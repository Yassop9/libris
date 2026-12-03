/** Home page sections that read the journal, the disks and the news report. */
import { apiGet, escapeHtml, formatRelative, formatSize } from "./api.js";
import { mountNews } from "./library-news.js";

const BADGE = { "réussi": "badge-success", partiel: "badge-warning", "échec": "badge-danger" };
const empty = (title, text) => `<div class="empty-state"><strong>${escapeHtml(title)}</strong><p>${escapeHtml(text)}</p></div>`;

async function transfers(target) {
  try {
    const { entries = [] } = await apiGet("/api/journal?limit=50");
    const recent = entries.filter((entry) => entry.kind !== "extension").slice(0, 6);
    target.innerHTML = recent.length
      ? recent.map((entry) => `<a class="recent-row" href="#activity" data-page="activity"><span class="recent-copy"><strong>${escapeHtml(entry.title)}</strong><small>${escapeHtml(entry.kind)} · ${escapeHtml(formatRelative(entry.time))}</small></span><span class="badge ${BADGE[entry.status] || "badge-muted"}">${escapeHtml(entry.status)}</span></a>`).join("")
      : empty("Aucun transfert pour l’instant", "Les envois vers la liseuse apparaîtront ici.");
  } catch (error) { target.innerHTML = empty("Journal indisponible", error.message); }
}

const bar = (value, max, label) => `<span class="storage-bar" role="img" aria-label="${escapeHtml(label)}"><i style="width:${max ? Math.max(2, Math.round((value / max) * 100)) : 0}%"></i></span>`;

async function storage(heaviest, disks, caption) {
  try {
    const report = await apiGet("/api/library/storage");
    const onReader = report.heaviest_on_reader.length > 0;
    const list = onReader ? report.heaviest_on_reader : report.heaviest;
    const size = (entry) => (onReader ? entry.reader_bytes : entry.size_bytes);
    caption.textContent = onReader ? "Sur la Vivlio, les plus lourdes séries." : "Dans ta bibliothèque, les plus lourdes séries.";
    heaviest.innerHTML = list.length
      ? list.map((entry) => `<a class="storage-row" href="#library/${encodeURIComponent(entry.item_id)}"><span class="storage-name" title="${escapeHtml(entry.title)}">${escapeHtml(entry.title)}</span>${bar(size(entry), size(list[0]), formatSize(size(entry)))}<span class="storage-size">${formatSize(size(entry))}</span></a>`).join("")
      : empty("Rien à mesurer", "Ajoute des livres pour voir ce qui prend de la place.");
    disks.innerHTML = report.disks.length
      ? report.disks.map((disk) => `<div class="storage-row"><span class="storage-name">${escapeHtml(disk.name)}</span>${bar(disk.used_bytes, disk.total_bytes, `${formatSize(disk.used_bytes)} utilisés`)}<span class="storage-size">${formatSize(disk.free_bytes)} libres sur ${formatSize(disk.total_bytes)}</span></div>`).join("")
      : "";
  } catch (error) { heaviest.innerHTML = empty("Espace indisponible", error.message); }
}

export function mountDashboardExtras(root) {
  const part = (name) => root.querySelector(`[data-dashboard="${name}"]`);
  if (part("news")) mountNews(part("news"));
  if (part("transfers")) transfers(part("transfers"));
  if (part("heaviest")) storage(part("heaviest"), part("disks"), part("storage-caption"));
}
