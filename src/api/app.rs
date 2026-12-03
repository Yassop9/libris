//! The application itself: identity, first-launch welcome, "close when the page is closed",
//! quit, restart and the manual update check. These routes answer before the activity counter
//! so quitting or restarting is judged on the *other* running work.
use super::{data_dir, read_body, respond};
use crate::app;
use serde::Deserialize;
use serde_json::json;
use tiny_http::{Method, Request, StatusCode};

#[derive(Deserialize, Default)]
#[serde(default)]
struct PrefsBody {
    welcome_seen: Option<bool>,
    auto_quit: Option<bool>,
}

pub(super) fn is_app_route(path: &str) -> bool {
    path == "/api/app" || path.starts_with("/api/app/")
}

fn state() -> serde_json::Value {
    let prefs = data_dir().map(|d| app::read_prefs(&d)).unwrap_or_default();
    json!({
        "app": "libris",
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "port": app::port(),
        "demo": app::demo(),
        "welcome_seen": prefs.welcome_seen,
        "auto_quit": prefs.auto_quit || app::auto_quit_forced(),
        "auto_quit_forced": app::auto_quit_forced(),
        "auto_quit_grace_seconds": app::grace_secs(),
        // Lets the page tell the restarted server from the one still shutting down.
        "pid": std::process::id(),
    })
}

fn busy_error(what: &str) -> String {
    format!("Une opération est en cours (transfert, import, analyse…) : attends qu’elle se termine avant de {what}.")
}

pub(super) fn handle(mut request: Request) {
    let method = request.method().clone();
    let path = request
        .url()
        .split('?')
        .next()
        .unwrap_or_default()
        .to_owned();
    let answer = |request: Request, result: Result<serde_json::Value, String>| match result {
        Ok(value) => respond(request, StatusCode(200), value),
        Err(message) => respond(request, StatusCode(400), json!({"error": message})),
    };
    match (&method, path.as_str()) {
        (Method::Get, "/api/app") => respond(request, StatusCode(200), state()),
        (Method::Post, "/api/app/heartbeat") => {
            app::beat();
            respond(request, StatusCode(200), json!({"ok": true}));
        }
        (Method::Post, "/api/app/prefs") => {
            let result = read_body(&mut request)
                .and_then(|b| {
                    serde_json::from_str::<PrefsBody>(&b)
                        .map_err(|e| format!("Requête invalide : {e}"))
                })
                .and_then(|b| {
                    let dir = data_dir()?;
                    app::update_prefs(&dir, b.welcome_seen, b.auto_quit)
                })
                .map(|_| state());
            answer(request, result);
        }
        (Method::Post, "/api/app/update-check") => {
            // Slow network call: only on an explicit click, never at startup.
            let outcome =
                crate::update::check(env!("CARGO_PKG_VERSION"), &crate::update::fetch_online);
            respond(request, StatusCode(200), json!(outcome));
        }
        (Method::Post, "/api/app/quit" | "/api/app/restart") => {
            let restart = path.ends_with("restart");
            if app::busy() {
                return answer(
                    request,
                    Err(busy_error(if restart { "redémarrer" } else { "quitter" })),
                );
            }
            respond(
                request,
                StatusCode(200),
                json!({"ok": true, "restart": restart}),
            );
            std::thread::sleep(std::time::Duration::from_millis(150));
            if restart {
                app::restart();
            }
            app::quit();
        }
        _ => respond(
            request,
            StatusCode(404),
            json!({"error": "Route introuvable."}),
        ),
    }
}
