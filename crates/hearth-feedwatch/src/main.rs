//! `hearth-feedwatch [--feeds <dir>]`: one run over every watched program.

fn main() -> anyhow::Result<()> {
    let feeds = std::env::args().skip_while(|a| a != "--feeds").nth(1).unwrap_or_else(|| "feeds".into());
    let programs = hearth_feedwatch::sources::load_dir(&std::path::Path::new(&feeds).join("sources"))?;
    for p in &programs {
        println!("{}: {} source(s)", p.program, p.sources.len());
    }
    Ok(())
}
