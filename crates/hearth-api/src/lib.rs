//! hearth-api: the command registry, request/response types and role declarations.
//! Desktop IPC and the HTTP server both route into the same registry.

use std::path::PathBuf;
use std::sync::Arc;

use hearth_core::auth::lockout::PinLockout;
use hearth_core::blobs::BlobStore;
use hearth_core::config::Config;
use hearth_core::db::Pool;

pub mod commands;
#[cfg(test)]
pub mod matrix;
pub mod registry;
#[cfg(test)]
pub mod testkit;

pub use registry::{Ctx, MinRole, Registry};

/// Shared application state behind every command.
pub struct App {
    pub pool: Pool,
    pub blobs: BlobStore,
    pub data_dir: PathBuf,
    pub lockout: PinLockout,
    pub config: Config,
    /// Book lookup by ISBN (HTTP in the app, fixtures in tests).
    pub openlibrary: Arc<dyn hearth_core::books::openlibrary::OpenLibraryClient>,
    /// Program feed polling (start it with `start_background`).
    pub programs: Arc<hearth_core::programs::poller::Poller>,
}

impl App {
    pub fn new(pool: Pool, config: Config) -> Arc<Self> {
        let data_dir = config.data_dir();
        let programs = Arc::new(hearth_core::programs::poller::Poller::from_config(pool.clone(), &config.feeds));
        Arc::new(Self {
            blobs: BlobStore::new(&data_dir),
            programs,
            pool,
            data_dir,
            lockout: PinLockout::new(),
            config,
            openlibrary: Arc::new(hearth_core::books::openlibrary::HttpOpenLibrary::new()),
        })
    }

    /// An app over a fresh in-memory database and a temp data dir (tests).
    pub async fn in_memory() -> Arc<Self> {
        let pool = hearth_core::db::open_in_memory().await.expect("in-memory db");
        let dir = std::env::temp_dir().join(format!("hearth-test-{}", hearth_core::ids::new_id()));
        let mut config = Config::default();
        config.storage.data_dir = dir.to_string_lossy().to_string();
        let mut app = Self::new(pool, config);
        Arc::get_mut(&mut app).expect("fresh app").openlibrary =
            Arc::new(hearth_core::books::openlibrary::FixtureOpenLibrary::repo());
        app
    }
}

impl App {
    /// Where backups go: `backup.dir`, else `<data_dir>/backups`.
    pub fn backup_dir(&self) -> PathBuf {
        if self.config.backup.dir.trim().is_empty() {
            self.data_dir.join("backups")
        } else {
            PathBuf::from(&self.config.backup.dir)
        }
    }

    /// Background jobs: program feed polling (on start, then every `feeds.poll_hours`) and the
    /// daily backup (checked hourly; one snapshot per day, pruned to `backup.keep_daily`).
    pub fn start_background(self: &Arc<Self>) {
        let clock = Arc::new(hearth_core::programs::poller::SystemClock);
        self.programs.clone().spawn(clock);
        let app = self.clone();
        tokio::spawn(async move {
            loop {
                let dir = app.backup_dir();
                let keep = app.config.backup.keep_daily.max(1);
                if let Err(e) = hearth_core::backup::daily(&app.pool, &app.blobs, &dir, keep, chrono::Utc::now()).await
                {
                    tracing::warn!("daily backup failed: {e}");
                }
                tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
            }
        });
    }
}

/// The full registry of every command.
pub fn registry() -> Registry {
    let mut r = Registry::new();
    commands::register_all(&mut r);
    r
}
