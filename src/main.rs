mod api;
mod backup;
mod config;
mod connectors;
mod device;
mod epub;
mod journal;
mod library;
mod lightnovel;
mod notes;
mod platform;
mod server;
mod stats;
mod store;
mod suwayomi;

fn main() {
    if let Err(error) = server::run() {
        eprintln!("Impossible de démarrer Libris : {error}");
        std::process::exit(1);
    }
}
