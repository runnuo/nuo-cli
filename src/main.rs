#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod cli;
mod commands;
mod status;

use status::{StatusOptions, run as run_status};

use cli::{CliArgs, Mode, StatusAction};

/// Worker-thread stack size.
const WORKER_STACK_BYTES: usize = 8 * 1024 * 1024;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    nuo::dev_env::init();
    let _tracing_guard = logging::init_tracing();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .thread_stack_size(WORKER_STACK_BYTES)
        .enable_all()
        .build()?;
    let result = runtime.block_on(run());
    runtime.shutdown_background();
    result
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let parsed = match cli::parse(&args) {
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
        Mode::Action(args, json) => commands::action::run(args, json).await,
        Mode::Voice(options) => Ok(nuo::transport::voice::run(options).await?),
        Mode::Computer(options) => {
            println!("{}", nuo::transport::computer::run(options).await?);
            Ok(())
        }
        Mode::Data(args) => {
            let output = nuo_host::data::command(&args, |request| {
                nuo::transport::owner_extension(nuo_protocol::ControlRequest::ManageKnowledge {
                    request: Box::new(request),
                })
            })
            .await?;
            println!("{output}");
            Ok(())
        }
        Mode::Package(command, json) => {
            println!(
                "{}",
                commands::package::run(command, json, nuo::transport::owner_extension).await?
            );
            Ok(())
        }
        Mode::Extension(args) => Ok(nuo_host::extensions::manage(
            &nuo_host::paths::for_app(nuo_host::paths::CLI_APP_NAME)
                .config_dir
                .join("extensions"),
            nuo::EXTENSION_HOST,
            &args,
        )?),
        Mode::Version => {
            println!("nuo {}", nuo::build_info::BUILD_VERSION);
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
        Mode::Init { dir } => Ok(commands::init::run(dir)?),
        Mode::Status(action) => run_status_action(action).await,
    }
}

#[cfg(feature = "interactive")]
async fn run_interactive(args: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    let tui_args = nuo::shell::cli::parse(&args)?;
    nuo::shell::runner::run_with_options(tui_args).await
}

#[cfg(not(feature = "interactive"))]
async fn run_interactive(_args: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    Err("prompt execution and the TUI require a build with the `interactive` feature".into())
}

async fn run_status_action(action: StatusAction) -> Result<(), Box<dyn std::error::Error>> {
    match action {
        StatusAction::Probe { kind, remote, json } => {
            commands::probe::run(kind, remote, json).await
        }
        StatusAction::Status {
            remote,
            watch,
            json,
            include_idle,
            diagnostic,
        } => {
            run_status(
                remote,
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

mod logging;
