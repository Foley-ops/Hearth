//! Command handlers, one module per area.

pub mod assessment;
pub mod auth;
pub mod backup;
pub mod books;
pub mod builder;
pub mod calendar;
pub mod categories;
pub mod codeplugin;
pub mod community;
pub mod compliance;
pub mod courses;
pub mod drafts;
pub mod export;
pub mod library;
pub mod pack;
pub mod people;
pub mod plugin_ui;
pub mod portfolio;
pub mod privacy;
pub mod schedule;
pub mod terms;
pub mod today;
pub mod transcript;
pub mod work;

use crate::Registry;

pub fn register_all(r: &mut Registry) {
    auth::register(r);
    assessment::register(r);
    people::register(r);
    pack::register(r);
    plugin_ui::register(r);
    portfolio::register(r);
    privacy::register(r);
    terms::register(r);
    today::register(r);
    transcript::register(r);
    categories::register(r);
    codeplugin::register(r);
    community::register(r);
    compliance::register(r);
    schedule::register(r);
    courses::register(r);
    drafts::register(r);
    export::register(r);
    library::register(r);
    books::register(r);
    backup::register(r);
    builder::register(r);
    calendar::register(r);
    work::register(r);
}
