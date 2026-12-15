import { coverMarkup, escapeHtml, formatSize, loadCatalog, progressLabel } from "./api.js";
import { renderIcons } from "./icons.js";
import { onRouteParam, routeParam, routeSub } from "./navigation.js";
import { mountSeriesNotes } from "./series-notes.js";
import { mountSeriesTransfer } from "./series-transfer.js";
import { mountSeriesTidy, mountSplitPages } from "./series-tidy.js";
import { mountLibraryDuplicates } from "./library-duplicates.js";
import { mountLibraryIntegrity } from "./library-files.js";
import { mountLibraryImport } from "./library-import.js";
import { loadShelves, openShelfOrderDialog, openShelvesDialog } from "./library-shelves.js";
import { renderVolumePage } from "./library-volume.js";
import { percentOf, progressBar, typeLabel, volumeCard, volumeRow, volumesOf } from "./library-volumes.js";
import { notFoundMarkup, toast } from "./ui-kit.js";
import { LOCATION_FILTERS, loadDamaged, locationBadges, retrieveSelection, selectionPlan, sendLabel, sendSelection } from "./library-locations.js";

const PREFS_KEY = "libris-library-prefs";
const SORTS = {
  title: (a, b) => a.title.localeCompare(b.title, "fr", { numeric: true }),
  read: (a, b) => (b.progress?.last_read_unix || 0) - (a.progress?.last_read_unix || 0),
  added: (a, b) => lastAdded(b) - lastAdded(a),
  size: (a, b) => (b.size_bytes || 0) - (a.size_bytes || 0),
  files: (a, b) => (b.copies?.length || 0) - (a.copies?.length || 0),
  shelf: (a, b) => a.title.localeCompare(b.title, "fr", { numeric: true }), // refined in filteredItems
};
const lastAdded = (item) => Math.max(0, ...(item.copies || []).map((copy) => copy.modified_unix || 0));
const duplicateBadge = (item) => item.duplicates
  ? `<span class="badge badge-muted" title="${escapeHtml(item.duplicates.cards.map((card) => card.title).join(" · "))}">${item.duplicates.hidden ? `${plural(item.duplicates.hidden, "doublon")} replié${item.duplicates.hidden > 1 ? "s" : ""}` : "Doublon possible"}</span>` : "";
const plural = (n, word) => `${n.toLocaleString("fr-FR")} ${word}${n > 1 ? "s" : ""}`;

function loadPrefs() {
  const defaults = { kind: "all", progress: "all", location: "all", author: "all", sort: "title", shelf: "all", view: localStorage.getItem("libris-library-view") };
  try { Object.assign(defaults, JSON.parse(localStorage.getItem(PREFS_KEY))); } catch { /* defaults */ }
  if (!["grid", "list", "shelf"].includes(defaults.view)) defaults.view = "grid";
  if (!SORTS[defaults.sort]) defaults.sort = "title";
  if (!LOCATION_FILTERS[defaults.location]) defaults.location = "all";
  return defaults;
}

export async function initializeLibrary() {
  const root = document.querySelector("#page-content");
  const page = root?.querySelector(".library-page");
  const list = root?.querySelector("#library-books");
  const status = root?.querySelector("#library-status");
  const count = root?.querySelector("#library-count");
  const search = root?.querySelector("[data-library-search]");
  const detail = root?.querySelector("#library-current-book");
  const notes = root?.querySelector("#library-series-notes");
  if (!list || !status || !count || !search || !detail || !notes) return;
  mountLibraryImport(page);
  mountLibraryDuplicates(page);
  mountLibraryIntegrity(page);

  try {
    const [catalog, shelves] = await Promise.all([loadCatalog(), loadShelves().catch(() => [])]);
    if (!list.isConnected) return;
    const items = catalog.items || [];
    const sources = catalog.sources || [];
    const prefs = loadPrefs();
    let shelfList = shelves;
    let activeBook = routeParam() || null;
    let activeVolume = routeSub() || null;
    // Damaged files come from the last integrity check; Vivlio badges only make sense when the reader is known.
    const ctx = { damaged: new Set(), readerKnown: sources.some((source) => source.source_kind === "vivlio" && source.available) };
    const selected = new Set();
    let selecting = false;
    const savePrefs = () => { localStorage.setItem(PREFS_KEY, JSON.stringify(prefs)); localStorage.setItem("libris-library-view", prefs.view); };

    status.innerHTML = sources.length ? sources.map((source) =>
      `<div class="library-source-state"><span class="status-dot ${source.available ? "online" : "muted"}"></span><span><strong>${escapeHtml(source.name)}</strong><small>${source.available ? `${source.issue_count ? `${source.issue_count} problème(s) · ` : ""}Source disponible` : escapeHtml(source.source_id === "vivlio-unresponsive" ? source.issues[0].message : "Dossier indisponible")}</small></span></div>`,
    ).join("") : `<div class="empty-state"><strong>Aucun dossier de livres</strong><p>Ajoute un dossier ou branche ta Vivlio pour remplir la bibliothèque.</p><a class="button button-primary" href="#settings" data-page="settings">Ajouter un dossier</a></div>`;

    const shelfSelect = root.querySelector("[data-library-shelf]");
    const orderButton = root.querySelector("[data-library-shelf-order]");
    orderButton.addEventListener("click", () => openShelfOrderDialog({ shelfId: prefs.shelf, items, onChange: syncShelves }));
    const syncShelves = (next) => {
      shelfList = next;
      if (prefs.shelf !== "all" && !next.some((shelf) => shelf.id === prefs.shelf)) prefs.shelf = "all";
      shelfSelect.innerHTML = `<option value="all">Toutes</option>${next.map((shelf) => `<option value="${escapeHtml(shelf.id)}">${escapeHtml(shelf.name)} (${shelf.work_ids.length})</option>`).join("")}`;
      shelfSelect.value = prefs.shelf;
      shelfSelect.closest("label").hidden = !next.length;
      orderButton.hidden = prefs.shelf === "all";
      render();
    };
    const shelfDialog = (item) => () => openShelvesDialog({ workId: item.id, title: item.title, onChange: syncShelves });

    const filteredItems = () => {
      const query = search.value.trim().toLocaleLowerCase("fr");
      const shelf = shelfList.find((entry) => entry.id === prefs.shelf);
      return items.filter((item) => {
        if (prefs.kind !== "all" && (prefs.kind === "manga") !== (item.content_kind === "manga")) return false;
        if (prefs.progress !== "all" && (item.progress?.state || "unread") !== prefs.progress) return false;
        if (!LOCATION_FILTERS[prefs.location][1](item, ctx)) return false;
        if (prefs.author !== "all" && (item.author || "") !== prefs.author) return false;
        if (shelf && !shelf.work_ids.includes(item.id)) return false;
        const copies = (item.copies || []).map((copy) => `${copy.source_name} ${copy.relative_path}`).join(" ");
        return `${item.title} ${item.series || ""} ${item.author || ""} ${copies}`.toLocaleLowerCase("fr").includes(query);
      }).sort(prefs.sort === "shelf" && shelf
        ? (a, b) => shelf.work_ids.indexOf(a.id) - shelf.work_ids.indexOf(b.id)
        : SORTS[prefs.sort]);
    };
    const href = (item) => `#library/${encodeURIComponent(item.id)}`;
    const picked = (item) => selected.has(item.id) ? ` is-selected" aria-current="true` : "";
    const card = (item) => `<a class="library-book-card${picked(item)}" href="${href(item)}" data-work="${escapeHtml(item.id)}" aria-label="${escapeHtml(item.title)}"><span class="library-book-cover">${coverMarkup(item)}</span><span class="library-book-info"><strong title="${escapeHtml(item.title)}">${escapeHtml(item.title)}</strong><small>${escapeHtml(item.author || item.series || typeLabel(item))}</small>${progressBar(percentOf(item.progress))}${locationBadges(item, ctx)}${duplicateBadge(item)}</span></a>`;
    const row = (item) => `<a class="library-work-row${picked(item)}" href="${href(item)}" data-work="${escapeHtml(item.id)}" aria-label="${escapeHtml(item.title)}"><span class="library-row-cover">${coverMarkup(item)}</span><span class="library-row-info"><strong>${escapeHtml(item.title)}</strong><small>${escapeHtml([item.author, item.formats.join(" · ")].filter(Boolean).join(" · "))}</small>${locationBadges(item, ctx)}</span><span class="library-row-state">${plural(volumesOf(item).length, "volume")}<small>${escapeHtml(formatSize(item.size_bytes))}</small></span></a>`;

    const seriesHeader = (item, volumes) => {
      const counts = { reading: 0, finished: 0, unread: 0 };
      volumes.forEach((volume) => { if (volume.progress?.state in counts) counts[volume.progress.state] += 1; });
      const stats = [plural(volumes.length, "volume"), counts.finished && `${counts.finished} terminé${counts.finished > 1 ? "s" : ""}`, counts.reading && `${counts.reading} en cours`, counts.unread && `${counts.unread} à lire`, formatSize(item.size_bytes)].filter(Boolean);
      return `<section class="series-hero card-surface"><span class="series-hero-cover">${coverMarkup(item)}</span><div class="series-hero-info"><h2>${escapeHtml(item.title)}</h2><p>${escapeHtml([item.author, typeLabel(item)].filter(Boolean).join(" · "))}</p><div class="series-hero-stats">${stats.map((stat) => `<span>${escapeHtml(stat)}</span>`).join("")}</div>${item.progress ? `<div class="series-hero-progress"><span>${escapeHtml(progressLabel(item.progress))}</span>${progressBar(percentOf(item.progress))}</div>` : ""}<div class="series-hero-actions"><span class="series-actions-slot" data-series-actions></span><button class="button" type="button" data-shelf>Ajouter à une étagère</button></div></div></section>`;
    };

    const setResults = (html, className = "library-results") => { list.className = className; list.innerHTML = html; };
    const resultClass = () => prefs.view === "list" ? "library-results library-results-list" : `library-results library-results-grid${prefs.view === "shelf" ? " library-results-shelf" : ""}`;
    const setHeading = (text) => { const title = document.querySelector("#page-title"); if (title) title.textContent = text; };
    const clearDetail = () => { detail.innerHTML = ""; notes.innerHTML = ""; delete detail.dataset.view; };

    const render = () => {
      const selected = activeBook && items.find((item) => item.id === activeBook);
      page.classList.toggle("is-series", Boolean(activeBook));
      page.classList.toggle("is-volume", Boolean(activeBook && activeVolume));
      if (activeBook && !selected) {
        clearDetail();
        setResults("");
        detail.innerHTML = notFoundMarkup("Cette série n’existe pas ou plus dans la bibliothèque.");
        return setHeading("Page introuvable");
      }
      if (selected) {
        const allVolumes = volumesOf(selected);
        const volume = activeVolume && allVolumes.find((entry) => entry.key === activeVolume);
        const viewKey = `${selected.id}/${activeVolume || ""}`;
        const rebuild = detail.dataset.view !== viewKey;
        if (activeVolume && !volume) {
          clearDetail();
          setResults("");
          detail.innerHTML = notFoundMarkup("Ce volume n’existe pas ou plus dans la bibliothèque.");
          return setHeading("Page introuvable");
        }
        setHeading(`Bibliothèque / ${selected.title}${volume ? ` / ${volume.label}` : ""}`);
        if (volume) {
          if (rebuild) { clearDetail(); detail.dataset.view = viewKey; renderVolumePage(detail, selected, volume, { onShelvesChange: syncShelves }); }
          return setResults("");
        }
        search.placeholder = "Rechercher un tome ou un chapitre…";
        const query = search.value.trim().toLocaleLowerCase("fr");
        const volumes = allVolumes.filter((entry) => `${entry.label} ${entry.subtitle} ${entry.file}`.toLocaleLowerCase("fr").includes(query));
        count.textContent = plural(volumes.length, "volume");
        // Rebuild the header only when the series changes, so typing in the search keeps its panels.
        if (rebuild) {
          clearDetail();
          detail.dataset.view = viewKey;
          detail.innerHTML = seriesHeader(selected, allVolumes);
          mountSeriesTransfer(detail.querySelector("[data-series-actions]"), selected, allVolumes);
          mountSeriesTidy(detail.querySelector("[data-series-actions]"), selected);
          mountSplitPages(detail.querySelector("[data-series-actions]"), selected);
          detail.querySelector("[data-shelf]").addEventListener("click", shelfDialog(selected));
          mountSeriesNotes(notes, selected);
        }
        if (!volumes.length) setResults(`<div class="empty-state"><strong>Aucun volume trouvé</strong><p>Essaie une autre recherche.</p></div>`);
        else setResults(volumes.map((entry) => (prefs.view === "list" ? volumeRow : volumeCard)(entry, selected)).join(""), resultClass());
        return;
      }
      clearDetail();
      setHeading("Bibliothèque");
      search.placeholder = "Rechercher un titre, une série ou un auteur…";
      const filtered = filteredItems();
      count.textContent = plural(filtered.length, "livre");
      if (!filtered.length) setResults(`<div class="empty-state"><strong>Aucun livre trouvé</strong><p>Essaie avec un autre filtre ou une autre recherche.</p></div>`);
      else setResults(filtered.map(prefs.view === "list" ? row : card).join(""), resultClass());
      renderIcons(list);
      drawSelection();
    };

    const bar = root.querySelector("[data-library-selection]");
    const selectButton = root.querySelector("[data-library-select]");
    const drawSelection = () => {
      const chosen = items.filter((item) => selected.has(item.id));
      selectButton.classList.toggle("active", selecting);
      selectButton.setAttribute("aria-pressed", String(selecting));
      bar.hidden = !chosen.length || Boolean(activeBook);
      if (bar.hidden) return;
      const plan = selectionPlan(chosen);
      bar.innerHTML = `<strong>${plural(chosen.length, "série")} sélectionnée${chosen.length > 1 ? "s" : ""}</strong>
        <button class="button button-primary" type="button" data-selection-send ${plan.sendCount && ctx.readerKnown ? "" : "disabled"} title="${ctx.readerKnown ? (plan.sendCount ? "" : "Tout est déjà sur la Vivlio.") : "Branche la Vivlio."}">${escapeHtml(sendLabel(plan))}</button>
        <button class="button" type="button" data-selection-retrieve ${plan.retrieve.length ? "" : "disabled"} title="${plan.retrieve.length ? "" : "Aucun volume présent seulement sur la Vivlio."}">Récupérer sur le Mac${plan.retrieve.length ? ` (${plan.retrieve.length})` : ""}</button>
        <button class="button button-subtle" type="button" data-selection-all>Tout sélectionner</button>
        <button class="button button-subtle" type="button" data-selection-clear>Annuler</button>`;
      bar.plan = plan;
    };
    const markCards = () => list.querySelectorAll("[data-work]").forEach((cardElement) => {
      const on = selected.has(cardElement.dataset.work);
      cardElement.classList.toggle("is-selected", on);
      if (on) cardElement.setAttribute("aria-current", "true"); else cardElement.removeAttribute("aria-current");
    });
    let anchor = null;
    list.addEventListener("click", (event) => {
      const cardElement = event.target.closest("[data-work]");
      if (!cardElement || !(selecting || event.metaKey || event.ctrlKey || event.shiftKey)) return;
      event.preventDefault();
      const id = cardElement.dataset.work;
      const ids = [...list.querySelectorAll("[data-work]")].map((element) => element.dataset.work);
      if (event.shiftKey && anchor && ids.includes(anchor)) {
        const [from, to] = [ids.indexOf(anchor), ids.indexOf(id)].sort((a, b) => a - b);
        ids.slice(from, to + 1).forEach((entry) => selected.add(entry));
      } else if (selected.has(id)) selected.delete(id);
      else selected.add(id);
      anchor = id;
      markCards();
      drawSelection();
    });
    selectButton.addEventListener("click", () => {
      selecting = !selecting;
      if (!selecting) selected.clear();
      markCards();
      drawSelection();
    });
    bar.addEventListener("click", async (event) => {
      const button = event.target.closest("button");
      if (!button) return;
      if (button.matches("[data-selection-clear]")) { selected.clear(); selecting = false; }
      else if (button.matches("[data-selection-all]")) list.querySelectorAll("[data-work]").forEach((element) => selected.add(element.dataset.work));
      else {
        button.disabled = true;
        try {
          if (button.matches("[data-selection-send]")) await sendSelection(bar.plan);
          if (button.matches("[data-selection-retrieve]")) await retrieveSelection(bar.plan);
        } catch (error) {
          toast(error.message || String(error), "error");
        }
        button.disabled = false;
      }
      markCards();
      drawSelection();
    });
    document.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && bar.isConnected && selected.size) { selected.clear(); selecting = false; markCards(); drawSelection(); }
    });

    const locationSelect = root.querySelector("[data-library-location]");
    locationSelect.innerHTML = Object.entries(LOCATION_FILTERS).map(([value, [label]]) => `<option value="${value}">${escapeHtml(label)}</option>`).join("");
    const authors = [...new Set(items.map((item) => item.author).filter(Boolean))].sort((a, b) => a.localeCompare(b, "fr"));
    if (prefs.author !== "all" && !authors.includes(prefs.author)) prefs.author = "all";
    root.querySelector("[data-library-author]").innerHTML = `<option value="all">Tous</option>${authors.map((author) => `<option value="${escapeHtml(author)}">${escapeHtml(author)}</option>`).join("")}`;
    root.querySelector("[data-library-author]").closest("label").hidden = authors.length < 2;
    loadDamaged().then((damaged) => { ctx.damaged = damaged; if (list.isConnected) render(); }).catch(() => {});

    const pressed = (buttons, isOn) => buttons.forEach((button) => { button.classList.toggle("active", isOn(button)); button.setAttribute("aria-pressed", String(isOn(button))); });
    const kindButtons = [...root.querySelectorAll("[data-library-kind]")];
    const viewButtons = [...root.querySelectorAll("[data-library-view]")];
    kindButtons.forEach((button) => button.addEventListener("click", () => { prefs.kind = button.dataset.libraryKind; savePrefs(); pressed(kindButtons, (b) => b === button); render(); }));
    viewButtons.forEach((button) => button.addEventListener("click", () => { prefs.view = button.dataset.libraryView; savePrefs(); pressed(viewButtons, (b) => b === button); render(); }));
    for (const [name, key] of [["[data-library-progress]", "progress"], ["[data-library-location]", "location"], ["[data-library-author]", "author"], ["[data-library-sort]", "sort"], ["[data-library-shelf]", "shelf"]]) {
      const select = root.querySelector(name);
      select.value = prefs[key];
      select.addEventListener("change", () => { prefs[key] = select.value; orderButton.hidden = prefs.shelf === "all"; savePrefs(); render(); });
    }
    pressed(kindButtons, (b) => b.dataset.libraryKind === prefs.kind);
    pressed(viewButtons, (b) => b.dataset.libraryView === prefs.view);

    // The series and volume live in the URL: reload keeps them and the topbar back arrow walks them.
    // Leaving the list keeps its search and scroll, so "back" lands where the user was.
    let listState = { query: "", scroll: 0 };
    onRouteParam((param, sub) => {
      if (!activeBook) listState = { query: search.value, scroll: window.scrollY };
      activeBook = param || null;
      activeVolume = sub || null;
      search.value = activeBook ? "" : listState.query;
      render();
      drawSelection();
      window.scrollTo({ top: activeBook ? 0 : listState.scroll });
    });
    search.addEventListener("input", render);
    syncShelves(shelfList);
  } catch (error) {
    status.innerHTML = `<div class="empty-state"><strong>Impossible de lire la bibliothèque</strong><p>${escapeHtml(error.message)}</p></div>`;
    list.innerHTML = "";
    count.textContent = "Catalogue indisponible";
  }
}
