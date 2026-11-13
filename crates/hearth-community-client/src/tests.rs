use super::*;

fn cfg(url: &str) -> Config {
    Config { homeserver: Some(url.to_string()) }
}

#[tokio::test]
async fn not_configured_means_hidden() {
    assert!(matches!(CommunityClient::login(&Config::default(), "ana", "pw").await, Err(Error::NotConfigured)));
    let bad = Config { homeserver: Some("ftp://example.org".into()) };
    assert!(matches!(CommunityClient::login(&bad, "ana", "pw").await, Err(Error::Invalid(_))));
}

#[tokio::test]
async fn sign_in_list_send_read_and_create_against_a_mock_homeserver() {
    let (url, st) = mock::spawn().await;
    assert!(matches!(CommunityClient::login(&cfg(&url), "ana", "nope").await, Err(Error::Server(_))));
    let (c, session) = CommunityClient::login(&cfg(&url), "ana", "pw").await.unwrap();
    assert_eq!(session.user_id(), mock::USER);
    let rooms = c.rooms().await.unwrap();
    assert_eq!(rooms.len(), 1);
    assert_eq!(rooms[0].name.as_deref(), Some("Hill Country Co-op"));
    assert_eq!(rooms[0].topic.as_deref(), Some("Park days and field trips"));
    c.send("!coop:hearth.test", "Park day Friday at 10?").await.unwrap();
    c.send("!coop:hearth.test", "We'll bring snacks").await.unwrap();
    assert!(c.send("!coop:hearth.test", "  ").await.is_err());
    let msgs = c.messages("!coop:hearth.test", 20).await.unwrap();
    assert_eq!(
        msgs.iter().map(|m| m.body.as_str()).collect::<Vec<_>>(),
        ["Park day Friday at 10?", "We'll bring snacks"]
    );
    let ev = serde_json::json!({ "kind": "event", "title": "Park day", "start": "2026-11-20T10:00:00-06:00", "end": "2026-11-20T12:00:00-06:00" });
    c.send_hearth("!coop:hearth.test", "Park day, Nov 20 at 10", ev.clone()).await.unwrap();
    let last = c.messages("!coop:hearth.test", 20).await.unwrap().pop().unwrap();
    assert_eq!(last.hearth, Some(ev));
    let huge = serde_json::json!({ "kind": "pack", "dataBase64": "A".repeat(MAX_PAYLOAD) });
    assert!(c.send_hearth("!coop:hearth.test", "big", huge).await.is_err());
    // A kept session resumes without signing in again.
    let json = serde_json::to_string(&session).unwrap();
    let again = CommunityClient::restore(&serde_json::from_str(&json).unwrap()).await.unwrap();
    let id = again.create_group("Math circle", Some("Saturdays"), &["@bo:hearth.test".into()]).await.unwrap();
    assert!(again.rooms().await.unwrap().iter().any(|r| r.room_id == id && r.name.as_deref() == Some("Math circle")));
    assert!(again.create_group("x", None, &["not-a-user".into()]).await.is_err());
    let dm = again.create_direct("@bo:hearth.test").await.unwrap();
    let s = st.lock().unwrap();
    assert_eq!(s.logins, 1, "restore does not sign in again");
    assert!(s.rooms[&dm].direct);
    assert_eq!(s.rooms[&id].invited, ["@bo:hearth.test"]);
}
