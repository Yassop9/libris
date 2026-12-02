import { apiDelete, apiGet, apiPost, escapeHtml } from "./api.js";
import { toast, withBusy } from "./ui-kit.js";

const q = (copy) => `source_id=${encodeURIComponent(copy.source_id)}&path=${encodeURIComponent(copy.relative_path)}`;
const coverableFormat = /\.(cbz|zip|epub)$/i;

/** Lets the user pick a cover among the first images of a volume's file, or upload one. */
export async function openCoverPicker({ workId, volume }) {
  const copy = volume?.copies?.find((c) => c.source_kind !== "vivlio" && coverableFormat.test(c.relative_path))
    || volume?.copies?.find((c) => c.source_kind !== "vivlio");
  if (!copy) return toast("Aucun exemplaire local pour choisir une couverture.", "error");
  let count = 0;
  try {
    count = (await apiGet(`/api/library/cover/candidates?${q(copy)}`)).count;
  } catch {
    // Not an archive (PDF…): upload and reset still work.
  }
  const dialog = document.createElement("dialog");
  dialog.className = "dialog cover-dialog";
  dialog.setAttribute("aria-labelledby", "cover-dialog-title");
  const thumbs = Array.from({ length: count }, (_, i) =>
    `<button type="button" class="cover-candidate" data-index="${i}" aria-label="Choisir l’image ${i + 1}"><img src="/api/library/cover/candidate?${q(copy)}&index=${i}" alt="" loading="lazy" /></button>`).join("");
  dialog.innerHTML = `<h2 id="cover-dialog-title">Choisir la couverture</h2>
    <p>${escapeHtml(volume.label || workId || "")}</p>
    <div class="cover-grid">${thumbs || "<p>Aucune image à proposer dans ce fichier.</p>"}</div>
    <input type="file" accept="image/png,image/jpeg,image/webp" hidden data-cover-file />
    <div class="dialog-actions">
      <button class="button" type="button" data-cover-reset>Rétablir</button>
      <button class="button" type="button" data-cover-upload>Importer une image…</button>
      <button class="button" type="button" data-cover-close>Fermer</button>
    </div>`;
  dialog.addEventListener("close", () => dialog.remove());
  dialog.addEventListener("click", (event) => { if (event.target === dialog) dialog.close(); });
  document.body.append(dialog);

  const done = (message) => {
    const stamp = Date.now();
    document.querySelectorAll(`img[src*="/api/library/cover?"]`).forEach((img) => {
      const url = new URL(img.getAttribute("src"), location.origin);
      url.searchParams.set("v", stamp);
      img.src = url.pathname + url.search;
    });
    toast(message);
    dialog.close();
    document.querySelector("[data-refresh-page]")?.click();
  };
  const fail = (error) => toast(error.message, "error");
  const file = dialog.querySelector("[data-cover-file]");
  dialog.querySelector("[data-cover-close]").addEventListener("click", () => dialog.close());
  dialog.querySelector("[data-cover-upload]").addEventListener("click", () => file.click());
  file.addEventListener("change", async () => {
    if (!file.files[0]) return;
    try {
      const response = await fetch(`/api/library/cover/upload?${q(copy)}`, { method: "POST", body: file.files[0] });
      const data = await response.json();
      if (!response.ok) throw new Error(data.error || "Import impossible.");
      done("Couverture importée.");
    } catch (error) { fail(error); }
  });
  dialog.querySelector("[data-cover-reset]").addEventListener("click", (event) =>
    withBusy(event.currentTarget, "…", () => apiDelete("/api/library/cover/choose", { source_id: copy.source_id, path: copy.relative_path })
      .then(() => done("Couverture d’origine rétablie.")).catch(fail)));
  dialog.querySelector(".cover-grid").addEventListener("click", (event) => {
    const button = event.target.closest("[data-index]");
    if (!button) return;
    apiPost("/api/library/cover/choose", { source_id: copy.source_id, path: copy.relative_path, index: Number(button.dataset.index) })
      .then(() => done("Couverture mise à jour.")).catch(fail);
  });
  dialog.showModal();
}
