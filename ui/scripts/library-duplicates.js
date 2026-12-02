/** "Doublons" panel: byte-identical files, same volume in several files, works to merge. Logical only. */
import { apiGet, apiPost, escapeHtml, formatSize } from "./api.js";
import { refreshLibrary } from "./library-import.js";
import { toast } from "./ui-kit.js";

const ref = (entry) => ({ source_id: entry.source_id, relative_path: entry.relative_path });
const line = (entry) => `${escapeHtml(entry.source_name || "")} · ${escapeHtml(entry.relative_path)}`;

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
    const act = (label, payload) => {
      actions.push(payload);
      return `<button class="button" type="button" data-duplicates-action="${actions.length - 1}">${label}</button>`;
    };

    const render = (report) => {
      actions = [];
      const copyRow = (entry) => `<li><span class="journal-path">${line(entry)}</span><small>${escapeHtml(entry.format)} · ${formatSize(entry.size_bytes)}</small>${act("Masquer", { action: "hide", ...ref(entry) })}</li>`;
      const section = (title, content) => content ? `<section><h3>${title}</h3>${content}</section>` : "";
      const identical = report.identical.map((group) => `<ul class="duplicates-group">${group.map(copyRow).join("")}</ul>`).join("");
      const volumes = report.same_volume.map((group) => `<div class="duplicates-group"><strong>${escapeHtml(group.title)}${group.volume != null ? ` · tome ${group.volume}` : ""}</strong><ul>${group.copies.map(copyRow).join("")}</ul></div>`).join("");
      const merges = report.merge_candidates.map((candidate) => {
        const [first, ...others] = candidate.items;
        const buttons = others.map((other) => act(`Fusionner avec « ${escapeHtml(other.item_title)} »`, { action: "merge", a: ref(first), b: ref(other) })).join("");
        return `<div class="duplicates-group"><strong>${escapeHtml(candidate.title)}</strong><ul>${candidate.items.map((item) => `<li><span class="journal-path">${line(item)}</span><small>${escapeHtml(item.format)}</small></li>`).join("")}</ul>${buttons}</div>`;
      }).join("");
      const hidden = report.hidden.map((copy) => `<li><span class="journal-path">${line(copy)}</span>${act("Annuler", { action: "unhide", ...ref(copy) })}</li>`).join("");
      const merged = report.merged.map((merge) => `<li><span class="journal-path">${escapeHtml(merge.title)} + ${escapeHtml(merge.other_title)}</span>${act("Annuler", { action: "unmerge", a: merge.a, b: merge.b })}</li>`).join("");
      body.innerHTML = [
        section("Fichiers identiques", identical),
        section("Même tome en plusieurs fichiers", volumes),
        section("Œuvres à fusionner", merges),
        section("Copies masquées", hidden && `<ul class="duplicates-group">${hidden}</ul>`),
        section("Œuvres fusionnées", merged && `<ul class="duplicates-group">${merged}</ul>`),
      ].join("") || `<div class="empty-state"><strong>Aucun doublon</strong><p>Ta bibliothèque est propre.</p></div>`;
    };

    const load = async () => {
      try { render(await apiGet("/api/library/duplicates")); } catch (error) { body.textContent = error.message; }
    };
    body.addEventListener("click", async (event) => {
      const target = event.target.closest("[data-duplicates-action]");
      if (!target) return;
      target.disabled = true;
      try {
        await apiPost("/api/library/overrides", actions[Number(target.dataset.duplicatesAction)]);
        changed = true;
        await load();
      } catch (error) {
        toast(error.message, "error");
        target.disabled = false;
      }
    });
    await load();
  });
}
