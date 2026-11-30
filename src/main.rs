use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use cc_local_proxy::cli::{self, Command};
use cc_local_proxy::config;
use cc_local_proxy::keys::{SystemClock, SystemKeySource};
use cc_local_proxy::log::stderr_sink;
use cc_local_proxy::server;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match cli::parse_args(&args) {
        Ok(c) => c,
        Err(why) => {
            eprintln!("cc-local-proxy: {why}\n{}", cli::USAGE);
            return ExitCode::from(64);
        }
    };
    match command {
        Command::Version => {
            println!("{}", cli::version_line());
            ExitCode::SUCCESS
        }
        Command::Check { config } => {
            let Some(path) = config_path(config) else {
                return no_home();
            };
            let loaded = config::load(&path);
            let report = cli::check(&path, &loaded, &SystemKeySource);
            print!("{}", report.text);
            ExitCode::from(report.code as u8)
        }
        Command::Run { config } => {
            let Some(path) = config_path(config) else {
                return no_home();
            };
            run(&path)
        }
    }
}

fn config_path(given: Option<PathBuf>) -> Option<PathBuf> {
    given.or_else(config::default_path)
}

fn no_home() -> ExitCode {
    eprintln!("cc-local-proxy: can't find the config: HOME isn't set; use --config <path>");
    ExitCode::FAILURE
}

fn run(path: &std::path::Path) -> ExitCode {
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("cc-local-proxy: can't start the async runtime: {e}");
            return ExitCode::FAILURE;
        }
    };
    runtime.block_on(async {
        let loaded = config::load(path);
        let started = server::start(
            loaded,
            Arc::new(SystemKeySource),
            Arc::new(SystemClock::new()),
            stderr_sink(),
        )
        .await;
        match started {
            Ok(running) => {
                let _ = running.task.await;
                ExitCode::FAILURE
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        }
    })
}
