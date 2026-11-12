//! App users: guardians (login + password), co-teachers, and student portal users (PIN).

use serde::{Deserialize, Serialize};

use crate::auth::hash::{hash, hash_pin, validate_password, verify};
use crate::auth::lockout::PinLockout;
use crate::auth::{Actor, Role};
use crate::db::Pool;
use crate::household::{self, Household};
use crate::ids::new_id;
use crate::time::{now_iso, now_utc};
use crate::{CoreError, CoreResult, audit, students};

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub household_id: String,
    pub role: String,
    pub display_name: String,
    pub login: Option<String>,
    #[serde(skip)]
    pub password_hash: Option<String>,
    #[serde(skip)]
    pub pin_hash: Option<String>,
    pub student_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl User {
    pub fn actor(&self) -> CoreResult<Actor> {
        Ok(Actor {
            user_id: self.id.clone(),
            role: Role::parse(&self.role).ok_or_else(|| CoreError::internal("bad role"))?,
            household_id: self.household_id.clone(),
            student_id: self.student_id.clone(),
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupGuardian {
    pub guardian_name: String,
    pub login: String,
    pub password: String,
    pub household_name: String,
    pub jurisdiction_id: String,
    pub timezone: String,
}

pub async fn has_guardian(pool: &Pool) -> CoreResult<bool> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM app_user WHERE role='guardian'").fetch_one(pool).await?;
    Ok(n > 0)
}

pub async fn get(pool: &Pool, id: &str) -> CoreResult<User> {
    sqlx::query_as("SELECT * FROM app_user WHERE id=?")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("user"))
}

/// First run: create the household and its guardian. `Conflict` once a guardian exists.
pub async fn setup_guardian(pool: &Pool, s: SetupGuardian) -> CoreResult<(Household, User)> {
    if has_guardian(pool).await? {
        return Err(CoreError::Conflict("This household is already set up".into()));
    }
    if s.guardian_name.trim().is_empty() {
        return Err(CoreError::invalid("guardianName", "Your name is required"));
    }
    let login = s.login.trim().to_lowercase();
    if login.is_empty() {
        return Err(CoreError::invalid("login", "Login is required"));
    }
    validate_password(&s.password)?;
    let h = household::create(pool, &s.household_name, &s.jurisdiction_id, &s.timezone).await?;
    let id = new_id();
    let now = now_iso();
    sqlx::query("INSERT INTO app_user (id,household_id,role,display_name,login,password_hash,created_at,updated_at) VALUES (?,?,'guardian',?,?,?,?,?)")
        .bind(&id)
        .bind(&h.id)
        .bind(s.guardian_name.trim())
        .bind(&login)
        .bind(hash(&s.password)?)
        .bind(&now)
        .bind(&now)
        .execute(pool)
        .await?;
    let user = get(pool, &id).await?;
    audit::record(pool, Some(&user.actor()?), "auth.setupGuardian", &h.id, serde_json::json!({})).await?;
    Ok((h, user))
}

/// Guardian / co-teacher login. Wrong login or password -> `Forbidden` (same message).
pub async fn login(pool: &Pool, login: &str, password: &str) -> CoreResult<User> {
    let user: Option<User> = sqlx::query_as("SELECT * FROM app_user WHERE login=? AND role!='student'")
        .bind(login.trim().to_lowercase())
        .fetch_optional(pool)
        .await?;
    match user {
        Some(u) if u.password_hash.as_deref().is_some_and(|h| verify(password, h)) => Ok(u),
        _ => Err(CoreError::forbidden("Login or password is incorrect")),
    }
}

/// The portal user for a student, if one exists.
pub async fn student_user(pool: &Pool, student_id: &str) -> CoreResult<Option<User>> {
    Ok(sqlx::query_as("SELECT * FROM app_user WHERE student_id=? AND role='student'")
        .bind(student_id)
        .fetch_optional(pool)
        .await?)
}

/// Set (or change) a student's PIN, creating their portal user if needed.
pub async fn set_student_pin(pool: &Pool, actor: &Actor, student_id: &str, pin: &str) -> CoreResult<()> {
    let s = students::get_in(pool, actor, student_id).await?;
    let pin_hash = hash_pin(pin)?;
    let now = now_iso();
    match student_user(pool, student_id).await? {
        Some(u) => {
            sqlx::query("UPDATE app_user SET pin_hash=?, display_name=?, updated_at=? WHERE id=?")
                .bind(&pin_hash)
                .bind(&s.display_name)
                .bind(&now)
                .bind(&u.id)
                .execute(pool)
                .await?;
            crate::auth::session::revoke_user(pool, &u.id).await?;
        }
        None => {
            sqlx::query("INSERT INTO app_user (id,household_id,role,display_name,pin_hash,student_id,created_at,updated_at) VALUES (?,?,'student',?,?,?,?,?)")
                .bind(new_id())
                .bind(&s.household_id)
                .bind(&s.display_name)
                .bind(&pin_hash)
                .bind(student_id)
                .bind(&now)
                .bind(&now)
                .execute(pool)
                .await?;
        }
    }
    audit::record(pool, Some(actor), "student.setPin", student_id, serde_json::json!({})).await
}

/// Student sign-in by tile + PIN, rate-limited by `lockout`.
pub async fn login_student_pin(pool: &Pool, lockout: &PinLockout, student_id: &str, pin: &str) -> CoreResult<User> {
    let now = now_utc();
    lockout.check(student_id, now)?;
    let student = students::get(pool, student_id).await.map_err(|_| CoreError::forbidden("Unknown student"))?;
    if student.archived {
        return Err(CoreError::forbidden("Unknown student"));
    }
    let user =
        student_user(pool, student_id).await?.ok_or_else(|| CoreError::forbidden("Ask a grown-up to set your PIN"))?;
    let ok = user.pin_hash.as_deref().is_some_and(|h| verify(pin, h));
    lockout.attempt(student_id, ok, now)?;
    Ok(user)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentTile {
    pub id: String,
    pub display_name: String,
    pub color: String,
}

/// Students who can sign in (active, with a PIN): shown on the student sign-in panel.
pub async fn student_tiles(pool: &Pool) -> CoreResult<Vec<StudentTile>> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT s.id, s.display_name, s.color FROM student s JOIN app_user u ON u.student_id=s.id AND u.role='student'
         WHERE s.archived=0 AND u.pin_hash IS NOT NULL ORDER BY s.birthdate",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(id, display_name, color)| StudentTile { id, display_name, color }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;

    pub fn setup() -> SetupGuardian {
        SetupGuardian {
            guardian_name: "Nick".into(),
            login: "Nick@Example.org".into(),
            password: "a long password".into(),
            household_name: "Demo Homeschool".into(),
            jurisdiction_id: "US-TX".into(),
            timezone: "America/Chicago".into(),
        }
    }

    #[tokio::test]
    async fn setup_once_login_and_pin() {
        let pool = open_in_memory().await.unwrap();
        let (h, g) = setup_guardian(&pool, setup()).await.unwrap();
        assert!(matches!(setup_guardian(&pool, setup()).await, Err(CoreError::Conflict(_))));
        assert_eq!(login(&pool, "nick@example.org", "a long password").await.unwrap().id, g.id);
        assert!(matches!(login(&pool, "nick@example.org", "nope").await, Err(CoreError::Forbidden(_))));
        let actor = g.actor().unwrap();
        let s = students::create(
            &pool,
            &actor,
            students::NewStudent { display_name: "June".into(), birthdate: "2020-03-01".into(), ..Default::default() },
        )
        .await
        .unwrap();
        assert!(student_tiles(&pool).await.unwrap().is_empty());
        set_student_pin(&pool, &actor, &s.id, "2468").await.unwrap();
        assert_eq!(student_tiles(&pool).await.unwrap().len(), 1);
        let lock = PinLockout::new();
        let u = login_student_pin(&pool, &lock, &s.id, "2468").await.unwrap();
        assert_eq!(u.household_id, h.id);
        assert!(login_student_pin(&pool, &lock, &s.id, "1111").await.is_err());
    }
}
