/** Shelves: user collections of works. One dialog adds a work to shelves and manages them. */
import { apiDelete, apiGet, apiPost, escapeHtml } from "./api.js";
import { confirmAction, toast } from "./ui-kit.js";

export async function loadShelves() {
  return (await apiGet("/api/shelves")).shelves || [];
}

/** `onChange(shelves)` runs after every mutation so the caller can refresh its filters. */
export async function openShelvesDialog({ workId, title, onChange = () => {} }) {
  let shelves;
  try { shelves = await loadShelves(); } catch (error) { return toast(error.message, "error"); }
  let editing = null;
  const dialog = document.createElement("dialog");
  dialog.className = "dialog shelves-dialog";
  dialog.setAttribute("aria-labelledby", "shelves-title");

  const draw = () => {
    const rows = shelves.map((shelf) => editing === shelf.id
      ? `<li class="shelf-row"><form data-rename="${escapeHtml(shelf.id)}"><input name="name" value="${escapeHtml(shelf.name)}" maxlength="80" aria-label="Nom de l’étagère" required><button class="button button-primary" type="submit">Enregistrer</button><button class="button" type="button" data-cancel>Annuler</button></form></li>`
      : `<li class="shelf-row"><label><input type="checkbox" data-toggle="${escapeHtml(shelf.id)}" ${shelf.work_ids.includes(workId) ? "checked" : ""}><span>${escapeHtml(shelf.name)}</span><small>${shelf.work_ids.length}</small></label><button class="text-link" type="button" data-edit="${escapeHtml(shelf.id)}">Renommer</button><button class="text-link" type="button" data-delete="${escapeHtml(shelf.id)}">Supprimer</button></li>`).join("");
    dialog.innerHTML = `<h2 id="shelves-title">Ajouter à une étagère</h2><p>${escapeHtml(title)}</p>
      ${shelves.length ? `<ul class="shelf-list">${rows}</ul>` : `<p class="shelf-empty">Aucune étagère pour l’instant.</p>`}
      <form class="shelf-create" data-create><input name="name" maxlength="80" placeholder="Nouvelle étagère" aria-label="Nom de la nouvelle étagère" required><button class="button" type="submit">Créer</button></form>
      <div class="dialog-actions"><button class="button" type="button" data-close>Fermer</button></div>`;
  };
  // Every action goes through here: the server answer is shown, failures leave the list as it was.
  const act = async (task) => {
    try { await task(); shelves = await loadShelves(); onChange(shelves); } catch (error) { toast(error.message, "error"); }
    draw();
  };

  dialog.addEventListener("change", (event) => {
    const box = event.target.closest("[data-toggle]");
    if (box) act(() => apiPost("/api/shelves/items", { shelf_id: box.dataset.toggle, work_id: workId, add: box.checked }));
  });
  dialog.addEventListener("click", async (event) => {
    if (event.target === dialog || event.target.closest("[data-close]")) return dialog.close();
    if (event.target.closest("[data-cancel]")) { editing = null; return draw(); }
    const edit = event.target.closest("[data-edit]");
    if (edit) { editing = edit.dataset.edit; draw(); return dialog.querySelector("[data-rename] input").focus(); }
    const del = event.target.closest("[data-delete]");
    if (del && await confirmAction({ title: "Supprimer cette étagère ?", message: "Les livres restent dans la bibliothèque.", confirmLabel: "Supprimer", danger: true })) {
      act(() => apiDelete("/api/shelves", { id: del.dataset.delete }));
    }
  });
  dialog.addEventListener("submit", (event) => {
    event.preventDefault();
    const name = event.target.elements.name.value;
    if (event.target.matches("[data-create]")) act(() => apiPost("/api/shelves", { name }));
    else if (event.target.matches("[data-rename]")) {
      const id = event.target.dataset.rename;
      editing = null;
      act(() => apiPost("/api/shelves/rename", { id, name }));
    }
  });
  dialog.addEventListener("close", () => dialog.remove());
  draw();
  document.body.append(dialog);
  dialog.showModal();
}
