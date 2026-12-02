import { apiGet, escapeHtml, formatRelative } from "./api.js";

const BADGE = { "réussi": "success-pill", partiel: "muted-pill", "échec": "danger-pill" };

function entryRow(entry) {
  const details = entry.details || [];
  const badge = `<span class="status-pill ${BADGE[entry.status] || "muted-pill"}">${escapeHtml(entry.status)}</span>`;
  const head = `<strong>${escapeHtml(entry.title)}</strong><small>${escapeHtml(formatRelative(entry.time))}</small>${badge}`;
  if (!details.length) return `<div class="journal-entry"><div class="journal-head">${head}</div></div>`;
  const rows = details
    .map((d) => `<li><span class="journal-path">${escapeHtml(d.path)}</span><span>${escapeHtml(d.outcome)}${d.message ? ` · ${escapeHtml(d.message)}` : ""}</span></li>`)
    .join("");
  return `<details class="journal-entry"><summary class="journal-head">${head}</summary><ul class="journal-details">${rows}</ul></details>`;
}

export async function initializeActivity() {
  const root = document.querySelector("#activity-journal");
  if (!root) return;
  try {
    const { entries = [] } = await apiGet("/api/journal?limit=200");
    root.innerHTML = entries.length
      ? entries.map(entryRow).join("")
      : `<div class="empty-state">Aucune opération enregistrée pour l’instant.</div>`;
  } catch (error) {
    root.innerHTML = `<div class="empty-state"><strong>Journal indisponible</strong><p>${escapeHtml(error.message)}</p></div>`;
  }
}
