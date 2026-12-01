import { apiGet, escapeHtml } from "./api.js";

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
    if (device.total_bytes && device.free_bytes != null) {
      const used = Math.max(0, 100 - (device.free_bytes / device.total_bytes) * 100);
      bar.style.width = `${used}%`;
    }
  } catch (error) {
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

  refresh?.addEventListener("click", render);
  await render();
}

function formatSize(bytes) {
  if (!Number.isFinite(bytes)) return "";
  const units = ["o", "Ko", "Mo", "Go", "To"];
  let value = bytes;
  let index = 0;
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024;
    index += 1;
  }
  return `${value.toLocaleString("fr-FR", { maximumFractionDigits: 1 })} ${units[index]}`;
}
