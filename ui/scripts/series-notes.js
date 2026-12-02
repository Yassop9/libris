import { apiDelete, apiGet, apiPost, escapeHtml, formatRelative } from "./api.js";
import { confirmAction, toast, withBusy } from "./ui-kit.js";

/** Reading notebook of a work, shown under its series header. */
export async function mountSeriesNotes(container, item) {
  if (!container) return;
  container.innerHTML = `<details class="series-notes-details"><summary class="section-heading">Carnet de lecture (<span data-note-count>…</span>)</summary>
    <form class="note-form" data-note-add><label for="note-new">Nouvelle note</label>
    <textarea id="note-new" rows="2" maxlength="5000"></textarea>
    <button class="button button-primary" type="submit">Ajouter</button></form>
    <div class="note-list" data-note-list></div></details>`;
  const details = container.querySelector("details");
  const list = container.querySelector("[data-note-list]");
  const form = container.querySelector("[data-note-add]");
  let notes = [];

  const render = () => {
    container.querySelector("[data-note-count]").textContent = notes.length;
    list.innerHTML = notes.length
      ? notes.map((n) => `<article class="note card-surface" data-id="${escapeHtml(n.id)}"><p>${escapeHtml(n.text)}</p><footer><small>${escapeHtml(formatRelative(n.updated || n.created))}</small><button class="text-link" type="button" data-edit>Modifier</button><button class="text-link" type="button" data-delete>Supprimer</button></footer></article>`).join("")
      : `<p class="note-empty">Aucune note pour cette œuvre.</p>`;
  };
  const load = async () => {
    try {
      const first = !details.dataset.loaded;
      notes = (await apiGet(`/api/notes?work=${encodeURIComponent(item.id)}`)).notes || [];
      details.dataset.loaded = "1";
      // Closed when empty; later reloads keep whatever the reader chose.
      if (first) details.open = notes.length > 0;
      render();
    } catch (error) {
      list.innerHTML = `<p class="note-empty">${escapeHtml(error.message)}</p>`;
    }
  };

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const field = form.querySelector("textarea");
    const text = field.value.trim();
    if (!text) return field.focus();
    try {
      await withBusy(form.querySelector("button"), "Ajout…", () => apiPost("/api/notes", { work_id: item.id, text }));
      field.value = "";
      await load();
    } catch (error) {
      toast(error.message, "error");
    }
  });

  list.addEventListener("click", async (event) => {
    const note = event.target.closest(".note");
    if (!note) return;
    const id = note.dataset.id;
    if (event.target.closest("[data-delete]")) {
      const ok = await confirmAction({ title: "Supprimer cette note ?", message: "Cette action est définitive.", confirmLabel: "Supprimer", danger: true });
      if (!ok) return;
      try {
        await apiDelete("/api/notes", { id });
        await load();
      } catch (error) {
        toast(error.message, "error");
      }
    } else if (event.target.closest("[data-edit]")) {
      const current = notes.find((n) => n.id === id);
      note.innerHTML = `<form class="note-form" data-note-edit><label for="note-edit-${escapeHtml(id)}">Modifier la note</label><textarea id="note-edit-${escapeHtml(id)}" rows="3" maxlength="5000">${escapeHtml(current.text)}</textarea><div><button class="button button-primary" type="submit">Enregistrer</button> <button class="button" type="button" data-cancel>Annuler</button></div></form>`;
      note.querySelector("textarea").focus();
    } else if (event.target.closest("[data-cancel]")) {
      render();
    }
  });

  list.addEventListener("submit", async (event) => {
    event.preventDefault();
    const id = event.target.closest(".note").dataset.id;
    const text = event.target.querySelector("textarea").value.trim();
    if (!text) return toast("La note est vide.", "error");
    try {
      await apiPost("/api/notes/update", { id, text });
      await load();
    } catch (error) {
      toast(error.message, "error");
    }
  });

  await load();
}
