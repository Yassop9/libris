import { initializeNavigation } from "./navigation.js";
import { initializeTheme } from "./theme.js";
import { renderIcons } from "./icons.js";
import { refreshDeviceSummary } from "./device.js";
import { initializeAppExtras } from "./app-extras.js";

async function mount(selector, path) {
  const response = await fetch(path);
  if (!response.ok) throw new Error(`Composant introuvable : ${path}`);
  document.querySelector(selector).innerHTML = await response.text();
}

const sidebarKey = "libris-sidebar";
// Set before the first paint so a collapsed sidebar does not animate in on load.
if (localStorage.getItem(sidebarKey) === "collapsed") document.documentElement.dataset.sidebar = "collapsed";

// Collapses the sidebar to an icon rail; the choice survives restarts.
function initializeSidebarToggle() {
  const toggle = document.querySelector("[data-sidebar-toggle]");
  const apply = (collapsed) => {
    document.documentElement.dataset.sidebar = collapsed ? "collapsed" : "expanded";
    const text = collapsed ? "Déplier le menu" : "Replier le menu";
    toggle.setAttribute("aria-expanded", String(!collapsed));
    toggle.setAttribute("aria-label", text);
    toggle.title = text;
  };
  // Icon-only links still need a visible name on hover.
  document.querySelectorAll(".primary-nav a, .settings-link").forEach((link) => {
    if (!link.title) link.title = link.textContent.trim().replace(/\s+/g, " ");
  });
  apply(localStorage.getItem(sidebarKey) === "collapsed");
  toggle.addEventListener("click", () => {
    const collapsed = document.documentElement.dataset.sidebar !== "collapsed";
    localStorage.setItem(sidebarKey, collapsed ? "collapsed" : "expanded");
    apply(collapsed);
  });
}

try {
  await Promise.all([
    mount("#sidebar-mount", "/components/sidebar.html"),
    mount("#topbar-mount", "/components/topbar.html"),
  ]);
  renderIcons(document);
  initializeTheme();
  initializeSidebarToggle();
  initializeNavigation();
  refreshDeviceSummary();
  initializeAppExtras();
} catch (error) {
  document.querySelector("#page-content").innerHTML =
    `<section class="empty-state"><strong>Libris n’a pas pu démarrer</strong><p>${error.message}</p></section>`;
}
