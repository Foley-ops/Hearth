//! Desktop startup: resolve the app-data and config folders, load config, open and migrate
//! the database.

use std::path::Path;
use std::sync::Arc;

use hearth_api::App;
use hearth_core::config::Config;
use hearth_core::{CoreError, CoreResult};

/// Load `<config_dir>/hearth.toml` (missing = defaults). Unless the file or environment set
/// `storage.data_dir`, data lives in the OS app-data folder.
pub fn load_config(config_dir: &Path, data_dir: &Path) -> CoreResult<Config> {
    std::fs::create_dir_all(config_dir).map_err(CoreError::internal)?;
    let mut config = Config::load(Some(&config_dir.join("hearth.toml")))?;
    if config.storage.data_dir == Config::default().storage.data_dir {
        config.storage.data_dir = data_dir.to_string_lossy().to_string();
    }
    Ok(config)
}

/// Everything the desktop needs before the first window opens.
pub async fn startup(config_dir: &Path, data_dir: &Path) -> CoreResult<Arc<App>> {
    let config = load_config(config_dir, data_dir)?;
    std::fs::create_dir_all(config.data_dir()).map_err(CoreError::internal)?;
    let pool = hearth_core::db::open(&config.data_dir()).await?;
    let secrets = secret_store(&config);
    Ok(App::new_with_secrets(pool, config, secrets))
}

/// AI keys go to the OS keychain once `run` has installed it; otherwise (no keychain, or tests) to
/// the encrypted file beside the data, and Settings → AI says which.
pub fn secret_store(config: &Config) -> Arc<dyn hearth_core::ai::SecretStore> {
    let file = Arc::new(hearth_core::ai::FileSecrets::new(&config.data_dir(), false));
    if hearth_core::ai::keychain::installed() {
        // Keys saved on a run without a keychain are still read, and deleted with their household.
        Arc::new(hearth_core::ai::secrets::LayeredSecrets {
            primary: Arc::new(hearth_core::ai::keychain::KeychainSecrets),
            fallback: file,
        })
    } else {
        file
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn startup_creates_and_migrates_in_temp_dirs() {
        let root = std::env::temp_dir().join(format!("hearth-desktop-{}", hearth_core::ids::new_id()));
        let (cfg, data) = (root.join("config"), root.join("data"));
        let app = startup(&cfg, &data).await.unwrap();
        assert!(data.join("hearth.db").exists());
        assert_eq!(app.data_dir, data);
        assert_eq!(app.secrets.kind(), "encrypted_file", "tests never touch the real keychain");
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM household").fetch_one(&app.pool).await.unwrap();
        assert_eq!(n, 0);
        app.pool.close().await;
        // A config file can move the data elsewhere.
        std::fs::write(cfg.join("hearth.toml"), format!("[storage]\ndata_dir = {:?}\n", root.join("elsewhere")))
            .unwrap();
        let c = load_config(&cfg, &data).unwrap();
        assert_eq!(c.data_dir(), root.join("elsewhere"));
        let _ = std::fs::remove_dir_all(root);
    }
}
