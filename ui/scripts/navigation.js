import { hydratePage } from "./components.js";
import { renderIcons } from "./icons.js";
import { updateThemeChoices } from "./theme.js";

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

export function initializeNavigation() {
  const content = document.querySelector("#page-content");

  async function navigate(page, updateHash = true) {
    const selected = pages[page] ? page : "dashboard";
    const response = await fetch(`/pages/${pages[selected].file}`);
    if (!response.ok)
      throw new Error(`Impossible de charger la page ${selected}.`);
    content.innerHTML = await response.text();
    renderIcons(content);
    document.querySelector("#page-title").textContent = pages[selected].title;
    document
      .querySelectorAll("[data-page]")
      .forEach((link) =>
        link.classList.toggle("active", link.dataset.page === selected),
      );
    if (updateHash && location.hash !== `#${selected}`)
      history.pushState({ page: selected }, "", `#${selected}`);
    hydratePage(selected);
    updateThemeChoices();
    renderIcons(content);
    content.focus({ preventScroll: true });
  }

  document.addEventListener("click", (event) => {
    const link = event.target.closest("[data-page]");
    if (link) {
      event.preventDefault();
      navigate(link.dataset.page);
    }
  });

  window.addEventListener("popstate", () =>
    navigate(location.hash.slice(1), false),
  );
  window.addEventListener("hashchange", () =>
    navigate(location.hash.slice(1), false),
  );
  navigate(location.hash.slice(1) || "dashboard", false).catch((error) => {
    content.innerHTML = `<section class="empty-state"><strong>Libris n’a pas pu charger cette page</strong><p>${error.message}</p></section>`;
  });
}
