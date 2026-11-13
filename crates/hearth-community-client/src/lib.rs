//! Hearth's community client: a thin layer over the Matrix Rust SDK for the guardian-only
//! community (PROJECT §8.14). It signs in, lists joined rooms, reads and sends messages, and
//! creates groups. The homeserver URL comes from configuration; with none set the feature is
//! hidden. Who may call this (guardians only, never students) is enforced by `hearth-api`.
//!
//! The client keeps no store of its own (no encryption store, no sync loop): each call is one
//! client-server API request through the SDK, which keeps it simple to test against a mock.

use matrix_sdk::authentication::matrix::MatrixSession;
use matrix_sdk::ruma::api::client::{config, membership, message, redact, room, state};
use matrix_sdk::ruma::events::GlobalAccountDataEventType;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::{EventId, OwnedEventId};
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

/// Power level Hearth gives group moderators (Matrix convention: 50 moderator, 100 admin).
pub const MODERATOR_LEVEL: i64 = 50;

fn raw<T>(v: serde_json::Value) -> Result<matrix_sdk::ruma::serde::Raw<T>> {
    Ok(matrix_sdk::ruma::serde::Raw::from_json(
        serde_json::value::RawValue::from_string(v.to_string()).map_err(server)?,
    ))
}

impl CommunityClient {
    fn user(id: &str) -> Result<OwnedUserId> {
        UserId::parse(id.trim()).map_err(|_| Error::Invalid(format!("{id} is not a Matrix user id")))
    }

    fn event(id: &str) -> Result<OwnedEventId> {
        EventId::parse(id).map_err(|_| Error::Invalid("Not an event id".into()))
    }

    fn me(&self) -> Result<OwnedUserId> {
        self.client.user_id().map(|u| u.to_owned()).ok_or_else(|| Error::Server("not signed in".into()))
    }

    /// Report a message to the homeserver's administrators.
    pub async fn report(&self, room_id: &str, event_id: &str, reason: &str) -> Result<()> {
        let mut req = room::report_content::v3::Request::new(Self::room_id(room_id)?, Self::event(event_id)?);
        req.reason = Some(reason.trim().chars().take(500).collect()).filter(|r: &String| !r.is_empty());
        self.client.send(req).await.map_err(server)?;
        Ok(())
    }

    /// Users this account has blocked (Matrix "ignored users").
    pub async fn blocked(&self) -> Result<Vec<String>> {
        let req =
            config::get_global_account_data::v3::Request::new(self.me()?, GlobalAccountDataEventType::IgnoredUserList);
        let v: serde_json::Value = match self.client.send(req).await {
            Ok(r) => serde_json::from_str(r.account_data.json().get()).unwrap_or_default(),
            Err(_) => serde_json::Value::Null,
        };
        Ok(v["ignored_users"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default())
    }

    /// Block or unblock a user; their messages stop showing for this account.
    pub async fn set_blocked(&self, user: &str, blocked: bool) -> Result<Vec<String>> {
        let uid = Self::user(user)?;
        let mut list = self.blocked().await?;
        list.retain(|u| u != uid.as_str());
        if blocked {
            list.push(uid.to_string());
        }
        let map: serde_json::Map<String, serde_json::Value> =
            list.iter().map(|u| (u.clone(), serde_json::json!({}))).collect();
        let req = config::set_global_account_data::v3::Request::new_raw(
            self.me()?,
            GlobalAccountDataEventType::IgnoredUserList,
            raw(serde_json::json!({ "ignored_users": map }))?,
        );
        self.client.send(req).await.map_err(server)?;
        Ok(list)
    }

    async fn power_levels(&self, room: &RoomId) -> Result<serde_json::Value> {
        let req = state::get_state_event_for_key::v3::Request::new(
            room.to_owned(),
            StateEventType::RoomPowerLevels,
            String::new(),
        );
        let res = self.client.send(req).await.map_err(server)?;
        let v: serde_json::Value = serde_json::from_str(res.event_or_content.get()).map_err(server)?;
        Ok(v.get("content").cloned().unwrap_or(v))
    }

    /// This account's power level in a room (0 when unset).
    pub async fn my_level(&self, room_id: &str) -> Result<i64> {
        let pl = self.power_levels(&Self::room_id(room_id)?).await?;
        let me = self.me()?;
        Ok(pl["users"][me.as_str()].as_i64().or(pl["users_default"].as_i64()).unwrap_or(0))
    }

    /// Make someone a group moderator (or not). Needs a higher level than theirs.
    pub async fn set_moderator(&self, room_id: &str, user: &str, moderator: bool) -> Result<()> {
        let room = Self::room_id(room_id)?;
        let uid = Self::user(user)?;
        let mut pl = self.power_levels(&room).await?;
        if !pl["users"].is_object() {
            pl["users"] = serde_json::json!({});
        }
        if moderator {
            pl["users"][uid.as_str()] = serde_json::json!(MODERATOR_LEVEL);
        } else if let Some(m) = pl["users"].as_object_mut() {
            m.remove(uid.as_str());
        }
        let req = state::send_state_event::v3::Request::new_raw(
            room,
            StateEventType::RoomPowerLevels,
            String::new(),
            raw(pl)?,
        );
        self.client.send(req).await.map_err(server)?;
        Ok(())
    }

    /// Remove a member from a group (moderators).
    pub async fn remove_member(&self, room_id: &str, user: &str, reason: &str) -> Result<()> {
        let mut req = membership::kick_user::v3::Request::new(Self::room_id(room_id)?, Self::user(user)?);
        req.reason = Some(reason.trim().to_string()).filter(|r| !r.is_empty());
        self.client.send(req).await.map_err(server)?;
        Ok(())
    }

    /// Take down a message (its author, or a moderator).
    pub async fn redact(&self, room_id: &str, event_id: &str, reason: &str) -> Result<()> {
        let mut req = redact::redact_event::v3::Request::new(
            Self::room_id(room_id)?,
            Self::event(event_id)?,
            TransactionId::new(),
        );
        req.reason = Some(reason.trim().to_string()).filter(|r| !r.is_empty());
        self.client.send(req).await.map_err(server)?;
        Ok(())
    }
}

#[cfg(any(test, feature = "mock"))]
pub mod mock;

#[cfg(test)]
mod tests;
