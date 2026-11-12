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
    /// Fill a fresh data directory with sample data.
    Seed {
        /// The demo household (Eli and June, a fall term, rhythms, books).
        #[arg(long)]
        demo: bool,
        #[arg(long, default_value = "./data")]
        data_dir: PathBuf,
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
