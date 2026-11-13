//! Hearth's community client: a thin layer over the Matrix Rust SDK for the guardian-only
//! community (PROJECT §8.14). It signs in, lists joined rooms, reads and sends messages, and
//! creates groups. The homeserver URL comes from configuration; with none set the feature is
//! hidden. Who may call this (guardians only, never students) is enforced by `hearth-api`.
//!
//! The client keeps no store of its own (no encryption store, no sync loop): each call is one
//! client-server API request through the SDK, which keeps it simple to test against a mock.

use matrix_sdk::authentication::matrix::MatrixSession;
use matrix_sdk::ruma::api::client::{membership, message, room, state};
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::{OwnedRoomId, OwnedUserId, RoomId, TransactionId, UInt, UserId};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("The community is not set up on this Hearth (no homeserver configured)")]
    NotConfigured,
    #[error("{0}")]
    Invalid(String),
    #[error("The community server said: {0}")]
    Server(String),
}

pub type Result<T> = std::result::Result<T, Error>;

fn server(e: impl std::fmt::Display) -> Error {
    Error::Server(e.to_string())
}

/// Where the community lives. `homeserver: None` hides the feature.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Config {
    pub homeserver: Option<String>,
}

/// A signed-in session, kept by the caller (Hearth stores it locally, never exports it).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub homeserver: String,
    pub matrix: MatrixSession,
}

impl Session {
    pub fn user_id(&self) -> &str {
        self.matrix.meta.user_id.as_str()
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoomSummary {
    pub room_id: String,
    pub name: Option<String>,
    pub topic: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub event_id: String,
    pub sender: String,
    pub body: String,
    /// Milliseconds since the Unix epoch, from the server.
    pub ts: u64,
    /// Hearth's structured payload (`org.hearth` in the content): a local event or a share.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hearth: Option<serde_json::Value>,
}

/// Key under which Hearth puts structured data in a message's content. Other Matrix clients
/// just show the plain-text body.
pub const HEARTH_KEY: &str = "org.hearth";
/// Largest structured payload Hearth will put in one message (events must stay under 64 KiB).
pub const MAX_PAYLOAD: usize = 48 * 1024;

pub struct CommunityClient {
    client: matrix_sdk::Client,
    homeserver: String,
}

async fn build(homeserver: &str) -> Result<matrix_sdk::Client> {
    let url = url_ok(homeserver)?;
    matrix_sdk::Client::builder().homeserver_url(url).build().await.map_err(server)
}

fn url_ok(h: &str) -> Result<String> {
    let h = h.trim().trim_end_matches('/');
    if !(h.starts_with("https://") || h.starts_with("http://127.0.0.1") || h.starts_with("http://localhost")) {
        return Err(Error::Invalid("The homeserver must be an https:// address".into()));
    }
    Ok(h.to_string())
}

impl CommunityClient {
    /// Sign in with a username and password; returns the client and the session to keep.
    pub async fn login(config: &Config, username: &str, password: &str) -> Result<(Self, Session)> {
        let hs = config.homeserver.as_deref().ok_or(Error::NotConfigured)?;
        let client = build(hs).await?;
        client
            .matrix_auth()
            .login_username(username.trim(), password)
            .initial_device_display_name("Hearth")
            .send()
            .await
            .map_err(server)?;
        let matrix = client.matrix_auth().session().ok_or_else(|| Error::Server("no session after sign-in".into()))?;
        let homeserver = url_ok(hs)?;
        Ok((Self { client, homeserver: homeserver.clone() }, Session { homeserver, matrix }))
    }

    /// Resume a kept session (no network call).
    pub async fn restore(session: &Session) -> Result<Self> {
        let client = build(&session.homeserver).await?;
        client.restore_session(session.matrix.clone()).await.map_err(server)?;
        Ok(Self { client, homeserver: session.homeserver.clone() })
    }

    pub fn homeserver(&self) -> &str {
        &self.homeserver
    }

    pub fn user_id(&self) -> Option<String> {
        self.client.user_id().map(|u| u.to_string())
    }

    fn room_id(id: &str) -> Result<OwnedRoomId> {
        RoomId::parse(id).map_err(|_| Error::Invalid("Not a room id".into()))
    }

    async fn state_string(&self, room: &RoomId, kind: StateEventType, field: &str) -> Option<String> {
        let req = state::get_state_event_for_key::v3::Request::new(room.to_owned(), kind, String::new());
        let res = self.client.send(req).await.ok()?;
        let v: serde_json::Value = serde_json::from_str(res.event_or_content.get()).ok()?;
        let v = v.get("content").unwrap_or(&v);
        v.get(field).and_then(|x| x.as_str()).map(str::to_string)
    }

    /// Rooms the user has joined, with their names and topics.
    pub async fn rooms(&self) -> Result<Vec<RoomSummary>> {
        let res = self.client.send(membership::joined_rooms::v3::Request::new()).await.map_err(server)?;
        let mut out = Vec::new();
        for id in res.joined_rooms {
            out.push(RoomSummary {
                name: self.state_string(&id, StateEventType::RoomName, "name").await,
                topic: self.state_string(&id, StateEventType::RoomTopic, "topic").await,
                room_id: id.to_string(),
            });
        }
        Ok(out)
    }

    /// Send a plain-text message; returns the event id.
    pub async fn send(&self, room_id: &str, body: &str) -> Result<String> {
        let body = body.trim();
        if body.is_empty() {
            return Err(Error::Invalid("Write a message".into()));
        }
        let content = RoomMessageEventContent::text_plain(body);
        let req =
            message::send_message_event::v3::Request::new(Self::room_id(room_id)?, TransactionId::new(), &content)
                .map_err(server)?;
        Ok(self.client.send(req).await.map_err(server)?.event_id.to_string())
    }

    /// Send a text message that also carries a Hearth payload (an event, a shared pack…).
    pub async fn send_hearth(&self, room_id: &str, body: &str, payload: serde_json::Value) -> Result<String> {
        let mut content = serde_json::json!({ "msgtype": "m.text", "body": body.trim() });
        content[HEARTH_KEY] = payload;
        let text = content.to_string();
        if text.len() > MAX_PAYLOAD {
            return Err(Error::Invalid("That is too large to share in a message".into()));
        }
        let raw =
            matrix_sdk::ruma::serde::Raw::from_json(serde_json::value::RawValue::from_string(text).map_err(server)?);
        let req = message::send_message_event::v3::Request::new_raw(
            Self::room_id(room_id)?,
            TransactionId::new(),
            matrix_sdk::ruma::events::MessageLikeEventType::RoomMessage,
            raw,
        );
        Ok(self.client.send(req).await.map_err(server)?.event_id.to_string())
    }

    /// The latest text messages in a room, oldest first.
    pub async fn messages(&self, room_id: &str, limit: u32) -> Result<Vec<Message>> {
        let mut req = message::get_message_events::v3::Request::backward(Self::room_id(room_id)?);
        req.limit = UInt::from(limit.clamp(1, 100));
        let res = self.client.send(req).await.map_err(server)?;
        let mut out: Vec<Message> = res
            .chunk
            .iter()
            .filter_map(|raw| {
                let v: serde_json::Value = serde_json::from_str(raw.json().get()).ok()?;
                if v["type"] != "m.room.message" {
                    return None;
                }
                Some(Message {
                    event_id: v["event_id"].as_str()?.to_string(),
                    sender: v["sender"].as_str()?.to_string(),
                    body: v["content"]["body"].as_str()?.to_string(),
                    ts: v["origin_server_ts"].as_u64().unwrap_or(0),
                    hearth: v["content"].get(HEARTH_KEY).cloned(),
                })
            })
            .collect();
        out.reverse();
        Ok(out)
    }

    /// Create a private group (invite-only room) and return its id.
    pub async fn create_group(&self, name: &str, topic: Option<&str>, invite: &[String]) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("Name the group".into()));
        }
        let mut req = room::create_room::v3::Request::new();
        req.name = Some(name.to_string());
        req.topic = topic.map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
        req.preset = Some(room::create_room::v3::RoomPreset::PrivateChat);
        req.invite = invite
            .iter()
            .map(|u| UserId::parse(u.as_str()).map_err(|_| Error::Invalid(format!("{u} is not a Matrix user id"))))
            .collect::<Result<Vec<OwnedUserId>>>()?;
        Ok(self.client.send(req).await.map_err(server)?.room_id.to_string())
    }

    /// Start a direct conversation with one parent.
    pub async fn create_direct(&self, user: &str) -> Result<String> {
        let uid = UserId::parse(user).map_err(|_| Error::Invalid(format!("{user} is not a Matrix user id")))?;
        let mut req = room::create_room::v3::Request::new();
        req.is_direct = true;
        req.preset = Some(room::create_room::v3::RoomPreset::TrustedPrivateChat);
        req.invite = vec![uid];
        Ok(self.client.send(req).await.map_err(server)?.room_id.to_string())
    }
}

#[cfg(any(test, feature = "mock"))]
pub mod mock;

#[cfg(test)]
mod tests;
