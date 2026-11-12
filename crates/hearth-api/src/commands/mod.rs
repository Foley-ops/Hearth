//! Command handlers, one module per area.

pub mod auth;

use crate::Registry;

pub fn register_all(r: &mut Registry) {
    auth::register(r);
}
