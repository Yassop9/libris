/** "Doublons" panel: display mode, identical files, merge suggestions with confirmation. Logical only. */
import { apiGet, apiPost, escapeHtml, formatSize, progressLabel } from "./api.js";
import { refreshLibrary } from "./library-import.js";
import { toast } from "./ui-kit.js";

const ref = (entry) => ({ source_id: entry.source_id, relative_path: entry.relative_path });
const line = (entry) => `${escapeHtml(entry.source_name || "")} · ${escapeHtml(entry.relative_path)}`;
const plural = (n, word) => `${n} ${word}${n > 1 ? "s" : ""}`;
const cardInfo = (card) => `${escapeHtml(card.places.join(", "))} · ${plural(card.file_count, "fichier")}`;

const MODES = [
  ["tous", "Tous", "Chaque entrée reste séparée, les doublons sont signalés."],
  ["masquer", "Masquer", "Les doublons sont repliés sous l’entrée principale."],
  ["regroupes", "Regrouper", "Les doublons sont rassemblés sous l’entrée principale."],
];
const REASONS = {
  same_isbn: ["Même ISBN", "Fichiers différents, même identifiant."],
  editions: ["Autres éditions", "Même titre, même auteur et même tome, fichiers différents."],
  close_names: ["Noms proches", "Même titre seulement : sans doute pas le même livre, rien n’est fusionné sans ton accord."],
};
const CONFIRM_TEXT = {
  different_files: "Ces entrées ne partagent aucun fichier : il peut s’agir d’éditions différentes.",
  different_progress: "Les progressions de lecture diffèrent. La fiche fusionnée en montre une seule ; chaque fichier garde la sienne.",
};

/** Resolves true when the user accepts the fusion after seeing every member's progress. */
function confirmFusion(answer) {
  return new Promise((resolve) => {
    const dialog = document.createElement("dialog");
    dialog.className = "dialog";
    dialog.setAttribute("aria-labelledby", "fusion-title");
    const members = answer.members.map((member) => `<li><strong>${escapeHtml(member.title)}</strong> · ${escapeHtml(progressLabel(member.progress))}<ul>${member.copies.map((copy) => `<li><span class="journal-path">${escapeHtml(copy.source_name)} · ${escapeHtml(copy.relative_path)}</span><small>${escapeHtml(progressLabel(copy.progress))}</small></li>`).join("")}</ul></li>`).join("");
    dialog.innerHTML = `<form method="dialog"><h2 id="fusion-title">Fusionner ces entrées ?</h2>
      ${answer.confirm.map((key) => `<p>${escapeHtml(CONFIRM_TEXT[key] || key)}</p>`).join("")}
      <ul class="duplicates-group">${members}</ul>
      <p class="note-empty">Aucun fichier n’est déplacé ; tu pourras annuler la fusion.</p>
      <div class="dialog-actions"><button class="button" value="cancel">Annuler</button><button class="button button-primary" value="confirm">Fusionner</button></div></form>`;
    dialog.addEventListener("click", (event) => { if (event.target === dialog) dialog.close("cancel"); });
    dialog.addEventListener("close", () => { resolve(dialog.returnValue === "confirm"); dialog.remove(); });
    document.body.append(dialog);
    dialog.showModal();
    dialog.querySelector('[value="cancel"]').focus();
  });
}

/** Merges `members` under `principal`; asks for what the server says is missing, then retries. */
export async function mergeEntries(members, principal) {
  const flags = {};
  for (let attempt = 0; attempt < 3; attempt += 1) {
    const answer = await apiPost("/api/library/merge", { members, principal, ...flags });
    if (!answer.confirm) return true;
    if (!(await confirmFusion(answer))) return false;
    if (answer.confirm.includes("different_files")) flags.confirm_different = true;
    if (answer.confirm.includes("different_progress")) flags.confirm_progress = true;
  }
  return false;
}

export function mountLibraryDuplicates(page) {
  const button = page.querySelector("[data-library-duplicates]");
  if (!button) return;

  button.addEventListener("click", async () => {
    const dialog = document.createElement("dialog");
    dialog.className = "dialog duplicates-dialog";
    dialog.setAttribute("aria-labelledby", "duplicates-title");
    dialog.innerHTML = `<h2 id="duplicates-title">Doublons</h2><p class="note-empty">Rien n’est supprimé : masquer ou fusionner ne change que l’affichage, et chaque action s’annule.</p><div data-duplicates-body>Analyse en cours…</div><div class="dialog-actions"><button class="button" type="button" data-duplicates-close>Fermer</button></div>`;
    const body = dialog.querySelector("[data-duplicates-body]");
    let changed = false;
    dialog.querySelector("[data-duplicates-close]").addEventListener("click", () => dialog.close());
    dialog.addEventListener("close", () => { dialog.remove(); if (changed) refreshLibrary(); });
    document.body.append(dialog);
    dialog.showModal();

    let actions = [];
    let suggestions = [];
    const act = (label, payload) => {
      actions.push(payload);
      return `<button class="button" type="button" data-duplicates-action="${actions.length - 1}">${label}</button>`;
    };

    const render = (report) => {
      actions = [];
      suggestions = report.suggestions;
      const copyRow = (entry) => `<li><span class="journal-path">${line(entry)}</span><small>${escapeHtml(entry.format)} · ${formatSize(entry.size_bytes)}</small>${act("Masquer", { action: "hide", ...ref(entry) })}</li>`;
      const section = (title, content, note = "") => content ? `<section><h3>${title}</h3>${note ? `<p class="note-empty">${note}</p>` : ""}${content}</section>` : "";

      const modes = `<fieldset class="duplicates-modes"><legend class="visually-hidden">Affichage des doublons</legend>${MODES.map(([value, label, hint]) => `<label title="${escapeHtml(hint)}"><input type="radio" name="duplicates-mode" value="${value}" ${report.mode === value ? "checked" : ""}> <span>${label}</span><small>${escapeHtml(hint)}</small></label>`).join("")}</fieldset>`;

      const groups = report.groups.map((group) => `<div class="duplicates-group"><strong>${plural(group.cards.length, "entrée")} avec des fichiers identiques${group.hidden ? ` · ${group.hidden} repliée${group.hidden > 1 ? "s" : ""}` : ""}</strong><ul>${group.cards.map((card) => `<li><span class="journal-path">${escapeHtml(card.title)}</span><small>${cardInfo(card)}</small>${card.id === group.principal ? `<span class="badge badge-success">Principale</span>` : act("Mettre en avant", { action: "set_principal", group: group.group, principal: card.id })}</li>`).join("")}</ul></div>`).join("");
      const identical = report.identical.map((group) => `<ul class="duplicates-group">${group.map(copyRow).join("")}</ul>`).join("");
      const volumes = report.same_volume.map((group) => `<div class="duplicates-group"><strong>${escapeHtml(group.title)}${group.volume != null ? ` · tome ${group.volume}` : ""}</strong><ul>${group.copies.map(copyRow).join("")}</ul></div>`).join("");

      const bySuggestion = Object.keys(REASONS).map((reason) => {
        const rows = report.suggestions.map((suggestion, index) => [suggestion, index]).filter(([suggestion]) => suggestion.reason === reason)
          .map(([suggestion, index]) => `<div class="duplicates-group" data-suggestion="${index}"><ul>${suggestion.items.map((card, position) => `<li><label class="journal-path"><input type="radio" name="principal-${index}" value="${escapeHtml(card.id)}" ${position === 0 ? "checked" : ""}> ${escapeHtml(card.title)}</label><small>${cardInfo(card)}</small></li>`).join("")}</ul><button class="button" type="button" data-duplicates-merge="${index}">Fusionner…</button></div>`).join("");
        return section(REASONS[reason][0], rows, REASONS[reason][1]);
      }).join("");

      const hidden = report.hidden.map((copy) => `<li><span class="journal-path">${line(copy)}</span>${act("Annuler", { action: "unhide", ...ref(copy) })}</li>`).join("");
      const merged = report.merged.map((merge) => `<li><span class="journal-path">${escapeHtml(merge.title)} + ${escapeHtml(merge.other_title)}</span>${act("Annuler la fusion", merge.fusion_id ? { action: "unfuse", id: merge.fusion_id } : { action: "unmerge", a: merge.a, b: merge.b })}</li>`).join("");
      const found = groups || identical || volumes || bySuggestion || hidden || merged;
      body.innerHTML = [
        section("Affichage", modes),
        section("Entrées avec des fichiers identiques", groups),
        section("Fichiers identiques", identical),
        section("Même tome en plusieurs fichiers", volumes),
        bySuggestion,
        section("Copies masquées", hidden && `<ul class="duplicates-group">${hidden}</ul>`),
        section("Œuvres fusionnées", merged && `<ul class="duplicates-group">${merged}</ul>`),
      ].join("") + (found ? "" : `<div class="empty-state"><strong>Aucun doublon</strong><p>Ta bibliothèque est propre.</p></div>`);
    };

    const load = async () => {
      try { render(await apiGet("/api/library/duplicates")); } catch (error) { body.textContent = error.message; }
    };
    const run = async (task, trigger) => {
      if (trigger) trigger.disabled = true;
      try { if (await task() !== false) { changed = true; await load(); } else if (trigger) trigger.disabled = false; }
      catch (error) { toast(error.message, "error"); if (trigger) trigger.disabled = false; }
    };
    body.addEventListener("click", (event) => {
      const target = event.target.closest("[data-duplicates-action]");
      if (target) return run(() => apiPost("/api/library/overrides", actions[Number(target.dataset.duplicatesAction)]), target);
      const merge = event.target.closest("[data-duplicates-merge]");
      if (!merge) return;
      const suggestion = suggestions[Number(merge.dataset.duplicatesMerge)];
      const principal = body.querySelector(`input[name="principal-${merge.dataset.duplicatesMerge}"]:checked`)?.value || suggestion.items[0].id;
      run(() => mergeEntries(suggestion.items.map((card) => card.id), principal), merge);
    });
    body.addEventListener("change", (event) => {
      if (event.target.name === "duplicates-mode") run(() => apiPost("/api/library/overrides", { action: "set_mode", mode: event.target.value }));
    });
    await load();
  });
}
