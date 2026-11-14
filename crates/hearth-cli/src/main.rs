//! hearth-cli: admin tasks (migrate, seed, export/import, pack validation, feed operations, AI
//! evals).

use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "hearth-cli", version, about = "Hearth admin CLI")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// AI features: golden-case evals (never against a real provider in CI).
    Ai {
        #[command(subcommand)]
        command: AiCommand,
    },
    /// Create or upgrade the database in a data directory.
    Migrate {
        #[arg(long, default_value = "./data")]
        data_dir: PathBuf,
    },
    /// Program feed maintenance (keys, approving, signing, projections).
    Feed {
        #[command(subcommand)]
        command: FeedCommand,
        /// The feeds directory (sources/, pending/, published/, public.key).
        #[arg(long, global = true, default_value = "feeds")]
        feeds: PathBuf,
    },
    /// Compliance pack maintenance.
    Pack {
        #[command(subcommand)]
        command: PackCommand,
    },
    /// Plugin packages: publisher keys, signing and checking (Plugin API v1 §10).
    Plugin {
        #[command(subcommand)]
        command: PluginCommand,
    },
    /// Research pack maintenance.
    Research {
        #[command(subcommand)]
        command: ResearchCommand,
    },
    /// Fill a fresh data directory with sample data.
    Seed {
        /// The demo household (Eli and June, a fall term, rhythms, books).
        #[arg(long)]
        demo: bool,
        #[arg(long, default_value = "./data")]
        data_dir: PathBuf,
    },
}

#[derive(Subcommand)]
enum AiCommand {
    /// Run a feature's golden cases (or `all`) and score them in code: schema, drafts, rubric.
    Eval {
        /// A feature key (e.g. resource_finder), or `all`.
        feature: String,
        /// `mock` (fixtures), or a provider id from --data-dir (maintainers only; set
        /// HEARTH_EVAL_API_KEY for a cloud provider). Only demo data is ever sent.
        #[arg(long, default_value = "mock")]
        provider: String,
        #[arg(long, default_value = "./data")]
        data_dir: PathBuf,
        /// The fixtures folder holding <feature>/cases/*.json.
        #[arg(long, default_value = "fixtures/ai/features")]
        cases: PathBuf,
        /// Only this case (its file name without .json).
        #[arg(long)]
        case: Option<String>,
        /// Print the report as JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum FeedCommand {
    /// Make a signing key pair: writes public.key and prints the secret once (store it as HEARTH_FEED_SK).
    Keygen {
        /// Replace an existing public.key (installs will stop trusting feeds signed with the old key).
        #[arg(long)]
        force: bool,
    },
    /// Merge a reviewed pending change into published/<jurisdiction>.json (bumps the version, adds history).
    Approve {
        /// The pending change id (file name in pending/ without .json).
        id: String,
        /// Who checked it against the official page.
        #[arg(long)]
        by: String,
    },
    /// Sign published/<jurisdiction>.json with HEARTH_FEED_SK (writes the .sig next to it).
    Sign {
        /// Jurisdiction, e.g. US-TX.
        #[arg(default_value = "US-TX")]
        jurisdiction: String,
    },
    /// Add a projected (estimate) window for the next cycle from the previous cycle's dates.
    Project {
        /// Program id, e.g. us-tx/tefa.
        program: String,
        /// The cycle to project, e.g. 2027-28.
        #[arg(long)]
        cycle: String,
        #[arg(long, default_value = "US-TX")]
        jurisdiction: String,
    },
    /// Check a feed file against its .sig and public.key.
    Verify { file: PathBuf },
}

#[derive(Subcommand)]
enum PackCommand {
    /// Create an empty, unverified compliance pack for a state (no requirements: a maintainer writes them).
    NewState {
        /// e.g. US-CA
        code: String,
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "packs/compliance/_drafts")]
        dir: PathBuf,
    },
}

#[derive(Subcommand)]
enum PluginCommand {
    /// Make a publisher key pair: writes <dir>/<name>.pub and prints the secret once (store it as HEARTH_PLUGIN_SK).
    Keygen {
        #[arg(long)]
        name: String,
        #[arg(long, default_value = ".")]
        dir: PathBuf,
        #[arg(long)]
        force: bool,
    },
    /// Sign a package with the secret in HEARTH_PLUGIN_SK (adds or replaces SIGNATURE).
    Sign {
        package: PathBuf,
        /// The publisher name shown on the install screen.
        #[arg(long)]
        publisher: String,
        /// Write the signed package here instead of in place.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Check a package signature (verified, unknown_key, unsigned or invalid).
    Verify { package: PathBuf },
    /// Scaffold a plugin project: <dir>/<last part of the id>.
    New {
        id: String,
        #[arg(long, default_value = "content")]
        kind: String,
        #[arg(long, default_value = ".")]
        dir: PathBuf,
    },
    /// Check the manifest, content files and code module against Plugin API v1.
    Validate { dir: PathBuf },
    /// Run the plugin's exports against the demo household on a fake clock and print the host calls.
    Test { dir: PathBuf },
    /// Build <id>-<version>.hpack (sign it with `plugin sign`).
    Pack {
        dir: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum ResearchCommand {
    /// Draft a study from OpenAlex by DOI into packs/research/_drafts.json for a maintainer to verify.
    Add {
        #[arg(long)]
        doi: String,
        #[arg(long, default_value = "packs/research/_drafts.json")]
        drafts: PathBuf,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    hearth_core::telemetry::init("warn");
    match Cli::parse().command {
        Command::Ai { command: AiCommand::Eval { feature, provider, data_dir, cases, case, json } } => {
            let args = hearth_cli::ai_eval::EvalArgs { feature, provider, data_dir, cases, case, json };
            let out = hearth_cli::ai_eval::run(args).await?;
            print!("{}", out.output);
            if out.code != 0 {
                std::process::exit(out.code);
            }
        }
        Command::Migrate { data_dir } => {
            hearth_core::db::open(&data_dir).await.context("migrating")?;
            println!("Database ready in {}", data_dir.display());
        }
        Command::Feed { command, feeds } => match command {
            FeedCommand::Keygen { force } => {
                let secret = hearth_feedwatch::keys::keygen(&feeds, force)?;
                println!("Wrote {}.", feeds.join("public.key").display());
                println!("Secret key (shown once; store it as HEARTH_FEED_SK, never commit it):");
                println!("{secret}");
            }
            FeedCommand::Approve { id, by } => {
                let path = hearth_feedwatch::publish::approve(&feeds, &id, &by, chrono::Utc::now())?;
                println!("Approved {id} into {}. Sign it next: hearth-cli feed sign", path.display());
            }
            FeedCommand::Sign { jurisdiction } => {
                let secret =
                    std::env::var("HEARTH_FEED_SK").context("set HEARTH_FEED_SK to the secret from feed keygen")?;
                let file = hearth_feedwatch::publish::published_path(&feeds, &jurisdiction);
                let sig = hearth_feedwatch::publish::sign(&file, &secret)?;
                hearth_feedwatch::publish::verify_file(&file, &feeds.join("public.key"))
                    .context("the signature does not match public.key")?;
                println!("Signed {} -> {}", file.display(), sig.display());
            }
            FeedCommand::Project { program, cycle, jurisdiction } => {
                let path =
                    hearth_feedwatch::project::project(&feeds, &jurisdiction, &program, &cycle, chrono::Utc::now())?;
                println!("Projected {program}/{cycle} in {}. Sign it next: hearth-cli feed sign", path.display());
            }
            FeedCommand::Verify { file } => {
                let feed = hearth_feedwatch::publish::verify_file(&file, &feeds.join("public.key"))?;
                println!("OK: {} version {} ({} window(s))", feed.jurisdiction, feed.version, feed.windows.len());
            }
        },
        Command::Pack { command: PackCommand::NewState { code, name, dir } } => {
            let f = hearth_cli::packs::write_state(&dir, &code, &name)?;
            println!("Wrote {} (unverified draft; hidden from the jurisdiction picker).", f.display());
        }
        Command::Plugin { command } => match command {
            PluginCommand::Keygen { name, dir, force } => {
                let secret = hearth_cli::plugin::keygen(&dir, &name, force)?;
                println!("Wrote {}/{name}.pub. Keep this secret safe; it is shown once:", dir.display());
                println!("{secret}");
            }
            PluginCommand::Sign { package, publisher, out } => {
                let secret = std::env::var("HEARTH_PLUGIN_SK")
                    .context("set HEARTH_PLUGIN_SK to the secret from plugin keygen")?;
                hearth_cli::plugin::sign(&package, out.as_deref(), &secret, &publisher)?;
                println!("Signed {} as {publisher}.", out.as_deref().unwrap_or(&package).display());
            }
            PluginCommand::New { id, kind, dir } => {
                let made = hearth_cli::plugin_dev::new(&dir, &id, &kind)?;
                println!("Made {}. See its README.md for the next steps.", made.display());
            }
            PluginCommand::Validate { dir } => {
                let problems = hearth_cli::plugin_dev::validate(&dir)?;
                if problems.is_empty() {
                    println!("{} is a valid Plugin API v1 plugin.", dir.display());
                } else {
                    for p in &problems {
                        eprintln!("{p}");
                    }
                    std::process::exit(1);
                }
            }
            PluginCommand::Test { dir } => {
                let report = hearth_cli::plugin_dev::test(&dir).await?;
                println!("{}", serde_json::to_string_pretty(&report)?);
                if report["results"].as_array().is_some_and(|r| r.iter().any(|x| x["ok"] == false)) {
                    std::process::exit(1);
                }
            }
            PluginCommand::Pack { dir, out } => {
                let path = hearth_cli::plugin_dev::pack(&dir, out.as_deref())?;
                println!("Wrote {}. Sign it with `hearth-cli plugin sign`.", path.display());
            }
            PluginCommand::Verify { package } => {
                let s = hearth_cli::plugin::verify(&package)?;
                println!("{}", serde_json::to_string_pretty(&s)?);
                if s["status"] == "invalid" {
                    std::process::exit(1);
                }
            }
        },
        Command::Research { command: ResearchCommand::Add { doi, drafts } } => {
            let work = hearth_cli::research::fetch_work(&doi).await?;
            let d = hearth_cli::research::add_from_work(&work, &drafts)?;
            println!("Drafted \"{}\" in {}.", d.title, drafts.display());
            println!(
                "Read the paper, set the evidence label, design, categories and summary, then move it into the pack."
            );
        }
        Command::Seed { demo, data_dir } => {
            anyhow::ensure!(demo, "only --demo is supported");
            let pool = hearth_core::db::open(&data_dir).await.context("opening database")?;
            hearth_cli::seed::seed_demo(&pool).await.context("seeding demo household")?;
            println!(
                "Seeded the demo household in {}. Guardian login: {} / {}",
                data_dir.display(),
                hearth_cli::seed::DEMO_LOGIN,
                hearth_cli::seed::DEMO_PASSWORD
            );
        }
    }
    Ok(())
}
