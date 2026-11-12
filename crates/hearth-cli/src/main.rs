//! hearth-cli: admin tasks (migrate, seed, export/import, pack validation, feed operations).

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
