//! ADR-177: on a hosted Hearth each household has its own content-pack catalog and its own
//! calendar accounts. Household B can neither see nor change household A's packs, catalog rows,
//! calendar accounts, links or synced events; the shared built-in catalog stays read-only; and a
//! hosted CalDAV address must be https on the public internet (ADR-160).

use std::sync::Arc;
use std::sync::atomic::Ordering;

use base64::Engine;
use hearth_core::CoreError;
use serde_json::{Value, json};

use crate::isolation::{A_CAL_EVENT, A_CAL_LINK, A_PACK, Other, install_a_pack, other_household, seed_a};
use crate::testkit::Kit;

async fn hosted() -> (Kit, Other) {
    let k = Kit::with_config(|c| c.server.hosted = true).await;
    seed_a(&k).await;
    let b = other_household(&k).await;
    (k, b)
}

/// The catalog rows (as JSON) with this `household_id` (`null` for the shared built-ins).
async fn catalog_rows(k: &Kit, household: &str) -> Vec<String> {
    let owner = format!("\"household_id\":{household}");
    crate::isolation::dump(&k.app.pool)
        .await
        .into_iter()
        .filter(|r| hearth_core::export::scope::CATALOG.iter().any(|t| r.starts_with(&format!("{t}:"))))
        .filter(|r| r.contains(&owner))
        .collect()
}

/// Every row (as JSON) of every table that holds household A's id.
async fn a_rows(k: &Kit) -> Vec<String> {
    let a = &k.guardian.household_id;
    crate::isolation::dump(&k.app.pool).await.into_iter().filter(|r| r.contains(a.as_str())).collect()
}

async fn ok(k: &Kit, who: &hearth_core::auth::Actor, cmd: &str, payload: Value) -> Value {
    k.as_actor(who, cmd, payload).await.unwrap_or_else(|e| panic!("{cmd}: {e:?}"))
}

#[tokio::test]
async fn content_packs_are_per_household_on_a_hosted_hearth() {
    let (k, b) = hosted().await;
    let a = k.guardian.household_id.clone();
    // B installs the same pack: B's own copy, with B's own ids.
    install_a_pack(&k, &b.guardian).await;
    let reads = [
        ("template.list", json!({})),
        ("library.resources", json!({})),
        ("library.studies", json!({})),
        ("category.list", json!({})),
        ("schedule.listRange", json!({ "from": "2026-11-09T00:00:00Z", "to": "2026-11-14T00:00:00Z" })),
        ("pack.list", json!({})),
        ("export.json", json!({})),
    ];
    let read_all = |who: hearth_core::auth::Actor| {
        let k = &k;
        async move {
            let mut out = Vec::new();
            for (cmd, p) in &reads {
                out.push((cmd.to_string(), ok(k, &who, cmd, p.clone()).await.to_string()));
            }
            out
        }
    };
    let seen = read_all(b.guardian.clone()).await;
    for (cmd, text) in &seen {
        assert!(!text.contains(&a), "{cmd} as B shows household A's rows");
    }
    let joined: String = seen.iter().map(|(_, t)| t.as_str()).collect();
    for own in [
        format!("org.example.a-only/template/a-only-journal@{}", b.household_id),
        format!("org.example.a-only/resource/a-only-guide@{}", b.household_id),
        format!("org.example.a-only/study/a-only-study@{}", b.household_id),
        "A-only research".to_string(),
        "A-only category".to_string(),
        "A-only field day".to_string(),
        // The shared built-ins too.
        "aops-section".to_string(),
        "core-resources:khan-academy".to_string(),
    ] {
        assert!(joined.contains(&own), "B sees its own {own}");
    }
    // A's switch is A's: disabling hides A's copy only, and the other way round.
    ok(&k, &k.guardian, "pack.setEnabled", json!({ "id": A_PACK, "enabled": false })).await;
    let mine = |v: Value| v.to_string().contains("a-only-journal");
    assert!(!mine(ok(&k, &k.guardian, "template.list", json!({})).await));
    assert!(mine(ok(&k, &b.guardian, "template.list", json!({})).await));
    let cats = ok(&k, &b.guardian, "category.list", json!({})).await.to_string();
    assert!(cats.contains("A-only category"), "B's category still shows");
    ok(&k, &k.guardian, "pack.setEnabled", json!({ "id": A_PACK, "enabled": true })).await;
    ok(&k, &b.guardian, "pack.setEnabled", json!({ "id": A_PACK, "enabled": false })).await;
    assert!(mine(ok(&k, &k.guardian, "template.list", json!({})).await));
    // A links its resource to its course; B can't link A's resource or use A's template.
    let a_resource = format!("org.example.a-only/resource/a-only-guide@{a}");
    ok(&k, &k.guardian, "library.addToCourse", json!({ "resourceId": a_resource, "courseId": k.course })).await;
    let b_course =
        ok(&k, &b.guardian, "course.create", json!({ "title": "B course", "gradingScheme": "complete" })).await;
    let r = k
        .as_actor(&b.guardian, "library.addToCourse", json!({ "resourceId": a_resource, "courseId": b_course["id"] }))
        .await;
    assert!(matches!(r, Err(CoreError::NotFound(_))), "{r:?}");
    let a_template = format!("org.example.a-only/template/a-only-journal@{a}");
    let e = hearth_core::templates::get(&k.app.pool, &b.household_id, &a_template).await;
    assert!(matches!(e, Err(CoreError::NotFound(_))));
    // B's uninstall removes B's rows only: A's rows (and A's course link) are unchanged, and the
    // shared built-ins are untouched.
    let before = a_rows(&k).await;
    let shared = catalog_rows(&k, "null").await;
    assert!(shared.iter().any(|r| r.contains("aops-section")), "the built-ins are shared rows");
    let b_json = format!("\"{}\"", b.household_id);
    let s = ok(&k, &b.guardian, "pack.uninstallPreview", json!({ "id": A_PACK })).await;
    assert_eq!(s["removes"]["templates"], 1, "{s}");
    ok(&k, &b.guardian, "pack.uninstall", json!({ "id": A_PACK, "confirm": true })).await;
    assert_eq!(a_rows(&k).await, before, "A's rows are unchanged");
    assert_eq!(catalog_rows(&k, "null").await, shared, "the shared built-ins are untouched");
    assert!(before.iter().any(|r| r.starts_with("course_resource:") && r.contains("a-only-guide")));
    assert!(catalog_rows(&k, &b_json).await.is_empty(), "B's copy is gone");
    // Deleting B (hosted) removes B's catalog rows only.
    install_a_pack(&k, &b.guardian).await;
    assert!(!catalog_rows(&k, &b_json).await.is_empty());
    ok(&k, &b.guardian, "privacy.deleteHousehold", json!({ "confirm": "Other Homeschool" })).await;
    assert!(catalog_rows(&k, &b_json).await.is_empty());
    assert_eq!(a_rows(&k).await, before);
    assert_eq!(catalog_rows(&k, "null").await, shared);
}

/// A content pack that also carries a compliance pack.
fn with_compliance() -> Vec<u8> {
    let mut files = hearth_core::plugins::package::unzip(&crate::isolation::a_pack()).unwrap();
    let mut m: Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
    m["provides"]["compliance"] = json!("content/compliance/");
    files.insert("manifest.json".into(), m.to_string().into_bytes());
    let yaml = "jurisdiction: US-ZZ\nname: Example\nversion: '1'\nlast_verified: 2026-11-12\nverified: false\nsources: [https://example.org]\nrequirements: []\n";
    files.insert("content/compliance/zz.yaml".into(), yaml.as_bytes().to_vec());
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    hearth_core::plugins::package::build(&refs)
}

#[tokio::test]
async fn a_hosted_household_installs_content_packs_only() {
    let (k, b) = hosted().await;
    let code = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/plugins/reading-report.hpack")).unwrap();
    for (what, bytes) in [("code plugin", code), ("compliance pack", with_compliance())] {
        let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
        for cmd in ["pack.preview", "pack.install"] {
            let r = k.as_actor(&b.guardian, cmd, json!({ "dataBase64": data, "allowUnsigned": true })).await;
            assert!(matches!(&r, Err(CoreError::Forbidden(m)) if m.contains(what)), "{cmd} {what}: {r:?}");
        }
    }
    assert_eq!(ok(&k, &b.guardian, "pack.list", json!({})).await, json!([]));
    // The kill switch is the operator's; a household's plugin settings are its own.
    let r = k.as_actor(&b.guardian, "plugin.setKillSwitch", json!({ "on": true })).await;
    assert!(matches!(&r, Err(CoreError::Forbidden(m)) if m.contains("every household")), "{r:?}");
    let r = k.as_actor(&b.guardian, "plugin.setConfig", json!({ "id": A_PACK, "values": {} })).await;
    assert!(matches!(r, Err(CoreError::NotFound(_))), "B has no such plugin: {r:?}");
    // A desktop Hearth still installs the code plugin.
    let desktop = Kit::new().await;
    let code = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/plugins/reading-report.hpack")).unwrap();
    let data = base64::engine::general_purpose::STANDARD.encode(&code);
    let p = ok(&desktop, &desktop.guardian, "pack.preview", json!({ "dataBase64": data })).await;
    assert_eq!(p["kind"], "code");
}

#[tokio::test]
async fn calendar_accounts_are_per_household_on_a_hosted_hearth() {
    let (k, b) = hosted().await;
    let a = k.guardian.household_id.clone();
    let providers = ok(&k, &b.guardian, "calendar.providers", json!({})).await;
    assert!(providers.as_array().unwrap().iter().all(|p| p["connected"] == false), "{providers}");
    let mine = ok(&k, &k.guardian, "calendar.providers", json!({})).await;
    assert!(mine.as_array().unwrap().iter().any(|p| p["provider"] == "caldav" && p["connected"] == true));
    assert_eq!(ok(&k, &b.guardian, "calendar.links", json!({})).await, json!([]));
    assert_eq!(ok(&k, &b.guardian, "calendar.sync", json!({})).await, json!([]));
    let r = k.as_actor(&b.guardian, "calendar.remoteCalendars", json!({ "provider": "caldav" })).await;
    assert!(r.unwrap_err().to_string().contains("Not connected"), "B's account, not A's");
    let before = a_rows(&k).await;
    ok(&k, &b.guardian, "calendar.disconnect", json!({ "provider": "caldav" })).await;
    ok(&k, &b.guardian, "calendar.removeLink", json!({ "id": A_CAL_LINK })).await;
    let r = k
        .as_actor(&b.guardian, "calendar.adoptEvent", json!({ "externalEventId": A_CAL_EVENT, "categoryId": "x" }))
        .await;
    assert!(matches!(r, Err(CoreError::NotFound(_))), "{r:?}");
    assert_eq!(a_rows(&k).await, before, "A's account, link and event are unchanged");
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM external_event WHERE id=?")
        .bind(A_CAL_EVENT)
        .fetch_one(&k.app.pool)
        .await
        .unwrap();
    assert_eq!(n, 1);
    assert!(k.app.secrets.get(&a, "calendar:caldav:password#0").await.unwrap().is_some(), "A's password is kept");
    // Google and Microsoft sign-in comes back to the server, so a hosted Hearth doesn't offer it.
    let configured = Kit::with_config(|c| {
        c.server.hosted = true;
        c.calendar.google.client_id = "registered".into();
    })
    .await;
    let p = ok(&configured, &configured.guardian, "calendar.providers", json!({})).await;
    assert!(p.as_array().unwrap().iter().all(|x| x["configured"] == (x["provider"] == "caldav")), "{p}");
    let r = configured.as_actor(&configured.guardian, "calendar.connect", json!({ "provider": "google" })).await;
    assert!(matches!(r, Err(CoreError::Forbidden(_))), "{r:?}");
    // Deleting A forgets A's calendar password too.
    ok(&k, &k.guardian, "privacy.deleteHousehold", json!({ "confirm": "Demo Homeschool" })).await;
    assert!(k.app.secrets.get(&a, "calendar:caldav:password#0").await.unwrap().is_none());
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM calendar_account").fetch_one(&k.app.pool).await.unwrap();
    assert_eq!(left, 0);
}

/// ADR-160: a household-entered CalDAV address on a hosted Hearth reaches the public internet
/// only: a literal local address, a name that resolves inward and a calendar id pointing inward
/// are all refused, and nothing reaches this computer.
#[tokio::test]
async fn a_hosted_caldav_address_to_a_private_network_is_refused() {
    let (port, hits) = crate::link_check_tests::local_server();
    let mut app = crate::App::in_memory_with(|c| c.server.hosted = true).await;
    Arc::get_mut(&mut app).unwrap().resolver = Arc::new(crate::link_check_tests::Inward);
    let registry = crate::registry();
    let (_, g) = hearth_core::auth::users::signup_guardian(
        &app.pool,
        hearth_core::auth::users::SetupGuardian {
            guardian_name: "Bo".into(),
            login: "bo".into(),
            password: "a long password too".into(),
            household_name: "Bo Home".into(),
            jurisdiction_id: "US-TX".into(),
            timezone: "America/Chicago".into(),
        },
    )
    .await
    .unwrap();
    let guardian = g.actor().unwrap();
    let call = |cmd: &'static str, p: Value| {
        let (registry, app, guardian) = (&registry, &app, &guardian);
        async move { crate::testkit::call(registry, app, Some(guardian), cmd, p).await }
    };
    for url in [
        format!("http://127.0.0.1:{port}/"),
        format!("https://127.0.0.1:{port}/"),
        format!("https://[::1]:{port}/"),
        format!("https://192.168.1.10:{port}/"),
        format!("https://inside.example:{port}/"),
    ] {
        let r =
            call("calendar.connect", json!({ "provider": "caldav", "url": url, "user": "me", "password": "pw" })).await;
        assert!(matches!(&r, Err(CoreError::Invalid { field, .. }) if field == "url"), "{url}: {r:?}");
    }
    for id in [format!("https://10.0.0.5:{port}/cal/"), format!("http://dav.example:{port}/cal/")] {
        let r = call("calendar.addLink", json!({ "provider": "caldav", "calendarId": id })).await;
        assert!(matches!(&r, Err(CoreError::Invalid { field, .. }) if field == "calendarId"), "{id}: {r:?}");
    }
    assert_eq!(hits.load(Ordering::SeqCst), 0, "the hosted server never connected");
    let p = call("calendar.providers", json!({})).await.unwrap();
    assert!(p.as_array().unwrap().iter().all(|x| x["connected"] == false), "nothing was saved");
    // A desktop Hearth may reach a CalDAV server on its own computer.
    let desktop = Kit::new().await;
    let r = desktop
        .guardian(
            "calendar.connect",
            json!({ "provider": "caldav", "url": format!("http://127.0.0.1:{port}/"), "user": "me", "password": "pw" }),
        )
        .await;
    assert!(r.is_err(), "the test server is not a CalDAV server");
    assert!(hits.load(Ordering::SeqCst) > 0, "but the desktop reached it");
}
