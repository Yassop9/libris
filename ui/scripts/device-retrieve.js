import { apiGet, apiPost, escapeHtml, formatSize, loadCatalog } from "./api.js";
import { toast, withBusy } from "./ui-kit.js";

const BADGES = {
  present: ["badge-success", "Sur le Mac"],
  different: ["badge-warning", "Différent"],
  absent: ["badge-muted", "Absent"],
};
const ROW_CAP = 300;

/** "Livres sur la liseuse": copy-only retrieval of reader books into the Mac library. */
export async function mountRetrieve() {
  const section = document.querySelector("#device-retrieve-section");
  const list = document.querySelector("#retrieve-list");
  const all = document.querySelector("#retrieve-all");
  const onlyAbsent = document.querySelector("#retrieve-only-absent");
  const button = document.querySelector("#retrieve-copy");
  if (!section) return;
  const message = (text) => { list.innerHTML = `<div class="empty-state"><p>${escapeHtml(text)}</p></div>`; };
  const selected = new Set();
  const decisions = new Map();
  let books = [];
  let busy = false;

  const visible = () => books.filter((book) => !onlyAbsent.checked || book.status !== "present").slice(0, ROW_CAP);
  const sync = () => {
    const count = books.filter((book) => selected.has(book.path)).length;
    button.textContent = `Copier vers le Mac (${count})`;
    button.disabled = busy || !count;
    const shown = visible();
    all.checked = shown.length > 0 && shown.every((book) => selected.has(book.path));
  };
  const paint = () => {
    const shown = visible();
    if (!shown.length) {
      message(books.length ? "Tous les livres de la liseuse sont déjà sur le Mac." : "Aucun livre trouvé sur la liseuse.");
      return sync();
    }
    const hidden = books.filter((book) => !onlyAbsent.checked || book.status !== "present").length - shown.length;
    list.innerHTML = shown.map((book, index) => {
      const [tone, label] = BADGES[book.status];
      const choice = book.status === "different"
        ? `<select data-decision="${index}" aria-label="Décision pour ${escapeHtml(book.title)}"><option value="">Choisir…</option><option value="skip">Ignorer</option><option value="keep_both">Garder les deux</option><option value="replace">Remplacer (ancien sauvegardé)</option></select>`
        : "";
      return `<div class="retrieve-row"><input type="checkbox" data-pick="${index}" aria-label="Sélectionner ${escapeHtml(book.title)}" ${selected.has(book.path) ? "checked" : ""} /><span class="file-type">${escapeHtml(book.format.toUpperCase())}</span><span><strong>${escapeHtml(book.title)}</strong><small>${escapeHtml(book.path)} · ${formatSize(book.size_bytes)}</small></span><span class="badge ${tone}">${label}</span>${choice}</div>`;
    }).join("") + (hidden > 0 ? `<div><small>${hidden.toLocaleString("fr-FR")} autres non affichés : copie par lots.</small></div>` : "");
    list.querySelectorAll("[data-decision]").forEach((select) => {
      select.value = decisions.get(shown[Number(select.dataset.decision)].path) || "";
    });
    sync();
  };

  list.addEventListener("change", (event) => {
    const shown = visible();
    const { pick, decision } = event.target.dataset;
    if (pick != null) {
      const book = shown[Number(pick)];
      if (event.target.checked) selected.add(book.path); else selected.delete(book.path);
    } else if (decision != null) {
      decisions.set(shown[Number(decision)].path, event.target.value);
    }
    sync();
  });
  all.addEventListener("change", () => {
    for (const book of visible()) {
      if (all.checked) selected.add(book.path); else selected.delete(book.path);
    }
    paint();
  });
  onlyAbsent.addEventListener("change", paint);

  button.addEventListener("click", async () => {
    const picked = books.filter((book) => selected.has(book.path));
    const missing = picked.find((book) => book.status === "different" && !decisions.get(book.path));
    if (missing) return toast(`Choisis une décision pour « ${missing.title} » (fichier différent sur le Mac).`, "error");
    busy = true;
    try {
      const result = await withBusy(button, "Copie en cours…", () => apiPost("/api/device/retrieve", {
        items: picked.map((book) => ({ path: book.path, decision: book.status === "different" ? decisions.get(book.path) : undefined })),
      }));
      const { copied, failed, skipped } = result.counts;
      toast(`${copied} copié(s)${skipped ? `, ${skipped} ignoré(s)` : ""}${failed ? `, ${failed} échec(s) : voir l’Activité` : ". Détails dans l’Activité."}`, failed ? "error" : "success");
      selected.clear();
      await load(true);
    } catch (error) {
      toast(error.message, "error");
    } finally {
      busy = false;
      sync();
    }
  });

  async function load(refresh) {
    section.hidden = false;
    message("Lecture des livres de la liseuse…");
    try {
      const data = await apiGet("/api/device/books");
      section.hidden = !data.connected;
      if (!data.connected) return;
      books = data.books;
      paint();
      // The catalog re-extracts covers and metadata from the new files on its next build.
      if (refresh) loadCatalog({ force: true }).catch(() => {});
    } catch (error) {
      section.hidden = false;
      message(`Lecture impossible : ${error.message}`);
    }
  }
  await load(false);
}
