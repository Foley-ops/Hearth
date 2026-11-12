//! Command registry: name -> async handler + minimum role.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use hearth_core::auth::{Actor, Role};
use hearth_core::{CoreError, CoreResult};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::App;

/// Minimum role a command declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MinRole {
    /// No session needed.
    Public,
    /// Any signed-in household member, including students.
    Member,
    /// Guardians and co-teachers.
    Adult,
    /// Guardians only.
    Guardian,
}

/// Per-call context handed to every handler.
#[derive(Clone)]
pub struct Ctx {
    pub app: Arc<App>,
    pub actor: Option<Actor>,
    pub session_id: Option<String>,
}

impl Ctx {
    /// The signed-in actor (handlers for non-public commands can rely on it).
    pub fn actor(&self) -> CoreResult<&Actor> {
        self.actor.as_ref().ok_or_else(|| CoreError::forbidden("not signed in"))
    }

    pub fn pool(&self) -> &hearth_core::db::Pool {
        &self.app.pool
    }
}

type BoxFut = Pin<Box<dyn Future<Output = CoreResult<Value>> + Send>>;
type Handler = Arc<dyn Fn(Ctx, Value) -> BoxFut + Send + Sync>;

#[derive(Clone)]
pub struct Command {
    pub name: &'static str,
    pub min_role: MinRole,
    handler: Handler,
}

#[derive(Clone, Default)]
pub struct Registry {
    commands: BTreeMap<&'static str, Command>,
}

/// Parse a JSON payload into a typed request (`invalid` on mismatch).
pub fn parse<T: DeserializeOwned>(v: Value) -> CoreResult<T> {
    let v = if v.is_null() { Value::Object(Default::default()) } else { v };
    serde_json::from_value(v).map_err(|e| CoreError::invalid("payload", e.to_string()))
}

/// Serialize a response value.
pub fn ok<T: Serialize>(t: T) -> CoreResult<Value> {
    serde_json::to_value(t).map_err(CoreError::internal)
}

fn allowed(min: MinRole, actor: Option<&Actor>) -> CoreResult<()> {
    if min == MinRole::Public {
        return Ok(());
    }
    let actor = actor.ok_or_else(|| CoreError::forbidden("not signed in"))?;
    let ok = match min {
        MinRole::Public | MinRole::Member => true,
        MinRole::Adult => actor.role != Role::Student,
        MinRole::Guardian => actor.role == Role::Guardian,
    };
    if ok { Ok(()) } else { Err(CoreError::forbidden("you don't have access to this")) }
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add<F, Fut>(&mut self, name: &'static str, min_role: MinRole, f: F)
    where
        F: Fn(Ctx, Value) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = CoreResult<Value>> + Send + 'static,
    {
        let handler: Handler = Arc::new(move |ctx, v| Box::pin(f(ctx, v)));
        assert!(self.commands.insert(name, Command { name, min_role, handler }).is_none(), "duplicate command {name}");
    }

    pub fn get(&self, name: &str) -> Option<&Command> {
        self.commands.get(name)
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.commands.keys().copied().collect()
    }

    pub fn commands(&self) -> impl Iterator<Item = &Command> {
        self.commands.values()
    }

    /// Route a call: unknown -> `NotFound`; role below the declared minimum -> `Forbidden`.
    pub async fn call(&self, ctx: Ctx, name: &str, payload: Value) -> CoreResult<Value> {
        let cmd = self.get(name).ok_or_else(|| CoreError::not_found(format!("command {name}")))?;
        allowed(cmd.min_role, ctx.actor.as_ref())?;
        (cmd.handler)(ctx, payload).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn dummy_command() {
        let app = App::in_memory().await;
        let mut r = Registry::new();
        r.add("test.echo", MinRole::Public, |_ctx, v| async move { Ok(json!({ "echo": v })) });
        r.add("test.guarded", MinRole::Guardian, |_ctx, _v| async move { Ok(json!(true)) });
        let ctx = Ctx { app: app.clone(), actor: None, session_id: None };
        assert_eq!(r.call(ctx.clone(), "test.echo", json!(1)).await.unwrap(), json!({ "echo": 1 }));
        assert!(matches!(r.call(ctx.clone(), "nope", json!(null)).await, Err(CoreError::NotFound(_))));
        assert!(matches!(r.call(ctx, "test.guarded", json!(null)).await, Err(CoreError::Forbidden(_))));
        let student =
            Actor { user_id: "u".into(), role: Role::Student, household_id: "h".into(), student_id: Some("s".into()) };
        let ctx = Ctx { app, actor: Some(student), session_id: None };
        assert!(matches!(r.call(ctx, "test.guarded", json!(null)).await, Err(CoreError::Forbidden(_))));
    }
}
