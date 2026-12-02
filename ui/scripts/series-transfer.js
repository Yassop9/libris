/** Send to / remove from the reader actions for a series and its volumes. */
import { apiGet, apiPost, escapeHtml } from "./api.js";
import { confirmAction, toast, withBusy } from "./ui-kit.js";

export const onReader = (volume) => volume.copies.filter((copy) => copy.source_kind === "vivlio");
export const macCopy = (volume) => volume.copies.find((copy) => copy.source_kind !== "vivlio");
const isEpub = (copy) => /\.epub$/i.test(copy.relative_path);
const toRef = (copy) => ({ source_id: copy.source_id, relative_path: copy.relative_path });
const plural = (n, word) => `${n} ${word}${n > 1 ? "s" : ""}`;

// Same refresh as the [data-refresh-page] buttons: reload the catalog and redraw the page.
const refresh = () => {
  const button = document.querySelector("[data-refresh-page]");
  if (button) button.click();
  else window.dispatchEvent(new HashChangeEvent("hashchange"));
};

function summary(report) {
  if (report.error) return { text: report.error, tone: "error" };
  const count = (status) => report.files.filter((file) => file.status === status).length;
  const parts = [
    count("Copied") && plural(count("Copied"), "envoyé"),
    count("AlreadyPresent") && `${count("AlreadyPresent")} déjà présent`,
    count("Skipped") && `${count("Skipped")} ignoré`,
    count("Failed") && `${count("Failed")} en échec`,
  ];
  const optimized = report.files.filter((file) => file.optimization === "EPUB optimisé").length;
  if (optimized) parts.push(`dont ${plural(optimized, "EPUB optimisé")}`);
  return { text: parts.filter(Boolean).join(" · ") || "Rien à envoyer.", tone: count("Failed") ? "error" : "success" };
}

export async function send(item, volumes, { policy = "ignore", optimize = false } = {}) {
  const copies = volumes.map(macCopy).filter(Boolean).map(toRef);
  const report = await apiPost("/api/device/send", { item_id: item.id, copies, policy, optimize_epub: optimize });
  const { text, tone } = summary(report);
  toast(text, tone);
  refresh();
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
  const dialog = document.createElement("dialog");
  dialog.className = "dialog transfer-dialog";
  dialog.setAttribute("aria-labelledby", "transfer-title");
  const rows = volumes.map((volume, index) => {
    const reader = onReader(volume).length > 0;
    const mac = Boolean(macCopy(volume));
    const state = [reader && "sur la liseuse", mac && "sur le Mac"].filter(Boolean).join(" · ");
    return `<li class="transfer-row"><label><input type="checkbox" value="${index}" ${mac && !reader ? "checked" : ""} ${mac ? "" : "disabled"}>
      <span>${escapeHtml(volume.label)}</span></label><small>${escapeHtml(state)}</small>
      ${reader ? `<button class="text-link" type="button" data-remove="${index}">Retirer de la liseuse</button>` : ""}</li>`;
  }).join("");
  dialog.innerHTML = `<form method="dialog"><h2 id="transfer-title">Envoyer sur la Vivlio</h2>
    <ul class="transfer-list">${rows}</ul>
    <label class="transfer-field">Si un fichier différent existe déjà
      <select name="policy"><option value="ignore">Ignorer</option><option value="keep_both">Garder les deux</option><option value="replace">Remplacer (l’ancien est mis de côté)</option></select></label>
    ${hasEpub ? `<label class="transfer-field transfer-check"><input type="checkbox" name="optimize"> Optimiser les EPUB pour KOReader</label>` : ""}
    <div class="dialog-actions"><button class="button" value="cancel">Fermer</button>
      <button class="button button-primary" type="button" data-submit>Envoyer</button></div></form>`;
  dialog.addEventListener("click", (event) => { if (event.target === dialog) dialog.close(); });
  dialog.addEventListener("close", () => dialog.remove());

  dialog.querySelector("[data-submit]").addEventListener("click", (event) => {
    const picked = [...dialog.querySelectorAll("input[type=checkbox][value]:checked")].map((box) => volumes[Number(box.value)]);
    if (!picked.length) return toast("Choisis au moins un tome.", "error");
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

  dialog.querySelectorAll("[data-remove]").forEach((button) => button.addEventListener("click", async () => {
    if (await removeFromReader(item, volumes[Number(button.dataset.remove)])) dialog.close();
  }));

  document.body.append(dialog);
  dialog.showModal();
}

/** Confirms, then removes every reader copy of `volume`; resolves to true when done. */
export async function removeFromReader(item, volume) {
  const ok = await confirmAction({
    title: `Retirer ${volume.label} de la liseuse ?`,
    message: "Le fichier n’est supprimé que s’il existe une copie identique sur le Mac. Sinon, il est mis de côté dans Libris/mis-de-cote sur la liseuse.",
    confirmLabel: "Retirer", danger: true,
  });
  if (!ok) return false;
  try {
    let deleted = 0, aside = 0;
    for (const copy of onReader(volume)) {
      const { outcome } = await apiPost("/api/device/remove", { item_id: item.id, relative_path: copy.relative_path });
      if (outcome === "Deleted") deleted += 1; else aside += 1;
    }
    toast([deleted && `${deleted} supprimé`, aside && `${aside} mis de côté`].filter(Boolean).join(" · "));
    refresh();
    return true;
  } catch (error) {
    toast(error.message || String(error), "error");
    return false;
  }
}
