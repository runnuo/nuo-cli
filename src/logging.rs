/// Initialize client logging guard under `nuo-cli`'s XDG state log directory.
pub fn init_tracing() -> Option<tracing_appender::non_blocking::WorkerGuard> {
    let dir = nuo_host::paths::for_app(nuo_host::paths::CLI_APP_NAME).log_dir();
    let file_name = "client.log";
    let role = "client";
    let level = std::env::var("NUO_LOG").unwrap_or_else(|_| String::from("info"));
    if level.eq_ignore_ascii_case("off") {
        return None;
    }
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let file_appender = tracing_appender::rolling::daily(dir, file_name);
    let (writer, guard) = tracing_appender::non_blocking(file_appender);
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(false)
        .with_thread_ids(true)
        .with_target(true)
        .try_init();
    tracing::info!(pid = std::process::id(), role, "tracing initialized");
    Some(guard)
}
