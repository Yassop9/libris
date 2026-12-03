/** EPUB optimisation for KOReader: settings form, preview dialog, restorable originals. */
import { apiGet, apiPost, escapeHtml, formatSize } from "./api.js";
import { confirmAction, toast, withBusy } from "./ui-kit.js";
import { trackJob } from "./jobs.js";

const SPACES = [["certains", "Certains seulement (bords, autour des images et des titres)"], ["adaptatif", "Adaptatif (+ artefacts répétés de conversion)"], ["tous", "Tous (même les changements de scène)"]];

/** Settings form (Paramètres > Optimisation des EPUB). */
export async function mountOptimSettings(container) {
  if (!container) return;
  let data;
  try { data = await apiGet("/api/epub/settings"); } catch (error) { container.innerHTML = `<small>${escapeHtml(error.message)}</small>`; return; }
  const o = data.options;
  const profiles = data.profiles.map((p) => `<option value="${p.id}" ${data.profile === p.id ? "selected" : ""}>${escapeHtml(p.name)}</option>`).join("");
  container.innerHTML = `<form class="optim-form">
    <label class="inline"><input type="checkbox" name="auto" ${data.auto ? "checked" : ""}> Optimiser automatiquement les EPUB à l’envoi sur la liseuse</label>
    <label>Profil<select name="profile">${profiles}<option value="personnalise" ${data.profile === "personnalise" ? "selected" : ""}>Personnalisé</option></select></label>
    <label>Espaces artificiels à retirer<select name="spaces">${SPACES.map(([v, t]) => `<option value="${v}" ${o.spaces === v ? "selected" : ""}>${t}</option>`).join("")}</select></label>
    <label class="inline"><input type="checkbox" name="trailing_br" ${o.trailing_br ? "checked" : ""}> Retirer les sauts de ligne en fin de paragraphe</label>
    <label class="inline"><input type="checkbox" name="images" ${o.images ? "checked" : ""}> Adapter les illustrations à l’écran (sans déformation)</label>
    <label>Hauteur maximale des illustrations<select name="max_height"><option value="">Sans limite</option>${data.max_heights.map((h) => `<option ${o.max_height === h ? "selected" : ""}>${h}</option>`).join("")}</select></label>
    <label class="inline"><input type="checkbox" name="body_margins" ${o.body_margins ? "checked" : ""}> Corriger les marges fixes du corps du texte</label>
    <small>L’original n’est jamais modifié sans sauvegarde : l’envoi utilise une copie optimisée, le texte, les images, le sommaire et les liens sont vérifiés avant de la garder.</small>
    <button class="button button-primary" type="submit">Enregistrer</button></form>`;
  const form = container.querySelector("form");
  const field = (name) => form.elements[name];
  field("profile").addEventListener("change", () => {
    const preset = data.profiles.find((p) => p.id === field("profile").value)?.options;
    if (!preset) return;
    field("spaces").value = preset.spaces;
    field("trailing_br").checked = preset.trailing_br;
    field("images").checked = preset.images;
    field("max_height").value = preset.max_height || "";
    field("body_margins").checked = preset.body_margins;
  });
  form.addEventListener("input", (event) => { if (event.target.name !== "profile" && event.target.name !== "auto") field("profile").value = "personnalise"; });
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    await withBusy(form.querySelector("[type=submit]"), "Enregistrement…", async () => {
      try {
        await apiPost("/api/epub/settings", { auto: field("auto").checked, options: {
          spaces: field("spaces").value, trailing_br: field("trailing_br").checked, images: field("images").checked,
          max_height: field("max_height").value || null, body_margins: field("body_margins").checked } });
        toast("Réglages d’optimisation enregistrés.");
      } catch (error) { toast(error.message || String(error), "error"); }
    });
  });
}

const OUTCOME = {
  deja_optimise: "Cet EPUB est déjà optimisé : rien à corriger.",
  rien_a_faire: "Rien à corriger dans cet EPUB avec ces réglages.",
};

/** Preview of what optimising `copy` would change, then copy or replace (original kept). */
export async function openOptimizeDialog(copy, { onDone } = {}) {
  const ref = { source_id: copy.source_id, relative_path: copy.relative_path };
  const dialog = document.createElement("dialog");
  dialog.className = "dialog optim-dialog";
  dialog.setAttribute("aria-labelledby", "optim-title");
  dialog.innerHTML = `<h2 id="optim-title">Optimiser cet EPUB pour KOReader</h2><div data-body><p>Analyse en cours…</p></div>
    <div class="dialog-actions"><button class="button" type="button" data-close>Fermer</button></div>`;
  dialog.addEventListener("close", () => dialog.remove());
  dialog.querySelector("[data-close]").addEventListener("click", () => dialog.close());
  document.body.append(dialog);
  dialog.showModal();
  const body = dialog.querySelector("[data-body]");
  let preview;
  try { preview = await apiPost("/api/epub/preview", ref); } catch (error) { body.innerHTML = `<p>${escapeHtml(error.message)}</p>`; return; }
  if (preview.outcome !== "optimisable") {
    body.innerHTML = `<p>${escapeHtml(OUTCOME[preview.outcome] || preview.reason || "Non optimisable.")}</p>`;
    return;
  }
  const saved = preview.size_before - preview.size_after;
  body.innerHTML = `<p><strong>${formatSize(preview.size_before)}</strong> → <strong>${formatSize(preview.size_after)}</strong>${saved > 0 ? ` (${formatSize(saved)} de moins)` : ""} · ${preview.modified.length} fichier${preview.modified.length > 1 ? "s" : ""} modifié${preview.modified.length > 1 ? "s" : ""}</p>
    <ul class="optim-changes">${preview.changes.map((c) => `<li>${escapeHtml(c)}</li>`).join("")}</ul>
    <details class="optim-checks"><summary>Contrôles passés (${preview.checks.length})</summary><ul>${preview.checks.map((c) => `<li>${escapeHtml(c)}</li>`).join("")}</ul></details>
    ${preview.sample ? `<p>Aperçu : ${escapeHtml(preview.sample.document)}</p><div class="optim-compare"><figure><iframe sandbox="" title="Avant"></iframe><figcaption>Avant</figcaption></figure><figure><iframe sandbox="" title="Après"></iframe><figcaption>Après</figcaption></figure></div>` : ""}
    <p>L’original n’est pas modifié sans sauvegarde restaurable.</p>`;
  if (preview.sample) {
    const [before, after] = body.querySelectorAll("iframe");
    before.srcdoc = preview.sample.before;
    after.srcdoc = preview.sample.after;
  }
  const actions = dialog.querySelector(".dialog-actions");
  actions.insertAdjacentHTML("afterbegin", `<button class="button" type="button" data-mode="copy">Enregistrer une copie</button><button class="button button-primary" type="button" data-mode="replace">Remplacer l’original (sauvegardé)</button>`);
  actions.querySelectorAll("[data-mode]").forEach((button) => button.addEventListener("click", async () => {
    const mode = button.dataset.mode;
    if (mode === "replace" && !await confirmAction({ title: "Remplacer l’original ?", message: "L’original est copié dans les sauvegardes de Libris avant d’être remplacé. Tu pourras le restaurer dans Paramètres > Optimisation des EPUB.", confirmLabel: "Remplacer" })) return;
    try {
      const { job_id: jobId } = await apiPost("/api/epub/optimize", { files: [ref], mode });
      dialog.close();
      trackJob(jobId, onDone);
    } catch (error) { toast(error.message || String(error), "error"); }
  }));
}

/** Originals saved before a replacement, with a restore button. */
export async function mountEpubBackups(container) {
  if (!container) return;
  const draw = async () => {
    let backups;
    try { ({ backups } = await apiGet("/api/epub/backups")); } catch (error) { container.innerHTML = `<div><small>${escapeHtml(error.message)}</small></div>`; return; }
    container.innerHTML = backups.length ? backups.map((b) => `<div><span><strong>${escapeHtml(String(b.relative_path).split("/").at(-1))}</strong><small>${escapeHtml(new Date(b.created * 1000).toLocaleString("fr-FR"))}${b.restored_at ? " · restauré" : ""}</small></span><button class="button button-subtle" type="button" data-restore-epub="${escapeHtml(b.id)}">Restaurer l’original</button></div>`).join("")
      : `<div><small>Aucun original sauvegardé pour l’instant.</small></div>`;
  };
  container.addEventListener("click", async (event) => {
    const button = event.target.closest("[data-restore-epub]");
    if (!button) return;
    const id = button.dataset.restoreEpub;
    if (!await confirmAction({ title: "Restaurer l’original ?", message: "La version optimisée est remplacée par l’EPUB d’origine.", confirmLabel: "Restaurer" })) return;
    try {
      try { await apiPost("/api/epub/restore", { id }); } catch (error) {
        if (!String(error.message).includes("modifié")) throw error;
        if (!await confirmAction({ title: "Le fichier a changé", message: `${error.message} La version actuelle sera gardée à côté de la sauvegarde.`, confirmLabel: "Écraser", danger: true })) return;
        await apiPost("/api/epub/restore", { id, force: true });
      }
      toast("Original restauré.");
      await draw();
    } catch (error) { toast(error.message || String(error), "error"); }
  });
  await draw();
}
