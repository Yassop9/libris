mod api;
mod config;
mod epub;
mod library;
mod platform;
mod server;

fn main() {
    if let Err(error) = server::run() {
        eprintln!("Impossible de démarrer Libris : {error}");
        std::process::exit(1);
    }
}
mod device;
mod stats;
