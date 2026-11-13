//! The host side: Extism setup and the capability-checked functions a plugin may import from
//! `extism:host/user`. Every function checks the grant first and fails the call if it is missing.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use extism::{Manifest, PTR, PluginBuilder, UserData, Wasm, host_fn};
use hearth_core::auth::Actor;
use hearth_core::db::Pool;
use hearth_core::{CoreError, CoreResult};
use serde_json::{Value, json};

#[derive(Clone)]
pub struct HostCtx {
    pub pool: Pool,
    pub household_id: String,
    pub actor: Actor,
    pub granted: Arc<Vec<String>>,
    pub rt: tokio::runtime::Handle,
    pub http: reqwest::Client,
    /// Capabilities the plugin was denied during this call (for the error message).
    pub log: Arc<Mutex<Vec<String>>>,
}

impl HostCtx {
    fn require(&self, cap: &str) -> Result<(), extism::Error> {
        if self.granted.iter().any(|g| g == cap) {
            return Ok(());
        }
        self.log.lock().unwrap().push(cap.to_string());
        Err(extism::Error::msg(format!("capability denied: {cap}")))
    }

    /// `net:example.org` allows example.org and *.example.org.
    fn require_host(&self, host: &str) -> Result<(), extism::Error> {
        let ok = self
            .granted
            .iter()
            .filter_map(|g| g.strip_prefix("net:"))
            .any(|d| host == d || host.ends_with(&format!(".{d}")));
        if ok {
            return Ok(());
        }
        self.log.lock().unwrap().push(format!("net:{host}"));
        Err(extism::Error::msg(format!("capability denied: net:{host}")))
    }
}

fn manifest(wasm: &[u8], timeout: Duration) -> Manifest {
    // 16 MiB of linear memory; no WASI, no files, no Extism HTTP (allowed_hosts stays empty).
    Manifest::new([Wasm::data(wasm.to_vec())]).with_timeout(timeout).with_memory_max(256)
}

fn denied(e: extism::Error, log: &Mutex<Vec<String>>) -> CoreError {
    let caps = log.lock().unwrap().clone();
    if let Some(c) = caps.first() {
        return CoreError::forbidden(format!("capability denied: {c}"));
    }
    CoreError::invalid("plugin", format!("The plugin failed: {e}"))
}

/// Check that a module compiles and links against Hearth's host functions.
pub fn compile(wasm: &[u8]) -> CoreResult<()> {
    let builder = PluginBuilder::new(manifest(wasm, Duration::from_secs(5))).with_wasi(false);
    // Link with stand-in functions that refuse everything: compilation only.
    let refuse = UserData::new(());
    let b = ["hearth_read", "hearth_http_get"].iter().fold(builder, |b, name| {
        b.with_function(*name, [PTR], [PTR], refuse.clone(), |_, _, _, _| Err(extism::Error::msg("not running")))
    });
    let b =
        b.with_function("hearth_write", [PTR, PTR], [PTR], refuse, |_, _, _, _| Err(extism::Error::msg("not running")));
    b.build().map(|_| ()).map_err(|e| CoreError::invalid("plugin", format!("The module cannot be loaded: {e}")))
}

host_fn!(hearth_read(ctx: HostCtx; entity: String) -> String {
    let c = ctx.get()?;
    let c = c.lock().unwrap().clone();
    c.require(&format!("read:{entity}"))?;
    let v = c.rt.block_on(read(&c.pool, &c.household_id, &entity)).map_err(|e| extism::Error::msg(e.to_string()))?;
    Ok(v.to_string())
});

host_fn!(hearth_write(ctx: HostCtx; entity: String, data: String) -> String {
    let c = ctx.get()?;
    let c = c.lock().unwrap().clone();
    c.require(&format!("write:{entity}"))?;
    let v: Value = serde_json::from_str(&data)?;
    let out = c.rt.block_on(write(&c, &entity, v)).map_err(|e| extism::Error::msg(e.to_string()))?;
    Ok(out.to_string())
});

host_fn!(hearth_http_get(ctx: HostCtx; url: String) -> String {
    let c = ctx.get()?;
    let c = c.lock().unwrap().clone();
    let (scheme, rest) = url.split_once("://").ok_or_else(|| extism::Error::msg("not a URL"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("").to_ascii_lowercase();
    let local = host == "127.0.0.1" || host == "localhost";
    if scheme != "https" && !(scheme == "http" && local) {
        return Err(extism::Error::msg("only https:// requests are allowed"));
    }
    c.require_host(&host)?;
    let body = c.rt.block_on(async {
        let r = c.http.get(&url).timeout(Duration::from_secs(10)).send().await?;
        let status = r.status().as_u16();
        let bytes = r.bytes().await?;
        Ok::<_, reqwest::Error>((status, bytes))
    }).map_err(|e| extism::Error::msg(e.to_string()))?;
    if body.1.len() > 1024 * 1024 {
        return Err(extism::Error::msg("response too large"));
    }
    Ok(json!({ "status": body.0, "body": String::from_utf8_lossy(&body.1) }).to_string())
});

async fn read(pool: &Pool, household: &str, entity: &str) -> CoreResult<Value> {
    let rows: Vec<(String,)> = match entity {
        "students" => {
            sqlx::query_as(
                "SELECT json_object('id', id, 'displayName', display_name, 'gradeLabel', grade_label)
                 FROM student WHERE household_id=? AND archived=0 ORDER BY display_name",
            )
            .bind(household)
            .fetch_all(pool)
            .await?
        }
        "reading" => sqlx::query_as(
            "SELECT json_object('studentId', e.student_id, 'date', s.on_date, 'minutes', s.minutes, 'pages', s.pages,
                   'bookTitle', b.title)
                 FROM reading_session s JOIN reading_entry e ON e.id=s.reading_entry_id JOIN book b ON b.id=e.book_id
                 JOIN student st ON st.id=e.student_id WHERE st.household_id=? ORDER BY s.on_date",
        )
        .bind(household)
        .fetch_all(pool)
        .await?,
        "courses" => {
            sqlx::query_as(
                "SELECT json_object('id', id, 'title', title) FROM course WHERE household_id=? ORDER BY title",
            )
            .bind(household)
            .fetch_all(pool)
            .await?
        }
        "assignments" => {
            sqlx::query_as(
                "SELECT json_object('id', a.id, 'studentId', a.student_id, 'courseId', a.course_id, 'title', a.title,
                   'dueDate', a.due_date, 'status', a.status)
                 FROM assignment a JOIN course c ON c.id=a.course_id WHERE c.household_id=? ORDER BY a.due_date",
            )
            .bind(household)
            .fetch_all(pool)
            .await?
        }
        other => return Err(CoreError::invalid("entity", format!("unknown entity {other}"))),
    };
    Ok(Value::Array(rows.into_iter().filter_map(|(s,)| serde_json::from_str(&s).ok()).collect()))
}

async fn write(c: &HostCtx, entity: &str, v: Value) -> CoreResult<Value> {
    match entity {
        "notes" => {
            let n: hearth_core::notes::NewNote = serde_json::from_value(json!({
                "studentId": v["studentId"], "body": v["body"], "onDate": v["onDate"]
            }))
            .map_err(|e| CoreError::invalid("note", e.to_string()))?;
            let today = chrono::Utc::now().date_naive();
            let note = hearth_core::notes::create(&c.pool, &c.actor, n, today).await?;
            Ok(json!({ "id": note.id }))
        }
        other => Err(CoreError::invalid("entity", format!("unknown entity {other}"))),
    }
}

/// Run `function` with `input` in a fresh plugin instance (blocking; call from spawn_blocking).
pub fn call(wasm: &[u8], ctx: HostCtx, function: &str, input: &str, timeout: Duration) -> CoreResult<String> {
    let log = ctx.log.clone();
    let data = UserData::new(ctx);
    let mut plugin = PluginBuilder::new(manifest(wasm, timeout))
        .with_wasi(false)
        .with_function("hearth_read", [PTR], [PTR], data.clone(), hearth_read)
        .with_function("hearth_write", [PTR, PTR], [PTR], data.clone(), hearth_write)
        .with_function("hearth_http_get", [PTR], [PTR], data, hearth_http_get)
        .build()
        .map_err(|e| CoreError::invalid("plugin", format!("The module cannot be loaded: {e}")))?;
    if !plugin.function_exists(function) {
        return Err(CoreError::invalid("plugin", format!("The plugin has no {function} function")));
    }
    plugin.call::<&str, String>(function, input).map_err(|e| denied(e, &log))
}
