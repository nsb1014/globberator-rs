//! `globberator`: every command prints JSON on stdout; errors print
//! {"error": ...} on stderr and exit non-zero. `globberator mcp` serves the
//! same commands as MCP tools over stdio.
mod mcp;

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.is_empty() || argv[0] == "--help" || argv[0] == "help" {
        println!("{}", gb_tools::cmd::USAGE);
        std::process::exit(if argv.is_empty() { 2 } else { 0 });
    }
    if argv[0] == "mcp" {
        if let Err(e) = mcp::serve() { eprintln!("{}", serde_json::json!({"error": e.to_string()})); std::process::exit(1); }
        return;
    }
    match gb_tools::cmd::dispatch(&argv) {
        Ok(v) => println!("{}", gb_tools::jsfmt::pretty(&v)),
        Err(e) => {
            eprintln!("{}", serde_json::json!({"error": format!("{e:#}")}));
            std::process::exit(1);
        }
    }
}
