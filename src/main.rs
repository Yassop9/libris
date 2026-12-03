#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod api;
mod backup;
mod backup_copy;
mod config;
mod connectors;
mod device;
mod epub;
mod journal;
mod library;
mod lightnovel;
mod notes;
mod platform;
mod resources;
mod server;
mod stats;
mod store;
mod suwayomi;

fn main() {
    if let Err(error) = server::run() {
        server::report(&format!("Impossible de démarrer Libris : {error}"));
        std::process::exit(1);
    }
}
