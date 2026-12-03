import { apiGet, apiPost, escapeHtml, formatSize } from "./api.js";
import { confirmAction, toast, withBusy } from "./ui-kit.js";

const num = (n) => n.toLocaleString("fr-FR");

/** Sends the old folder left by the last migration to the Trash, after Libris checked every file has an identical copy. */
export async function releaseOldFolder(button, source) {
  const ok = await confirmAction({
    title: "Libérer l’ancien dossier ?",
    message: `${source} sera placé dans la Corbeille, seulement si chaque fichier a une copie identique dans le nouveau dossier. Tu peux le remettre en place depuis la Corbeille.`,
    confirmLabel: "Mettre à la corbeille",
    danger: true,
  });
  if (!ok) return false;
  try {
    const done = await withBusy(button, "Vérification…", () => apiPost("/api/library/migrate/release"));
    toast(done.message);
    return true;
  } catch (error) {
    toast(error.message, "error");
    return false;
  }
}

/** Dialog to move a library root to another folder. `onDone` runs after the dialog closes if the root moved. */
export function openMigration(root, onDone) {
  const dialog = document.createElement("dialog");
  dialog.className = "dialog migrate-dialog";
  dialog.setAttribute("aria-labelledby", "migrate-title");
  dialog.innerHTML = `<h2 id="migrate-title">Déplacer « ${escapeHtml(root.name)} »</h2>
    <p>Les livres sont copiés et vérifiés dans le nouveau dossier, puis Libris l’utilise à la place de l’ancien. L’ancien dossier n’est jamais supprimé.</p>
    <div class="migrate-body">
      <div class="path-field">${escapeHtml(root.path)}</div>
      <button class="button" type="button" data-migrate-choose>Choisir la destination…</button>
      <div data-migrate-info aria-live="polite"></div>
    </div>
    <div class="dialog-actions">
      <button class="button" type="button" data-migrate-close>Annuler</button>
      <button class="button button-primary" type="button" data-migrate-start disabled>Déplacer</button>
    </div>`;
  document.body.append(dialog);
  const $ = (selector) => dialog.querySelector(selector);
  const info = $("[data-migrate-info]");
  const startButton = $("[data-migrate-start]");
  const closeButton = $("[data-migrate-close]");
  let destination = null;
  let running = false;
  let moved = false;

  dialog.addEventListener("cancel", (event) => { if (running) event.preventDefault(); });
  dialog.addEventListener("close", () => { dialog.remove(); if (moved) onDone?.(); });
  closeButton.addEventListener("click", () => dialog.close());

  $("[data-migrate-choose]").addEventListener("click", async () => {
    try {
      const picked = await apiPost("/api/library/migrate/choose");
      if (picked.cancelled) return;
      info.textContent = "Calcul en cours…";
      const { plan, destination: resolved } = await apiPost("/api/library/migrate/plan", { root_id: root.id, destination: picked.path });
      destination = resolved;
      const free = plan.free_bytes == null ? "inconnu" : formatSize(plan.free_bytes);
      info.innerHTML = `<div class="path-field">${escapeHtml(resolved)}</div>
        <p>${num(plan.files)} fichiers · ${escapeHtml(formatSize(plan.bytes))} au total, ${escapeHtml(formatSize(plan.needed_bytes))} à copier.</p>
        <p>Espace libre à destination : <span class="badge ${plan.enough_space ? "badge-success" : "badge-danger"}">${escapeHtml(free)}</span></p>
        ${plan.enough_space ? "" : "<p>Espace insuffisant : choisis un autre disque.</p>"}`;
      startButton.disabled = !plan.enough_space;
    } catch (error) {
      destination = null;
      startButton.disabled = true;
      info.textContent = error.message;
    }
  });

  startButton.addEventListener("click", async () => {
    running = true;
    startButton.hidden = true;
    closeButton.disabled = true;
    $("[data-migrate-choose]").disabled = true;
    info.innerHTML = `<div class="storage-track" role="progressbar" aria-valuemin="0" aria-valuemax="100"><span style="width:0%"></span></div><p data-migrate-line>Préparation…</p>`;
    const bar = info.querySelector(".storage-track");
    const line = info.querySelector("[data-migrate-line]");
    const timer = setInterval(async () => {
      try {
        const s = await apiGet("/api/library/migrate/status");
        if (s.state !== "running") return;
        const pct = s.total_bytes ? Math.round((s.done_bytes / s.total_bytes) * 100) : 0;
        bar.firstElementChild.style.width = `${pct}%`;
        bar.setAttribute("aria-valuenow", pct);
        line.textContent = `${num(s.done_files)} / ${num(s.total_files)} fichiers · ${s.current}`;
      } catch { /* the final response below reports real errors */ }
    }, 700);
    let result;
    try {
      result = await apiPost("/api/library/migrate/start", { root_id: root.id, destination });
    } catch (error) {
      result = { state: "failed", error: error.message, failed: [] };
    }
    clearInterval(timer);
    running = false;
    closeButton.disabled = false;
    closeButton.textContent = "Fermer";
    moved = result.switched;
    const failed = result.failed || [];
    info.innerHTML = result.switched
      ? `<p><span class="badge badge-success">Terminé</span> ${num(result.copied)} copiés, ${num(result.skipped)} déjà présents. Libris utilise maintenant le nouveau dossier.</p><p>L’ancien dossier est conservé. Une fois sûr du résultat, tu peux le libérer (Corbeille) : <button class="button button-subtle" type="button" data-migrate-release>Libérer l’ancien dossier</button></p>`
      : `<p><span class="badge badge-danger">Incomplet</span> ${escapeHtml(result.error || `${failed.length} fichier(s) en échec.`)}</p>
         ${failed.length ? `<div class="file-list">${failed.slice(0, 20).map((f) => `<div><span><strong>${escapeHtml(f.path)}</strong><small>${escapeHtml(f.message)}</small></span></div>`).join("")}</div>` : ""}
         <p>Rien n’a été supprimé et Libris utilise toujours l’ancien dossier. Tu peux relancer : les fichiers déjà copiés seront reconnus.</p>`;
    if (result.switched) toast("Bibliothèque déplacée.");
    const release = $("[data-migrate-release]");
    release?.addEventListener("click", async () => { if (await releaseOldFolder(release, result.source)) release.hidden = true; });
  });

  dialog.showModal();
}
