#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use nuo::transport;
mod cli;
mod commands;
mod status;

use status::{StatusOptions, run as run_status};

use cli::{CliArgs, Mode, ServerAction};
use std::path::{Path, PathBuf};

/// Worker-thread stack size.
const WORKER_STACK_BYTES: usize = 8 * 1024 * 1024;

/// `nuo init [dir]` — scaffold the project-local `.nuo/` tree.
fn run_init(dir: Option<String>) -> Result<(), Box<dyn std::error::Error>> {
    let base = dir.map_or_else(|| PathBuf::from("."), PathBuf::from);
    let nuo_dir = base.join(".nuo");
    if nuo_dir.exists() {
        println!(
            "nuo is already configured in '{}'. Nothing to do.",
            base.display()
        );
        return Ok(());
    }
    std::fs::create_dir_all(nuo_dir.join("skills"))?;
    println!("Initialized nuo configuration in '{}'.", base.display());
    println!("- .nuo/skills");
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    nuo::dev_env::init();
    let _tracing_guard = transport::init_tracing();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .thread_stack_size(WORKER_STACK_BYTES)
        .enable_all()
        .build()?;
    let result = runtime.block_on(run());
    runtime.shutdown_background();
    result
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let parsed = match cli::parse(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("nuo: {error}\n\nRun 'nuo --help' for more information.");
            std::process::exit(2);
        }
    };

    let CliArgs {
        mode,
        project: project_override,
    } = parsed;

    match mode {
        Mode::Interactive(args) => run_interactive(args).await,
        Mode::Version => {
            println!("nuo {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Mode::Help(topic) => {
            if let Some(text) = cli::help_text(topic.as_deref()) {
                print!("{text}");
            }
            Ok(())
        }
        Mode::Completions(shell) => {
            print!("{}", cli::completion_script(shell));
            Ok(())
        }
        Mode::Thread(action) => commands::thread::run(action, project_override).await,
        Mode::Update(action) => commands::update::run(action).await,
        Mode::Init { dir } => run_init(dir),
        Mode::Server(action) => run_server_action(action, project_override).await,
    }
}

#[cfg(feature = "interactive")]
async fn run_interactive(args: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    let tui_args = nuo::shell::cli::parse(&args)?;
    nuo::shell::runner::run_with_options(tui_args).await
}

#[cfg(not(feature = "interactive"))]
async fn run_interactive(_args: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    Err("interactive mode is unavailable: this build was compiled without the `interactive` feature"
        .into())
}

/// Pure wire control-plane verbs for observing/signalling a running `nuo-server`.
async fn run_server_action(
    action: ServerAction,
    project_override: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    match action {
        ServerAction::Start { .. } | ServerAction::Restart { .. } => {
            Err("`nuo` is a pure protocol client and does not host `nuo-server` in-process.\n\
                 Start or restart the server directly via `nuo-server` or `systemctl --user start nuo-server`."
                .into())
        }
        ServerAction::Stop => {
            let Some(info) = transport::discover(Path::new(".")).await else {
                eprintln!("nuo: no local nuo-server is running.");
                return Ok(());
            };
            transport::stop(&info).await?;
            eprintln!("nuo: server stopped (pid {}).", info.pid);
            Ok(())
        }
        ServerAction::Reload => {
            let info = transport::discover(Path::new("."))
                .await
                .ok_or("no local nuo-server is running")?;
            transport::reload(&info).await?;
            eprintln!("nuo: server reloaded (configuration, MCP servers, skills).");
            Ok(())
        }
        ServerAction::Token => {
            let project_root = project_override
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let info = transport::discover(&project_root)
                .await
                .ok_or("no local nuo-server is running")?;
            match info.token {
                Some(token) => println!("{token}"),
                None => eprintln!("nuo: server authentication is disabled."),
            }
            Ok(())
        }
        ServerAction::Status {
            watch,
            json,
            include_idle,
            diagnostic,
        } => {
            let project_root = project_override
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            run_status(
                &project_root,
                StatusOptions {
                    watch,
                    json,
                    include_idle,
                    diagnostic,
                },
            )
            .await
        }
    }
}
