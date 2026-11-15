//! The model gateway (AI_INTEGRATION §4). Hearth talks to models only through this module.
//!
//! A request reaches a [`Provider`] only as a [`Cleared`] value, and only code in `crate::ai` can
//! build one. Every model call therefore passes the gateway's policy check, pseudonymization and
//! call log. AI is optional: nothing else in Hearth depends on this module.
//!
//! ```
//! use hearth_core::ai::{DataClass, Tier};
//! // Data classes are ordered from "no household data" to "sensitive notes".
//! assert!(DataClass::D0 < DataClass::D1 && DataClass::D2 < DataClass::D3);
//! // A stored cloud allowance can be D0–D2. D3 never goes to a cloud model, so it reads as "no cloud".
//! assert_eq!(DataClass::parse_allowance(Some("D2")), Some(DataClass::D2));
//! assert_eq!(DataClass::parse_allowance(Some("D3")), None);
//! assert_eq!(DataClass::parse_allowance(None), None);
//! assert_eq!(serde_json::to_string(&Tier::Vision).unwrap(), "\"vision\"");
//! ```

use serde::{Deserialize, Serialize};

pub mod anthropic;
pub mod cache;
pub mod features;
pub mod gateway;
mod http;
pub mod key;
#[cfg(feature = "keychain")]
pub mod keychain;
pub mod ledger;
pub mod mock;
pub mod openai;
pub mod plugin;
pub mod policy;
pub mod probe;
pub mod prompts;
pub mod provider;
pub mod providers;
pub mod pseudo;
pub mod router;
pub mod runs;
pub mod secrets;
pub mod sensitive;
pub mod settings;
pub mod speech;
mod sse;
#[cfg(test)]
mod testing;
pub mod types;
pub mod validate;

pub use anthropic::Anthropic;
pub use key::ApiKey;
pub use openai::{Endpoint, OpenAiCompat};
pub use provider::{AiError, Cleared, Provider};
pub use providers::{HttpProviderFactory, NewProvider, ProviderFactory, ProviderKind, ProviderRow, ProviderView};
pub use secrets::{FileSecrets, MemorySecrets, SecretStore};
pub use types::*;

/// How sensitive the data in a request is (AI_INTEGRATION §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DataClass {
    /// No household data.
    D0,
    /// Household planning data without student work.
    D1,
    /// Student work and performance.
    D2,
    /// Sensitive notes. Never sent to a cloud model.
    D3,
}

impl DataClass {
    pub fn as_str(self) -> &'static str {
        match self {
            DataClass::D0 => "D0",
            DataClass::D1 => "D1",
            DataClass::D2 => "D2",
            DataClass::D3 => "D3",
        }
    }

    pub fn parse(s: &str) -> Option<DataClass> {
        match s {
            "D0" => Some(DataClass::D0),
            "D1" => Some(DataClass::D1),
            "D2" => Some(DataClass::D2),
            "D3" => Some(DataClass::D3),
            _ => None,
        }
    }

    /// A stored `allow_cloud_class`: the highest class a feature may send to a cloud model.
    /// `D0`–`D2` allow that much. Anything else, including `D3` and NULL, means no cloud.
    pub fn parse_allowance(s: Option<&str>) -> Option<DataClass> {
        s.and_then(DataClass::parse).filter(|c| *c != DataClass::D3)
    }
}

/// Model tiers a feature asks for (§4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Small,
    Vision,
    Long,
}

/// Where a provider runs. Decided from its URL, never from what someone typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Locality {
    Local,
    Cloud,
}

/// A model capability that the probe checks and a feature may need.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cap {
    Tools,
    JsonSchema,
    Images,
}
