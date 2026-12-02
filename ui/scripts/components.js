import { apiGet, coverMarkup, escapeHtml, formatRelative, formatSize, loadCatalog, progressLabel } from "./api.js";
import { renderIcons } from "./icons.js";
import { initializeLibrary } from "./library.js";
import { initializeDevicePage } from "./device.js";
import { initializeSettings } from "./settings.js";
import { initializeStatistics } from "./statistics.js";
import { initializeSearch, initializeSources } from "./search.js";
import { initializeSuwayomi } from "./suwayomi.js";
import { initializeHelp } from "./help.js";

const initializers = {
  dashboard: initializeDashboard,
  library: initializeLibrary,
  device: initializeDevicePage,
  activity: initializeActivity,
  settings: initializeSettings,
  statistics: initializeStatistics,
  search: initializeSearch,
  sources: initializeSources,
  suwayomi: initializeSuwayomi,
  help: initializeHelp,
};

export function hydratePage(page) {
  initializers[page]?.();
}

export function metricCard(metric) {
  return `<article class="metric-card"><div class="metric-card-heading"><span class="metric-label">${escapeHtml(metric.label)}</span><span class="metric-icon ${escapeHtml(metric.tone)}" data-icon="${escapeHtml(metric.icon)}" aria-hidden="true"></span></div><strong>${escapeHtml(metric.value)}</strong><span class="metric-foot">${escapeHtml(metric.detail)}</span></article>`;
}

const lastRead = (item) => item.progress?.last_read_unix || 0;
const lastAdded = (item) => Math.max(0, ...(item.copies || []).map((copy) => copy.modified_unix || 0));
const percentOf = (item) =>
  item.progress?.state === "reading" && Number.isFinite(item.progress.percent)
    ? Math.max(0, Math.min(100, Math.round(item.progress.percent * 100)))
    : 0;
const openBook = (item) => `href="#library" data-page="library" data-library-focus="${escapeHtml(item.id)}"`;

function continueCard(item) {
  const percent = percentOf(item);
  return `<a class="continue-card" ${openBook(item)}><span class="continue-cover">${coverMarkup(item)}</span><span class="continue-info"><strong title="${escapeHtml(item.title)}">${escapeHtml(item.title)}</strong><small>${escapeHtml(item.author || item.series || "")}</small><span class="book-progress" role="progressbar" aria-label="Progression de lecture" aria-valuenow="${percent}" aria-valuemin="0" aria-valuemax="100"><i style="width:${percent}%"></i></span><span class="book-state">${escapeHtml(progressLabel(item.progress))} · ${escapeHtml(formatRelative(lastRead(item)))}</span></span></a>`;
}

function listRow(item, icon, detail, when) {
  return `<a class="recent-row" ${openBook(item)}><span class="recent-cover">${coverMarkup(item)}</span><span class="recent-copy"><strong>${escapeHtml(item.title)}</strong><small>${escapeHtml(detail)}</small></span><span class="recent-date">${escapeHtml(when)}</span></a>`;
}

function empty(title, text, action = "") {
  return `<div class="empty-state"><strong>${escapeHtml(title)}</strong><p>${escapeHtml(text)}</p>${action}</div>`;
}

async function initializeDashboard() {
  const metrics = document.querySelector("#dashboard-metrics");
  const reading = document.querySelector("#continue-reading");
  const recent = document.querySelector("#recent-books");
  const lastReads = document.querySelector("#recent-reads");
  const today = document.querySelector("#dashboard-date");
  if (!metrics || !reading || !recent || !lastReads) return;
  if (today) today.textContent = new Date().toLocaleDateString("fr-FR", { weekday: "long", day: "numeric", month: "long" });

  const [catalogResult, deviceResult] = await Promise.allSettled([loadCatalog(), apiGet("/api/device")]);
  if (!metrics.isConnected) return;
  const items = catalogResult.value?.items || [];
  const device = deviceResult.value;
  const inProgress = items.filter((item) => item.progress?.state === "reading").sort((a, b) => lastRead(b) - lastRead(a));
  const onDevice = items.filter((item) => item.copies.some((copy) => copy.source_kind === "vivlio")).length;

  metrics.innerHTML = [
    { label: "Livres et séries", value: items.length.toLocaleString("fr-FR"), detail: `${items.reduce((sum, item) => sum + item.copies.length, 0).toLocaleString("fr-FR")} fichiers`, icon: "book-open", tone: "violet" },
    { label: "En cours de lecture", value: inProgress.length.toLocaleString("fr-FR"), detail: "D’après KOReader", icon: "clock", tone: "blue" },
    { label: "Sur la liseuse", value: device?.connected ? onDevice.toLocaleString("fr-FR") : "—", detail: device?.connected ? device.name || "Vivlio" : "Liseuse débranchée", icon: "device-tablet", tone: "green" },
    { label: "Espace libre", value: device?.free_bytes != null ? formatSize(device.free_bytes) : "—", detail: device?.total_bytes ? `sur ${formatSize(device.total_bytes)}` : "Sur ta Vivlio", icon: "circle-stack", tone: "amber" },
  ].map(metricCard).join("");

  if (catalogResult.status === "rejected") {
    reading.innerHTML = empty("Bibliothèque indisponible", catalogResult.reason.message);
    recent.innerHTML = lastReads.innerHTML = "";
  } else if (!items.length) {
    reading.innerHTML = empty("Ta bibliothèque est vide", "Ajoute un dossier de livres ou branche ta Vivlio.", `<a class="button button-primary" href="#settings" data-page="settings">Ajouter un dossier</a>`);
    recent.innerHTML = lastReads.innerHTML = "";
  } else {
    reading.innerHTML = inProgress.length
      ? inProgress.slice(0, 4).map(continueCard).join("")
      : empty("Aucune lecture en cours", "La progression KOReader apparaîtra ici quand la liseuse est branchée.");
    recent.innerHTML = [...items].sort((a, b) => lastAdded(b) - lastAdded(a)).slice(0, 5)
      .map((item) => listRow(item, "plus", [item.author, item.formats.join(" · ")].filter(Boolean).join(" · "), formatRelative(lastAdded(item))))
      .join("");
    const reads = items.filter(lastRead).sort((a, b) => lastRead(b) - lastRead(a)).slice(0, 5);
    lastReads.innerHTML = reads.length
      ? reads.map((item) => listRow(item, "clock", progressLabel(item.progress), formatRelative(lastRead(item)))).join("")
      : empty("Pas encore d’historique", "Lis un livre sur la Vivlio puis branche-la.");
  }
  renderIcons(document.querySelector("#page-content"));
}

function dayLabel(unix) {
  const date = new Date(unix * 1000);
  const days = Math.round((new Date().setHours(0, 0, 0, 0) - new Date(date).setHours(0, 0, 0, 0)) / 86400000);
  const full = date.toLocaleDateString("fr-FR", { day: "numeric", month: "long", year: days > 300 ? "numeric" : undefined });
  if (days === 0) return ["Aujourd’hui", full];
  if (days === 1) return ["Hier", full];
  return [date.toLocaleDateString("fr-FR", { weekday: "long" }).replace(/^./, (c) => c.toUpperCase()), full];
}

async function initializeActivity() {
  const root = document.querySelector("#activity-timeline");
  const chips = document.querySelectorAll("[data-activity-filter]");
  if (!root) return;
  let filter = "all";
  let events = [];
  const render = () => {
    const shown = events.filter((event) => filter === "all" || event.kind === filter).slice(0, 80);
    if (!shown.length) {
      root.innerHTML = empty("Aucune activité", filter === "read" ? "Aucune lecture KOReader trouvée." : "Aucun fichier trouvé dans tes dossiers.");
      return;
    }
    let html = "";
    let currentDay = "";
    for (const event of shown) {
      const [day, full] = dayLabel(event.when);
      if (day + full !== currentDay) {
        html += `${currentDay ? "</div>" : ""}<div class="timeline-date">${escapeHtml(day)} <span>${escapeHtml(full)}</span></div><div class="timeline">`;
        currentDay = day + full;
      }
      const read = event.kind === "read";
      html += `<a class="timeline-item" ${openBook(event.item)}><span class="timeline-marker ${read ? "success" : ""}" data-icon="${read ? "book-open" : "plus"}" aria-hidden="true"></span><div class="timeline-main"><strong>${escapeHtml(event.item.title)}</strong><p>${escapeHtml(read ? progressLabel(event.item.progress) : [event.item.author, event.item.formats.join(" · ")].filter(Boolean).join(" · "))}</p><small>${escapeHtml(new Date(event.when * 1000).toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" }))}</small></div><span class="status-pill ${read ? "success-pill" : "muted-pill"}">${read ? "Lecture" : "Ajout"}</span></a>`;
    }
    root.innerHTML = `${html}</div>`;
    renderIcons(root);
  };
  chips.forEach((chip) => chip.addEventListener("click", () => {
    filter = chip.dataset.activityFilter;
    chips.forEach((item) => {
      item.classList.toggle("active", item === chip);
      item.setAttribute("aria-pressed", String(item === chip));
    });
    render();
  }));
  try {
    const { items = [] } = await loadCatalog();
    events = items.flatMap((item) => [
      lastRead(item) && { kind: "read", when: lastRead(item), item },
      lastAdded(item) && { kind: "added", when: lastAdded(item), item },
    ]).filter(Boolean).sort((a, b) => b.when - a.when);
    render();
  } catch (error) {
    root.innerHTML = empty("Activité indisponible", error.message);
  }
}
