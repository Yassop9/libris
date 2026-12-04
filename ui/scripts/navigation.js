import { hydratePage } from "./components.js";
import { renderIcons } from "./icons.js";
import { updateThemeChoices } from "./theme.js";
import { loadCatalog } from "./api.js";
import { refreshDeviceSummary } from "./device.js";
import { notFoundMarkup } from "./ui-kit.js";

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
  reader: { file: "reader.html", title: "Lecteur" },
};

let currentPage = null;
let currentParam = "";
let currentSub = "";
let paramListener = null;

/** Second part of the hash (`#library/<id>`), so a reload reopens the same view. */
export function routeParam() {
  return currentParam;
}

/** Third part (`#library/<id>/<volume>`). */
export function routeSub() {
  return currentSub;
}

/** The current page is told when only its parameter changes (no page reload). */
export function onRouteParam(listener) {
  paramListener = listener;
}

export function setRouteParam(page, param, sub = "") {
  const hash = [page, param && encodeURIComponent(param), param && sub && encodeURIComponent(sub)].filter(Boolean).join("/");
  if (location.hash !== `#${hash}`) location.hash = hash;
}

export function initializeNavigation() {
  const content = document.querySelector("#page-content");

  async function navigate(page, param = "", sub = "") {
    const selected = pages[page] ? page : "dashboard";
    currentParam = selected === page ? param : "";
    currentSub = selected === page ? sub : "";
    paramListener = null;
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
    const hash = location.hash.slice(1);
    const [page, ...rest] = hash.split("/");
    const [param = "", sub = ""] = rest.map((part) => decodeURIComponent(part));
    updateBackButton();
    if (pages[page] || !page) {
      if (page && page === currentPage && paramListener) {
        currentParam = param;
        currentSub = sub;
        paramListener(param, sub);
        return;
      }
      return navigate(page, param, sub);
    }
    // In-page anchors scroll instead of navigating.
    const target = document.getElementById(decodeURIComponent(hash));
    if (target && content.contains(target)) target.scrollIntoView({ behavior: "smooth", block: "start" });
    else showNotFound();
  }

  function showNotFound() {
    currentPage = null;
    paramListener = null;
    content.innerHTML = notFoundMarkup();
    document.querySelector("#page-title").textContent = "Page introuvable";
    document.title = "Page introuvable — Libris";
    document.querySelectorAll("[data-page]").forEach((link) => link.classList.remove("active"));
  }

  function updateBackButton() {
    if (!Number.isInteger(history.state?.depth)) {
      // A fresh entry: one step deeper than the page we came from.
      const depth = Number(sessionStorage.getItem("libris-depth"));
      history.replaceState({ depth: Number.isFinite(depth) && currentPage ? depth + 1 : 0 }, "");
    }
    sessionStorage.setItem("libris-depth", String(history.state.depth));
    const back = document.querySelector("[data-history-back]");
    if (back) back.disabled = history.state.depth <= 0;
  }

  document.addEventListener("click", (event) => {
    if (event.target.closest("[data-history-back]") && history.state?.depth > 0) history.back();
  });

  document.addEventListener("click", (event) => {
    const link = event.target.closest("[data-page]");
    if (!link) return;
    event.preventDefault();
    const page = link.dataset.page;
    const hash = link.dataset.libraryFocus ? `library/${encodeURIComponent(link.dataset.libraryFocus)}` : page;
    if (location.hash === `#${hash}`) navigate(page, link.dataset.libraryFocus || "");
    else location.hash = hash;
  });

  document.addEventListener("click", async (event) => {
    const button = event.target.closest("[data-refresh-page]");
    if (!button) return;
    button.disabled = true;
    button.classList.add("is-busy");
    try {
      await Promise.allSettled([loadCatalog({ force: true }), refreshDeviceSummary()]);
      await navigate(currentPage || "dashboard", currentParam, currentSub);
    } finally {
      button.disabled = false;
      button.classList.remove("is-busy");
    }
  });

  // The pages drawn from the catalog saved last time catch up with the rebuilt one,
  // unless the user is typing or in a dialog: the next page they open gets it anyway.
  document.addEventListener("libris:catalog-updated", () => {
    const page = currentPage || "dashboard";
    const busy = document.querySelector("dialog[open]") || content.querySelector("input:focus, textarea:focus, select:focus");
    if (["dashboard", "library"].includes(page) && !busy) navigate(page, currentParam, currentSub);
  });

  window.addEventListener("hashchange", route);
  route();
  loadCatalog().catch(() => {});
}
