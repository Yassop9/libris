/** Settings > À propos: close-with-page option, restart, manual update check. */
import { apiGet, apiPost, escapeHtml } from "./api.js";
import { confirmAction, toast, withBusy } from "./ui-kit.js";

export async function mountAppControls() {
  const box = document.querySelector("[data-auto-quit]");
  const note = document.querySelector("[data-auto-quit-note]");
  if (box) {
    const app = await apiGet("/api/app").catch(() => null);
    if (app) {
      box.checked = app.auto_quit;
      if (app.auto_quit_forced) { box.disabled = true; note.textContent = "Activé par l’option --auto-quit ou LIBRIS_AUTO_QUIT : retire-la pour le désactiver ici."; }
    }
    box.addEventListener("change", () => apiPost("/api/app/prefs", { auto_quit: box.checked }).then(() => toast(box.checked ? "Libris se fermera avec la page." : "Libris reste ouvert.")).catch((e) => { box.checked = !box.checked; toast(e.message, "error"); }));
  }
  document.querySelector("[data-restart-app]")?.addEventListener("click", async (event) => {
    if (!await confirmAction({ title: "Redémarrer Libris ?", message: "Le serveur local redémarre et la page se recharge.", confirmLabel: "Redémarrer" })) return;
    const before = await apiGet("/api/app").then((a) => a.pid, () => null);
    try { await apiPost("/api/app/restart"); } catch (error) { return toast(error.message, "error"); }
    toast("Redémarrage…");
    // The old server keeps answering for a moment, and a request caught during the switch can hang:
    // wait for a new process id, each try cut short.
    const fresh = () => fetch("/api/app", { cache: "no-store", signal: AbortSignal.timeout(2000) })
      .then((r) => (r.ok ? r.json() : null)).then((a) => a && a.pid !== before, () => false);
    for (let i = 0; i < 60; i += 1) {
      await new Promise((r) => setTimeout(r, 500));
      if (await fresh()) return location.reload();
    }
    toast("Libris ne répond pas : relance-le depuis tes applications.", "error");
  });
  document.querySelector("[data-check-update]")?.addEventListener("click", (event) => withBusy(event.currentTarget, "Vérification…", async () => {
    const out = document.querySelector("[data-update-result]");
    try {
      const r = await apiPost("/api/app/update-check");
      out.innerHTML = r.state === "available" ? `Version ${escapeHtml(r.latest)} disponible (tu as la ${escapeHtml(r.current)}). <a class="text-link" href="${escapeHtml(r.url)}" target="_blank" rel="noopener noreferrer">Voir la version</a> — rien n’est téléchargé automatiquement.`
        : r.state === "up_to_date" ? `Libris est à jour (${escapeHtml(r.current)}).` : escapeHtml(r.reason);
    } catch (error) { out.textContent = error.message; }
  }));
}
