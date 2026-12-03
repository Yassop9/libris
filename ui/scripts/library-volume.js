/** Volume page (`#library/<work>/<volume>`): cover, facts, reading state and actions. */
import { apiGet, escapeHtml, formatRelative, formatSize, progressLabel } from "./api.js";
import { macCopy, onReader, removeFromReader, replaceOnReader, send } from "./series-transfer.js";
import { openOptimizeDialog } from "./epub-optim.js";
import { openShelvesDialog } from "./library-shelves.js";
import { extensionOf, percentOf, progressBar, typeLabel, volumeCover } from "./library-volumes.js";
import { toast, withBusy } from "./ui-kit.js";

const where = (copy) => (copy.source_kind === "vivlio" ? "Vivlio" : "Mac");

export function renderVolumePage(container, item, volume, { onShelvesChange } = {}) {
  const readable = volume.copies.find((copy) => ["cbz", "zip", "epub"].includes(extensionOf(copy.relative_path)));
  const lastRead = volume.progress?.last_read_unix;
  const facts = [item.author, typeLabel(item), volume.format, formatSize(volume.size)].filter(Boolean);
  const onDevice = onReader(volume).length > 0;
  const macEpub = volume.copies.find((copy) => copy.source_kind !== "vivlio" && extensionOf(copy.relative_path) === "epub");
  container.innerHTML = `<section class="volume-page card-surface">
    <span class="volume-page-cover">${volumeCover(volume, item)}</span>
    <div class="volume-page-info">
      <a class="text-link" href="#library/${encodeURIComponent(item.id)}">${escapeHtml(item.title)}</a>
      <h2>${escapeHtml(volume.label)}${volume.subtitle ? ` · ${escapeHtml(volume.subtitle)}` : ""}</h2>
      <p>${escapeHtml(facts.join(" · "))}</p>
      <div class="series-hero-stats">${[...new Set(volume.copies.map(where))].map((name) => `<span class="badge badge-muted">${name}</span>`).join("")}</div>
      <div class="series-hero-progress"><span>${escapeHtml(progressLabel(volume.progress))}${lastRead ? ` · lu ${escapeHtml(formatRelative(lastRead))}` : ""}</span>${progressBar(percentOf(volume.progress))}</div>
      <div class="series-hero-actions">
        ${readable ? `<a class="button button-primary" href="#reader/${readable.source_id}/${encodeURIComponent(readable.relative_path)}">Lire</a>` : ""}
        <button class="button" type="button" data-change-cover>Changer la couverture</button>
        ${macCopy(volume) && !onDevice ? `<button class="button" type="button" data-send disabled>Envoyer sur la Vivlio</button>` : ""}
        ${onDevice ? `<button class="button" type="button" data-remove disabled>Retirer de la liseuse</button>` : ""}
        ${onDevice && macCopy(volume) ? `<button class="button" type="button" data-replace disabled title="Remplace le fichier de la liseuse par celui du Mac en gardant ta progression">Remplacer sur la liseuse</button>` : ""}
        ${macEpub ? `<button class="button" type="button" data-optimize>Optimiser l’EPUB…</button>` : ""}
        <button class="button" type="button" data-shelf>Ajouter à une étagère</button>
      </div>
      <details class="volume-files"><summary>Détails du fichier</summary><ul>${volume.copies.map((copy) => `<li><strong>${where(copy)}</strong><span class="journal-path">${escapeHtml(copy.relative_path)}</span><small>${escapeHtml(copy.source_name)} · ${formatSize(copy.size_bytes)}</small></li>`).join("")}</ul></details>
    </div></section>`;

  container.querySelector("[data-change-cover]").addEventListener("click", () =>
    import("./library-cover.js").then((m) => m.openCoverPicker({ workId: item.id, volume })));
  container.querySelector("[data-shelf]").addEventListener("click", () =>
    openShelvesDialog({ workId: item.id, title: item.title, onChange: onShelvesChange }));

  const sendButton = container.querySelector("[data-send]");
  const removeButton = container.querySelector("[data-remove]");
  const replaceButton = container.querySelector("[data-replace]");
  container.querySelector("[data-optimize]")?.addEventListener("click", () => openOptimizeDialog(macEpub));
  replaceButton?.addEventListener("click", () => replaceOnReader(item, volume));
  // Both need the reader plugged in.
  apiGet("/api/device").then((device) => {
    if (!device.connected) return [sendButton, removeButton, replaceButton].forEach((button) => button && (button.title = "Branche la Vivlio."));
    [sendButton, removeButton, replaceButton].forEach((button) => button && (button.disabled = false));
  }).catch(() => {});
  sendButton?.addEventListener("click", () => withBusy(sendButton, "Envoi…", async () => {
    try { await send(item, [volume]); } catch (error) { toast(error.message || String(error), "error"); }
  }));
  removeButton?.addEventListener("click", () => removeFromReader(item, volume));
}
