//! Command handlers, one module per area.

pub mod a11y;
pub mod ai;
pub mod assessment;
pub mod auth;
pub mod backup;
pub mod books;
pub mod builder;
pub mod calendar;
pub mod categories;
pub mod community;
pub mod compliance;
pub mod courses;
pub mod drafts;
pub mod export;
pub mod helpers;
pub mod library;
pub mod mcp;
pub mod pack;
pub mod people;
pub mod plugin_ui;
pub mod portfolio;
pub mod privacy;
pub mod progress;
pub mod proposals;
pub mod schedule;
pub mod speech;
pub mod terms;
pub mod today;
pub mod transcript;
pub mod tutor;
pub mod work;

use crate::Registry;

pub fn register_all(r: &mut Registry) {
    a11y::register(r);
    ai::register(r);
    auth::register(r);
    assessment::register(r);
    people::register(r);
    pack::register(r);
    plugin_ui::register(r);
    portfolio::register(r);
    privacy::register(r);
    progress::register(r);
    terms::register(r);
    today::register(r);
    transcript::register(r);
    tutor::register(r);
    helpers::register(r);
    categories::register(r);
    community::register(r);
    compliance::register(r);
    schedule::register(r);
    speech::register(r);
    courses::register(r);
    drafts::register(r);
    export::register(r);
    library::register(r);
    mcp::register(r);
    books::register(r);
    backup::register(r);
    builder::register(r);
    calendar::register(r);
    work::register(r);
}
