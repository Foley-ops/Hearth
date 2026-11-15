//! hearth-api: the command registry, request/response types and role declarations.
//! Desktop IPC and the HTTP server both route into the same registry.

use std::path::PathBuf;
use std::sync::Arc;

use hearth_core::auth::lockout::PinLockout;
use hearth_core::blobs::BlobStore;
use hearth_core::config::Config;
use hearth_core::db::Pool;

pub mod a11y;
pub mod ai_features;
pub mod commands;
#[cfg(test)]
pub mod isolation;
#[cfg(test)]
pub mod matrix;
pub mod registry;
/// Student helpers in the portal (S352): word help, the practice quiz and dictation.
pub mod student_ai;
/// The student AI authorization sweep (S356, ADR-156).
#[cfg(test)]
mod student_ai_matrix;
/// The fixture household, for this crate's tests and (feature `testkit`) other crates' tests.
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;

pub use registry::{Ctx, Mcp, McpKind, MinRole, Registry};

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
    /// Where AI provider keys are kept: the OS keychain on the desktop, an encrypted file on servers,
    /// memory in tests. Never the database.
    pub secrets: Arc<dyn hearth_core::ai::SecretStore>,
    /// The model gateway: every AI call goes through it.
    pub ai: Arc<hearth_core::ai::gateway::Gateway>,
}

impl App {
    /// Blob storage for a household: its own folder in hosted mode, the shared store otherwise.
    pub fn blobs_for(&self, household_id: &str) -> BlobStore {
        if self.config.server.hosted { self.blobs.scoped(household_id) } else { self.blobs.clone() }
    }

    pub fn new(pool: Pool, config: Config) -> Arc<Self> {
        let secrets = Arc::new(hearth_core::ai::FileSecrets::new(&config.data_dir(), config.server.hosted));
        Self::new_with_secrets(pool, config, secrets)
    }

    /// An app whose AI keys live in `secrets` (the desktop passes the OS keychain).
    pub fn new_with_secrets(pool: Pool, config: Config, secrets: Arc<dyn hearth_core::ai::SecretStore>) -> Arc<Self> {
        let data_dir = config.data_dir();
        let ai = Arc::new(hearth_core::ai::gateway::Gateway::new(pool.clone(), secrets.clone(), config.server.hosted));
        // Speech engines on this machine (ADR-146); catalog downloads are the only network use.
        ai.set_speech(Arc::new(hearth_core::ai::speech::SpeechEngines::from_config(
            &config,
            Arc::new(hearth_core::ai::speech::models::HttpSource),
        )));
        let programs = Arc::new(hearth_core::programs::poller::Poller::from_config(pool.clone(), &config.feeds));
        Arc::new(Self {
            blobs: BlobStore::new(&data_dir),
            programs,
            pool,
            data_dir,
            lockout: PinLockout::new(),
            config,
            openlibrary: Arc::new(hearth_core::books::openlibrary::HttpOpenLibrary::new()),
            ai,
            secrets,
        })
    }

    /// How plugins run here: with the model gateway for `hearth_ai_complete`.
    pub fn plugin_run_options(&self) -> hearth_core::plugins::runtime::RunOptions {
        hearth_core::plugins::runtime::RunOptions { ai: Some(self.ai.clone()), ..Default::default() }
    }

    /// An app over a fresh in-memory database and a temp data dir (tests).
    pub async fn in_memory() -> Arc<Self> {
        Self::in_memory_with(|_| {}).await
    }

    /// An in-memory app with a tweaked configuration (tests).
    pub async fn in_memory_with(edit: impl FnOnce(&mut Config)) -> Arc<Self> {
        let pool = hearth_core::db::open_in_memory().await.expect("in-memory db");
        let dir = std::env::temp_dir().join(format!("hearth-test-{}", hearth_core::ids::new_id()));
        let mut config = Config::default();
        config.storage.data_dir = dir.to_string_lossy().to_string();
        edit(&mut config);
        let mut app = Self::new(pool, config);
        let fresh = Arc::get_mut(&mut app).expect("fresh app");
        fresh.openlibrary = Arc::new(hearth_core::books::openlibrary::FixtureOpenLibrary::repo());
        fresh.secrets = Arc::new(hearth_core::ai::MemorySecrets::default());
        fresh.ai = Arc::new(hearth_core::ai::gateway::Gateway::new(
            fresh.pool.clone(),
            fresh.secrets.clone(),
            fresh.config.server.hosted,
        ));
        // No test app can start a download.
        fresh.ai.set_speech(Arc::new(hearth_core::ai::speech::SpeechEngines::from_config(
            &fresh.config,
            Arc::new(hearth_core::ai::speech::NoNetwork),
        )));
        app
    }
}

impl App {
    /// Is the weekly library link check on (`[library] link_check`, off by default) and due?
    pub async fn link_check_due(&self, now: chrono::DateTime<chrono::Utc>) -> bool {
        self.config.library.link_check && hearth_core::library::linkcheck::due(&self.pool, now).await.unwrap_or(false)
    }

    /// Background jobs: program feed polling (on start, then every `feeds.poll_hours`) and the
    /// daily backup (checked hourly; one snapshot per day, pruned to `backup.keep_daily`).
    pub fn start_background(self: &Arc<Self>) {
        // Recordings a crash left in <data_dir>/speech/tmp.
        self.ai.speech().sweep_tmp();
        let clock = Arc::new(hearth_core::programs::poller::SystemClock);
        self.programs.clone().spawn(clock);
        // Plugin events (Plugin API v1 §7): delivered soon after they are emitted, retried every minute;
        // clock events (week, term, compliance due) are checked on the same beat.
        let app = self.clone();
        tokio::spawn(async move {
            loop {
                let opts = app.plugin_run_options();
                let blobs = |h: &str| app.blobs_for(h);
                if let Err(e) = hearth_core::plugins::events::tick(&app.pool, chrono::Utc::now()).await {
                    tracing::warn!("plugin clock events failed: {e}");
                }
                if let Err(e) = hearth_core::plugins::events::deliver(&app.pool, &blobs, &opts).await {
                    tracing::warn!("plugin event delivery failed: {e}");
                }
                tokio::select! {
                    _ = hearth_core::plugins::events::WAKE.notified() => {}
                    _ = tokio::time::sleep(std::time::Duration::from_secs(60)) => {}
                }
            }
        });
        let app = self.clone();
        tokio::spawn(async move {
            loop {
                let run = async {
                    let s = hearth_core::backup::settings(&app.pool, &app.config).await?;
                    let dir = PathBuf::from(&s.dir);
                    hearth_core::backup::daily(&app.pool, &app.blobs, &dir, s.keep_daily, chrono::Utc::now()).await
                };
                if let Err(e) = run.await {
                    tracing::warn!("daily backup failed: {e}");
                }
                // Library links: checked weekly, when `[library] link_check` is on, so a dead link is
                // never shown as live.
                let now = chrono::Utc::now();
                if app.link_check_due(now).await {
                    let http = hearth_core::library::linkcheck::client(hearth_core::library::linkcheck::TIMEOUT);
                    match hearth_core::library::linkcheck::check_all(&app.pool, &http, now).await {
                        Ok(None) => {
                            tracing::info!("link check skipped: no site answered (offline?); next try in a day")
                        }
                        Ok(Some(_)) => {}
                        Err(e) => tracing::warn!("link check failed: {e}"),
                    }
                }
                // Progress flags (PROGRESS_ANALYTICS §4): once a day per household, in its own time zone.
                if let Err(e) = hearth_core::analytics::lifecycle::nightly(&app.pool, chrono::Utc::now()).await {
                    tracing::warn!("progress flags failed: {e}");
                }
                // Scheduled AI features (the weekly digest), after the flags they read; in the
                // background so a slow model never holds up this loop.
                crate::ai_features::overnight::spawn(&app);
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

#[cfg(test)]
mod link_check_tests {
    use super::App;

    #[tokio::test]
    async fn link_check_is_opt_in() {
        let now = chrono::Utc::now();
        // A fresh install: every link is unchecked, but the check is off, so nothing is requested.
        let off = App::in_memory().await;
        assert!(hearth_core::library::linkcheck::due(&off.pool, now).await.unwrap());
        assert!(!off.link_check_due(now).await, "off by default");
        let on = App::in_memory_with(|c| c.library.link_check = true).await;
        assert!(on.link_check_due(now).await);
    }
}
