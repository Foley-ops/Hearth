//! `hearth-feedwatch [--feeds <dir>]`: one run over every watched program (schedule it with cron
//! or a timer; see docs/FEED_OPERATIONS.md). Proposals land in `<dir>/pending/` for review.

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let feeds = std::env::args().skip_while(|a| a != "--feeds").nth(1).unwrap_or_else(|| "feeds".into());
    let http = hearth_feedwatch::fetch::client()?;
    let report = hearth_feedwatch::run::run_once(std::path::Path::new(&feeds), &http, chrono::Utc::now()).await?;
    for p in &report.pending {
        println!("pending: {}", p.display());
    }
    for e in &report.errors {
        eprintln!("source failed: {e}");
    }
    if report.pending.is_empty() {
        println!("no changes");
    }
    Ok(())
}
