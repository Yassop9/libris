/** File actions on a book (open, reveal, check, move, trash) and the "Intégrité" panel. */
import { apiGet, apiPost, escapeHtml, formatSize } from "./api.js";
import { refreshLibrary } from "./library-import.js";
import { toast, withBusy } from "./ui-kit.js";

let osName;
const fileManagerLabel = async () => {
  osName ??= await apiGet("/api/app").then((app) => app.os).catch(() => "");
  return osName === "windows" ? "Afficher dans l’Explorateur" : osName === "macos" ? "Afficher dans le Finder" : "Afficher dans le dossier";
};
const ref = (copy) => ({ source_id: copy.source_id, relative_path: copy.relative_path });
const checkable = (copy) => /\.(epub|cbz|zip)$/i.test(copy.relative_path);

/** Opens a known folder (see /api/system/folders) in Finder / Explorer. */
export async function openFolder(id) {
  try { await apiPost("/api/system/open", { what: "folder", folder: id }); } catch (error) { toast(error.message, "error"); }
}

function modal(html, id) {
  const dialog = document.createElement("dialog");
  dialog.className = "dialog duplicates-dialog";
  dialog.setAttribute("aria-labelledby", id);
  dialog.innerHTML = html;
  dialog.addEventListener("close", () => dialog.remove());
  document.body.append(dialog);
  dialog.showModal();
  return dialog;
}

/** One row of buttons per copy of a volume, plus its integrity state. */
export async function mountFileActions(container, volume) {
  const label = await fileManagerLabel();
  const rows = volume.copies.map((copy, index) => {
    const onReader = copy.source_kind === "vivlio";
    return `<li data-copy="${index}"><strong>${onReader ? "Vivlio" : "Mac"}</strong><span class="journal-path">${escapeHtml(copy.relative_path)}</span><small>${escapeHtml(copy.source_name)} · ${formatSize(copy.size_bytes)}</small>
      <span data-integrity></span>
      <span class="series-hero-actions">
        <button class="button button-subtle" type="button" data-file-action="open">Ouvrir avec l’application par défaut</button>
        <button class="button button-subtle" type="button" data-file-action="reveal">${label}</button>
        ${checkable(copy) ? `<button class="button button-subtle" type="button" data-file-action="check">Vérifier le fichier</button>` : ""}
        ${onReader ? "" : `<button class="button button-subtle" type="button" data-file-action="move">Déplacer / renommer…</button>`}
        <button class="button button-subtle" type="button" data-file-action="trash">Mettre à la corbeille…</button>
      </span></li>`;
  }).join("");
  container.innerHTML = `<summary>Fichiers</summary><ul>${rows}</ul>`;

  const showState = (index, damaged, reason) => {
    const slot = container.querySelector(`[data-copy="${index}"] [data-integrity]`);
    slot.innerHTML = damaged ? `<span class="badge badge-danger">Endommagé</span> <small>${escapeHtml(reason)}</small>` : "";
  };
  apiGet("/api/library/integrity").then(({ damaged }) => {
    volume.copies.forEach((copy, index) => {
      const hit = damaged.find((d) => d.source_id === copy.source_id && d.relative_path === copy.relative_path);
      if (hit) showState(index, true, hit.reason);
    });
  }).catch(() => {});

  container.addEventListener("click", async (event) => {
    const button = event.target.closest("[data-file-action]");
    if (!button) return;
    const index = Number(button.closest("[data-copy]").dataset.copy);
    const copy = volume.copies[index];
    const action = button.dataset.fileAction;
    try {
      if (action === "open" || action === "reveal") {
        await withBusy(button, "Ouverture…", () => apiPost("/api/system/open", { what: "book", mode: action, ...ref(copy) }));
      } else if (action === "check") {
        const result = await withBusy(button, "Vérification…", () => apiPost("/api/library/integrity/check", { ...ref(copy), force: true }));
        showState(index, result.damaged.length > 0, result.damaged[0]?.reason);
        if (result.damaged.length) toast("Ce fichier est endommagé.", "error"); else toast("Fichier intact.");
      } else if (action === "move") await openMoveDialog(copy);
      else if (action === "trash") await openTrashDialog(copy);
    } catch (error) {
      toast(error.message || String(error), "error");
    }
  });
}

async function openTrashDialog(copy) {
  const p = await apiPost("/api/library/file/delete-preview", ref(copy));
  const lines = [
    `<li><strong>Fichier</strong> <span class="journal-path">${escapeHtml(p.path)}</span> (${escapeHtml(formatSize(p.size_bytes))}, ${escapeHtml(p.location)})</li>`,
    p.companion ? `<li>Le fichier compagnon macOS <span class="journal-path">${escapeHtml(p.companion)}</span> part aussi.</li>` : "",
    p.others.length ? `<li>Autres exemplaires conservés : ${p.others.map((o) => escapeHtml(`${o.source_name} · ${o.relative_path}`)).join(" ; ")}</li>` : `<li><strong>Dernier exemplaire de ce livre</strong> dans Libris.</li>`,
    p.progress && p.progress.state !== "unknown" ? `<li>Progression de lecture : ${escapeHtml(p.progress.state === "finished" ? "terminé" : `${Math.round((p.progress.percent || 0) * 100)} %`)}${p.keeps_progress ? " (la progression KOReader sur la liseuse est conservée)" : ""}.</li>` : "",
    p.notes || p.shelves ? `<li>${p.notes} note(s) et ${p.shelves} étagère(s) liées à cette œuvre restent en place.</li>` : "",
  ].join("");
  const dialog = modal(`<form method="dialog"><h2 id="trash-title">Mettre à la corbeille ?</h2>
    <p>${escapeHtml(p.title || "")}</p><ul>${lines}</ul>
    <p class="note-empty">Le fichier est déplacé dans la Corbeille du système : tu peux le remettre en place depuis là.</p>
    <div class="dialog-actions"><button class="button" value="cancel">Annuler</button><button class="button button-danger" value="confirm">Mettre à la corbeille</button></div></form>`, "trash-title");
  dialog.querySelector('[value="cancel"]').focus();
  dialog.addEventListener("close", async () => {
    if (dialog.returnValue !== "confirm") return;
    try {
      const done = await apiPost("/api/library/file/delete", { ...ref(copy), confirm_path: p.path });
      toast(done.message);
      location.hash = "#library";
      await refreshLibrary();
    } catch (error) { toast(error.message, "error"); }
  });
}

async function openMoveDialog(copy) {
  const { roots } = await apiGet("/api/library/file/folders");
  if (!roots.length) throw new Error("Aucun dossier de bibliothèque disponible.");
  const parts = String(copy.relative_path).split("/");
  const file = parts.pop();
  const own = roots.find((r) => r.source_id === copy.source_id) || roots[0];
  const dialog = modal(`<form method="dialog"><h2 id="move-title">Déplacer / renommer</h2>
    <p class="note-empty">Le livre garde ses couvertures choisies, ses notes et ses étagères. Rien n’est écrasé.</p>
    <label>Dossier de bibliothèque <select data-move-root>${roots.map((r) => `<option value="${escapeHtml(r.source_id)}" ${r === own ? "selected" : ""}>${escapeHtml(r.name)}</option>`).join("")}</select></label>
    <label>Sous-dossier <input data-move-folder list="move-folders" value="${escapeHtml(parts.join("/"))}" placeholder="(à la racine)"><datalist id="move-folders"></datalist></label>
    <label>Nom du fichier <input data-move-name value="${escapeHtml(file)}"></label>
    <p data-move-error class="note-empty" role="alert"></p>
    <div class="dialog-actions"><button class="button" value="cancel">Annuler</button><button class="button button-primary" type="button" data-move-submit>Déplacer</button></div></form>`, "move-title");
  const $ = (selector) => dialog.querySelector(selector);
  const fill = () => { $("#move-folders").innerHTML = roots.find((r) => r.source_id === $("[data-move-root]").value).folders.map((f) => `<option value="${escapeHtml(f)}">`).join(""); };
  fill();
  $("[data-move-root]").addEventListener("change", fill);
  $("[data-move-submit]").addEventListener("click", async (event) => {
    const button = event.currentTarget;
    $("[data-move-error]").textContent = "";
    try {
      const done = await withBusy(button, "Déplacement…", () => apiPost("/api/library/file/move", {
        ...ref(copy), dest_source_id: $("[data-move-root]").value, folder: $("[data-move-folder]").value, name: $("[data-move-name]").value,
      }));
      toast(done.message);
      dialog.close("done");
      location.hash = "#library";
      await refreshLibrary();
    } catch (error) { $("[data-move-error]").textContent = error.message; }
  });
}

/** "Intégrité" button of the library toolbar: damaged archives and on-demand (re)check. */
export function mountLibraryIntegrity(page) {
  const button = page?.querySelector("[data-library-integrity]");
  if (!button) return;
  button.addEventListener("click", async () => {
    const dialog = modal(`<h2 id="integrity-title">Intégrité des fichiers</h2>
      <p class="note-empty">Vérifie que les EPUB, CBZ et ZIP sont lisibles et complets. Un fichier déjà vérifié et inchangé n’est pas relu.</p>
      <div data-integrity-body>Lecture…</div>
      <div class="dialog-actions"><button class="button" type="button" data-integrity-force>Tout revérifier</button><button class="button button-primary" type="button" data-integrity-run>Vérifier les fichiers</button><button class="button" type="button" data-integrity-close>Fermer</button></div>`, "integrity-title");
    const body = dialog.querySelector("[data-integrity-body]");
    dialog.querySelector("[data-integrity-close]").addEventListener("click", () => dialog.close());
    const render = (damaged, checked) => {
      body.innerHTML = `${checked != null ? `<p>${checked} archive(s) vérifiée(s).</p>` : ""}${damaged.length
        ? `<ul class="duplicates-group">${damaged.map((d) => `<li><span class="badge badge-danger">Endommagé</span> <span class="journal-path">${escapeHtml(d.source_name)} · ${escapeHtml(d.relative_path)}</span><small>${escapeHtml(d.reason)}</small></li>`).join("")}</ul>`
        : `<div class="empty-state"><strong>Aucun fichier endommagé connu</strong><p>Lance une vérification pour en être sûr.</p></div>`}`;
    };
    apiGet("/api/library/integrity").then((r) => render(r.damaged)).catch((e) => { body.textContent = e.message; });
    for (const [selector, force, label] of [["[data-integrity-run]", false, "Vérification…"], ["[data-integrity-force]", true, "Revérification…"]]) {
      const run = dialog.querySelector(selector);
      run.addEventListener("click", () => withBusy(run, label, async () => {
        try {
          const result = await apiPost("/api/library/integrity/check", { force });
          render(result.damaged, result.checked);
        } catch (error) { body.textContent = error.message; }
      }));
    }
  });
}
