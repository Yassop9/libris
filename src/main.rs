#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod api;
mod app;
mod backup;
mod backup_copy;
mod config;
mod connectors;
mod demo;
mod device;
mod epub;
mod jobs;
mod journal;
mod library;
mod lightnovel;
mod markdown;
mod notes;
mod platform;
mod resources;
mod server;
mod smoke;
mod stats;
mod store;
mod suwayomi;
mod update;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(error) = app::apply_args(&args) {
        server::report(&format!(
            "{error}\nOptions : --no-browser, --auto-quit, --demo, --smoke-test, --port N."
        ));
        std::process::exit(2);
    }
    if std::env::var("LIBRIS_SMOKE_TEST").as_deref() != Ok("1") {
        if let Err(error) = app::configured_port() {
            server::report(&error);
            std::process::exit(2);
        }
    }
    if std::env::var("LIBRIS_SMOKE_TEST").as_deref() == Ok("1") {
        std::process::exit(smoke::run());
    }
    if app::demo() {
        if let Err(error) = demo::setup() {
            server::report(&format!(
                "Impossible de préparer la démonstration : {error}"
            ));
            std::process::exit(1);
        }
    }
    #[cfg(target_os = "macos")]
    if std::env::current_exe().is_ok_and(|exe| server::in_app_bundle(&exe)) {
        platform::macos_app::run(serve);
    }
    serve();
}

fn serve() {
    if let Err(error) = server::run() {
        server::report(&format!("Impossible de démarrer Libris : {error}"));
        if app::demo() {
            demo::cleanup();
        }
        std::process::exit(1);
    }
}
