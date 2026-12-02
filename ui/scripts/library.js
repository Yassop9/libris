import { apiGet, escapeHtml } from "./api.js";
import { renderIcons } from "./icons.js";

export async function initializeLibrary() {
  const root = document.querySelector("#page-content");
  const list = root?.querySelector("#library-books");
  const status = root?.querySelector("#library-status");
  const count = root?.querySelector("#library-count");
  const search = root?.querySelector("[data-library-search]");
  const detail = root?.querySelector("#library-current-book");
  if (!list || !status || !count || !search || !detail) return;

  try {
    const catalog = await apiGet("/api/library/catalog");
    const items = catalog.items || [];
    const sources = catalog.sources || [];
    const navigationCount = document.querySelector('[data-page="library"] .nav-count');
    if (navigationCount) navigationCount.textContent = items.length.toLocaleString("fr-FR");
    let kind = "all";
    let progress = "all";
    let view = "grid";
    let activeBook = null;

    status.innerHTML = sources.map((source) =>
      `<div class="library-source-state"><span class="status-dot ${source.available ? "online" : "muted"}"></span><span><strong>${escapeHtml(source.name)}</strong><small>${source.available ? `${source.issue_count ? `${source.issue_count} problème(s) · ` : ""}Source disponible` : "Dossier indisponible"}</small></span></div>`,
    ).join("");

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
    const formatSize = (bytes) => {
      if (!Number.isFinite(bytes)) return "";
      const units = ["o", "Ko", "Mo", "Go", "To"];
      let value = bytes;
      let index = 0;
      while (value >= 1024 && index < units.length - 1) { value /= 1024; index += 1; }
      return `${value.toLocaleString("fr-FR", { maximumFractionDigits: 1 })} ${units[index]}`;
    };
    const progressLabel = (value) => {
      if (!value) return "À lire";
      if (value.state === "finished") return "Terminé";
      if (value.state === "reading" && Number.isFinite(value.percent)) return `${Math.round(value.percent * 100)} % lu`;
      if (value.state === "reading") return "En cours";
      if (value.state === "unread") return "À lire";
      return "Progression inconnue";
    };
    const cover = (item) => item.cover_url
      ? `<img src="${escapeHtml(item.cover_url)}" alt="" loading="lazy" />`
      : `<span>${escapeHtml(item.title.slice(0, 1).toLocaleUpperCase("fr"))}</span>`;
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
    const copyRow = (copy) => `<article class="library-copy-row"><span class="library-copy-source"><span class="status-dot ${copy.source_kind === "vivlio" ? "online" : "muted"}"></span>${escapeHtml(copy.source_name)}</span><span class="library-copy-path"><strong>${escapeHtml(String(copy.relative_path).split(/[\\/]/).at(-1) || "Livre")}</strong><small>${escapeHtml(copy.relative_path)}</small></span><span class="library-copy-format">${escapeHtml(copy.relative_path.split(".").at(-1)?.toUpperCase() || "")}</span><span class="file-size">${formatSize(copy.size_bytes)}</span><span class="library-row-state">${escapeHtml(progressLabel(copy.progress))}</span></article>`;

    const render = () => {
      const filtered = filteredItems();
      const selected = activeBook && filtered.find((item) => item.id === activeBook);
      count.textContent = selected
        ? `${selected.copies.length.toLocaleString("fr-FR")} exemplaire${selected.copies.length > 1 ? "s" : ""}`
        : `${filtered.length.toLocaleString("fr-FR")} livre${filtered.length > 1 ? "s" : ""}`;
      if (selected) {
        detail.innerHTML = `<div class="library-work-heading"><button class="library-book-back" type="button" data-library-back>← Tous les livres</button><div><h2>${escapeHtml(selected.title)}</h2><small>${escapeHtml([selected.author, selected.series].filter(Boolean).join(" · "))}</small></div></div>`;
        list.className = "library-copy-list";
        list.innerHTML = selected.copies.map(copyRow).join("");
        return;
      }
      activeBook = null;
      detail.innerHTML = "";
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
    root.addEventListener("click", (event) => {
      const book = event.target.closest("[data-open-library-book]");
      if (book) activeBook = book.dataset.openLibraryBook;
      else if (event.target.closest("[data-library-back]")) activeBook = null;
      else return;
      render();
    });
    search.addEventListener("input", render);
    render();
  } catch (error) {
    status.innerHTML = `<div class="empty-state"><strong>Impossible de lire la bibliothèque</strong><p>${escapeHtml(error.message)}</p></div>`;
    list.innerHTML = "";
    count.textContent = "Catalogue indisponible";
  }
}
