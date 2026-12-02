import { apiDelete, apiGet, apiPost, escapeHtml, formatSize, loadCatalog } from "./api.js";
import { confirmAction, toast, withBusy } from "./ui-kit.js";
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

  mountBackups();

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

const REASONS = { automatic: "Automatique", manual: "Manuelle", "before-restore": "Avant restauration" };

async function mountBackups() {
  const list = document.querySelector("#backup-list");
  const create = document.querySelector("[data-create-backup]");
  if (!list || !create) return;
  const load = async () => {
    try {
      const { backups } = await apiGet("/api/backups");
      list.innerHTML = backups.length
        ? backups.map((b) => {
            const files = Object.values(b.files);
            const size = formatSize(files.reduce((sum, f) => sum + f.size, 0));
            return `<div data-backup="${escapeHtml(b.id)}"><span><strong>${escapeHtml(REASONS[b.reason] || b.reason)} · ${escapeHtml(new Date(b.created * 1000).toLocaleString("fr-FR"))}</strong><small>${files.length} fichier${files.length > 1 ? "s" : ""} · ${escapeHtml(size)}</small></span><button class="button button-subtle" type="button" data-verify-backup>Vérifier</button><button class="button button-subtle" type="button" data-restore-backup>Restaurer</button></div>`;
          }).join("")
        : `<div><small>Aucune sauvegarde pour l’instant.</small></div>`;
    } catch (error) {
      list.innerHTML = `<div><small>${escapeHtml(error.message)}</small></div>`;
    }
  };
  create.addEventListener("click", () => withBusy(create, "Sauvegarde…", async () => {
    try {
      await apiPost("/api/backups");
      toast("Sauvegarde créée.");
      await load();
    } catch (error) {
      toast(error.message, "error");
    }
  }));
  list.addEventListener("click", async (event) => {
    const button = event.target.closest("[data-verify-backup], [data-restore-backup]");
    if (!button) return;
    const id = button.closest("[data-backup]").dataset.backup;
    try {
      if (button.hasAttribute("data-verify-backup")) {
        await withBusy(button, "Vérification…", () => apiPost("/api/backups/verify", { id }));
        toast("Sauvegarde intacte.");
      } else {
        const ok = await confirmAction({ title: "Restaurer cette sauvegarde ?", message: "Une sauvegarde de l’état actuel est faite d’abord, puis la configuration, les notes et le journal sont remplacés.", confirmLabel: "Restaurer", danger: true });
        if (!ok) return;
        await withBusy(button, "Restauration…", () => apiPost("/api/backups/restore", { id }));
        toast("Sauvegarde restaurée. Recharge Libris pour tout relire.");
        await load();
      }
    } catch (error) {
      toast(error.message, "error");
    }
  });
  await load();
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
