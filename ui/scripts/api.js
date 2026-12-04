export async function apiGet(path) {
  return request(path, { method: "GET" });
}

export async function apiPost(path, body = {}) {
  return request(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
}

/** Raw bytes upload (large binary files such as backups). */
export async function apiPostBytes(path, bytes) {
  return request(path, { method: "POST", headers: { "Content-Type": "application/octet-stream" }, body: bytes });
}

export async function apiDelete(path, body = {}) {
  return request(path, {
    method: "DELETE",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
}

async function request(path, options) {
  const response = await fetch(path, options);
  const data = await response.json();
  if (!response.ok) throw new Error(data.error || "La requête a échoué.");
  return data;
}

export function escapeHtml(value) {
  return String(value).replace(
    /[&<>"']/g,
    (char) =>
      ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[
        char
      ],
  );
}

let catalogRequest = null;
let launched = false;

function showCatalogCount(catalog) {
  const count = document.querySelector('[data-page="library"] .nav-count');
  if (count) count.textContent = (catalog.items || []).length.toLocaleString("fr-FR");
  return catalog;
}

/**
 * Shared catalog request: pages reuse it until the user asks for a refresh.
 * At launch the catalog saved last time answers at once; when the rebuilt one differs,
 * "libris:catalog-updated" tells the open page to draw itself again.
 */
export function loadCatalog({ force = false } = {}) {
  if (force || !catalogRequest) {
    const fresh = apiGet("/api/library/catalog").then(showCatalogCount);
    let shown = fresh;
    if (!launched && !force) {
      const last = apiGet("/api/library/catalog/last");
      shown = last.then(showCatalogCount, () => fresh);
      fresh.then((catalog) => {
        if (catalogRequest === shown) catalogRequest = fresh;
        last.then((old) => {
          if (JSON.stringify(old) !== JSON.stringify(catalog)) document.dispatchEvent(new Event("libris:catalog-updated"));
        }, () => {});
      }, () => {});
    }
    launched = true;
    catalogRequest = shown;
    fresh.catch(() => { if (catalogRequest === shown || catalogRequest === fresh) catalogRequest = null; });
    followCatalogBuild(fresh);
  }
  return catalogRequest;
}

/** While the catalog builds, the "Lecture du catalogue…" placeholders say which folder and how far. */
async function followCatalogBuild(request) {
  let pending = true;
  request.finally(() => (pending = false)).catch(() => {});
  await new Promise((resolve) => setTimeout(resolve, 800));
  while (pending) {
    try {
      const state = await apiGet("/api/library/catalog/progress");
      if (pending && state.building) {
        const text = state.total
          ? `Lecture du catalogue… ${state.source} : ${state.done.toLocaleString("fr-FR")} fichiers sur ${state.total.toLocaleString("fr-FR")}`
          : `Lecture du catalogue… ${state.source === "comparaison des fichiers" ? "comparaison des fichiers" : `inventaire de ${state.source}`}`;
        document.querySelectorAll("[data-catalog-loading]").forEach((element) => { element.textContent = text; });
      }
    } catch {
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, 1000));
  }
}

export function formatSize(bytes) {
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

const relativeFormat = new Intl.RelativeTimeFormat("fr", { numeric: "auto" });

export function formatRelative(unixSeconds) {
  if (!unixSeconds) return "";
  const seconds = unixSeconds - Date.now() / 1000;
  const steps = [
    [60, "second"],
    [3600, "minute"],
    [86400, "hour"],
    [604800, "day"],
    [2629800, "week"],
    [31557600, "month"],
  ];
  for (const [limit, unit] of steps) {
    if (Math.abs(seconds) < limit) {
      const divisor = { second: 1, minute: 60, hour: 3600, day: 86400, week: 604800, month: 2629800 }[unit];
      return relativeFormat.format(Math.round(seconds / divisor), unit);
    }
  }
  return relativeFormat.format(Math.round(seconds / 31557600), "year");
}

export function progressLabel(value) {
  if (!value || value.state === "unread") return "À lire";
  if (value.state === "finished") return "Terminé";
  if (value.state === "reading" && Number.isFinite(value.percent)) return `${Math.round(value.percent * 100)} % lu`;
  if (value.state === "reading") return "En cours";
  return "Progression inconnue";
}

/** Cover image, or a placeholder showing the title initials on a hue derived from the title. */
export function coverMarkup(item) {
  let hash = 0;
  for (const char of item.title) hash = (hash * 31 + char.codePointAt(0)) % 360;
  const initials = item.title.split(/[\s\-–:]+/).filter((word) => /[\p{L}\p{N}]/u.test(word)).slice(0, 2).map((word) => [...word.replace(/^[^\p{L}\p{N}]+/u, "")][0] || "").join("").toLocaleUpperCase("fr");
  const placeholder = `<span class="cover-placeholder" style="--hue:${hash}"><b aria-hidden="true">${escapeHtml(initials || "?")}</b></span>`;
  // The placeholder stays underneath: it shows while the cover loads and if extraction fails.
  return item.cover_url
    ? `${placeholder}<img class="cover-image" src="${escapeHtml(item.cover_url)}" alt="" loading="lazy" onerror="this.remove()" />`
    : placeholder;
}
