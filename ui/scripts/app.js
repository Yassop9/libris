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

try {
  await Promise.all([
    mount("#sidebar-mount", "/components/sidebar.html"),
    mount("#topbar-mount", "/components/topbar.html"),
  ]);
  renderIcons(document);
  initializeTheme();
  initializeNavigation();
  refreshDeviceSummary();
  initializeAppExtras();
} catch (error) {
  document.querySelector("#page-content").innerHTML =
    `<section class="empty-state"><strong>Libris n’a pas pu démarrer</strong><p>${error.message}</p></section>`;
}
