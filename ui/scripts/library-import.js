/** "Importer…" button and drag & drop: sends books one by one into a library folder. */
import { apiGet, escapeHtml, formatSize, loadCatalog } from "./api.js";
import { toast } from "./ui-kit.js";

const ROOT_KEY = "libris-import-root";
const MAX_BYTES = 2 * 1024 * 1024 * 1024;

/** Reloads the catalog and redraws the library page (same trick as the series actions). */
export async function refreshLibrary() {
  await loadCatalog({ force: true }).catch(() => {});
  const button = document.querySelector("[data-refresh-page]");
  if (button) button.click();
  else window.dispatchEvent(new HashChangeEvent("hashchange"));
}

// Raw body, one file per request: the server streams it to disk. XHR gives upload progress.
function upload(file, rootId, onProgress) {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open("POST", `/api/library/import?name=${encodeURIComponent(file.name)}&root_id=${encodeURIComponent(rootId)}`);
    xhr.setRequestHeader("Content-Type", "application/octet-stream");
    xhr.upload.onprogress = (event) => event.lengthComputable && onProgress(event.loaded / event.total);
    xhr.onerror = () => reject(new Error("Connexion interrompue."));
    xhr.onload = () => {
      let data = {};
      try { data = JSON.parse(xhr.responseText); } catch { /* keep the generic message */ }
      if (xhr.status === 200) resolve(data);
      else reject(new Error(data.error || "Import impossible."));
    };
    xhr.send(file);
  });
}

export function mountLibraryImport(page) {
  const button = page.querySelector("[data-library-import]");
  if (!button) return;
  const input = document.createElement("input");
  input.type = "file";
  input.multiple = true;
  input.hidden = true;
  input.accept = ".epub,.cbz,.cbr,.cb7,.zip,.pdf,.djvu,.fb2,.mobi,.azw3,.txt";
  page.append(input);

  let busy = false;
  let dialog = null;

  async function importFiles(files) {
    if (busy || !files.length) return;
    let roots = [];
    try { roots = (await apiGet("/api/library/roots")).roots || []; } catch (error) { toast(error.message, "error"); return; }
    if (!roots.length) { toast("Ajoute d’abord un dossier de bibliothèque dans les réglages.", "error"); return; }
    busy = true;
    dialog = document.createElement("dialog");
    dialog.className = "dialog import-dialog";
    dialog.setAttribute("aria-labelledby", "import-title");
    const saved = localStorage.getItem(ROOT_KEY);
    const options = roots.map((root) => `<option value="${escapeHtml(root.id)}"${root.id === saved ? " selected" : ""}>${escapeHtml(root.name)}</option>`).join("");
    dialog.innerHTML = `<h2 id="import-title">Importer dans la bibliothèque</h2>
      <label class="transfer-field">Dossier de destination<select data-import-root>${options}</select></label>
      <ul class="import-list">${files.map((file, index) => `<li data-import-row="${index}"><span class="import-name">${escapeHtml(file.name)}</span><small>${formatSize(file.size)}</small><progress max="1" value="0"></progress><span class="import-state">En attente</span></li>`).join("")}</ul>
      <div class="dialog-actions"><button class="button button-primary" type="button" data-import-start>Importer</button><button class="button" type="button" data-import-close>Fermer</button></div>`;
    dialog.addEventListener("close", () => { busy = false; dialog.remove(); refreshLibrary(); });
    dialog.querySelector("[data-import-close]").addEventListener("click", () => dialog.close());
    document.body.append(dialog);
    dialog.showModal();
    const start = dialog.querySelector("[data-import-start]");
    start.addEventListener("click", async () => {
      start.disabled = true;
      const select = dialog.querySelector("[data-import-root]");
      select.disabled = true;
      localStorage.setItem(ROOT_KEY, select.value);
      const counts = { done: 0, skipped: 0, failed: 0 };
      for (const [index, file] of files.entries()) {
        const row = dialog.querySelector(`[data-import-row="${index}"]`);
        const bar = row.querySelector("progress");
        const state = row.querySelector(".import-state");
        if (file.size > MAX_BYTES) { state.textContent = "Fichier trop volumineux (2 Go max)."; counts.failed += 1; continue; }
        state.textContent = "Envoi…";
        try {
          const result = await upload(file, select.value, (ratio) => { bar.value = ratio; });
          bar.value = 1;
          state.textContent = result.skipped ? `Déjà présent : ${result.relative_path}` : `Importé : ${result.relative_path}`;
          counts[result.skipped ? "skipped" : "done"] += 1;
        } catch (error) {
          state.textContent = error.message;
          row.classList.add("is-error");
          counts.failed += 1;
        }
      }
      const parts = [counts.done && `${counts.done} importé${counts.done > 1 ? "s" : ""}`, counts.skipped && `${counts.skipped} déjà présent${counts.skipped > 1 ? "s" : ""}`, counts.failed && `${counts.failed} en échec`];
      toast(parts.filter(Boolean).join(" · ") || "Rien à importer.", counts.failed ? "error" : "success");
    });
  }

  button.addEventListener("click", () => input.click());
  input.addEventListener("change", () => { importFiles([...input.files]); input.value = ""; });
  page.addEventListener("dragover", (event) => {
    if (event.dataTransfer?.types?.includes("Files")) event.preventDefault();
  });
  page.addEventListener("drop", (event) => {
    if (!event.dataTransfer?.files?.length) return;
    event.preventDefault();
    importFiles([...event.dataTransfer.files]);
  });
}
