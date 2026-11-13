use super::*;
use hearth_core::db::open_in_memory;
use hearth_core::scheduler::testkit::week;

fn probe() -> Vec<u8> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/plugins/probe.wasm"))
        .expect("fixtures/plugins/probe.wasm")
}

fn package(caps: &[&str]) -> Vec<u8> {
    let reports: Vec<Value> =
        ["students", "reading", "note", "fetch", "spin"].iter().map(|r| json!({ "id": r, "title": r })).collect();
    build(
        &json!({
            "id": "org.hearth.test.probe", "version": "0.1.0", "kind": "code-plugin", "title": "Probe",
            "wasm": "probe.wasm", "capabilities": caps, "reports": reports,
        }),
        &probe(),
    )
}

fn blobs() -> BlobStore {
    BlobStore::new(&std::env::temp_dir().join(format!("hearth-cp-{}", hearth_core::ids::new_id())))
}

fn opts() -> RunOptions {
    RunOptions { timeout: Duration::from_secs(5), ..Default::default() }
}

#[test]
fn capability_names_and_package_checks() {
    for ok in ["read:students", "read:reading", "report", "net:api.example.org"] {
        assert!(valid_capability(ok), "{ok}");
    }
    for bad in ["read:everything", "write:grades", "write:notes", "net:", "net:../x", "admin", "net:a b"] {
        assert!(!valid_capability(bad), "{bad}");
    }
    let i = inspect(&package(&["report", "read:students", "net:example.org"])).unwrap();
    assert_eq!(i.capabilities.len(), 3);
    assert!(i.capabilities[2].description.contains("example.org"));
    let no_report = build(
        &json!({ "id": "org.x.y", "version": "1", "kind": "code-plugin", "title": "X", "wasm": "p.wasm",
                 "reports": [{ "id": "r", "title": "R" }] }),
        &probe(),
    );
    assert!(inspect(&no_report).is_err(), "reports need the report capability");
    let not_wasm = build(
        &json!({ "id": "org.x.y", "version": "1", "kind": "code-plugin", "title": "X", "wasm": "p.wasm" }),
        b"MZ",
    );
    assert!(inspect(&not_wasm).is_err());
}

/// The S225 check: a plugin without a capability is denied.
#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_without_a_capability_is_denied() {
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let b = blobs();
    // Plugins never write (they will propose drafts in Plugin API v1): write:notes is not grantable.
    assert!(install(&pool, &b, &w.actor, &package(&["report", "write:notes"]), &[]).await.is_err());
    // Requested read:students, but the guardian approved only report.
    let v = install(&pool, &b, &w.actor, &package(&["report", "read:students"]), &["report".into()]).await.unwrap();
    assert_eq!(v.granted.len(), 1);
    let r = run_report(&pool, &b, &w.actor, &v.id, "students", &opts()).await;
    assert!(matches!(&r, Err(CoreError::Forbidden(m)) if m.contains("read:students")), "{r:?}");
    let r = run_report(&pool, &b, &w.actor, &v.id, "reading", &opts()).await;
    assert!(
        matches!(&r, Err(CoreError::Forbidden(m)) if m.contains("read:reading")),
        "never requested, never granted: {r:?}"
    );
    let r = run_report(&pool, &b, &w.actor, &v.id, "note", &opts()).await;
    assert!(matches!(r, Err(CoreError::Forbidden(_))));
    let notes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM note").fetch_one(&pool).await.unwrap();
    assert_eq!(notes, 0, "a denied write writes nothing");
    let r = run_report(&pool, &b, &w.actor, &v.id, "fetch", &opts()).await;
    assert!(matches!(&r, Err(CoreError::Forbidden(m)) if m.contains("net:example.org")), "{r:?}");

    // Approve more: the read now works, within the household only; writing is still refused.
    let v = install(
        &pool,
        &b,
        &w.actor,
        &package(&["report", "read:students"]),
        &["report".into(), "read:students".into()],
    )
    .await
    .unwrap();
    let r = run_report(&pool, &b, &w.actor, &v.id, "students", &opts()).await.unwrap();
    assert_eq!(r.rows.len(), 2);
    let r = run_report(&pool, &b, &w.actor, &v.id, "note", &opts()).await;
    assert!(matches!(&r, Err(CoreError::Forbidden(m)) if m.contains("write:notes")), "{r:?}");
    let notes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM note").fetch_one(&pool).await.unwrap();
    assert_eq!(notes, 0, "plugins never write directly");

    // Without `report`, no report runs at all; turned off, nothing runs.
    let v =
        install(&pool, &b, &w.actor, &package(&["report", "read:students"]), &["read:students".into()]).await.unwrap();
    assert!(v.reports.is_empty(), "reports only show once report is granted");
    assert!(matches!(run_report(&pool, &b, &w.actor, &v.id, "students", &opts()).await, Err(CoreError::Forbidden(_))));
    // Approving something the plugin never asked for is refused.
    assert!(install(&pool, &b, &w.actor, &package(&["report"]), &["read:reading".into()]).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn network_only_to_granted_domains() {
    // A local stand-in for the internet; tests never touch the live network.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf).await;
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello").await;
            });
        }
    });
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let b = blobs();
    let caps = ["report", "net:127.0.0.1"];
    let v = install(&pool, &b, &w.actor, &package(&caps), &caps.map(String::from)).await.unwrap();
    let ok = run_report(&pool, &b, &w.actor, &v.id, "fetch", &opts()).await;
    // The probe fetches its default URL (example.org) unless told otherwise: denied.
    assert!(matches!(&ok, Err(CoreError::Forbidden(m)) if m.contains("net:example.org")), "{ok:?}");
    // Through the host directly, with a URL on the granted host, it goes through.
    let ctx = host::HostCtx {
        pool: pool.clone(),
        household_id: w.actor.household_id.clone(),
        actor: w.actor.clone(),
        granted: Arc::new(caps.map(String::from).to_vec()),
        rt: tokio::runtime::Handle::current(),
        http: reqwest::Client::new(),
        log: Default::default(),
    };
    let input = json!({ "report": "fetch", "url": format!("http://127.0.0.1:{port}/data") }).to_string();
    let out = tokio::task::spawn_blocking(move || host::call(&probe(), ctx, "report", &input, Duration::from_secs(5)))
        .await
        .unwrap()
        .unwrap();
    assert!(out.contains("hello"), "{out}");
}

#[tokio::test(flavor = "multi_thread")]
async fn runaway_plugins_time_out() {
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let b = blobs();
    let v = install(&pool, &b, &w.actor, &package(&["report"]), &["report".into()]).await.unwrap();
    let quick = RunOptions { timeout: Duration::from_millis(300), ..Default::default() };
    let started = std::time::Instant::now();
    assert!(run_report(&pool, &b, &w.actor, &v.id, "spin", &quick).await.is_err());
    assert!(started.elapsed() < Duration::from_secs(5));
    set_enabled(&pool, &w.actor, &v.id, false).await.unwrap();
    assert!(run_report(&pool, &b, &w.actor, &v.id, "students", &opts()).await.is_err());
    uninstall(&pool, &w.actor, &v.id).await.unwrap();
    assert!(list(&pool, &w.actor).await.unwrap().is_empty());
    let student = Actor { role: hearth_core::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
    assert!(install(&pool, &b, &student, &package(&["report"]), &[]).await.is_err());
}

/// S226: the example plugin installs and renders "Reading minutes by week"
/// (`UPDATE_PLUGIN_FIXTURES=1` rebuilds plugins/reading-minutes.hplugin).
#[tokio::test(flavor = "multi_thread")]
async fn reading_minutes_example_plugin() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    let hplugin = root.join("reading-minutes.hplugin");
    if std::env::var("UPDATE_PLUGIN_FIXTURES").is_ok() {
        let manifest: Value =
            serde_json::from_str(&std::fs::read_to_string(root.join("reading-minutes/manifest.json")).unwrap())
                .unwrap();
        let wasm = std::fs::read(root.join("../fixtures/plugins/reading-minutes.wasm")).unwrap();
        std::fs::write(&hplugin, build(&manifest, &wasm)).unwrap();
    }
    let bytes = std::fs::read(&hplugin).expect("plugins/reading-minutes.hplugin");
    let i = inspect(&bytes).unwrap();
    assert_eq!(
        i.capabilities.iter().map(|c| c.capability.as_str()).collect::<Vec<_>>(),
        ["report", "read:students", "read:reading"]
    );
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let b = blobs();
    let all: Vec<String> = i.capabilities.iter().map(|c| c.capability.clone()).collect();
    let v = install(&pool, &b, &w.actor, &bytes, &all).await.unwrap();
    assert_eq!(v.reports[0].title, "Reading minutes by week");
    sqlx::query("INSERT INTO book (id, household_id, title, kind, created_at, updated_at) VALUES ('b1', ?, 'Heidi', 'reading', '', '')")
        .bind(&w.actor.household_id)
        .execute(&pool)
        .await
        .unwrap();
    for (entry, student) in [("e1", &w.eli), ("e2", &w.june)] {
        sqlx::query("INSERT INTO reading_entry (id, student_id, book_id, status, started_on) VALUES (?, ?, 'b1', 'reading', '2026-10-01')")
            .bind(entry)
            .bind(student)
            .execute(&pool)
            .await
            .unwrap();
    }
    // Eli: 30 + 25 this week (Mon Nov 9), 40 last week; June: 15 this week; one far-old session.
    for (id, entry, on, min) in [
        ("s1", "e1", "2026-11-09", 30),
        ("s2", "e1", "2026-11-11", 25),
        ("s3", "e1", "2026-11-04", 40),
        ("s4", "e2", "2026-11-10", 15),
        ("s5", "e1", "2026-01-05", 99),
    ] {
        sqlx::query("INSERT INTO reading_session (id, reading_entry_id, on_date, minutes) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind(entry)
            .bind(on)
            .bind(min)
            .execute(&pool)
            .await
            .unwrap();
    }
    let opts = RunOptions { today: Some("2026-11-12".into()), ..opts() };
    let r = run_report(&pool, &b, &w.actor, &v.id, "weekly", &opts).await.unwrap();
    assert_eq!(r.title, "Reading minutes by week");
    assert_eq!(r.rows.len(), 8);
    let names: Vec<&str> = r.columns.iter().map(String::as_str).collect();
    let eli = names.iter().position(|n| *n == "Eli").unwrap();
    let june = names.iter().position(|n| *n == "June").unwrap();
    let last = r.rows.last().unwrap();
    assert_eq!(last[0], json!("2026-11-09"));
    assert_eq!(
        (last[eli].clone(), last[june].clone(), last.last().unwrap().clone()),
        (json!(55), json!(15), json!(70))
    );
    let prev = &r.rows[6];
    assert_eq!((prev[0].clone(), prev[eli].clone()), (json!("2026-11-02"), json!(40)));
    assert_eq!(r.rows[0][0], json!("2026-09-21"));
    // Installed without read:reading, the same report is refused.
    let v = install(&pool, &b, &w.actor, &bytes, &["report".into(), "read:students".into()]).await.unwrap();
    assert!(matches!(run_report(&pool, &b, &w.actor, &v.id, "weekly", &opts).await, Err(CoreError::Forbidden(_))));
}
