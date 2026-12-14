//! `owltype-mcp`: the stdio MCP server and unified `--json` CLI (`owltype`) helper.
//! It holds no input state; every bridge call goes to Owltype.app over the private Unix socket.

use owl_agent_mcp::cli::{self, Command};
use owl_agent_mcp::server::OwltypeMcp;
use rmcp::ServiceExt;

fn main() -> std::process::ExitCode {
    let mut raw_args = std::env::args_os();
    let argv0 = raw_args.next();
    let mut args = Vec::new();
    for raw in raw_args {
        match raw.into_string() {
            Ok(arg) => args.push(arg),
            Err(_) => {
                eprintln!("owltype: arguments must be valid UTF-8");
                return std::process::ExitCode::from(64);
            }
        }
    }

    let command = match cli::parse_command(argv0.as_deref(), &args) {
        Ok(command) => command,
        Err(error) => return cli::emit_error(&error),
    };
    if command != Command::ServeMcp {
        return cli::run_command(command);
    }

    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("tokio runtime");
    let served = runtime.block_on(async {
        let service = OwltypeMcp.serve(rmcp::transport::stdio()).await?;
        service.waiting().await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    });
    match served {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("owltype-mcp: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
