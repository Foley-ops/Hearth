//! `hearth-cli ai eval <feature|all> --provider <mock|id>` (BUILD_PLAN_2 S344): run AI features'
//! golden cases (`fixtures/ai/features/<key>/cases/*.json`) against a throwaway copy of the demo
//! household and print a report (`case | schema | drafts | rubric | ms`, or JSON with `--json`).
//! The scoring is all code (`hearth_api::ai_features::evals`); the exit code is 1 when a case
//! fails.
//!
//! - `--provider mock` (the default) needs nothing: the mock answers from the fixtures. This is the
//!   only provider tests and CI ever use.
//! - `--provider <id>` (maintainers only, never in CI: refused when `CI` is set) copies that
//!   provider and its probed models, read-only from `--data-dir`, into the demo household, so only
//!   synthetic data (Eli and June, pseudonymized as usual) is ever sent. A cloud provider's key is
//!   read from `HEARTH_EVAL_API_KEY` into memory only; it is never printed or written.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use hearth_api::App;
use hearth_api::ai_features::{CATALOG, evals};
use hearth_core::ai::policy::{FeatureSetting, save_setting};
use hearth_core::ai::providers::{self, NewProvider};
use hearth_core::ai::{ApiKey, DataClass, Locality, MemorySecrets};

/// The key a cloud provider's evals use (never stored, never printed).
pub const KEY_VAR: &str = "HEARTH_EVAL_API_KEY";

/// What `ai eval` was asked.
#[derive(Debug, Clone)]
pub struct EvalArgs {
    /// A feature key, or `all`.
    pub feature: String,
    /// `mock`, or a provider id in `data_dir`'s database.
    pub provider: String,
    pub data_dir: PathBuf,
    /// The fixtures folder (`<cases>/<key>/cases/*.json`).
    pub cases: PathBuf,
    /// Only the case with this file name (without `.json`).
    pub case: Option<String>,
    pub json: bool,
}

/// The reports, what to print, and the exit code.
#[derive(Debug)]
pub struct Outcome {
    pub code: i32,
    pub reports: Vec<evals::Report>,
    pub output: String,
}

/// Run the evals and build the report.
pub async fn run(args: EvalArgs) -> Result<Outcome> {
    evals::allowed(&args.provider, std::env::var_os("CI").is_some())?;
    let keys: Vec<&'static str> = if args.feature == "all" {
        // An engine-only feature (narration transcription) asks no model: nothing to evaluate.
        CATALOG.iter().filter(|f| f.asks_model()).map(|f| f.key()).collect()
    } else {
        match CATALOG.iter().find(|f| f.key() == args.feature) {
            Some(f) if !f.asks_model() => bail!("{} asks no model, so it has no evals", args.feature),
            Some(f) => vec![f.key()],
            None => bail!("unknown AI feature {:?} (use a feature key or `all`)", args.feature),
        }
    };

    // A throwaway demo household: in memory, keys in memory, files in a temp folder.
    let pool = hearth_core::db::open_in_memory().await?;
    let demo = crate::seed::seed_demo(&pool).await.context("seeding the demo household")?;
    let mut config = hearth_core::config::Config::default();
    let tmp = std::env::temp_dir().join(format!("hearth-eval-{}", hearth_core::ids::new_id()));
    config.storage.data_dir = tmp.to_string_lossy().to_string();
    let app = App::new_with_secrets(pool, config, Arc::new(MemorySecrets::default()));
    let reports = run_cases(&app, &demo.actor, &args, &keys).await;
    let _ = std::fs::remove_dir_all(&tmp);
    let reports = reports?;

    let failed = reports.iter().any(|r| r.failed > 0);
    let output = if args.json {
        serde_json::to_string_pretty(&reports)? + "\n"
    } else {
        let mut s: String = reports.iter().map(evals::table).collect::<Vec<_>>().join("\n");
        let (p, f) = reports.iter().fold((0, 0), |(p, f), r| (p + r.passed, f + r.failed));
        s.push_str(&format!("\n{} feature(s): {p} case(s) passed, {f} failed\n", reports.len()));
        s
    };
    Ok(Outcome { code: i32::from(failed), reports, output })
}

/// Run `keys`' cases in the demo household.
async fn run_cases(
    app: &Arc<App>,
    demo: &hearth_core::auth::Actor,
    args: &EvalArgs,
    keys: &[&'static str],
) -> Result<Vec<evals::Report>> {
    // A real provider is copied in, and each feature switched on for it here, in the throwaway
    // demo household only: a cloud allowance of D2 is the maintainer's explicit choice for
    // synthetic data (a context may raise a feature's class to D2; D3 never goes to a cloud model).
    let (provider, cloud) = if args.provider == "mock" {
        (evals::EvalProvider::Mock { fixtures: args.cases.clone() }, None)
    } else {
        let key = std::env::var(KEY_VAR).ok();
        let (id, locality) = copy_provider(app, demo, &args.data_dir, &args.provider, key).await?;
        (evals::EvalProvider::Real { provider_id: id }, Some(locality == Locality::Cloud))
    };
    let mut reports = vec![];
    for &key in keys {
        let cases = evals::load_cases(&args.cases, key)?;
        if let Some(only) = &args.case
            && !cases.iter().any(|(stem, _)| stem == only)
        {
            if args.feature == "all" {
                continue;
            }
            bail!("{key} has no case named {only:?}");
        }
        if let Some(cloud) = cloud {
            let s = FeatureSetting { enabled: true, allow_cloud: cloud.then_some(DataClass::D2), ..Default::default() };
            save_setting(&app.pool, demo, key, &s).await?;
        }
        reports.push(evals::run_feature(app, demo, key, &args.cases, &provider, args.case.as_deref()).await?);
    }
    Ok(reports)
}

/// Copy provider `id` (and its probed models) from the database in `data_dir`, opened read-only,
/// into the demo household; a cloud provider needs `api_key` (from `HEARTH_EVAL_API_KEY`), kept in
/// the demo's in-memory key store only. Returns the copy's id and locality.
async fn copy_provider(
    app: &Arc<App>,
    demo: &hearth_core::auth::Actor,
    data_dir: &Path,
    id: &str,
    api_key: Option<String>,
) -> Result<(String, Locality)> {
    let file = data_dir.join("hearth.db");
    if !file.exists() {
        bail!("no Hearth database in {}", data_dir.display());
    }
    let opts = sqlx::sqlite::SqliteConnectOptions::new().filename(&file).read_only(true);
    let src = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect_with(opts).await?;
    let mut found = None;
    for h in hearth_core::household::all(&src).await? {
        if let Ok(row) = providers::get(&src, &h.id, id).await {
            let models = hearth_core::ai::router::load_routes(&src, &h.id).await?;
            found = Some((row, models));
            break;
        }
    }
    src.close().await;
    let Some((row, models)) = found else { bail!("no AI provider {id:?} in {}", data_dir.display()) };
    let models: Vec<_> = models.into_iter().filter(|m| m.provider.id == row.id && m.caps.is_some()).collect();
    if models.is_empty() {
        bail!("{} has no checked models: check them in Settings → AI first", row.label);
    }
    let api_key = match row.locality {
        Locality::Local => None,
        Locality::Cloud => {
            let k = api_key
                .filter(|k| !k.trim().is_empty())
                .ok_or_else(|| anyhow::anyhow!("Set {KEY_VAR} to run evals against a cloud provider."))?;
            Some(ApiKey::new(k)?)
        }
    };
    let new = NewProvider { kind: row.kind, label: row.label.clone(), base_url: row.base_url.clone(), api_key };
    let copy = providers::add(&app.pool, app.secrets.as_ref(), demo, new, false).await?;
    for m in models {
        let caps = m.caps.unwrap_or_default();
        providers::add_model(&app.pool, demo, &copy.id, &m.model, m.tier, &caps).await?;
    }
    Ok((copy.id, copy.locality))
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn cases() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ai/features")
    }

    fn args(feature: &str, provider: &str) -> EvalArgs {
        EvalArgs {
            feature: feature.into(),
            provider: provider.into(),
            data_dir: std::env::temp_dir().join(format!("hearth-eval-test-{}", hearth_core::ids::new_id())),
            cases: cases(),
            case: None,
            json: true,
        }
    }

    /// The S344 Check: `ai eval resource_finder --provider mock --json` on the demo household exits
    /// 0 with every case passed.
    #[tokio::test]
    async fn ai_eval_runs_against_the_mock() {
        let out = run(args("resource_finder", "mock")).await.unwrap();
        assert_eq!(out.code, 0, "{}", out.output);
        let v: Value = serde_json::from_str(&out.output).unwrap();
        assert_eq!(v[0]["feature"], "resource_finder");
        assert!(v[0]["passed"].as_u64().unwrap() >= 1, "{v}");
        assert_eq!(v[0]["failed"], 0, "{v}");
        assert_eq!(v[0]["provider"], "mock");
        assert!(out.reports.iter().all(|r| r.failed == 0));
    }

    #[tokio::test]
    async fn the_table_names_each_case() {
        let mut a = args("resource_finder", "mock");
        a.json = false;
        a.case = Some("basic".into());
        let out = run(a).await.unwrap();
        assert_eq!(out.code, 0, "{}", out.output);
        assert!(out.output.contains("case") && out.output.contains("| valid"), "{}", out.output);
        assert!(out.output.contains("1 case(s) passed, 0 failed"), "{}", out.output);
    }

    /// A maintainer's provider is copied read-only into the demo household with its checked models;
    /// a cloud one needs HEARTH_EVAL_API_KEY's key, which lands only in the demo's in-memory store.
    /// (Nothing here calls a model or the network: a public https host is classified without DNS.)
    #[tokio::test]
    async fn providers_are_copied_into_the_demo_household() {
        use hearth_core::ai::types::Caps;
        use hearth_core::ai::{ProviderKind, Tier};

        let dir = std::env::temp_dir().join(format!("hearth-eval-src-{}", hearth_core::ids::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = hearth_core::db::open(&dir).await.unwrap();
        let owner = crate::seed::seed_demo(&src).await.unwrap().actor;
        let keys = MemorySecrets::default();
        let caps = Caps { probe_version: 1, json_schema: true, ..Default::default() };
        let mut ids = vec![];
        for (label, url, key) in
            [("Box", "http://localhost:11434/v1", None), ("Cloud", "https://api.example.com/v1", Some("sk-src"))]
        {
            let new = NewProvider {
                kind: ProviderKind::OpenaiCompat,
                label: label.into(),
                base_url: url.into(),
                api_key: key.map(|k| ApiKey::new(k).unwrap()),
            };
            let p = providers::add(&src, &keys, &owner, new, false).await.unwrap();
            providers::add_model(&src, &owner, &p.id, "llama", Some(Tier::Small), &caps).await.unwrap();
            ids.push(p.id);
        }
        src.close().await;

        let pool = hearth_core::db::open_in_memory().await.unwrap();
        let demo = crate::seed::seed_demo(&pool).await.unwrap().actor;
        let app =
            App::new_with_secrets(pool, hearth_core::config::Config::default(), Arc::new(MemorySecrets::default()));
        let h = &demo.household_id;

        let (local, l) = copy_provider(&app, &demo, &dir, &ids[0], None).await.unwrap();
        assert_eq!(l, Locality::Local);
        let routes = hearth_core::ai::router::load_routes(&app.pool, h).await.unwrap();
        assert!(routes.iter().any(|r| r.provider.id == local && r.model == "llama" && r.caps.as_ref() == Some(&caps)));

        let e = copy_provider(&app, &demo, &dir, &ids[1], None).await.unwrap_err().to_string();
        assert_eq!(e, "Set HEARTH_EVAL_API_KEY to run evals against a cloud provider.");
        let (cloud, c) = copy_provider(&app, &demo, &dir, &ids[1], Some("sk-eval".into())).await.unwrap();
        assert_eq!(c, Locality::Cloud);
        let row = providers::get(&app.pool, h, &cloud).await.unwrap();
        let r = row.secret_ref.as_deref().unwrap();
        assert!(app.secrets.get(h, r).await.unwrap().is_some(), "the key is in the demo's store");

        assert!(copy_provider(&app, &demo, &dir, "nope", None).await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn unknown_features_and_providers_are_refused() {
        assert!(run(args("not_a_feature", "mock")).await.is_err());
        // Without a database there is nothing to copy (and in CI a real provider is refused first).
        let e = run(args("resource_finder", "prov_1")).await.unwrap_err().to_string();
        assert!(e.contains("no Hearth database") || e.contains("never run in CI"), "{e}");
    }
}
