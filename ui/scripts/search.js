import { apiGet, apiPost, coverMarkup, escapeHtml, loadCatalog } from "./api.js";
import { renderIcons } from "./icons.js";
import { initializeLightNovels } from "./lightnovels.js";
import { annaBookmarklet, annaSearchUrl, connectorSources, importAnna, initializeConnectors } from "./connectors.js";
import { toast } from "./ui-kit.js";

const sourcesKey = "libris-sources";
const catalogs = {
  openlibrary: {
    name: "Open Library",
    async search(query) {
      const url = `https://openlibrary.org/search.json?limit=24&fields=key,title,author_name,first_publish_year,cover_i&q=${encodeURIComponent(query)}`;
      const data = await fetchJson(url);
      return (data.docs || []).map((doc) => ({
        title: doc.title,
        author: (doc.author_name || []).slice(0, 2).join(", "),
        detail: doc.first_publish_year ? `Publié en ${doc.first_publish_year}` : "",
        cover: doc.cover_i ? `https://covers.openlibrary.org/b/id/${doc.cover_i}-M.jpg` : null,
        link: `https://openlibrary.org${doc.key}`,
        source: "Open Library",
      }));
    },
  },
  gutenberg: {
    name: "Project Gutenberg",
    async search(query) {
      const url = `https://gutendex.com/books/?search=${encodeURIComponent(query)}`;
      const data = await fetchJson(url);
      return (data.results || []).slice(0, 24).map((book) => ({
        title: book.title,
        author: (book.authors || []).map((author) => author.name).slice(0, 2).join(", "),
        detail: book.languages?.length ? `Langue : ${book.languages.join(", ").toUpperCase()}` : "",
        cover: book.formats?.["image/jpeg"] || null,
        link: `https://www.gutenberg.org/ebooks/${book.id}`,
        download: book.formats?.["application/epub+zip"] || null,
        source: "Gutenberg",
      }));
    },
  },
};

async function fetchJson(url) {
  const response = await fetch(url, { signal: AbortSignal.timeout(15000) });
  if (!response.ok) throw new Error(`Réponse ${response.status}`);
  return response.json();
}

export function enabledSources() {
  try {
    const stored = JSON.parse(localStorage.getItem(sourcesKey));
    if (stored && typeof stored === "object") return { openlibrary: stored.openlibrary !== false, gutenberg: stored.gutenberg !== false };
  } catch {}
  return { openlibrary: true, gutenberg: true };
}

function saveSources(value) {
  localStorage.setItem(sourcesKey, JSON.stringify(value));
}

const normalize = (text) => String(text || "").normalize("NFD").replace(/\p{Diacritic}/gu, "").toLocaleLowerCase("fr").replace(/[^\p{L}\p{N}]+/gu, " ").trim();

/** Download state per file URL, kept across re-renders: idle (absent), busy, done, duplicate, error. */
const downloads = new Map();
const downloadLabels = { busy: "Téléchargement…", done: "Importé", duplicate: "Déjà dans la bibliothèque", error: "Réessayer" };

function downloadButton(result) {
  const state = downloads.get(result.download)?.state;
  const label = downloadLabels[state] || result.downloadLabel || "Télécharger";
  const disabled = state === "busy" || state === "done" || state === "duplicate";
  const icon = "arrow-down-tray";
  return `<button class="button ${state === "error" ? "button-danger" : "button-primary"}" type="button" data-download="${escapeHtml(result.download)}" data-title="${escapeHtml(result.title)}" data-author="${escapeHtml(result.author || "")}"${disabled ? " disabled" : ""}><span data-icon="${icon}" aria-hidden="true"></span> ${escapeHtml(label)}</button>`;
}

function resultCard(result, owned) {
  const cover = coverMarkup({ title: result.title, author: result.author }) + (result.cover
    ? `<img class="cover-image" src="${escapeHtml(result.cover)}" alt="" loading="lazy" referrerpolicy="no-referrer" onerror="this.remove()" />`
    : "");
  return `<article class="search-result"><span class="search-result-cover">${cover}</span><div class="search-result-info"><strong>${escapeHtml(result.title)}</strong><small>${escapeHtml(result.author || "Auteur inconnu")}</small><span class="search-result-meta"><span class="source-tag">${escapeHtml(result.source)}</span>${owned ? `<span class="badge badge-success">Dans ta bibliothèque</span>` : ""}${result.detail ? `<span>${escapeHtml(result.detail)}</span>` : ""}</span><span class="search-result-actions"><a class="button button-subtle" href="${escapeHtml(result.link)}" target="_blank" rel="noopener noreferrer">Voir la fiche <span data-icon="arrow-top-right-on-square" aria-hidden="true"></span></a>${result.download ? downloadButton(result) : ""}</span></div></article>`;
}

const RECENT_KEY = "libris-recent-searches";
const RECENT_MAX = 8;

export function recentSearches() {
  try {
    const stored = JSON.parse(localStorage.getItem(RECENT_KEY));
    return Array.isArray(stored) ? stored.filter((query) => typeof query === "string" && query.trim()).slice(0, RECENT_MAX) : [];
  } catch { return []; }
}

/** Puts `query` first (no duplicate, accents and case ignored) and keeps the last few. */
export function rememberSearch(query) {
  const key = normalize(query);
  const next = [query, ...recentSearches().filter((old) => normalize(old) !== key)].slice(0, RECENT_MAX);
  localStorage.setItem(RECENT_KEY, JSON.stringify(next));
  return next;
}

export function initializeSearch() {
  const root = document.querySelector("#page-content");
  const modeButtons = root.querySelectorAll("[data-search-mode]");
  const panels = root.querySelectorAll("[data-search-panel]");
  const form = root.querySelector("[data-book-search]");
  const results = root.querySelector("#book-results");
  const tags = root.querySelector("#active-source-tags");
  const novelForm = root.querySelector("[data-ln-form]");
  const novelResults = root.querySelector("#novel-results");
  if (!form || !results) return;
  initializeLightNovels(root);

  modeButtons.forEach((button) => button.addEventListener("click", () => {
    modeButtons.forEach((item) => {
      item.classList.toggle("active", item === button);
      item.setAttribute("aria-pressed", String(item === button));
    });
    panels.forEach((panel) => (panel.hidden = panel.dataset.searchPanel !== button.dataset.searchMode));
  }));

  const sources = enabledSources();
  const active = Object.entries(catalogs).filter(([id]) => sources[id]);
  const renderTags = () => {
    tags.innerHTML = active.length
      ? active.map(([, source]) => `<span class="source-tag"><i></i> ${escapeHtml(source.name)}</span>`).join("")
      : `<span class="source-tag source-tag-off">Aucune source activée</span>`;
  };
  renderTags();
  // Enabled connectors join the built-in catalogs once their list has loaded.
  const anna = root.querySelector("[data-anna-guide]");
  const connectorsReady = connectorSources().then((extra) => {
    active.push(...extra.map((source) => [source.id, source]));
    renderTags();
    anna.hidden = !active.some(([id]) => id === "connector:anna");
  });

  const recentBox = root.querySelector("[data-recent-searches]");
  const renderRecent = () => {
    const recent = recentSearches();
    recentBox.hidden = !recent.length;
    recentBox.innerHTML = recent.length
      ? `<h2>Recherches récentes</h2>${recent.map((query) => `<button class="filter-chip" type="button" data-recent="${escapeHtml(query)}">${escapeHtml(query)}</button>`).join("")}<button class="text-link" type="button" data-recent-clear>Effacer</button>`
      : "";
  };
  recentBox.addEventListener("click", (event) => {
    if (event.target.closest("[data-recent-clear]")) {
      localStorage.removeItem(RECENT_KEY);
      return renderRecent();
    }
    const chip = event.target.closest("[data-recent]");
    if (chip) {
      form.elements.query.value = chip.dataset.recent;
      launch(chip.dataset.recent);
    }
  });
  // The last query stays in the field, ready to be searched again or edited.
  form.elements.query.value = recentSearches()[0] || "";
  renderRecent();
  // Downloads land in the chosen library folder (the first one by default).
  let roots = [];
  let rootId = "";
  apiGet("/api/library/roots").then((data) => {
    roots = data.roots || [];
    rootId = roots[0]?.id || "";
  }).catch(() => {});
  const rootPicker = () => roots.length > 1
    ? `<label class="search-root">Importer dans <select data-download-root>${roots.map((r) => `<option value="${escapeHtml(r.id)}"${r.id === rootId ? " selected" : ""}>${escapeHtml(r.name)}</option>`).join("")}</select></label>`
    : "";
  results.addEventListener("change", (event) => {
    if (event.target.matches("[data-download-root]")) rootId = event.target.value;
  });
  results.addEventListener("click", async (event) => {
    const button = event.target.closest("[data-download]");
    if (!button) return;
    const url = button.dataset.download;
    if (!rootId) return toast("Ajoute d’abord un dossier de bibliothèque dans les réglages.", "error");
    const set = (state) => {
      downloads.set(url, { state });
      button.outerHTML = downloadButton({ download: url, title: button.dataset.title, author: button.dataset.author });
      renderIcons(results);
    };
    set("busy");
    try {
      const report = await apiPost("/api/connectors/download", { url, title: button.dataset.title, author: button.dataset.author, root_id: rootId });
      toast(report.skipped ? "Ce livre est déjà dans ta bibliothèque (fichier identique)." : `Importé : ${report.relative_path}`, "success");
      downloads.set(url, { state: report.skipped ? "duplicate" : "done" });
    } catch (error) {
      downloads.set(url, { state: "error" });
      toast(error.message, "error");
    }
    const fresh = results.querySelector(`[data-download="${CSS.escape(url)}"]`);
    if (fresh) fresh.outerHTML = downloadButton({ download: url, title: button.dataset.title, author: button.dataset.author });
    renderIcons(results);
  });

  let searchId = 0;
  const runSearch = async (query, only) => {
    const chosen = active.filter(([id]) => !only || id === only);
    if (!chosen.length) {
      results.innerHTML = `<div class="empty-state"><strong>Aucune source activée</strong><p>Active au moins un catalogue pour lancer une recherche.</p><a class="button button-subtle" href="#sources" data-page="sources">Gérer les sources</a></div>`;
      return;
    }
    const id = ++searchId;
    const owned = new Set(((await loadCatalog().catch(() => null))?.items || []).map((item) => normalize(item.title)));
    const found = [];
    const failures = [];
    let pending = chosen.length;
    // Each catalog shows its results as soon as it answers; a slow one does not hold the others.
    const render = () => {
      if (id !== searchId) return;
      const warning = failures.length ? `<p class="search-warning">${escapeHtml(failures.join(", "))} n’a pas répondu. Réessaie plus tard ou vérifie ta connexion internet.</p>` : "";
      const waiting = pending ? ` · recherche en cours dans ${pending} catalogue${pending > 1 ? "s" : ""}…` : "";
      results.innerHTML = found.length
        ? `${warning}<p class="search-count">${found.length} résultat${found.length > 1 ? "s" : ""}${waiting}</p>${rootPicker()}<div class="search-results">${found.map((result) => resultCard(result, owned.has(normalize(result.title)))).join("")}</div>`
        : pending
          ? `${warning}<div class="empty-state">Recherche de « ${escapeHtml(query)} »…</div>`
          : `${warning}<div class="empty-state"><strong>Aucun résultat</strong><p>Essaie un autre titre, un auteur ou un ISBN.</p></div>`;
      renderIcons(results);
    };
    render();
    await Promise.all(chosen.map(async ([, source]) => {
      try {
        found.push(...(await source.search(query)));
      } catch {
        failures.push(source.name);
      }
      pending -= 1;
      render();
    }));
  };

  const launch = (query, only) => {
    rememberSearch(query);
    renderRecent();
    runSearch(query, only);
  };
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    const query = form.elements.query.value.trim();
    if (!query) return;
    // Anna's Archive blocks robots: the user's own browser opens the same search, the results come back by paste.
    if (!anna.hidden) {
      window.open(annaSearchUrl(query), "_blank", "noopener");
      anna.querySelector("[data-anna-open]").href = annaSearchUrl(query);
      anna.open = true;
    }
    launch(query);
  });

  const annaStatus = anna.querySelector("[data-anna-status]");
  const receiveAnna = async (html, query) => {
    annaStatus.textContent = "Lecture de la page…";
    try {
      const found = await importAnna(html, query);
      annaStatus.textContent = `${found.length} fiche${found.length > 1 ? "s" : ""} importée${found.length > 1 ? "s" : ""} depuis ton navigateur.`;
      form.elements.query.value = query;
      if (query) {
        anna.querySelector("[data-anna-open]").href = annaSearchUrl(query);
        runSearch(query);
      }
    } catch (error) {
      annaStatus.textContent = "";
      toast(error.message, "error");
    }
  };
  anna.querySelector("[data-anna-bookmarklet]").href = annaBookmarklet();
  anna.querySelector("[data-anna-bookmarklet]").addEventListener("click", (event) => {
    event.preventDefault();
    toast("Glisse ce lien dans ta barre de favoris, puis clique-le sur la page de résultats Anna.");
  });
  // Copying a results page puts its HTML on the clipboard, record links included; its plain text has none.
  anna.querySelector("[data-anna-paste]").addEventListener("paste", (event) => {
    event.preventDefault();
    const html = event.clipboardData?.getData("text/html");
    if (!html) return toast("Le presse-papiers ne contient pas la page avec ses liens : sur Anna, fais ⌘A puis ⌘C.", "error");
    receiveAnna(html, form.elements.query.value.trim());
  });
  anna.querySelector("[data-anna-file]").addEventListener("change", async (event) => {
    const file = event.target.files[0];
    event.target.value = "";
    if (file) receiveAnna(await file.text(), form.elements.query.value.trim());
  });
  // The bookmarklet opens `#search/anna-import=<json>` with the cards of the page; nothing leaves the machine.
  const marker = "#search/anna-import=";
  if (location.hash.startsWith(marker)) {
    const raw = location.hash.slice(marker.length);
    history.replaceState(history.state, "", "#search");
    connectorsReady.then(() => {
      let page;
      try {
        page = JSON.parse(decodeURIComponent(raw));
      } catch {
        return toast("Import Anna : la page envoyée par le favori est illisible.", "error");
      }
      anna.hidden = false;
      anna.open = true;
      let query = "";
      try { query = new URL(page.url).searchParams.get("q") || ""; } catch {}
      receiveAnna(page.html, query);
    });
  }
  root.querySelectorAll("[data-search-example]").forEach((button) => button.addEventListener("click", () => {
    form.elements.query.value = button.dataset.searchExample;
    launch(button.dataset.searchExample, button.dataset.searchSource);
  }));

  // The online search runs from lightnovels.js on the same form; this part lists the matches already in the library.
  novelForm?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const query = normalize(novelForm.elements.q.value);
    try {
      const { items = [] } = await loadCatalog();
      const novels = items.filter((item) => item.content_kind === "light_novel" && normalize(`${item.title} ${item.series} ${item.author}`).includes(query));
      novelResults.innerHTML = novels.length
        ? `<h3 class="search-count">Déjà dans ta bibliothèque</h3><div class="search-results">${novels.map((item) => `<a class="search-result" href="#library" data-page="library" data-library-focus="${escapeHtml(item.id)}"><span class="search-result-cover">${coverMarkup(item)}</span><div class="search-result-info"><strong>${escapeHtml(item.title)}</strong><small>${escapeHtml(item.author || item.series || "")}</small><span class="search-result-meta"><span class="badge badge-success">${item.copies.length} fichier${item.copies.length > 1 ? "s" : ""}</span></span></div></a>`).join("")}</div>`
        : "";
    } catch (error) {
      novelResults.innerHTML = `<div class="search-warning">${escapeHtml(error.message)}</div>`;
    }
  });
}

export function initializeSources() {
  const root = document.querySelector("#page-content");
  const summary = root.querySelector("#source-summary-count");
  if (!summary) return;
  initializeConnectors(root);
  const sources = enabledSources();
  const render = () => {
    const count = Object.values(sources).filter(Boolean).length;
    summary.textContent = `${count} source${count > 1 ? "s" : ""} activée${count > 1 ? "s" : ""}`;
    root.querySelectorAll("[data-source-toggle]").forEach((toggle) => {
      const on = sources[toggle.dataset.sourceToggle];
      toggle.classList.toggle("on", on);
      toggle.setAttribute("aria-checked", String(on));
      const pill = toggle.closest(".source-card").querySelector(".badge");
      pill.textContent = on ? "Activée" : "Désactivée";
      pill.className = `badge ${on ? "badge-success" : "badge-muted"}`;
    });
  };
  root.querySelectorAll("[data-source-toggle]").forEach((toggle) => toggle.addEventListener("click", () => {
    sources[toggle.dataset.sourceToggle] = !sources[toggle.dataset.sourceToggle];
    saveSources(sources);
    render();
  }));
  render();
}
