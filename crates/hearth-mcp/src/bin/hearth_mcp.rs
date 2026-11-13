//! `hearth-mcp`: launched by an AI app on this computer to reach the running Hearth desktop app.
//! The stdio transport arrives in S309; until then the binary only explains itself.

fn main() {
    eprintln!("hearth-mcp: the stdio connection to the Hearth desktop app is not available in this build yet.");
    std::process::exit(2);
}
