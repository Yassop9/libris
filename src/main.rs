mod api;
mod backup;
mod config;
mod journal;
mod library;
mod notes;
mod platform;
mod server;
mod store;

fn main() {
    if let Err(error) = server::run() {
        eprintln!("Impossible de démarrer Libris : {error}");
        std::process::exit(1);
    }
}
mod device;
mod stats;
mod suwayomi;
