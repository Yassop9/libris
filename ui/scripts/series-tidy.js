/** "Ranger dans ma bibliothèque": moves a series' files into a shelf folder, after a preview. */
import { apiGet, apiPost, escapeHtml } from "./api.js";
import { toast, withBusy } from "./ui-kit.js";

const STATUS = { move: "Sera déplacé", already: "Déjà rangé", blocked: "Laissé en place", reader: "Reste sur la liseuse" };

export function mountSeriesTidy(container, item) {
  const refs = item.copies.filter((c) => c.source_kind !== "vivlio").map((c) => ({ source_id: c.source_id, relative_path: c.relative_path }));
  if (!container || !refs.length) return;
  const button = document.createElement("button");
  button.className = "button";
  button.type = "button";
  button.textContent = "Ranger dans ma bibliothèque…";
  container.append(button);
  button.addEventListener("click", async () => {
    let roots;
    try { roots = (await apiGet("/api/library/file/folders")).roots; } catch (e) { return toast(e.message, "error"); }
    if (!roots.length) return toast("Aucun dossier de bibliothèque disponible.", "error");
    const dialog = document.createElement("dialog");
    dialog.className = "dialog duplicates-dialog";
    dialog.setAttribute("aria-labelledby", "tidy-title");
    document.body.append(dialog);
    dialog.addEventListener("close", () => dialog.remove());
    const shelves = (root) => roots.find((r) => r.source_id === root).folders.filter((f) => !f.includes("/"));
    dialog.innerHTML = `<h2 id="tidy-title">Ranger « ${escapeHtml(item.title)} »</h2>
      <p class="note-empty">Les fichiers de la série sont déplacés sur le disque vers le dossier de l’étagère choisie. Rien n’est écrasé ; couvertures, notes et étagères virtuelles suivent. Les fichiers de la liseuse ne bougent pas.</p>
      <label>Dossier de bibliothèque <select data-root>${roots.map((r) => `<option value="${escapeHtml(r.source_id)}">${escapeHtml(r.name)}</option>`).join("")}</select></label>
      <label>Étagère <select data-shelf></select></label>
      <form data-new class="shelf-create"><input name="name" maxlength="80" placeholder="Nouvelle étagère (dossier)" aria-label="Nom de la nouvelle étagère"><button class="button" type="submit">Créer</button></form>
      <div data-preview></div><p data-error class="note-empty" role="alert"></p>
      <div class="dialog-actions"><button class="button" type="button" data-close>Annuler</button><button class="button" type="button" data-show>Aperçu</button><button class="button button-primary" type="button" data-apply disabled>Ranger</button></div>`;
    const $ = (s) => dialog.querySelector(s);
    const fill = (select) => { $("[data-shelf]").innerHTML = `<option value="">(à la racine)</option>` + shelves($("[data-root]").value).map((f) => `<option ${f === select ? "selected" : ""}>${escapeHtml(f)}</option>`).join(""); };
    const body = (confirm) => ({ items: refs, dest_source_id: $("[data-root]").value, shelf: $("[data-shelf]").value, confirm });
    const clear = () => { $("[data-preview]").innerHTML = ""; $("[data-apply]").disabled = true; };
    fill();
    $("[data-root]").addEventListener("change", () => { fill(); clear(); });
    $("[data-shelf]").addEventListener("change", clear);
    $("[data-close]").addEventListener("click", () => dialog.close());
    $("[data-new]").addEventListener("submit", async (event) => {
      event.preventDefault();
      const name = event.target.elements.name.value.trim();
      try {
        await apiPost("/api/shelves/folder", { dest_source_id: $("[data-root]").value, name });
        const entry = roots.find((r) => r.source_id === $("[data-root]").value);
        entry.folders.push(name);
        event.target.reset();
        fill(name);
        clear();
      } catch (error) { $("[data-error]").textContent = error.message; }
    });
    $("[data-show]").addEventListener("click", (event) => withBusy(event.currentTarget, "Calcul…", async () => {
      $("[data-error]").textContent = "";
      try {
        const plan = await apiPost("/api/shelves/tidy", body(false));
        $("[data-preview]").innerHTML = `<ul class="duplicates-group">${plan.items.map((i) => `<li><span class="badge">${STATUS[i.status] || i.status}</span> <span class="journal-path">${escapeHtml(i.relative_path)} → ${escapeHtml(i.target)}</span>${i.reason ? `<small>${escapeHtml(i.reason)}</small>` : ""}</li>`).join("")}</ul>`;
        $("[data-apply]").disabled = plan.movable === 0;
        if (!plan.movable) $("[data-error]").textContent = "Rien à déplacer.";
      } catch (error) { $("[data-error]").textContent = error.message; clear(); }
    }));
    $("[data-apply]").addEventListener("click", (event) => withBusy(event.currentTarget, "Rangement…", async () => {
      try {
        const done = await apiPost("/api/shelves/tidy", body(true));
        toast(done.message);
        dialog.close();
        document.querySelector("[data-refresh-page]")?.click();
      } catch (error) { $("[data-error]").textContent = error.message; }
    }));
    dialog.showModal();
  });
}
