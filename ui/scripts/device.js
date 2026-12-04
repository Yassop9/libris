import { apiGet, apiPost, escapeHtml, formatSize } from "./api.js";
import { confirmAction, toast, withBusy } from "./ui-kit.js";
import { renderRakuyomi } from "./rakuyomi.js";
import { mountRetrieve } from "./device-retrieve.js";
import { mountDeviceTools } from "./device-tools.js";

/** Shown when a mounted volume stopped answering (the server gave up after a few seconds). */
export const UNRESPONSIVE = "La Vivlio (ou un disque branché) ne répond pas. Éjecte-la dans le Finder ; si l’éjection reste bloquée, débranche-la puis rebranche-la, attends qu’elle réapparaisse et clique Actualiser.";

export async function refreshDeviceSummary() {
  const label = document.querySelector("#vivlio-status-label");
  if (!label) return;
  const dot = document.querySelector("#vivlio-status-dot");
  const volume = document.querySelector("#vivlio-volume-label");
  const disks = document.querySelector("#sidebar-disks");
  // The reader state shows as soon as it is known; disk space can wait for a long catalog build.
  const storageRequest = apiGet("/api/library/storage");
  const [device] = await Promise.allSettled([apiGet("/api/device")]);
  if (device.status === "fulfilled") {
    const connected = device.value.connected;
    label.textContent = connected ? "Vivlio branchée" : device.value.unresponsive ? "Vivlio ne répond pas" : "Vivlio débranchée";
    label.title = !connected && device.value.unresponsive ? UNRESPONSIVE : "";
    dot?.classList.toggle("online", connected);
    dot?.classList.toggle("muted", !connected);
    volume.textContent = connected ? device.value.name || "USB" : "";
  } else {
    label.textContent = "État de la liseuse indisponible";
  }
  const [storage] = await Promise.allSettled([storageRequest]);
  disks.innerHTML = storage.status === "fulfilled" && storage.value.disks.length
    ? storage.value.disks.map(diskRow).join("")
    : `<li class="disk-empty">${storage.status === "fulfilled" ? "Aucun disque à afficher" : "Espace disque indisponible"}</li>`;
}

function diskRow(disk) {
  const used = disk.total_bytes ? Math.round((disk.used_bytes / disk.total_bytes) * 100) : 0;
  const level = used >= 95 ? " critical" : used >= 85 ? " warning" : "";
  return `<li class="disk-row" title="${escapeHtml(`${disk.name} : ${formatSize(disk.used_bytes)} utilisés sur ${formatSize(disk.total_bytes)} (${used} %)`)}">
    <div class="disk-meta"><span>${escapeHtml(disk.name)}</span><small>${formatSize(disk.free_bytes)} libres</small></div>
    <div class="storage-track${level}" role="meter" aria-label="${escapeHtml(disk.name)}" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${used}"><span style="width:${used}%"></span></div>
  </li>`;
}

const ROW_CAP = 200;
const norm = (text) => text.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "");
const topFolder = (path) => (path.includes("/") ? path.split("/")[0] : "Racine");
const parentPath = (path) => path.split("/").slice(0, -1).join("/");

function fileRow(file) {
  const folder = parentPath(file.relative_path);
  return `<div><span class="file-type">${escapeHtml(file.extension.toUpperCase())}</span><span><strong>${escapeHtml(file.title)}</strong>${folder ? `<small>${escapeHtml(folder)}</small>` : ""}</span><span class="file-size">${formatSize(file.size_bytes)}</span></div>`;
}

// Groups are <details>; rows are only built when a group is opened.
function mountFiles(files) {
  const fold = document.querySelector("#device-files");
  const box = document.querySelector("#device-books");
  const query = document.querySelector("#device-files-query");
  document.querySelector("#device-files-count").textContent = files.length.toLocaleString("fr-FR");
  const paint = () => {
    const needle = norm(query.value.trim());
    const groups = new Map();
    for (const file of files) {
      if (needle && !norm(`${file.title} ${file.relative_path}`).includes(needle)) continue;
      const key = topFolder(file.relative_path);
      if (!groups.has(key)) groups.set(key, []);
      groups.get(key).push(file);
    }
    if (!groups.size) {
      box.innerHTML = `<div class="empty-state"><p>${files.length ? "Aucun fichier ne correspond." : "Aucun livre trouvé dans Livres/."}</p></div>`;
      return;
    }
    const sorted = [...groups].sort((x, y) => x[0].localeCompare(y[0], "fr"));
    box.innerHTML = "";
    for (const [name, items] of sorted) {
      const group = document.createElement("details");
      group.className = "files-group";
      group.innerHTML = `<summary><strong>${escapeHtml(name)}</strong><span class="badge badge-muted">${items.length.toLocaleString("fr-FR")}</span></summary><div class="file-list"></div>`;
      const fill = () => {
        const list = group.querySelector(".file-list");
        if (list.childElementCount) return;
        list.innerHTML = items.slice(0, ROW_CAP).map(fileRow).join("")
          + (items.length > ROW_CAP ? `<div><small>${(items.length - ROW_CAP).toLocaleString("fr-FR")} autres : affine la recherche.</small></div>` : "");
      };
      group.addEventListener("toggle", () => group.open && fill());
      box.append(group);
      if (needle && sorted.length <= 3) group.open = true;
    }
  };
  let timer;
  query.addEventListener("input", () => { clearTimeout(timer); timer = setTimeout(paint, 150); });
  fold.addEventListener("toggle", () => { if (fold.open && !box.childElementCount) paint(); }, { once: false });
}

export async function initializeDevicePage() {
  const overview = document.querySelector("#device-overview");
  if (!overview) return;
  overview.innerHTML = `<div class="empty-state">Lecture de la liseuse…</div>`;
  try {
    const [device, inventory] = await Promise.all([apiGet("/api/device"), apiGet("/api/library")]);
    const files = inventory.roots.find((root) => root.root.kind === "vivlio")?.files || [];
    if (device.connected) {
      const used = device.total_bytes && device.free_bytes != null ? Math.max(0, 100 - (device.free_bytes / device.total_bytes) * 100) : 0;
      overview.innerHTML = `<div class="device-copy"><div class="device-status"><span class="status-dot online"></span> Connectée</div><h2>${escapeHtml(device.name || "Vivlio")}</h2><p>${files.length.toLocaleString("fr-FR")} livres dans Livres/</p></div><div class="device-space"><strong>${device.free_bytes == null ? "—" : formatSize(device.free_bytes)}</strong><span>libres${device.total_bytes == null ? "" : ` sur ${formatSize(device.total_bytes)}`}</span><div class="storage-track" role="img" aria-label="${Math.round(used)} % utilisés"><span style="width:${used}%"></span></div></div>`;
    } else if (device.unresponsive) {
      overview.innerHTML = `<div class="empty-state"><strong>La liseuse ne répond pas</strong><p>${escapeHtml(UNRESPONSIVE)}</p></div>`;
    } else {
      overview.innerHTML = `<div class="empty-state"><strong>Vivlio non détectée</strong><p>Branche-la en USB ou choisis son dossier dans Paramètres.</p><a class="text-link" href="#settings" data-page="settings">Ouvrir les paramètres</a></div>`;
    }
    mountFiles(files);
  } catch (error) {
    overview.innerHTML = `<div class="empty-state"><strong>Lecture impossible</strong><p>${escapeHtml(error.message)}</p></div>`;
  }
  // Independent sections: a slow reader listing must not hold back the plugins.
  await Promise.all([mountRetrieve(), mountDeviceTools(), renderPlugins().then(renderRakuyomi)]);
}

const shorten = (text = "", max = 90) => (text.length > max ? `${text.slice(0, max - 1)}…` : text);
const pluginKey = (name) => name.replace(/\.koplugin$/, "");

function pluginRow({ title, version, description, enabled, actions = "" }) {
  const badge = enabled == null ? "" : `<span class="badge ${enabled ? "badge-success" : "badge-muted"}">${enabled ? "Activée" : "Désactivée"}</span>`;
  return `<div class="plugin-row"><span><strong>${escapeHtml(title)}${version ? ` <small>v${escapeHtml(version)}</small>` : ""}</strong><small>${escapeHtml(shorten(description))}</small></span><div class="plugin-actions">${badge}${actions}</div></div>`;
}

async function renderPlugins() {
  const installedBox = document.querySelector("#device-plugins");
  const availableBox = document.querySelector("#device-plugins-available");
  const backupsBox = document.querySelector("#device-plugins-backups");
  if (!installedBox || !availableBox || !backupsBox) return;
  const empty = (text) => `<div class="empty-state"><p>${escapeHtml(text)}</p></div>`;
  let catalog, installed, backups;
  installedBox.innerHTML = empty("Lecture des extensions…");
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
        const toggle = `<button class="button button-subtle" type="button" data-plugin-toggle="${escapeHtml(plugin.name)}" data-enabled="${plugin.enabled}">${plugin.enabled ? "Désactiver" : "Activer"}</button>`;
        const actions = match
          ? `${toggle}<button class="button" type="button" data-plugin-update="${escapeHtml(match.name)}">Mettre à jour</button><button class="button button-danger" type="button" data-plugin-remove="${escapeHtml(match.name)}">Désinstaller</button>`
          : toggle;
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
  act("[data-plugin-toggle]", (button) => call(button, "…", "/api/device/plugins/enable", { name: button.dataset.pluginToggle, enabled: button.dataset.enabled !== "true" }, (r) => `${r.name} ${r.enabled ? "activée" : "désactivée"} (réglages sauvegardés). Redémarre KOReader pour appliquer.`));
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
