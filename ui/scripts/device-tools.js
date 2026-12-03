/** Ma Vivlio: recent transfers, synchronisation, progress (.sdr) tidying and set-aside items. */
import { apiGet, apiPost, escapeHtml, formatSize } from "./api.js";
import { confirmAction, toast, withBusy } from "./ui-kit.js";
import { mountRecentJobs, trackJob } from "./jobs.js";

const MODES = { doc: "À côté du livre (doc)", dir: "Dossier central de KOReader (dir)", hash: "Selon l’empreinte du livre (hash)" };
const ISSUE = { misplaced: "Mal placé", orphan: "Sans livre", conflict: "Conflit" };
const fail = (error) => toast(error.message || String(error), "error");
const empty = (text) => `<div class="empty-state"><p>${escapeHtml(text)}</p></div>`;

async function mountSync(box) {
  const draw = async () => {
    const [missing, free] = await Promise.all([apiGet("/api/device/missing"), apiGet("/api/device/free-space")]);
    if (!missing.connected) { box.innerHTML = empty("Branche la Vivlio pour comparer."); return; }
    const size = (rows) => formatSize(rows.reduce((sum, row) => sum + row.size_bytes, 0));
    box.innerHTML = `<ul class="sync-list">
      <li><strong>${missing.to_reader.length}</strong> fichier${missing.to_reader.length > 1 ? "s" : ""} du Mac absent${missing.to_reader.length > 1 ? "s" : ""} de la liseuse (${size(missing.to_reader)})
        <button class="button" type="button" data-send-missing ${missing.to_reader.length ? "" : "disabled"}>Envoyer ce qui manque</button></li>
      <li><strong>${missing.to_mac.length}</strong> fichier${missing.to_mac.length > 1 ? "s" : ""} de la liseuse absent${missing.to_mac.length > 1 ? "s" : ""} du Mac (${size(missing.to_mac)})
        <button class="button" type="button" data-go-retrieve ${missing.to_mac.length ? "" : "disabled"}>Copier sur le Mac ce qui manque</button></li>
      <li><strong>${free.files.length}</strong> fichier${free.files.length > 1 ? "s" : ""} (${formatSize(free.total_bytes)}) ont une copie vérifiée sur le Mac
        <button class="button" type="button" data-free-space ${free.files.length ? "" : "disabled"}>Libérer de la place</button></li></ul>`;
  };
  box.addEventListener("click", async (event) => {
    const button = event.target.closest("button");
    if (!button) return;
    try {
      if (button.matches("[data-go-retrieve]")) {
        document.querySelector("#device-retrieve-section")?.scrollIntoView({ behavior: "smooth" });
      } else if (button.matches("[data-send-missing]")) {
        if (!await confirmAction({ title: "Envoyer ce qui manque ?", message: "Tous les fichiers du Mac absents de la liseuse sont copiés (vérifiés, avec les réglages d’optimisation EPUB). Tu peux annuler en cours de route.", confirmLabel: "Envoyer" })) return;
        const { job_id: jobId } = await apiPost("/api/device/send-missing", {});
        trackJob(jobId, draw);
      } else if (button.matches("[data-free-space]")) {
        if (!await confirmAction({ title: "Libérer de la place ?", message: "Les fichiers de la liseuse dont une copie identique est vérifiée (SHA-256) sur le Mac sont retirés de la liseuse. La progression KOReader (.sdr) n’est jamais touchée.", confirmLabel: "Libérer", danger: true })) return;
        const { job_id: jobId } = await apiPost("/api/device/free-space", {});
        trackJob(jobId, draw);
      }
    } catch (error) { fail(error); }
  });
  await draw().catch((error) => { box.innerHTML = empty(error.message); });
}

async function mountSdr(box) {
  box.innerHTML = `<div class="optim-form"><label>Où KOReader range la progression<select name="target">${Object.entries(MODES).map(([k, v]) => `<option value="${k}">${v}</option>`).join("")}</select></label>
    <div><button class="button" type="button" data-scan>Analyser</button></div><div data-plan class="sdr-list"></div></div>`;
  const select = box.querySelector("[name=target]");
  const planBox = box.querySelector("[data-plan]");
  let plan;
  const scan = async () => {
    planBox.innerHTML = empty("Analyse…");
    try { plan = await apiGet(`/api/device/sidecars?target=${select.value}`); } catch (error) { planBox.innerHTML = empty(error.message); return; }
    const changeMode = plan.current_mode !== plan.target_mode;
    const rows = plan.entries.map((entry, i) => {
      const can = entry.issue !== "conflict";
      const action = entry.issue === "orphan" ? "aside" : "move";
      return `<label><input type="checkbox" data-entry="${i}" data-action="${action}" ${entry.issue === "misplaced" ? "checked" : ""} ${can ? "" : "disabled"}>
        <span><strong>${escapeHtml(entry.book || entry.path)}</strong><small>${ISSUE[entry.issue]} · ${entry.files} fichier${entry.files > 1 ? "s" : ""}${entry.percent != null ? ` · ${Math.round(entry.percent * 100)} %` : ""}${entry.issue === "orphan" ? " · à mettre de côté (restaurable)" : entry.issue === "conflict" ? " · une progression existe déjà à destination" : ""}</small></span></label>`;
    }).join("");
    planBox.innerHTML = `<p>${plan.well_placed} bien placé${plan.well_placed > 1 ? "s" : ""} · ${plan.entries.length} à examiner. Réglage actuel de KOReader : <strong>${MODES[plan.current_mode]}</strong>.</p>${rows}
      ${plan.entries.length || changeMode ? `<label class="inline"><input type="checkbox" data-set-mode ${changeMode ? "checked" : ""}> Régler aussi KOReader sur « ${MODES[plan.target_mode]} »</label>
      <div><button class="button button-primary" type="button" data-apply>Appliquer</button></div>` : ""}`;
  };
  box.querySelector("[data-scan]").addEventListener("click", scan);
  select.addEventListener("change", () => { planBox.innerHTML = ""; });
  planBox.addEventListener("click", async (event) => {
    const apply = event.target.closest("[data-apply]");
    if (!apply) return;
    const ops = [...planBox.querySelectorAll("[data-entry]:checked")].map((box) => ({ path: plan.entries[Number(box.dataset.entry)].path, action: box.dataset.action }));
    const setMode = Boolean(planBox.querySelector("[data-set-mode]")?.checked);
    if (!ops.length && !setMode) return toast("Rien de coché.", "error");
    const aside = ops.filter((op) => op.action === "aside").length;
    if (!await confirmAction({ title: "Ranger la progression ?", message: `${ops.length - aside} dossier(s) déplacé(s)${aside ? `, ${aside} mis de côté dans Libris/mis-de-cote` : ""}${setMode ? `, KOReader réglé sur « ${MODES[select.value]} » (ancien réglage sauvegardé)` : ""}. Aucun dossier de progression n’est supprimé. Ferme KOReader (liseuse en USB) pendant l’opération.`, confirmLabel: "Appliquer" })) return;
    await withBusy(apply, "Rangement…", async () => {
      try {
        const result = await apiPost("/api/device/sidecars/apply", { target: select.value, ops, set_mode: setMode });
        const failed = result.results.filter((r) => !r.ok).length + (result.mode_error ? 1 : 0);
        toast(`${result.results.length - failed} fait${failed ? `, ${failed} refusé(s) : ${[...result.results.filter((r) => !r.ok).map((r) => r.message), result.mode_error].filter(Boolean)[0]}` : ""}.`, failed ? "error" : "success");
        await scan();
      } catch (error) { fail(error); }
    });
  });
}

async function mountAside(box) {
  const draw = async () => {
    let groups;
    try { ({ groups } = await apiGet("/api/device/aside")); } catch (error) { box.innerHTML = empty(error.message); return; }
    box.innerHTML = groups.length ? groups.map((g) => `<div class="plugin-row"><span><strong>${escapeHtml(g.id)}</strong><small>${g.files} fichier${g.files > 1 ? "s" : ""} · ${formatSize(g.size_bytes)} · ${escapeHtml(g.sample.slice(0, 3).join(", "))}${g.files > 3 ? "…" : ""}</small></span><div class="plugin-actions"><button class="button" type="button" data-restore-aside="${escapeHtml(g.id)}">Remettre en place</button></div></div>`).join("")
      : empty("Rien n’est mis de côté sur la liseuse.");
  };
  box.addEventListener("click", async (event) => {
    const button = event.target.closest("[data-restore-aside]");
    if (!button) return;
    if (!await confirmAction({ title: "Remettre en place ?", message: "Les fichiers reviennent à leur emplacement d’origine. Un fichier déjà présent à cet endroit est lui-même mis de côté, jamais écrasé.", confirmLabel: "Remettre en place" })) return;
    try {
      const { restored } = await withBusy(button, "Restauration…", () => apiPost("/api/device/aside/restore", { id: button.dataset.restoreAside }));
      toast(`${restored.length} fichier${restored.length > 1 ? "s" : ""} remis en place.`);
      await draw();
    } catch (error) { fail(error); }
  });
  await draw();
}

export function mountDeviceTools() {
  mountRecentJobs(document.querySelector("#device-jobs"));
  const sync = document.querySelector("#device-sync");
  const sdr = document.querySelector("#device-sdr");
  const aside = document.querySelector("#device-aside");
  return Promise.all([sync && mountSync(sync), sdr && mountSdr(sdr), aside && mountAside(aside)]);
}
