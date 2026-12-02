import { coverMarkup, escapeHtml, formatSize, loadCatalog, progressLabel } from "./api.js";
import { renderIcons } from "./icons.js";
import { onRouteParam, routeParam, setRouteParam } from "./navigation.js";
import { mountSeriesNotes } from "./series-notes.js";
import { mountSeriesTransfer } from "./series-transfer.js";
import { mountLibraryDuplicates } from "./library-duplicates.js";
import { mountLibraryImport } from "./library-import.js";

export async function initializeLibrary() {
  const root = document.querySelector("#page-content");
  const list = root?.querySelector("#library-books");
  const status = root?.querySelector("#library-status");
  const count = root?.querySelector("#library-count");
  const search = root?.querySelector("[data-library-search]");
  const detail = root?.querySelector("#library-current-book");
  if (!list || !status || !count || !search || !detail) return;
  mountLibraryImport(root.querySelector(".library-page"));
  mountLibraryDuplicates(root.querySelector(".library-page"));

  try {
    const catalog = await loadCatalog();
    if (!list.isConnected) return;
    const items = catalog.items || [];
    const sources = catalog.sources || [];
    let kind = "all";
    let progress = "all";
    let view = ["grid", "list", "shelf"].includes(localStorage.getItem("libris-library-view")) ? localStorage.getItem("libris-library-view") : "grid";
    let activeBook = routeParam() || null;

    status.innerHTML = sources.length ? sources.map((source) =>
      `<div class="library-source-state"><span class="status-dot ${source.available ? "online" : "muted"}"></span><span><strong>${escapeHtml(source.name)}</strong><small>${source.available ? `${source.issue_count ? `${source.issue_count} problème(s) · ` : ""}Source disponible` : "Dossier indisponible"}</small></span></div>`,
    ).join("") : `<div class="empty-state"><strong>Aucun dossier de livres</strong><p>Ajoute un dossier ou branche ta Vivlio pour remplir la bibliothèque.</p><a class="button button-primary" href="#settings" data-page="settings">Ajouter un dossier</a></div>`;

    const matchesProgress = (item) => {
      if (progress === "all") return true;
      const state = item.progress?.state || "unread";
      return state === progress;
    };
    const filteredItems = () => items.filter((item) => {
      const matchesKind = kind === "all" || (kind === "manga" ? item.content_kind === "manga" : item.content_kind !== "manga");
      const query = search.value.trim().toLocaleLowerCase("fr");
      const copies = (item.copies || []).map((copy) => `${copy.source_name} ${copy.relative_path}`).join(" ");
      const text = `${item.title} ${item.series || ""} ${item.author || ""} ${copies}`.toLocaleLowerCase("fr");
      return matchesKind && matchesProgress(item) && text.includes(query);
    });
    const cover = coverMarkup;
    const sourceBadges = (item) => {
      const counts = new Map();
      (item.copies || []).forEach((copy) => counts.set(copy.source_name, (counts.get(copy.source_name) || 0) + 1));
      return [...counts].map(([name, total]) => `<span class="library-copy-badge">${escapeHtml(name)} · ${total}</span>`).join("");
    };
    const card = (item) => {
      const percent = item.progress?.state === "reading" && Number.isFinite(item.progress.percent)
        ? Math.max(0, Math.min(100, Math.round(item.progress.percent * 100))) : 0;
      const subtitle = [item.author, item.series, item.formats.join(" · ")].filter(Boolean).join(" · ");
      return `<button type="button" class="library-book-card" data-open-library-book="${escapeHtml(item.id)}" aria-label="Afficher tous les exemplaires de ${escapeHtml(item.title)}"><span class="library-book-cover">${cover(item)}<span class="library-cover-badges">${sourceBadges(item)}</span></span><span class="library-book-info"><strong title="${escapeHtml(item.title)}">${escapeHtml(item.title)}</strong><small>${escapeHtml(subtitle || (item.content_kind === "manga" ? "Manga" : "Livre"))}</small><span class="book-state">${escapeHtml(progressLabel(item.progress))} · ${item.copies.length} exemplaire${item.copies.length > 1 ? "s" : ""}</span>${percent ? `<span class="book-progress" role="progressbar" aria-label="Progression de lecture" aria-valuenow="${percent}" aria-valuemin="0" aria-valuemax="100"><i style="width:${percent}%"></i></span>` : ""}</span></button>`;
    };
    const row = (item) => `<button type="button" class="library-work-row" data-open-library-book="${escapeHtml(item.id)}"><span class="library-row-cover">${cover(item)}</span><span class="library-row-info"><strong>${escapeHtml(item.title)}</strong><small>${escapeHtml([item.author, item.series, item.formats.join(" · ")].filter(Boolean).join(" · "))}</small></span><span class="library-row-state">${item.copies.length} exemplaire${item.copies.length > 1 ? "s" : ""}</span></button>`;
    const percentOf = (progress) => progress?.state === "reading" && Number.isFinite(progress.percent)
      ? Math.max(0, Math.min(100, Math.round(progress.percent * 100))) : progress?.state === "finished" ? 100 : 0;
    const progressBar = (percent) => percent
      ? `<span class="book-progress" role="progressbar" aria-label="Progression de lecture" aria-valuenow="${percent}" aria-valuemin="0" aria-valuemax="100"><i style="width:${percent}%"></i></span>` : "";
    const coverExtensions = new Set(["epub", "cbz", "zip", "pdf"]);
    const extensionOf = (path) => String(path).split(".").at(-1)?.toLowerCase() || "";
    const coverUrl = (copy) => coverExtensions.has(extensionOf(copy.relative_path))
      ? `/api/library/cover?source_id=${encodeURIComponent(copy.source_id)}&path=${encodeURIComponent(copy.relative_path)}` : null;

    // One volume per number (or per identical file when unnumbered), whatever the sources holding it.
    const volumesOf = (item) => {
      const byContent = new Map();
      for (const copy of item.copies) {
        const key = copy.volume_number != null ? `n:${copy.volume_number}` : `c:${copy.content_id}`;
        const volume = byContent.get(key) || { copies: [], number: copy.volume_number };
        volume.copies.push(copy);
        byContent.set(key, volume);
      }
      return [...byContent.values()].map((volume) => {
        const file = String(volume.copies[0].relative_path).split(/[\\/]/).at(-1) || "Livre";
        const stem = file.replace(/\.[^.]+$/, "");
        const chapter = /chap/i.test(stem);
        const label = volume.number != null ? `${chapter ? "Chapitre" : "Tome"} ${volume.number.toLocaleString("fr-FR")}` : stem;
        const rest = stem.replace(/^.*?(?:\bT|Tome|Vol\.?|Volume|Chapitre|Ch\.?)\s*0*\d+(?:[.,]\d+)?\s*(?:[-–:]\s*)?/i, "");
        const progress = volume.copies.map((copy) => copy.progress).find((value) => value && value.state !== "unknown")
          || volume.copies.find((copy) => copy.progress)?.progress;
        const local = volume.copies.find((copy) => copy.source_kind !== "vivlio" && coverUrl(copy));
        return {
          label,
          subtitle: volume.number != null && rest !== stem ? rest : "",
          file,
          copies: volume.copies,
          progress,
          size: volume.copies[0].size_bytes,
          format: extensionOf(file).toUpperCase(),
          cover_url: coverUrl(local || volume.copies[0]),
        };
      });
    };
    const volumeSources = (volume) => [...new Set(volume.copies.map((copy) => copy.source_name))]
      .map((name) => `<span class="library-copy-badge">${escapeHtml(name)}</span>`).join("");
    const volumeCard = (volume, item) => `<article class="library-book-card volume-card" title="${escapeHtml(volume.copies.map((copy) => `${copy.source_name} : ${copy.relative_path}`).join("\n"))}"><span class="library-book-cover">${cover({ title: `${item.title} ${volume.label}`, cover_url: volume.cover_url })}<span class="library-cover-badges">${volumeSources(volume)}</span></span><span class="library-book-info"><strong>${escapeHtml(volume.label)}</strong><small>${escapeHtml(volume.subtitle || `${volume.format} · ${formatSize(volume.size)}`)}</small><span class="book-state">${volume.progress ? escapeHtml(progressLabel(volume.progress)) : "Pas sur la liseuse"}</span>${progressBar(percentOf(volume.progress))}</span></article>`;
    const volumeRow = (volume, item) => `<article class="library-work-row volume-row"><span class="library-row-cover">${cover({ title: `${item.title} ${volume.label}`, cover_url: volume.cover_url })}</span><span class="library-row-info"><strong>${escapeHtml(volume.label)}${volume.subtitle ? ` · ${escapeHtml(volume.subtitle)}` : ""}</strong><small>${escapeHtml(volume.file)}</small></span><span class="volume-row-sources">${volumeSources(volume)}</span><span class="library-row-state">${escapeHtml(volume.format)} · ${formatSize(volume.size)}</span><span class="library-row-state volume-row-progress">${volume.progress ? escapeHtml(progressLabel(volume.progress)) : "—"}${progressBar(percentOf(volume.progress))}</span></article>`;
    const seriesHeader = (item, volumes) => {
      const counts = { reading: 0, finished: 0, unread: 0 };
      volumes.forEach((volume) => { if (volume.progress?.state in counts) counts[volume.progress.state] += 1; });
      const stats = [
        `${volumes.length} ${volumes.length > 1 ? "volumes" : "volume"}`,
        counts.finished && `${counts.finished} terminé${counts.finished > 1 ? "s" : ""}`,
        counts.reading && `${counts.reading} en cours`,
        counts.unread && `${counts.unread} à lire`,
        formatSize(item.size_bytes),
      ].filter(Boolean);
      const percent = percentOf(item.progress);
      return `<section class="series-hero card-surface"><span class="series-hero-cover">${cover(item)}</span><div class="series-hero-info"><button class="library-book-back" type="button" data-library-back>← Tous les livres</button><h2>${escapeHtml(item.title)}</h2><p>${escapeHtml([item.author, item.content_kind === "manga" ? "Manga" : item.content_kind === "light_novel" ? "Light novel" : "Livre", item.formats.join(" · ")].filter(Boolean).join(" · "))}</p><div class="series-hero-stats">${stats.map((stat) => `<span>${escapeHtml(stat)}</span>`).join("")}</div>${item.progress ? `<div class="series-hero-progress"><span>${escapeHtml(progressLabel(item.progress))}</span>${progressBar(percent)}</div>` : ""}<div class="series-hero-actions" data-series-actions></div></div></section><section class="series-notes" data-series-notes></section>`;
    };

    const render = () => {
      const filtered = filteredItems();
      // The open series ignores the list filters: the search box filters its volumes instead.
      const selected = activeBook && items.find((item) => item.id === activeBook);
      root.querySelector(".library-page")?.classList.toggle("is-series", Boolean(selected));
      const pageTitle = document.querySelector("#page-title");
      if (pageTitle) pageTitle.textContent = selected ? `Bibliothèque / ${selected.title}` : "Bibliothèque";
      search.placeholder = selected ? "Rechercher un tome ou un chapitre…" : "Rechercher un titre, une série ou un auteur…";
      if (selected) {
        const query = search.value.trim().toLocaleLowerCase("fr");
        const allVolumes = volumesOf(selected);
        const volumes = allVolumes.filter((volume) => `${volume.label} ${volume.subtitle} ${volume.file}`.toLocaleLowerCase("fr").includes(query));
        count.textContent = `${volumes.length.toLocaleString("fr-FR")} volume${volumes.length > 1 ? "s" : ""}`;
        // Rebuild the header only when the series changes, so typing in the search keeps its panels.
        if (detail.dataset.series !== selected.id) {
          detail.dataset.series = selected.id;
          detail.innerHTML = seriesHeader(selected, allVolumes);
          mountSeriesTransfer(detail.querySelector("[data-series-actions]"), selected, allVolumes);
          mountSeriesNotes(detail.querySelector("[data-series-notes]"), selected);
        }
        if (!volumes.length) {
          list.className = "library-results";
          list.innerHTML = `<div class="empty-state"><strong>Aucun volume trouvé</strong><p>Essaie une autre recherche.</p></div>`;
        } else if (view === "list") {
          list.className = "library-results library-results-list";
          list.innerHTML = volumes.map((volume) => volumeRow(volume, selected)).join("");
        } else {
          list.className = `library-results library-results-grid${view === "shelf" ? " library-results-shelf" : ""}`;
          list.innerHTML = volumes.map((volume) => volumeCard(volume, selected)).join("");
        }
        return;
      }
      count.textContent = `${filtered.length.toLocaleString("fr-FR")} livre${filtered.length > 1 ? "s" : ""}`;
      activeBook = null;
      detail.innerHTML = "";
      delete detail.dataset.series;
      if (!filtered.length) {
        list.innerHTML = `<div class="empty-state"><strong>Aucun livre trouvé</strong><p>Essaie avec un autre filtre ou une autre recherche.</p></div>`;
        list.className = "library-results";
      } else if (view === "list") {
        list.className = "library-results library-results-list";
        list.innerHTML = filtered.map(row).join("");
      } else {
        list.className = `library-results library-results-grid${view === "shelf" ? " library-results-shelf" : ""}`;
        list.innerHTML = filtered.map(card).join("");
      }
      renderIcons(list);
    };

    root.querySelectorAll("[data-library-kind]").forEach((button) => button.addEventListener("click", () => {
      kind = button.dataset.libraryKind;
      root.querySelectorAll("[data-library-kind]").forEach((item) => {
        const selected = item === button;
        item.classList.toggle("active", selected);
        item.setAttribute("aria-pressed", String(selected));
      });
      render();
    }));
    root.querySelectorAll("[data-library-view]").forEach((button) => button.addEventListener("click", () => {
      view = button.dataset.libraryView;
      localStorage.setItem("libris-library-view", view);
      root.querySelectorAll("[data-library-view]").forEach((item) => {
        const selected = item === button;
        item.classList.toggle("active", selected);
        item.setAttribute("aria-pressed", String(selected));
      });
      render();
    }));
    root.querySelector("[data-library-progress]")?.addEventListener("change", (event) => {
      progress = event.target.value;
      render();
    });
    // Bound to this page's section, not #page-content, so listeners do not pile up across visits.
    root.querySelector(".library-page")?.addEventListener("click", (event) => {
      const book = event.target.closest("[data-open-library-book]");
      // The series lives in the URL: reload keeps it and the back arrow returns to the list.
      if (book) setRouteParam("library", book.dataset.openLibraryBook);
      else if (event.target.closest("[data-library-back]")) setRouteParam("library", "");
    });
    onRouteParam((param) => {
      activeBook = param || null;
      search.value = "";
      render();
      window.scrollTo({ top: 0 });
    });
    root.querySelectorAll("[data-library-view]").forEach((item) => {
      item.classList.toggle("active", item.dataset.libraryView === view);
      item.setAttribute("aria-pressed", String(item.dataset.libraryView === view));
    });
    search.addEventListener("input", render);
    render();
  } catch (error) {
    status.innerHTML = `<div class="empty-state"><strong>Impossible de lire la bibliothèque</strong><p>${escapeHtml(error.message)}</p></div>`;
    list.innerHTML = "";
    count.textContent = "Catalogue indisponible";
  }
}
