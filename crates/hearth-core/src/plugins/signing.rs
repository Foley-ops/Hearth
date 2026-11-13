//! Package signatures (Plugin API v1 §10). Filled in by S242; until then every package is
//! reported as unsigned and installs.

use serde_json::{Value, json};

use super::install::Loaded;
use crate::CoreResult;

/// Check a package's signature; returns the status recorded with the install.
pub fn check(_loaded: &Loaded, _bytes: &[u8], _allow_unsigned: bool) -> CoreResult<Value> {
    Ok(json!({ "status": "unsigned" }))
}
