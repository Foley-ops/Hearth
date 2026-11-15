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
/// ADR-177: per-household content packs and calendar accounts on a hosted Hearth.
#[cfg(test)]
mod hosted_households;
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
    /// How a hosted Hearth looks up names for a household's outbound requests; only public
    /// answers are connected to (ADR-160). The system's resolver; tests point names inward.
    pub resolver: Arc<dyn hearth_core::egress::Resolve>,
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
            resolver: Arc::new(hearth_core::egress::SystemResolver),
        })
    }

    /// On a hosted Hearth, the guard for a household's outbound requests: public internet
    /// addresses only (ADR-160). None on a desktop or self-hosted Hearth.
    pub fn egress_guard(&self) -> Option<Arc<dyn hearth_core::egress::Resolve>> {
        self.config.server.hosted.then(|| self.resolver.clone())
    }

    /// How plugins run here: with the model gateway for `hearth_ai_complete`, and on a hosted
    /// Hearth reaching public internet addresses only (ADR-160).
    pub fn plugin_run_options(&self) -> hearth_core::plugins::runtime::RunOptions {
        let public_only = self.egress_guard();
        hearth_core::plugins::runtime::RunOptions { ai: Some(self.ai.clone()), public_only, ..Default::default() }
    }

    /// What calendar accounts need: the secret store for their tokens and, on a hosted Hearth,
    /// the guard every CalDAV request goes through (ADR-160, ADR-177).
    pub fn calendar_env(&self) -> hearth_core::calendar::accounts::Env {
        hearth_core::calendar::accounts::Env { secrets: self.secrets.clone(), guard: self.egress_guard() }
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

    /// The link checker's client: on a hosted Hearth it reaches public internet addresses only,
    /// because a household's content plugin can supply the links (ADR-160).
    pub fn link_check_client(&self) -> hearth_core::library::linkcheck::Http {
        self.link_check_client_with(self.resolver.clone())
    }

    /// [`Self::link_check_client`] looking names up through `resolver` when hosted (tests use fake DNS).
    fn link_check_client_with(
        &self,
        resolver: Arc<dyn hearth_core::egress::Resolve>,
    ) -> hearth_core::library::linkcheck::Http {
        let timeout = hearth_core::library::linkcheck::TIMEOUT;
        if self.config.server.hosted {
            hearth_core::library::linkcheck::public_client(timeout, resolver)
        } else {
            hearth_core::library::linkcheck::client(timeout)
        }
    }

    /// Background jobs: program feed polling (on start, then every `feeds.poll_hours`) and the
    /// daily backup (checked hourly; one snapshot per day, pruned to `backup.keep_daily`).
    pub fn start_background(self: &Arc<Self>) {
        // Recordings a crash left in <data_dir>/speech/tmp.
        self.ai.speech().sweep_tmp();
        if self.config.server.hosted
            && let Some(var) = hearth_core::egress::proxy_from_env()
        {
            // ADR-160: the proxy looks up names itself, and its own name must resolve to a public
            // address (or be given as an IP address) or every outbound request is refused.
            tracing::warn!(
                "{var} is set on a hosted Hearth: name the proxy by its IP address if it is on a private network, \
                 and make sure it refuses private address ranges itself"
            );
        }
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
            // Calendar accounts saved before ADR-177 move into the secret store before the first
            // backup, so their tokens are not copied into it.
            if let Err(e) =
                hearth_core::calendar::accounts::adopt_legacy_accounts(&app.pool, app.secrets.as_ref()).await
            {
                tracing::warn!("calendar accounts from before could not move to the secret store: {e}");
            }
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
                    let http = app.link_check_client();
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
    use std::sync::Arc;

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

    /// ADR-160: plugins on a hosted Hearth reach public internet addresses only.
    #[tokio::test]
    async fn hosted_plugins_reach_public_addresses_only() {
        assert!(App::in_memory().await.plugin_run_options().public_only.is_none());
        let hosted = App::in_memory_with(|c| c.server.hosted = true).await;
        assert!(hosted.plugin_run_options().public_only.is_some());
    }

    /// DNS that answers 127.0.0.1 for every name, so a "public" name points at this computer.
    pub(crate) struct Inward;

    #[async_trait::async_trait]
    impl hearth_core::egress::Resolve for Inward {
        async fn lookup(&self, _host: &str, _port: u16) -> Vec<std::net::IpAddr> {
            vec![std::net::Ipv4Addr::LOCALHOST.into()]
        }
    }

    /// A server on 127.0.0.1 answering 200 to each connection; returns its port and a connection count.
    pub(crate) fn local_server() -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = hits.clone();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = s.read(&mut [0u8; 4096]);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
            }
        });
        (port, hits)
    }

    /// ADR-160: the hourly loop's link check reaches this server's own network on a desktop
    /// Hearth only; a hosted one refuses a literal local address and a name that resolves to one.
    #[tokio::test]
    async fn the_hosted_link_check_reaches_public_addresses_only() {
        use hearth_core::library::linkcheck::check_one;
        let (port, hits) = local_server();
        let literal = format!("http://127.0.0.1:{port}/");
        let hosted = App::in_memory_with(|c| c.server.hosted = true).await;
        assert_eq!(check_one(&hosted.link_check_client(), &literal).await, "unreachable");
        let named = format!("http://inside.example:{port}/");
        assert_eq!(check_one(&hosted.link_check_client_with(Arc::new(Inward)), &named).await, "unreachable");
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0, "the hosted check never connected");
        let desktop = App::in_memory().await;
        assert_eq!(check_one(&desktop.link_check_client(), &literal).await, "ok");
    }
}
