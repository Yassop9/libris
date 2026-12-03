import { apiGet, apiPost, escapeHtml } from "./api.js";
import { confirmAction, toast, withBusy } from "./ui-kit.js";

/** Compact Rakuyomi panel in Ma Vivlio; stays hidden unless the plugin folder exists on the reader. */
export async function renderRakuyomi() {
  const box = document.querySelector("#device-rakuyomi");
  if (!box) return;
  let data;
  try {
    data = await apiGet("/api/device/rakuyomi");
  } catch {
    box.hidden = true;
    return;
  }
  box.hidden = !data.present;
  if (!data.present) return;
  const s = data.state;
  const lists = s.source_lists.map((url) => `<div><span><strong>${escapeHtml(url)}</strong></span><button class="button button-subtle" type="button" data-raku-remove="${escapeHtml(url)}">Retirer</button></div>`).join("");
  const count = s.sources.length;
  box.innerHTML = `<div class="section-heading plugin-sub"><div><h3>Rakuyomi</h3><p>Réglages lus dans settings.json sur la liseuse. Seuls les catalogues de sources sont modifiables ici ; une sauvegarde est faite avant chaque modification.</p></div></div>
    ${s.settings_error ? `<div class="empty-state"><strong>Lecture impossible</strong><p>${escapeHtml(s.settings_error)}</p></div>` : `
    <div class="file-list">${lists || "<div><small>Aucun catalogue.</small></div>"}</div>
    <form class="raku-add" data-raku-add><input type="url" class="path-field" placeholder="https://…/index.min.json" aria-label="Adresse d’un catalogue de sources" required><button class="button" type="submit">Ajouter</button></form>
    <p class="raku-meta"><small>Langues : ${escapeHtml(s.languages.join(", ") || "—")} · Stockage : ${escapeHtml(s.storage_size_limit || "—")} · ${count} source${count > 1 ? "s" : ""} installée${count > 1 ? "s" : ""}${count > 1 ? "s" : ""}${count ? ` (${escapeHtml(s.sources.join(", "))})` : ""}</small></p>
    <p class="raku-meta"><small>Les sources (.aix), les langues et le dossier de stockage se gèrent depuis Rakuyomi dans KOReader.</small></p>`}`;

  const update = async (button, action, url, done) => {
    try {
      await withBusy(button, "…", () => apiPost("/api/device/rakuyomi/settings", { action, url }));
      toast(done);
      await renderRakuyomi();
    } catch (error) {
      toast(error.message, "error");
    }
  };
  box.querySelector("[data-raku-add]")?.addEventListener("submit", (event) => {
    event.preventDefault();
    update(event.target.querySelector("button"), "add", event.target.querySelector("input").value, "Catalogue ajouté (sauvegarde faite).");
  });
  box.querySelectorAll("[data-raku-remove]").forEach((button) => button.addEventListener("click", async () => {
    const ok = await confirmAction({ title: "Retirer ce catalogue ?", message: "settings.json est sauvegardé avant la modification.", confirmLabel: "Retirer", danger: true });
    if (ok) update(button, "remove", button.dataset.rakuRemove, "Catalogue retiré (sauvegarde faite).");
  }));
}
