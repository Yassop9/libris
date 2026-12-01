import { books, metrics, recentActivity } from "./data/demo.js";
import { initializeLibrary } from "./library.js";
import { initializeDevicePage } from "./device.js";
import { initializeSettings } from "./settings.js";
import { initializeStatistics } from "./statistics.js";

function escapeHtml(value) {
  return String(value).replace(
    /[&<>"']/g,
    (char) =>
      ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[
        char
      ],
  );
}

export function metricCard(metric) {
  return `<article class="metric-card"><div class="metric-card-heading"><span class="metric-label">${escapeHtml(metric.label)}</span><span class="metric-icon ${escapeHtml(metric.tone)}" data-icon="${escapeHtml(metric.icon)}" aria-hidden="true"></span></div><strong>${escapeHtml(metric.value)}</strong><span class="metric-foot">${escapeHtml(metric.detail)}</span></article>`;
}

export function bookCard(book, compact = false) {
  const progress = Math.max(0, Math.min(100, Number(book.progress) || 0));
  return `<article class="book-card ${compact ? "book-card-compact" : ""}"><div class="book-cover ${escapeHtml(book.cover)}" aria-hidden="true">${escapeHtml(book.initial)}</div><div class="book-info"><strong title="${escapeHtml(book.title)}">${escapeHtml(book.title)}</strong><small>${escapeHtml(book.author)}</small><span class="book-state">${escapeHtml(book.kind)}</span>${progress ? `<div class="book-progress" aria-label="Progression : ${progress} %"><i style="width:${progress}%"></i></div><span class="book-state">${progress} % · En cours</span>` : `<span class="book-state">${escapeHtml(book.added)}</span>`}</div></article>`;
}

function activityRow(item) {
  return `<div class="recent-row"><span class="activity-icon" data-icon="${escapeHtml(item.icon)}" aria-hidden="true"></span><span class="recent-copy"><strong>${escapeHtml(item.title)}</strong><small>${escapeHtml(item.detail)}</small></span><span class="recent-date">${escapeHtml(item.time)}</span></div>`;
}

export function hydratePage(page) {
  if (page === "library") initializeLibrary();
  if (page === "device") initializeDevicePage();
  if (page === "settings") initializeSettings();
  if (page === "statistics") initializeStatistics();

  if (page === "search") {
    const root = document.querySelector("#page-content");
    const buttons = root.querySelectorAll("[data-search-mode]");
    const panels = root.querySelectorAll("[data-search-panel]");

    buttons.forEach((button) => {
      button.addEventListener("click", () => {
        buttons.forEach((item) => {
          const selected = item === button;
          item.classList.toggle("active", selected);
          item.setAttribute("aria-pressed", String(selected));
        });
        panels.forEach((panel) => {
          panel.hidden = panel.dataset.searchPanel !== button.dataset.searchMode;
        });
      });
    });
  }

  if (page === "dashboard") {
    document.querySelector("#dashboard-metrics").innerHTML = metrics
      .map(metricCard)
      .join("");
    document.querySelector("#continue-reading").innerHTML = books
      .filter((book) => book.progress > 0)
      .map((book) => bookCard(book, true))
      .join("");
    document.querySelector("#recent-books").innerHTML = recentActivity
      .map(activityRow)
      .join("");
  }

  if (page === "library") {
    const list = document.querySelector("#library-books");
    const search = document.querySelector("[data-library-search]");
    const render = (query = "") => {
      const filtered = books.filter((book) =>
        `${book.title} ${book.author}`
          .toLocaleLowerCase("fr")
          .includes(query.toLocaleLowerCase("fr")),
      );
      list.innerHTML = filtered.length
        ? filtered.map((book) => bookCard(book)).join("")
        : `<div class="empty-state"><span data-icon="magnifying-glass" aria-hidden="true"></span><strong>Aucun livre trouvé</strong><p>Essaie avec un autre titre ou auteur.</p></div>`;
      document.querySelector("#library-count").textContent =
        `${filtered.length} livre${filtered.length > 1 ? "s" : ""}`;
    };
    render();
    search.addEventListener("input", () => render(search.value.trim()));
  }
}
