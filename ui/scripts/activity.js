import { apiGet, escapeHtml, formatRelative } from "./api.js";
import { mountRecentJobs } from "./jobs.js";

const BADGE = { "réussi": "badge-success", partiel: "badge-warning", "échec": "badge-danger" };

function entryRow(entry) {
  const details = entry.details || [];
  const badge = `<span class="badge ${BADGE[entry.status] || "badge-muted"}">${escapeHtml(entry.status)}</span>`;
  const head = `<strong>${escapeHtml(entry.title)}</strong><small>${escapeHtml(formatRelative(entry.time))}</small>${badge}`;
  if (!details.length) return `<div class="journal-entry"><div class="journal-head">${head}</div></div>`;
  const rows = details
    .map((d) => `<li><span class="journal-path">${escapeHtml(d.path)}</span><span>${escapeHtml(d.outcome)}${d.message ? ` · ${escapeHtml(d.message)}` : ""}</span></li>`)
    .join("");
  return `<details class="journal-entry"><summary class="journal-head">${head}</summary><ul class="journal-details">${rows}</ul></details>`;
}

/** Running and recent jobs (sends, light novel downloads…), live, above the journal. */
async function showJobs() {
  const section = document.querySelector("#activity-jobs");
  const { jobs = [] } = await apiGet("/api/jobs").catch(() => ({}));
  if (!section || !jobs.length) return;
  section.hidden = false;
  mountRecentJobs(section.querySelector(".job-list"));
}

export async function initializeActivity() {
  const root = document.querySelector("#activity-journal");
  if (!root) return;
  showJobs();
  try {
    const { entries = [] } = await apiGet("/api/journal?limit=200");
    root.innerHTML = entries.length
      ? entries.map(entryRow).join("")
      : `<div class="empty-state"><strong>Aucune opération pour l’instant</strong><p>Les envois, récupérations, retraits et sauvegardes apparaîtront ici.</p><a class="text-link" href="#library" data-page="library">Ouvrir la bibliothèque</a></div>`;
  } catch (error) {
    root.innerHTML = `<div class="empty-state"><strong>Journal indisponible</strong><p>${escapeHtml(error.message)}</p></div>`;
  }
}
