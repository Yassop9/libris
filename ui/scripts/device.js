import { apiGet, apiPost, escapeHtml, formatSize } from "./api.js";
import { confirmAction, toast, withBusy } from "./ui-kit.js";

export async function refreshDeviceSummary() {
  const label = document.querySelector("#vivlio-status-label");
  if (!label) return;
  const dot = document.querySelector("#vivlio-status-dot");
  const space = document.querySelector("#vivlio-space-label");
  const volume = document.querySelector("#vivlio-volume-label");
  const bar = document.querySelector("#vivlio-space-bar");
  try {
    const device = await apiGet("/api/device");
    label.textContent = device.connected ? "Vivlio branchée" : "Vivlio débranchée";
    dot?.classList.toggle("online", device.connected);
    dot?.classList.toggle("muted", !device.connected);
    volume.textContent = device.name || "USB";
    space.textContent = device.free_bytes == null ? "Espace indisponible" : `${formatSize(device.free_bytes)} libres`;
    const used = device.total_bytes && device.free_bytes != null
      ? Math.max(0, 100 - (device.free_bytes / device.total_bytes) * 100) : 0;
    bar.style.width = `${used}%`;
  } catch {
    label.textContent = "État de la liseuse indisponible";
    space.textContent = "";
  }
}

export async function initializeDevicePage() {
  const overview = document.querySelector("#device-overview");
  const list = document.querySelector("#device-books");
  const refresh = document.querySelector("[data-refresh-device]");
  if (!overview || !list) return;

  const render = async () => {
    overview.innerHTML = `<div class="empty-state">Lecture de la liseuse…</div>`;
    list.innerHTML = "";
    try {
      const [device, inventory] = await Promise.all([
        apiGet("/api/device"),
        apiGet("/api/library"),
      ]);
      const source = inventory.roots.find((root) => root.root.kind === "vivlio");
      const files = source?.files || [];
      overview.innerHTML = device.connected
        ? `<div class="device-copy"><div class="device-status"><span class="status-dot online"></span> Connectée</div><h2>${escapeHtml(device.name || "Vivlio")}</h2><p>${escapeHtml(device.path)}</p><p>${files.length.toLocaleString("fr-FR")} livres détectés dans Livres/</p></div><div class="device-space"><strong>${device.free_bytes == null ? "—" : formatSize(device.free_bytes)}</strong><span>espace disponible</span>${device.total_bytes == null ? "" : `<small>sur ${formatSize(device.total_bytes)}</small>`}</div>`
        : `<div class="empty-state"><strong>Vivlio non détectée</strong><p>Branche-la en USB ou choisis son dossier dans Paramètres.</p><a class="text-link" href="#settings" data-page="settings">Ouvrir les paramètres</a></div>`;
      list.innerHTML = files.length
        ? files
            .slice(0, 100)
            .map((file) => `<div><span class="file-type">${escapeHtml(file.extension.toUpperCase())}</span><span><strong>${escapeHtml(file.title)}</strong><small>${escapeHtml(file.series)} · ${escapeHtml(file.relative_path)}</small></span><span class="file-size">${formatSize(file.size_bytes)}</span></div>`)
            .join("")
        : `<div class="empty-state"><p>Aucun livre trouvé dans Livres/.</p></div>`;
      if (files.length > 100) list.insertAdjacentHTML("beforeend", `<div><small>${(files.length - 100).toLocaleString("fr-FR")} autres fichiers sont visibles dans Bibliothèque.</small></div>`);
    } catch (error) {
      overview.innerHTML = `<div class="empty-state"><strong>Lecture impossible</strong><p>${escapeHtml(error.message)}</p></div>`;
    }
  };

  refresh?.addEventListener("click", () => { render(); renderPlugins(); });
  await render();
  await renderPlugins();
}

const shorten = (text = "", max = 90) => (text.length > max ? `${text.slice(0, max - 1)}…` : text);
const pluginKey = (name) => name.replace(/\.koplugin$/, "");

function pluginRow({ title, version, description, enabled, actions = "" }) {
  const badge = enabled == null ? "" : `<span class="status-pill ${enabled ? "success-pill" : "muted-pill"}">${enabled ? "Activée" : "Désactivée"}</span>`;
  return `<div class="plugin-row"><span><strong>${escapeHtml(title)}${version ? ` <small>v${escapeHtml(version)}</small>` : ""}</strong><small>${escapeHtml(shorten(description))}</small></span><div class="plugin-actions">${badge}${actions}</div></div>`;
}

async function renderPlugins() {
  const installedBox = document.querySelector("#device-plugins");
  const availableBox = document.querySelector("#device-plugins-available");
  const backupsBox = document.querySelector("#device-plugins-backups");
  if (!installedBox || !availableBox || !backupsBox) return;
  const empty = (text) => `<div class="empty-state"><p>${escapeHtml(text)}</p></div>`;
  let catalog, installed, backups;
  try {
    [catalog, installed, backups] = await Promise.all([
      apiGet("/api/device/plugins/catalog"),
      apiGet("/api/device/plugins"),
      apiGet("/api/device/plugins/backups"),
    ]);
  } catch (error) {
    installedBox.innerHTML = empty(error.message);
    availableBox.innerHTML = "";
    backupsBox.innerHTML = "";
    return;
  }
  if (!catalog.connected) {
    const note = empty("Branche la Vivlio pour gérer ses extensions.");
    installedBox.innerHTML = note;
    availableBox.innerHTML = "";
    backupsBox.innerHTML = empty("Aucune sauvegarde disponible.");
    return;
  }
  const known = new Map(catalog.plugins.map((plugin) => [pluginKey(plugin.name), plugin]));
  installedBox.innerHTML = installed.plugins.length
    ? installed.plugins.map((plugin) => {
        const match = known.get(plugin.name);
        const actions = match
          ? `<button class="button" type="button" data-plugin-update="${escapeHtml(match.name)}">Mettre à jour</button><button class="button button-danger" type="button" data-plugin-remove="${escapeHtml(match.name)}">Désinstaller</button>`
          : "";
        return pluginRow({ title: plugin.name, version: plugin.version, description: plugin.description || match?.description, enabled: plugin.enabled, actions });
      }).join("")
    : empty("Aucune extension installée. Ajoute-en une ci-dessous.");
  const missing = catalog.plugins.filter((plugin) => !plugin.installed);
  availableBox.innerHTML = missing.length
    ? missing.map((plugin) => pluginRow({ title: pluginKey(plugin.name), description: plugin.description, actions: `<button class="button button-primary" type="button" data-plugin-install="${escapeHtml(plugin.name)}">Installer</button>` })).join("")
    : empty("Toutes les extensions connues sont installées.");
  backupsBox.innerHTML = backups.backups.length
    ? backups.backups.map((backup) => pluginRow({ title: pluginKey(backup.plugin), version: backup.version, description: backup.created, actions: `<button class="button" type="button" data-plugin-restore="${escapeHtml(backup.id)}">Restaurer</button>` })).join("")
    : empty("Aucune sauvegarde pour l’instant.");

  const act = (selector, run) => document.querySelectorAll(selector).forEach((button) => button.addEventListener("click", () => run(button)));
  const call = async (button, busy, path, body, done) => {
    try {
      const result = await withBusy(button, busy, () => apiPost(path, body));
      toast(done(result));
      await renderPlugins();
    } catch (error) {
      toast(error.message, "error");
    }
  };
  const install = (button, label) => call(button, "Téléchargement…", "/api/device/plugins/install", { name: button.dataset.pluginInstall || button.dataset.pluginUpdate }, (r) => r.message || label);
  act("[data-plugin-install]", (button) => install(button, "Extension installée."));
  act("[data-plugin-update]", async (button) => {
    if (await confirmAction({ title: "Mettre à jour l’extension ?", message: "L’ancienne version est sauvegardée avant le remplacement.", confirmLabel: "Mettre à jour" })) install(button, "Extension mise à jour.");
  });
  act("[data-plugin-remove]", async (button) => {
    const name = button.dataset.pluginRemove;
    if (await confirmAction({ title: `Désinstaller ${pluginKey(name)} ?`, message: "L’extension est retirée de la liseuse et sauvegardée : tu pourras la restaurer.", confirmLabel: "Désinstaller", danger: true })) call(button, "Suppression…", "/api/device/plugins/uninstall", { name }, () => "Extension désinstallée (sauvegarde créée).");
  });
  act("[data-plugin-restore]", async (button) => {
    if (await confirmAction({ title: "Restaurer cette sauvegarde ?", message: "Une version déjà installée sera remplacée (et sauvegardée).", confirmLabel: "Restaurer", danger: true })) call(button, "Restauration…", "/api/device/plugins/restore", { id: button.dataset.pluginRestore }, (r) => r.message || "Sauvegarde restaurée.");
  });
}
