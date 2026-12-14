/** Volume model and small renderers shared by the library, series and volume views. */
import { coverMarkup, escapeHtml, formatSize, progressLabel } from "./api.js";
import { onReader } from "./series-transfer.js";

export const percentOf = (progress) => progress?.state === "reading" && Number.isFinite(progress.percent)
  ? Math.max(0, Math.min(100, Math.round(progress.percent * 100))) : progress?.state === "finished" ? 100 : 0;

export const progressBar = (percent) => percent
  ? `<span class="book-progress" role="progressbar" aria-label="Progression de lecture" aria-valuenow="${percent}" aria-valuemin="0" aria-valuemax="100"><i style="width:${percent}%"></i></span>` : "";

export const extensionOf = (path) => String(path).split(".").at(-1)?.toLowerCase() || "";
export const typeLabel = (item) => item.content_kind === "manga" ? "Manga" : item.content_kind === "light_novel" ? "Light novel" : "Livre";
export const onReaderBadge = (volume) => onReader(volume).length ? `<span class="badge badge-muted">Sur la liseuse</span>` : "";
export const volumeHref = (item, volume) => `#library/${encodeURIComponent(item.id)}/${encodeURIComponent(volume.key)}`;

const coverExtensions = new Set(["epub", "cbz", "zip", "pdf"]);
const coverUrl = (copy) => coverExtensions.has(extensionOf(copy.relative_path))
  ? `/api/library/cover?source_id=${encodeURIComponent(copy.source_id)}&path=${encodeURIComponent(copy.relative_path)}` : null;

const fileStem = (copy) => (String(copy.relative_path).split(/[\\/]/).at(-1) || "Livre").replace(/\.[^.]+$/, "");
/** « Chapitre 12 », « Ch.12 »: numbered by chapter (« T001 - Chapitres 1 à 500 » is a volume). */
export const isChapterFile = (copy) => /(?:^|[\s_-])(?:chapitre|chap\.?|ch\.?)\s*0*\d/i.test(fileStem(copy));

/** One volume per number (or per identical file when unnumbered), whatever the sources holding it.
 *  Tome 1 and Chapitre 1 share the number 1 but are different files: tomes come first. */
export function volumesOf(item) {
  const byKey = new Map();
  for (const copy of item.copies) {
    const chapter = isChapterFile(copy);
    const key = copy.volume_number != null ? `${chapter ? "ch" : "n"}${copy.volume_number}` : `c${copy.original_content_id || copy.content_id || copy.relative_path}`;
    const volume = byKey.get(key) || { key, copies: [], number: copy.volume_number, chapter };
    volume.copies.push(copy);
    byKey.set(key, volume);
  }
  const volumes = [...byKey.values()];
  volumes.sort((a, b) => Number(a.chapter) - Number(b.chapter));
  return volumes.map((volume) => {
    const file = String(volume.copies[0].relative_path).split(/[\\/]/).at(-1) || "Livre";
    const stem = file.replace(/\.[^.]+$/, "");
    const rest = stem.replace(/^.*?(?:\bT|Tome|Vol\.?|Volume|Chapitre|Ch\.?)\s*0*\d+(?:[.,]\d+)?\s*(?:[-–:]\s*)?/i, "");
    const progress = volume.copies.map((copy) => copy.progress).find((value) => value && value.state !== "unknown")
      || volume.copies.find((copy) => copy.progress)?.progress;
    const local = volume.copies.find((copy) => copy.source_kind !== "vivlio" && coverUrl(copy));
    // A light novel EPUB says which chapters it holds (« T001 - Chapitres 1 à 500 »): that is its name.
    const chapters = volume.number != null && /^chapitres?\s/i.test(rest);
    return {
      ...volume,
      label: chapters ? rest : volume.number != null ? `${volume.chapter ? "Chapitre" : "Tome"} ${volume.number.toLocaleString("fr-FR")}` : stem,
      subtitle: !chapters && volume.number != null && rest !== stem ? rest : "",
      file,
      progress,
      size: volume.copies[0].size_bytes,
      format: extensionOf(file).toUpperCase(),
      cover_url: coverUrl(local || volume.copies[0]),
    };
  });
}

export const volumeCover = (volume, item) => coverMarkup({ title: volume.label, cover_url: volume.cover_url });

export const volumeCard = (volume, item) => `<a class="library-book-card volume-card" href="${volumeHref(item, volume)}" aria-label="${escapeHtml(`${item.title}, ${volume.label}`)}"><span class="library-book-cover">${volumeCover(volume, item)}</span><span class="library-book-info"><strong>${escapeHtml(volume.label)}</strong><small>${escapeHtml(volume.subtitle || `${volume.format} · ${formatSize(volume.size)}`)}</small>${progressBar(percentOf(volume.progress))}${onReaderBadge(volume)}</span></a>`;

export const volumeRow = (volume, item) => `<a class="library-work-row volume-row" href="${volumeHref(item, volume)}" aria-label="${escapeHtml(`${item.title}, ${volume.label}`)}"><span class="library-row-cover">${volumeCover(volume, item)}</span><span class="library-row-info"><strong>${escapeHtml(volume.label)}${volume.subtitle ? ` · ${escapeHtml(volume.subtitle)}` : ""}</strong><small>${escapeHtml(`${volume.format} · ${formatSize(volume.size)}`)}</small></span><span class="volume-row-sources">${onReaderBadge(volume)}</span><span class="library-row-state volume-row-progress">${escapeHtml(progressLabel(volume.progress))}${progressBar(percentOf(volume.progress))}</span></a>`;
