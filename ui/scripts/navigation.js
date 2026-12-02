import { hydratePage } from "./components.js";
import { renderIcons } from "./icons.js";
import { updateThemeChoices } from "./theme.js";
import { loadCatalog } from "./api.js";
import { refreshDeviceSummary } from "./device.js";

const pages = {
  dashboard: { file: "dashboard.html", title: "Tableau de bord" },
  library: { file: "library.html", title: "Bibliothèque" },
  device: { file: "device.html", title: "Ma Vivlio" },
  activity: { file: "activity.html", title: "Activité" },
  search: { file: "search.html", title: "Rechercher des livres" },
  statistics: { file: "statistics.html", title: "Statistiques" },
  help: { file: "help.html", title: "Centre d’aide" },
  suwayomi: { file: "suwayomi.html", title: "Suwayomi" },
  sources: { file: "sources.html", title: "Sources" },
  settings: { file: "settings.html", title: "Paramètres" },
};

let currentPage = null;

export function initializeNavigation() {
  const content = document.querySelector("#page-content");

  async function navigate(page) {
    const selected = pages[page] ? page : "dashboard";
    try {
      const response = await fetch(`/pages/${pages[selected].file}`);
      if (!response.ok) throw new Error(`Impossible de charger la page ${selected}.`);
      content.innerHTML = await response.text();
    } catch (error) {
      content.innerHTML = `<section class="empty-state"><strong>Libris n’a pas pu charger cette page</strong><p>${error.message}</p></section>`;
      return;
    }
    currentPage = selected;
    document.querySelector("#page-title").textContent = pages[selected].title;
    document.title = `${pages[selected].title} — Libris`;
    document
      .querySelectorAll("[data-page]")
      .forEach((link) => link.classList.toggle("active", link.dataset.page === selected));
    renderIcons(content);
    hydratePage(selected);
    updateThemeChoices();
    content.scrollTop = 0;
    window.scrollTo(0, 0);
    content.focus({ preventScroll: true });
  }

  // The hash is the single source of truth: links and buttons only change it.
  function route() {
    const hash = decodeURIComponent(location.hash.slice(1));
    if (pages[hash] || !hash) return navigate(hash);
    // In-page anchors (settings sections, help topics) scroll instead of navigating.
    const target = document.getElementById(hash);
    if (target && content.contains(target)) target.scrollIntoView({ behavior: "smooth", block: "start" });
    else navigate("dashboard");
  }

  document.addEventListener("click", (event) => {
    const link = event.target.closest("[data-page]");
    if (!link) return;
    event.preventDefault();
    const page = link.dataset.page;
    if (link.dataset.libraryFocus) sessionStorage.setItem("libris-library-focus", link.dataset.libraryFocus);
    if (location.hash === `#${page}`) navigate(page);
    else location.hash = page;
  });

  document.addEventListener("click", async (event) => {
    const button = event.target.closest("[data-refresh-page]");
    if (!button) return;
    button.disabled = true;
    button.classList.add("is-busy");
    try {
      await Promise.allSettled([loadCatalog({ force: true }), refreshDeviceSummary()]);
      await navigate(currentPage || "dashboard");
    } finally {
      button.disabled = false;
      button.classList.remove("is-busy");
    }
  });

  window.addEventListener("hashchange", route);
  route();
  loadCatalog().catch(() => {});
}
