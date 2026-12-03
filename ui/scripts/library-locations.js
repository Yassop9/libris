/** Where each work's volumes live (Mac folders, extra disks, Vivlio): badges, filters, sorts and multi-select actions. */
import { apiGet, apiPost, escapeHtml, formatSize } from "./api.js";
import { trackJob } from "./jobs.js";
import { macCopy, onReader } from "./series-transfer.js";
import { confirmAction, toast } from "./ui-kit.js";
import { volumesOf } from "./library-volumes.js";

const cache = new WeakMap();

/** Volume counts per place; `both` counts volumes on the reader and on the Mac or a disk. */
export function locationsOf(item) {
  if (cache.has(item)) return cache.get(item);
  const counts = { volumes: 0, both: 0, macOnly: 0, readerOnly: 0, disk: 0, mac: 0 };
  for (const volume of volumesOf(item)) {
    const kinds = new Set(volume.copies.map((copy) => copy.source_kind));
    const reader = kinds.has("vivlio");
    const elsewhere = kinds.has("local") || kinds.has("external");
    counts.volumes += 1;
    if (reader && elsewhere) counts.both += 1;
    else if (reader) counts.readerOnly += 1;
    else counts.macOnly += 1;
    if (kinds.has("external")) counts.disk += 1;
    if (kinds.has("local")) counts.mac += 1;
  }
  cache.set(item, counts);
  return counts;
}

const key = (copy) => `${copy.source_id}\n${copy.relative_path}`;

/** Filters of the "Emplacement" menu; `ctx.damaged` holds the damaged copies once the integrity list has loaded. */
export const LOCATION_FILTERS = {
  all: ["Partout", () => true],
  "not-reader": ["Pas sur la Vivlio", (item) => locationsOf(item).macOnly > 0],
  "reader-only": ["Vivlio seulement", (item) => locationsOf(item).readerOnly > 0],
  both: ["Sur les deux", (item) => locationsOf(item).both > 0],
  disk: ["Sur un disque", (item) => locationsOf(item).disk > 0],
  mac: ["Sur le Mac", (item) => locationsOf(item).mac > 0],
  conflict: ["Conflits", (item) => Boolean(item.conflict)],
  damaged: ["Endommagés", (item, ctx) => item.copies.some((copy) => ctx.damaged.has(key(copy)))],
};

/** Damaged copies, as keys, from the last integrity check (nothing is re-read here). */
export async function loadDamaged() {
  const { damaged = [] } = await apiGet("/api/library/integrity");
  return new Set(damaged.map(key));
}

/** Small badges under a card: where the volumes are, conflicts and damaged files. */
export function locationBadges(item, ctx) {
  const at = locationsOf(item);
  const badge = (n, label, tone, title) => n ? `<span class="badge ${tone}" title="${escapeHtml(title)}">${escapeHtml(label)}${at.volumes > 1 ? ` ${n}` : ""}</span>` : "";
  const reader = ctx.readerKnown;
  const damaged = item.copies.filter((copy) => ctx.damaged.has(key(copy))).length;
  return `<span class="library-location">${[
    reader && badge(at.both, "Les deux", "badge-success", "Volumes sur le Mac (ou un disque) et sur la Vivlio"),
    badge(at.macOnly, reader ? "Hors Vivlio" : "Mac", "badge-muted", reader ? "Volumes pas encore sur la Vivlio" : "Volumes sur le Mac (Vivlio non branchée)"),
    reader && badge(at.readerOnly, "Vivlio seule", "badge-warning", "Volumes seulement sur la Vivlio : à récupérer sur le Mac"),
    badge(at.disk, "Disque", "badge-muted", "Volumes sur un disque supplémentaire"),
    item.conflict ? `<span class="badge badge-danger" title="Deux fichiers différents portent le même nom">Conflit</span>` : "",
    damaged ? `<span class="badge badge-danger">Endommagé${damaged > 1 ? ` ${damaged}` : ""}</span>` : "",
  ].filter(Boolean).join("")}</span>`;
}

const plural = (n, word) => `${n.toLocaleString("fr-FR")} ${word}${n > 1 ? "s" : ""}`;
const toRef = (copy) => ({ source_id: copy.source_id, relative_path: copy.relative_path });
const refresh = () => document.querySelector("[data-refresh-page]")?.click() ?? window.dispatchEvent(new HashChangeEvent("hashchange"));

/** What the selection bar can do for the selected works. */
export function selectionPlan(items) {
  const send = items
    .map((item) => ({ item, volumes: volumesOf(item).filter((volume) => !onReader(volume).length && macCopy(volume)) }))
    .filter((entry) => entry.volumes.length);
  const sendCount = send.reduce((n, entry) => n + entry.volumes.length, 0);
  const sendBytes = send.reduce((n, entry) => n + entry.volumes.reduce((m, volume) => m + (macCopy(volume).size_bytes || 0), 0), 0);
  const retrieve = items.flatMap((item) => volumesOf(item).filter((volume) => !macCopy(volume)).flatMap(onReader));
  return { send, sendCount, sendBytes, retrieve };
}

export const sendLabel = (plan) => `Envoyer sur la Vivlio${plan.sendCount ? ` (${plural(plan.sendCount, "volume")} · ${formatSize(plan.sendBytes)})` : ""}`;

/** Sends the missing volumes of each work, one job after the other (same checks as from the series page). */
export async function sendSelection(plan) {
  const ok = await confirmAction({
    title: `Envoyer ${plural(plan.sendCount, "volume")} sur la Vivlio ?`,
    message: `${plural(plan.send.length, "série")}, ${formatSize(plan.sendBytes)}. Seuls les volumes absents de la liseuse sont copiés ; chaque copie est vérifiée et rien n’est supprimé. Les envois se suivent dans le panneau Transferts.`,
    confirmLabel: "Envoyer",
  });
  if (!ok) return;
  for (const { item, volumes } of plan.send) {
    const { job_id: jobId } = await apiPost("/api/device/send", { item_id: item.id, copies: volumes.map(macCopy).map(toRef), policy: "ignore" });
    const job = await new Promise((resolve) => trackJob(jobId, resolve));
    if (job.state === "cancelled" || job.state === "failed") break;
  }
  refresh();
}

/** Copies to the Mac the selected volumes that exist only on the reader (never a file that differs on the Mac). */
export async function retrieveSelection(plan) {
  const { books = [], connected } = await apiGet("/api/device/books");
  if (!connected) return toast("Branche la Vivlio pour récupérer ses livres.", "error");
  const absent = new Set(books.filter((book) => book.status === "absent").map((book) => book.path));
  const paths = plan.retrieve.map((copy) => copy.relative_path).filter((path) => absent.has(path));
  if (!paths.length) return toast("Rien à récupérer : ces volumes sont déjà sur le Mac.");
  const ok = await confirmAction({
    title: `Récupérer ${plural(paths.length, "volume")} sur le Mac ?`,
    message: "Copie uniquement : rien n’est supprimé de la liseuse. Les fichiers arrivent dans ta bibliothèque, chaque copie est vérifiée.",
    confirmLabel: "Récupérer",
  });
  if (!ok) return;
  const { counts } = await apiPost("/api/device/retrieve", { items: paths.map((path) => ({ path })) });
  toast(`${counts.copied} copié(s)${counts.skipped ? `, ${counts.skipped} ignoré(s)` : ""}${counts.failed ? `, ${counts.failed} échec(s) : voir l’Activité` : "."}`, counts.failed ? "error" : "success");
  refresh();
}
