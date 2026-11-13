//! Profile storage: PostgreSQL in production (feature `postgres`), memory for tests and demos.
//! Secrets are stored only as SHA-256 hashes.

use std::sync::Mutex;

use sha2::{Digest, Sha256};

use crate::{Profile, ProfileInput, Query};

pub fn hash(secret: &str) -> String {
    Sha256::digest(secret.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn new_id() -> String {
    let mut b = [0u8; 12];
    getrandom::fill(&mut b).expect("random");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn matches(p: &ProfileInput, q: &Query) -> bool {
    let eq = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    p.area.state == q.state
        && q.area.as_deref().is_none_or(|a| eq(&p.area.name, a))
        && q.age_band.as_deref().is_none_or(|b| p.age_bands.iter().any(|x| x == b))
        && q.approach.as_deref().is_none_or(|a| p.approaches.iter().any(|x| x == a))
        && q.interest.as_deref().is_none_or(|i| p.interests.iter().any(|x| eq(x, i)))
}

pub enum Store {
    Memory(Mutex<Vec<(String, String, ProfileInput)>>),
    #[cfg(feature = "postgres")]
    Postgres(sqlx::PgPool),
}

impl Store {
    pub fn memory() -> Self {
        Store::Memory(Mutex::default())
    }

    /// Connect and run the migrations.
    #[cfg(feature = "postgres")]
    pub async fn postgres(url: &str) -> Result<Self, String> {
        let pool =
            sqlx::postgres::PgPoolOptions::new().max_connections(8).connect(url).await.map_err(|e| e.to_string())?;
        sqlx::migrate!("./migrations").run(&pool).await.map_err(|e| e.to_string())?;
        Ok(Store::Postgres(pool))
    }

    pub async fn create(&self, p: &ProfileInput, secret: &str) -> Result<String, String> {
        let id = new_id();
        match self {
            Store::Memory(m) => m.lock().unwrap().push((id.clone(), hash(secret), p.clone())),
            #[cfg(feature = "postgres")]
            Store::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO profile (id, secret_hash, display_name, contact, state, area_kind, area_name, age_bands, approaches, interests, bio)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
                )
                .bind(&id)
                .bind(hash(secret))
                .bind(p.display_name.trim())
                .bind(p.contact.trim())
                .bind(&p.area.state)
                .bind(&p.area.kind)
                .bind(p.area.name.trim())
                .bind(&p.age_bands)
                .bind(&p.approaches)
                .bind(&p.interests)
                .bind(&p.bio)
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
            }
        }
        Ok(id)
    }

    pub async fn update(&self, id: &str, secret: &str, p: &ProfileInput) -> Result<bool, String> {
        match self {
            Store::Memory(m) => {
                let mut v = m.lock().unwrap();
                match v.iter_mut().find(|(i, h, _)| i == id && *h == hash(secret)) {
                    Some(row) => {
                        row.2 = p.clone();
                        Ok(true)
                    }
                    None => Ok(false),
                }
            }
            #[cfg(feature = "postgres")]
            Store::Postgres(pool) => {
                let r = sqlx::query(
                    "UPDATE profile SET display_name=$3, contact=$4, state=$5, area_kind=$6, area_name=$7, age_bands=$8,
                       approaches=$9, interests=$10, bio=$11, updated_at=now() WHERE id=$1 AND secret_hash=$2",
                )
                .bind(id)
                .bind(hash(secret))
                .bind(p.display_name.trim())
                .bind(p.contact.trim())
                .bind(&p.area.state)
                .bind(&p.area.kind)
                .bind(p.area.name.trim())
                .bind(&p.age_bands)
                .bind(&p.approaches)
                .bind(&p.interests)
                .bind(&p.bio)
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
                Ok(r.rows_affected() == 1)
            }
        }
    }

    pub async fn delete(&self, id: &str, secret: &str) -> Result<bool, String> {
        match self {
            Store::Memory(m) => {
                let mut v = m.lock().unwrap();
                let before = v.len();
                v.retain(|(i, h, _)| !(i == id && *h == hash(secret)));
                Ok(v.len() < before)
            }
            #[cfg(feature = "postgres")]
            Store::Postgres(pool) => {
                let r = sqlx::query("DELETE FROM profile WHERE id=$1 AND secret_hash=$2")
                    .bind(id)
                    .bind(hash(secret))
                    .execute(pool)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(r.rows_affected() == 1)
            }
        }
    }

    /// Matching profiles, newest first, at most 50.
    pub async fn search(&self, q: &Query) -> Result<Vec<Profile>, String> {
        match self {
            Store::Memory(m) => Ok(m
                .lock()
                .unwrap()
                .iter()
                .rev()
                .filter(|(_, _, p)| matches(p, q))
                .take(50)
                .map(|(id, _, p)| Profile { id: id.clone(), input: p.clone() })
                .collect()),
            #[cfg(feature = "postgres")]
            Store::Postgres(pool) => {
                type Row =
                    (String, String, String, String, String, String, Vec<String>, Vec<String>, Vec<String>, String);
                let rows: Vec<Row> = sqlx::query_as(
                    "SELECT id, display_name, contact, state, area_kind, area_name, age_bands, approaches, interests, bio
                     FROM profile WHERE state=$1
                       AND ($2::text IS NULL OR lower(area_name)=lower($2))
                       AND ($3::text IS NULL OR $3 = ANY(age_bands))
                       AND ($4::text IS NULL OR $4 = ANY(approaches))
                       AND ($5::text IS NULL OR EXISTS (SELECT 1 FROM unnest(interests) i WHERE lower(i)=lower($5)))
                     ORDER BY created_at DESC LIMIT 50",
                )
                .bind(&q.state)
                .bind(&q.area)
                .bind(&q.age_band)
                .bind(&q.approach)
                .bind(&q.interest)
                .fetch_all(pool)
                .await
                .map_err(|e| e.to_string())?;
                Ok(rows
                    .into_iter()
                    .map(|r| Profile {
                        id: r.0,
                        input: ProfileInput {
                            display_name: r.1,
                            contact: r.2,
                            area: crate::Area { state: r.3, kind: r.4, name: r.5 },
                            age_bands: r.6,
                            approaches: r.7,
                            interests: r.8,
                            bio: r.9,
                        },
                    })
                    .collect())
            }
        }
    }
}
