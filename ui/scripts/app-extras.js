/** App-level extras: heartbeat (lets Libris close with the page when asked), demo banner, first-launch welcome. */
import { apiGet, apiPost } from "./api.js";

const beat = () => fetch("/api/app/heartbeat", { method: "POST", headers: { "Content-Type": "application/json" }, body: "{}" }).catch(() => {});

function welcome() {
  const dialog = document.createElement("dialog");
  dialog.className = "dialog";
  dialog.setAttribute("aria-labelledby", "welcome-title");
  dialog.innerHTML = `<form method="dialog"><h2 id="welcome-title">Bienvenue dans Libris</h2>
    <p>Libris range ta bibliothèque et ta liseuse Vivlio. Pour commencer : ajoute ton dossier de livres dans Paramètres, branche la liseuse en USB, puis explore la Bibliothèque. Le Centre d’aide explique le reste.</p>
    <div class="dialog-actions"><a class="button" href="#help" data-page="help" data-welcome-help>Centre d’aide</a><a class="button button-primary" href="#settings" data-page="settings" data-welcome-settings>Ajouter mon dossier</a><button class="button" value="ok">Plus tard</button></div></form>`;
  dialog.addEventListener("click", (event) => { if (event.target.closest("a")) dialog.close(); });
  dialog.addEventListener("close", () => { apiPost("/api/app/prefs", { welcome_seen: true }).catch(() => {}); dialog.remove(); });
  document.body.append(dialog);
  dialog.showModal();
}

export async function initializeAppExtras() {
  beat();
  setInterval(beat, 5000);
  document.addEventListener("visibilitychange", () => { if (!document.hidden) beat(); });
  const app = await apiGet("/api/app").catch(() => null);
  if (!app) return;
  if (app.demo) {
    const banner = document.createElement("div");
    banner.className = "demo-banner";
    banner.setAttribute("role", "status");
    banner.textContent = "Mode démonstration : bibliothèque et liseuse fictives, rien n’est enregistré dans tes vraies données.";
    document.body.prepend(banner);
  }
  if (!app.welcome_seen) welcome();
}
