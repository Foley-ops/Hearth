//! Command handlers, one module per area.

pub mod auth;
pub mod people;

use crate::Registry;

pub fn register_all(r: &mut Registry) {
    auth::register(r);
    people::register(r);
}
