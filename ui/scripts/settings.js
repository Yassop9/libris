import { apiDelete, apiGet, apiPost, escapeHtml, loadCatalog } from "./api.js";
import { renderIcons } from "./icons.js";
import { refreshDeviceSummary } from "./device.js";

export async function initializeSettings() {
  const list = document.querySelector("#library-roots");
  const addButton = document.querySelector("[data-add-library-root]");
  if (!list || !addButton) return;

  const sectionLinks = document.querySelectorAll("[data-scroll-to]");
  sectionLinks.forEach((link) => link.addEventListener("click", () => {
    document.getElementById(link.dataset.scrollTo)?.scrollIntoView({ behavior: "smooth", block: "start" });
    sectionLinks.forEach((item) => item.classList.toggle("selected", item === link));
  }));

  async function renderRoots() {
    const data = await apiGet("/api/library/roots");
    list.innerHTML = data.roots.length
      ? data.roots
          .map(
            (root) =>
              `<div><span class="file-type" data-icon="folder" aria-hidden="true"></span><span><strong>${escapeHtml(root.name)}</strong><small>${escapeHtml(root.path)}</small></span><button class="button button-subtle" type="button" data-remove-library-root="${escapeHtml(root.id)}">Retirer</button></div>`,
          )
          .join("")
      : `<div><span><strong>Aucun dossier ajouté</strong><small>Ajoute le dossier de ta bibliothèque ou d’un disque externe.</small></span></div>`;
    renderIcons(list);
    list.querySelectorAll("[data-remove-library-root]").forEach((button) => {
      button.addEventListener("click", async () => {
        try {
          button.disabled = true;
          await apiDelete("/api/library/roots", { id: button.dataset.removeLibraryRoot });
          loadCatalog({ force: true }).catch(() => {});
          await renderRoots();
        } catch (error) {
          showMessage(list, error.message);
        }
      });
    });
  }

  addButton.addEventListener("click", async () => {
    addButton.disabled = true;
    try {
      const result = await apiPost("/api/library/roots/select");
      if (!result.cancelled) {
        loadCatalog({ force: true }).catch(() => {});
        await renderRoots();
      }
    } catch (error) {
      showMessage(list, error.message);
    } finally {
      addButton.disabled = false;
    }
  });

  const selectDevice = document.querySelector("[data-select-vivlio]");
  const deviceStatus = document.querySelector("#device-settings-status");
  const pluginList = document.querySelector("#device-plugins");
  selectDevice?.addEventListener("click", async () => {
    selectDevice.disabled = true;
    try {
      const result = await apiPost("/api/device/select");
      if (result.cancelled) return;
      deviceStatus.textContent = result.path || "Vivlio détectée";
      loadCatalog({ force: true }).catch(() => {});
      await refreshDeviceSummary();
      renderPlugins(await apiGet("/api/device/plugins"));
    } catch (error) {
      showMessage(deviceStatus, error.message);
    } finally {
      selectDevice.disabled = false;
    }
  });

  try {
    await renderRoots();
    const [device, pluginData] = await Promise.all([
      apiGet("/api/device"),
      apiGet("/api/device/plugins"),
    ]);
    deviceStatus.textContent = device.connected
      ? `${device.name || "Vivlio"} · ${device.path}`
      : "Aucune liseuse détectée. Branche-la ou choisis son dossier.";
    renderPlugins(pluginData);
  } catch (error) {
    showMessage(list, error.message);
  }
}

function renderPlugins(data) {
  const list = document.querySelector("#device-plugins");
  if (!list) return;
  if (!data.connected) {
    list.innerHTML = `<div><small>Branche la Vivlio pour afficher les plugins installés.</small></div>`;
    return;
  }
  list.innerHTML = data.plugins.length
    ? data.plugins.map((plugin) => `<div><span class="file-type" aria-hidden="true">KO</span><span><strong>${escapeHtml(plugin.name)}</strong><small>${plugin.enabled ? "Activé" : "Désactivé"}</small></span>${plugin.repository ? `<a class="text-link" href="${escapeHtml(plugin.repository)}" target="_blank" rel="noopener noreferrer">Dépôt <span aria-hidden="true">↗</span></a>` : `<small>Dépôt inconnu</small>`}</div>`).join("")
    : `<div><small>Aucun plugin trouvé dans applications/koreader/plugins.</small></div>`;
}

function showMessage(root, message) {
  root.innerHTML = `<div class="empty-state"><strong>Action impossible</strong><p>${escapeHtml(message)}</p></div>`;
}
