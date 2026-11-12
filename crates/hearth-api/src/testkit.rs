//! Test harness: a set-up household with two students (Eli, June) and helpers to call any
//! command as the guardian, a co-teacher, or a student.

use std::sync::Arc;

use hearth_core::auth::{Actor, Role};
use hearth_core::{CoreResult, students};
use serde_json::Value;

use crate::{App, Ctx, Registry};

pub struct Kit {
    pub app: Arc<App>,
    pub registry: Registry,
    pub guardian: Actor,
    pub coteacher: Actor,
    pub eli: String,
    pub june: String,
    pub student_users: Vec<(String, String)>,
}

/// Call `command` on `registry` as `actor` (None = signed out).
pub async fn call(
    registry: &Registry,
    app: &Arc<App>,
    actor: Option<&Actor>,
    command: &str,
    payload: Value,
) -> CoreResult<Value> {
    registry.call(Ctx { app: app.clone(), actor: actor.cloned(), session_id: None }, command, payload).await
}

impl Kit {
    pub async fn new() -> Self {
        let app = App::in_memory().await;
        let registry = crate::registry();
        let (h, g) = hearth_core::auth::users::setup_guardian(
            &app.pool,
            hearth_core::auth::users::SetupGuardian {
                guardian_name: "Nick".into(),
                login: "nick".into(),
                password: "a long password".into(),
                household_name: "Demo Homeschool".into(),
                jurisdiction_id: "US-TX".into(),
                timezone: "America/Chicago".into(),
            },
        )
        .await
        .unwrap();
        let guardian = g.actor().unwrap();
        let new = |n: &str, b: &str| students::NewStudent {
            display_name: n.into(),
            birthdate: b.into(),
            ..Default::default()
        };
        let eli = students::create(&app.pool, &guardian, new("Eli", "2015-09-01")).await.unwrap().id;
        let june = students::create(&app.pool, &guardian, new("June", "2020-03-01")).await.unwrap().id;
        for (sid, pin) in [(&eli, "1111"), (&june, "2222")] {
            hearth_core::auth::users::set_student_pin(&app.pool, &guardian, sid, pin).await.unwrap();
        }
        sqlx::query("INSERT INTO app_user (id,household_id,role,display_name,login,created_at,updated_at) VALUES ('coteacher',?,'coteacher','Co','co','x','x')")
            .bind(&h.id)
            .execute(&app.pool)
            .await
            .unwrap();
        let coteacher =
            Actor { user_id: "coteacher".into(), role: Role::Coteacher, household_id: h.id.clone(), student_id: None };
        let mut student_users = Vec::new();
        for sid in [&eli, &june] {
            let u = hearth_core::auth::users::student_user(&app.pool, sid).await.unwrap().unwrap();
            student_users.push((sid.clone(), u.id));
        }
        Self { app, registry, guardian, coteacher, eli, june, student_users }
    }

    pub fn student_actor(&self, student_id: &str) -> Actor {
        Actor {
            user_id: self
                .student_users
                .iter()
                .find(|(s, _)| s == student_id)
                .map(|(_, u)| u.clone())
                .unwrap_or_default(),
            role: Role::Student,
            household_id: self.guardian.household_id.clone(),
            student_id: Some(student_id.to_string()),
        }
    }

    pub async fn guardian(&self, command: &str, payload: Value) -> CoreResult<Value> {
        call(&self.registry, &self.app, Some(&self.guardian), command, payload).await
    }

    pub async fn as_student(&self, student_id: &str, command: &str, payload: Value) -> CoreResult<Value> {
        call(&self.registry, &self.app, Some(&self.student_actor(student_id)), command, payload).await
    }

    pub async fn as_actor(&self, actor: &Actor, command: &str, payload: Value) -> CoreResult<Value> {
        call(&self.registry, &self.app, Some(actor), command, payload).await
    }
}
