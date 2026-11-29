//! shomorchestrate / shomorc — run synchronous agent pipelines.

use std::process::ExitCode;

use anyhow::Result;
use clap::{Parser, Subcommand};
use shomorchestrate::{
    format_check, format_list, resolve_pipeline, run_pipeline, search_dirs,
};

#[derive(Debug, Parser)]
#[command(
    name = "shomorchestrate",
    about = "Run a synchronous agent pipeline (also: shomorc)",
    long_about = "shomorchestrate (alias shomorc) runs a TOML pipeline: shomagent, \
shell, quickyn, and append steps with clipped context and retries.\n\n\
Examples:\n  \
shomorc run mts\n  \
shomorc check mts\n  \
shomorc list\n  \
shomorc schedule \"twice a day\" mts\n  \
shomorc logs mts",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Run a pipeline by name or .toml path.
    Run { name: String },
    /// Parse and print the step list.
    Check { name: String },
    /// List pipelines under search dirs.
    List,
    /// Print the last run log.
    Logs { name: Option<String> },
    /// Schedule via shomloop: `shomorc run <name>`.
    Schedule {
        frequency: String,
        name: String,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    match dispatch().await {
        Ok(code) => ExitCode::from(code as u8),
        Err(e) => {
            eprintln!("shomorc: {e:#}");
            ExitCode::from(1)
        }
    }
}

async fn dispatch() -> Result<i32> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Run { name } => {
            let (path, pipe) = resolve_pipeline(&name, &search_dirs())?;
            eprintln!("shomorc: running {} ({})", pipe.name, path.display());
            let result = run_pipeline(&pipe).await?;
            eprintln!(
                "shomorc: exit {} run {}",
                result.exit_code,
                result.run_path.display()
            );
            Ok(result.exit_code)
        }
        Cmd::Check { name } => {
            let (path, pipe) = resolve_pipeline(&name, &search_dirs())?;
            println!("{}", format_check(&pipe, Some(&path)));
            Ok(0)
        }
        Cmd::List => {
            print!("{}", format_list()?);
            Ok(0)
        }
        Cmd::Logs { name } => {
            let text = shomorchestrate::paths::format_last_logs(name.as_deref())?;
            print!("{text}");
            Ok(0)
        }
        Cmd::Schedule { frequency, name } => {
            let (_path, pipe) = resolve_pipeline(&name, &search_dirs())?;
            let cmd = format!("shomorc run {}", pipe.name);
            let (id, cron) = shomloop::schedule(&frequency, &cmd)?;
            println!("scheduled {id} ({cron}) {cmd}");
            Ok(0)
        }
    }
}
