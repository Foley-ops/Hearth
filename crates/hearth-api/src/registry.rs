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

/// Which MCP list a command appears in (AI_INTEGRATION §3.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum McpKind {
    Tool,
    Resource,
}

impl McpKind {
    pub fn as_str(self) -> &'static str {
        match self {
            McpKind::Tool => "tool",
            McpKind::Resource => "resource",
        }
    }
}

/// The MCP annotation on a command (AI_INTEGRATION §3.4). The MCP layer is generated from these:
/// a command with `expose: true` is published with its JSON Schema.
#[derive(Debug, Clone, Copy)]
pub struct Mcp {
    pub expose: bool,
    pub kind: McpKind,
    /// The lowest connection scope that may use it.
    pub scope: hearth_core::mcp::Scope,
    /// The most sensitive data it shares. `None` only for `hearth_apply_draft` (§3.4 "—").
    pub data_class: Option<hearth_core::ai::DataClass>,
    pub read_only: bool,
    /// Tool name, or URI template for a resource.
    pub name: &'static str,
    pub title: &'static str,
    /// Plain words, ending with what data it shares.
    pub description: &'static str,
    /// The input JSON Schema (2020-12), as text.
    pub input_schema: &'static str,
}

/// Per-call context handed to every handler.
#[derive(Clone)]
pub struct Ctx {
    pub app: Arc<App>,
    pub actor: Option<Actor>,
    pub session_id: Option<String>,
    /// Set only for calls from a connected AI app (MCP).
    pub mcp: Option<hearth_core::mcp::Caller>,
}

impl Ctx {
    /// A context for a UI or CLI call (not from a connected AI app).
    pub fn new(app: Arc<App>, actor: Option<Actor>, session_id: Option<String>) -> Self {
        Self { app, actor, session_id, mcp: None }
    }

    /// The signed-in household's blob store (tenant-scoped in hosted mode).
    pub fn blobs(&self) -> CoreResult<hearth_core::blobs::BlobStore> {
        Ok(self.app.blobs_for(&self.actor()?.household_id))
    }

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
    /// Set for commands a connected AI app may call; everything else is UI-only.
    pub mcp: Option<Mcp>,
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
        self.insert(name, min_role, None, f);
    }

    /// Add a command a connected AI app may call (AI_INTEGRATION §3.4). Only apps reach it: a UI
    /// call is refused, and apps reach nothing registered with `add`.
    pub fn add_mcp<F, Fut>(&mut self, name: &'static str, min_role: MinRole, mcp: Mcp, f: F)
    where
        F: Fn(Ctx, Value) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = CoreResult<Value>> + Send + 'static,
    {
        self.insert(name, min_role, Some(mcp), f);
    }

    fn insert<F, Fut>(&mut self, name: &'static str, min_role: MinRole, mcp: Option<Mcp>, f: F)
    where
        F: Fn(Ctx, Value) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = CoreResult<Value>> + Send + 'static,
    {
        if let Some(m) = &mcp {
            // Any annotation, exposed or not: turning `expose` on later must not create a clash.
            assert!(
                !self.commands.values().any(|c| c.mcp.is_some_and(|o| o.kind == m.kind && o.name == m.name)),
                "duplicate MCP {} {} on {name}",
                m.kind.as_str(),
                m.name
            );
        }
        let handler: Handler = Arc::new(move |ctx, v| Box::pin(f(ctx, v)));
        assert!(
            self.commands.insert(name, Command { name, min_role, mcp, handler }).is_none(),
            "duplicate command {name}"
        );
    }

    /// Exposed commands, tools first, each kind ordered by its MCP name (deterministic, §3.4).
    pub fn exposed(&self) -> Vec<(&'static str, Mcp)> {
        let mut out: Vec<(&'static str, Mcp)> =
            self.commands.values().filter_map(|c| c.mcp.filter(|m| m.expose).map(|m| (c.name, m))).collect();
        out.sort_by(|a, b| (a.1.kind, a.1.name).cmp(&(b.1.kind, b.1.name)));
        out
    }

    /// The command that implements a tool name or resource template.
    pub fn by_mcp_name(&self, kind: McpKind, name: &str) -> Option<(&'static str, Mcp)> {
        self.commands
            .values()
            .find_map(|c| c.mcp.filter(|m| m.expose && m.kind == kind && m.name == name).map(|m| (c.name, m)))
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
        // Connected AI apps reach only annotated commands, within their scope; the UI never reaches
        // those (AI_INTEGRATION §3.3–3.4). The MCP layer checks scope first so it can log the denial.
        match (&cmd.mcp, &ctx.mcp) {
            (Some(_), None) => return Err(CoreError::forbidden("Only connected AI apps use this")),
            (None, Some(_)) => return Err(CoreError::forbidden("AI apps can't use this")),
            (Some(m), Some(c)) if !m.expose || m.scope > c.scope => {
                return Err(CoreError::forbidden("This app's access doesn't include that"));
            }
            // An app always acts as the guardian who connected it (ADR-102), never as whoever else
            // a context might carry, so the role check above is about the connection's own guardian.
            (Some(_), Some(c)) if ctx.actor.as_ref() != Some(&c.actor) => {
                return Err(CoreError::forbidden("This app's access doesn't include that"));
            }
            _ => {}
        }
        if ctx.app.config.server.hosted && HOSTED_OPERATOR_ONLY.iter().any(|p| name.starts_with(p)) {
            return Err(CoreError::forbidden("On a hosted Hearth this is managed by the server operator"));
        }
        if !ctx.app.config.server.hosted && name == "auth.signup" {
            return Err(CoreError::forbidden("Sign-up is only for hosted Hearth"));
        }
        // Students never reach the community, whatever a command's role says (IDEA non-negotiable 3).
        if is_community(name) && ctx.actor.as_ref().is_some_and(|a| a.is_student()) {
            return Err(CoreError::forbidden("students cannot use the community"));
        }
        (cmd.handler)(ctx, payload).await
    }
}

/// Whole-database or shared-catalog features a household may not run on a hosted Hearth
/// (prefixes). Backups and imports cover every household; content packs and calendar accounts
/// are not yet per household (see DEFERRED.md).
pub const HOSTED_OPERATOR_ONLY: [&str; 19] = [
    "backup.",
    "import.",
    "pack.install",
    "pack.setEnabled",
    "pack.uninstall",
    "pack.uninstallPreview",
    "pack.approveUpdate",
    "pack.resume",
    "pack.preview",
    "pack.pause",
    "plugin.setKillSwitch",
    "plugin.setConfig",
    "calendar.connect",
    "calendar.disconnect",
    "calendar.remoteCalendars",
    "calendar.addLink",
    "calendar.removeLink",
    "calendar.sync",
    "calendar.adoptEvent",
];

/// Commands that belong to the parent community.
pub fn is_community(name: &str) -> bool {
    name.starts_with("community.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// S223: every community command (present and future) refuses student sessions.
    #[tokio::test]
    async fn students_get_forbidden_on_every_community_command() {
        let k = crate::testkit::Kit::new().await;
        let names: Vec<&str> = crate::registry().names().into_iter().filter(|n| is_community(n)).collect();
        assert!(names.len() >= 10, "{names:?}");
        for who in [k.eli.clone(), k.june.clone()] {
            let student = k.student_actor(&who);
            for n in &names {
                let r = k.as_actor(&student, n, json!({ "roomId": "!coop:hearth.test", "body": "hi" })).await;
                assert!(matches!(r, Err(CoreError::Forbidden(_))), "{n} as a student: {r:?}");
            }
        }
    }

    #[tokio::test]
    async fn dummy_command() {
        let app = App::in_memory().await;
        let mut r = Registry::new();
        r.add("test.echo", MinRole::Public, |_ctx, v| async move { Ok(json!({ "echo": v })) });
        r.add("test.guarded", MinRole::Guardian, |_ctx, _v| async move { Ok(json!(true)) });
        let ctx = Ctx::new(app.clone(), None, None);
        assert_eq!(r.call(ctx.clone(), "test.echo", json!(1)).await.unwrap(), json!({ "echo": 1 }));
        assert!(matches!(r.call(ctx.clone(), "nope", json!(null)).await, Err(CoreError::NotFound(_))));
        assert!(matches!(r.call(ctx, "test.guarded", json!(null)).await, Err(CoreError::Forbidden(_))));
        let student =
            Actor { user_id: "u".into(), role: Role::Student, household_id: "h".into(), student_id: Some("s".into()) };
        let ctx = Ctx::new(app, Some(student), None);
        assert!(matches!(r.call(ctx, "test.guarded", json!(null)).await, Err(CoreError::Forbidden(_))));
    }
}
