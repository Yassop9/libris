/** Send to / remove from the reader actions for a series and its volumes. */
import { apiGet, apiPost, escapeHtml, loadCatalog } from "./api.js";
import { trackJob } from "./jobs.js";
import { confirmAction, toast, withBusy } from "./ui-kit.js";

export const onReader = (volume) => volume.copies.filter((copy) => copy.source_kind === "vivlio");
export const macCopy = (volume) => volume.copies.find((copy) => copy.source_kind !== "vivlio");
const extension = (copy) => String(copy.relative_path).split(".").at(-1).toLowerCase();
const sameFormat = (volume) => extension(onReader(volume)[0]) === extension(macCopy(volume));
const isEpub = (copy) => /\.epub$/i.test(copy.relative_path);
const toRef = (copy) => ({ source_id: copy.source_id, relative_path: copy.relative_path });

// Same refresh as the [data-refresh-page] buttons: reload the catalog and redraw the page.
const refresh = () => {
  const button = document.querySelector("[data-refresh-page]");
  if (button) button.click();
  else window.dispatchEvent(new HashChangeEvent("hashchange"));
};

/** Starts the send as a background job and follows it in the live panel (cancellable). */
export async function send(item, volumes, { policy = "ignore", optimize } = {}) {
  const sent = volumes.map(macCopy).filter(Boolean);
  const copies = sent.map(toRef);
  // `optimize` left out: the "optimiser à l'envoi" setting decides.
  const body = { item_id: item.id, copies, policy };
  if (optimize !== undefined) body.optimize_epub = optimize;
  const { job_id: jobId } = await apiPost("/api/device/send", body);
  trackJob(jobId, (job) => showSent(item, sent, job));
}

const baseName = (path) => String(path).split(/[\\/]/).at(-1);

/** Adds to `item` a reader copy for each file `job` put (or found) on `reader`, the vivlio source. */
export function addSentCopies(item, sent, job, reader) {
  for (const file of job.files) {
    const copy = sent.find((candidate) => baseName(candidate.relative_path) === file.name);
    if (!copy || !file.destination || !["done", "skipped"].includes(file.state)) continue;
    const relativePath = file.destination.replace(/^Livres\//, "");
    if (item.copies.some((other) => other.source_kind === "vivlio" && other.relative_path === relativePath)) continue;
    item.copies.push({ ...copy, source_id: reader.source_id, source_name: reader.name, source_kind: "vivlio",
      relative_path: relativePath, progress: undefined, original_content_id: undefined });
  }
}

/** Marks what a finished send put on the reader at once (re-reading the reader takes a while);
 *  the rebuilt catalog then replaces this guess when it is ready. */
async function showSent(item, sent, job) {
  const reader = (await loadCatalog().catch(() => null))?.sources?.find((source) => source.source_kind === "vivlio");
  if (reader) addSentCopies(item, sent, job, reader);
  window.dispatchEvent(new HashChangeEvent("hashchange"));
  loadCatalog({ force: true }).then(() => document.dispatchEvent(new Event("libris:catalog-updated"))).catch(() => {});
}

/** Replaces the reader copy of `volume` by its Mac file (progress kept, old file set aside). */
export async function replaceOnReader(item, volume) {
  const reader = onReader(volume)[0];
  const mac = macCopy(volume);
  if (!reader || !mac) return false;
  const ok = await confirmAction({
    title: `Remplacer ${volume.label} sur la liseuse ?`,
    message: "Le fichier du Mac prend la place de celui de la liseuse. La progression KOReader (page, annotations) est conservée et sauvegardée ; l’ancien fichier est mis de côté dans Libris/mis-de-cote, restaurable depuis Ma Vivlio. Ferme KOReader pendant l’opération.",
    confirmLabel: "Remplacer",
  });
  if (!ok) return false;
  try {
    const { job_id: jobId } = await apiPost("/api/device/replace", { item_id: item.id, reader_path: reader.relative_path, source: toRef(mac) });
    trackJob(jobId, refresh);
    return true;
  } catch (error) {
    toast(error.message || String(error), "error");
    return false;
  }
}

export function mountSeriesTransfer(container, item, volumes) {
  if (!container) return;
  const missing = volumes.filter((volume) => !onReader(volume).length && macCopy(volume));
  container.innerHTML = `<button class="button button-primary" type="button" data-send-missing>Envoyer sur la Vivlio</button>
    <button class="button" type="button" data-choose-volumes>Choisir les tomes…</button>`;
  const primary = container.querySelector("[data-send-missing]");
  const choose = container.querySelector("[data-choose-volumes]");

  let connected = false;
  const sync = () => {
    const offline = "Branche la Vivlio pour envoyer des livres.";
    primary.disabled = !connected || !missing.length;
    primary.title = !connected ? offline : !missing.length ? "Tout est déjà sur la liseuse." : "";
    primary.textContent = connected && !missing.length ? "Déjà sur la Vivlio" : "Envoyer sur la Vivlio";
    choose.disabled = !connected;
    choose.title = connected ? "" : offline;
  };
  sync();
  apiGet("/api/device").then((device) => { connected = Boolean(device.connected); sync(); }).catch(() => {});

  primary.addEventListener("click", () => withBusy(primary, "Envoi…", async () => {
    try { await send(item, missing); } catch (error) { toast(error.message || String(error), "error"); }
  }));
  choose.addEventListener("click", () => openDialog(item, volumes));
}

function openDialog(item, volumes) {
  const hasEpub = volumes.some((volume) => volume.copies.some(isEpub));
  const anyOnReader = volumes.some((volume) => onReader(volume).length > 0);
  const dialog = document.createElement("dialog");
  dialog.className = "dialog transfer-dialog";
  dialog.setAttribute("aria-labelledby", "transfer-title");
  const rows = volumes.map((volume, index) => {
    const reader = onReader(volume).length > 0;
    const mac = Boolean(macCopy(volume));
    const state = [reader && "sur la liseuse", mac && "sur le Mac"].filter(Boolean).join(" · ");
    return `<li class="transfer-row"><label><input type="checkbox" value="${index}" ${mac && !reader ? "checked" : ""}>
      <span>${escapeHtml(volume.label)}</span></label><small>${escapeHtml(state)}</small>
      ${reader && mac && sameFormat(volume) ? `<button class="text-link" type="button" data-replace="${index}">Remplacer sur la liseuse</button>` : ""}
      ${reader ? `<button class="text-link" type="button" data-remove="${index}">Retirer de la liseuse</button>` : ""}</li>`;
  }).join("");
  dialog.innerHTML = `<form method="dialog"><h2 id="transfer-title">Envoyer sur la Vivlio</h2>
    <ul class="transfer-list">${rows}</ul>
    <label class="transfer-field">Si un fichier différent existe déjà
      <select name="policy"><option value="ignore">Ignorer</option><option value="keep_both">Garder les deux</option><option value="replace">Remplacer (l’ancien est mis de côté)</option></select></label>
    ${hasEpub ? `<label class="transfer-field transfer-check"><input type="checkbox" name="optimize"> Optimiser les EPUB pour KOReader (<a class="text-link" href="#settings" data-page="settings">réglages</a>)</label>` : ""}
    <div class="dialog-actions"><button class="button" value="cancel">Fermer</button>
      ${hasEpub ? `<button class="button" type="button" data-prepare title="Prépare des copies optimisées (l’original ne change pas) : l’envoi suivant les utilise tout de suite.">Optimiser les EPUB cochés</button>` : ""}
      ${anyOnReader ? `<button class="button button-danger" type="button" data-remove-checked>Retirer les cochés de la liseuse</button>` : ""}
      <button class="button button-primary" type="button" data-submit>Envoyer</button></div></form>`;
  dialog.addEventListener("click", (event) => { if (event.target === dialog) dialog.close(); });
  dialog.addEventListener("close", () => dialog.remove());
  const checked = () => [...dialog.querySelectorAll("input[type=checkbox][value]:checked")].map((box) => volumes[Number(box.value)]);

  dialog.querySelector("[data-submit]").addEventListener("click", (event) => {
    const picked = checked().filter(macCopy);
    if (!picked.length) return toast("Coche au moins un tome présent sur le Mac.", "error");
    withBusy(event.currentTarget, "Envoi…", async () => {
      try {
        await send(item, picked, {
          policy: dialog.querySelector("[name=policy]").value,
          optimize: Boolean(dialog.querySelector("[name=optimize]")?.checked),
        });
        dialog.close();
      } catch (error) { toast(error.message || String(error), "error"); }
    });
  });

  dialog.querySelector("[data-prepare]")?.addEventListener("click", async () => {
    const files = [...dialog.querySelectorAll("input[type=checkbox][value]:checked")]
      .map((box) => macCopy(volumes[Number(box.value)])).filter((copy) => copy && isEpub(copy)).map(toRef);
    if (!files.length) return toast("Coche au moins un tome EPUB sur le Mac.", "error");
    try {
      const { job_id: jobId } = await apiPost("/api/epub/optimize", { files, mode: "cache" });
      trackJob(jobId);
    } catch (error) { toast(error.message || String(error), "error"); }
  });
  const optimizeBox = dialog.querySelector("[name=optimize]");
  if (optimizeBox) apiGet("/api/epub/settings").then((s) => { optimizeBox.checked = Boolean(s.auto); }).catch(() => {});
  dialog.querySelectorAll("[data-replace]").forEach((button) => button.addEventListener("click", async () => {
    if (await replaceOnReader(item, volumes[Number(button.dataset.replace)])) dialog.close();
  }));
  dialog.querySelector("[data-remove-checked]")?.addEventListener("click", async () => {
    const picked = checked().filter((volume) => onReader(volume).length > 0);
    if (!picked.length) return toast("Coche au moins un tome présent sur la liseuse.", "error");
    if (await removeFromReader(item, picked)) dialog.close();
  });
  dialog.querySelectorAll("[data-remove]").forEach((button) => button.addEventListener("click", async () => {
    if (await removeFromReader(item, volumes[Number(button.dataset.remove)])) dialog.close();
  }));

  document.body.append(dialog);
  dialog.showModal();
}

/** Confirms once, then removes every reader copy of `volumes` (one volume or a list); resolves to true when done. */
export async function removeFromReader(item, volumes) {
  const list = [].concat(volumes);
  const ok = await confirmAction({
    title: list.length > 1 ? `Retirer ${list.length} tomes de la liseuse ?` : `Retirer ${list[0].label} de la liseuse ?`,
    message: "Le fichier n’est supprimé que s’il existe une copie identique sur le Mac. La progression de lecture (.sdr) n’est jamais touchée.",
    confirmLabel: "Retirer", danger: true,
  });
  if (!ok) return false;
  try {
    let deleted = 0, aside = 0, unconfirmed = [];
    for (const copy of list.flatMap(onReader)) {
      const { outcome } = await apiPost("/api/device/remove", { item_id: item.id, relative_path: copy.relative_path });
      if (outcome === "Deleted") deleted += 1;
      else if (outcome === "NeedsConfirmation") unconfirmed.push(copy);
      else aside += 1;
    }
    if (unconfirmed.length && await confirmAction({
      title: "Aucune copie sur le Mac",
      message: `${unconfirmed.length > 1 ? "Ces fichiers n’existent" : "Ce fichier n’existe"} que sur la liseuse. Il sera mis de côté dans Libris/mis-de-cote (restaurable depuis Ma Vivlio), pas supprimé.`,
      confirmLabel: "Mettre de côté", danger: true,
    })) {
      for (const copy of unconfirmed) {
        await apiPost("/api/device/remove", { item_id: item.id, relative_path: copy.relative_path, only_copy_ok: true });
        aside += 1;
      }
    }
    toast([deleted && `${deleted} supprimé`, aside && `${aside} mis de côté`, !deleted && !aside && "Rien retiré"].filter(Boolean).join(" · "));
    refresh();
    return true;
  } catch (error) {
    toast(error.message || String(error), "error");
    return false;
  }
}
