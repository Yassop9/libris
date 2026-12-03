/** Background jobs (sends, replacements, optimisations, free-space): live panel and recent list. */
import { apiGet, apiPost, escapeHtml, formatSize } from "./api.js";
import { toast } from "./ui-kit.js";

const STATE = {
  pending: ["En attente", "badge-muted"], running: ["En cours", "badge-info"], done: ["Terminé", "badge-success"],
  skipped: ["Ignoré", "badge-muted"], error: ["Erreur", "badge-danger"], cancelled: ["Annulé", "badge-muted"],
};
const JOB_STATE = { running: "En cours", done: "Terminé", cancelled: "Annulé", failed: "Interrompu" };
const finished = (job) => job.state !== "running";

const fileRow = (file) => {
  const [label, tone] = STATE[file.state] || STATE.pending;
  const pct = file.total_bytes ? Math.min(100, Math.round((file.done_bytes / file.total_bytes) * 100)) : 0;
  const bar = file.state === "running" && file.total_bytes
    ? `<span class="book-progress" role="progressbar" aria-valuenow="${pct}" aria-valuemin="0" aria-valuemax="100"><i style="width:${pct}%"></i></span>` : "";
  return `<li class="job-file"><span class="job-file-name">${escapeHtml(file.name)}</span><span class="badge ${tone}">${label}</span>
    ${bar}${file.message ? `<small>${escapeHtml(file.message)}</small>` : ""}</li>`;
};

export function jobSummary(job) {
  const count = (state) => job.files.filter((file) => file.state === state).length;
  return [count("done") && `${count("done")} terminé${count("done") > 1 ? "s" : ""}`, count("skipped") && `${count("skipped")} ignoré${count("skipped") > 1 ? "s" : ""}`,
    count("error") && `${count("error")} en erreur`, count("cancelled") && `${count("cancelled")} annulé${count("cancelled") > 1 ? "s" : ""}`]
    .filter(Boolean).join(" · ") || "Rien à faire.";
}

export function jobCard(job, { cancellable = true } = {}) {
  const done = job.files.filter((file) => !["pending", "running"].includes(file.state)).length;
  const bytes = job.files.reduce((sum, file) => sum + file.total_bytes, 0);
  return `<article class="job-card" data-job="${escapeHtml(job.id)}"><header><strong>${escapeHtml(job.title)}</strong>
    <span class="badge ${job.state === "done" ? "badge-success" : job.state === "running" ? "badge-info" : "badge-muted"}">${JOB_STATE[job.state]}</span></header>
    <small>${done}/${job.files.length} fichier${job.files.length > 1 ? "s" : ""}${bytes ? ` · ${formatSize(bytes)}` : ""} · ${escapeHtml(jobSummary(job))}</small>
    ${job.error ? `<p class="job-error">${escapeHtml(job.error)}</p>` : ""}
    <ul class="job-files">${job.files.map(fileRow).join("")}</ul>
    ${job.state === "running" && cancellable ? `<button class="button button-subtle" type="button" data-cancel-job="${escapeHtml(job.id)}" ${job.cancel_requested ? "disabled" : ""}>${job.cancel_requested ? "Annulation…" : "Annuler"}</button>` : ""}
  </article>`;
}

async function cancelJob(id) {
  try { await apiPost("/api/jobs/cancel", { id }); } catch (error) { toast(error.message || String(error), "error"); }
}

let panel;
const tracked = new Map(); // id -> onDone
let timer;

function ensurePanel() {
  if (panel?.isConnected) return panel;
  panel = document.createElement("aside");
  panel.className = "job-panel";
  panel.setAttribute("aria-label", "Travaux en cours");
  panel.setAttribute("aria-live", "polite");
  panel.addEventListener("click", (event) => {
    const cancel = event.target.closest("[data-cancel-job]");
    if (cancel) { cancel.disabled = true; cancelJob(cancel.dataset.cancelJob); }
    const close = event.target.closest("[data-close-jobs]");
    if (close) { panel.remove(); }
  });
  document.body.append(panel);
  return panel;
}

async function poll() {
  clearTimeout(timer);
  let jobs;
  try { ({ jobs } = await apiGet("/api/jobs")); } catch { timer = setTimeout(poll, 2000); return; }
  const mine = jobs.filter((job) => tracked.has(job.id));
  ensurePanel().innerHTML = `<div class="job-panel-head"><strong>Transferts</strong><button class="button button-subtle" type="button" data-close-jobs aria-label="Masquer">×</button></div>${mine.map((job) => jobCard(job)).join("")}`;
  for (const job of mine.filter(finished)) {
    const onDone = tracked.get(job.id);
    tracked.delete(job.id);
    toast(`${job.title} : ${jobSummary(job)}`, job.files.some((file) => file.state === "error") || job.state === "failed" ? "error" : "success");
    onDone?.(job);
  }
  if (tracked.size) timer = setTimeout(poll, 700);
}

/** Shows a live panel for a started job; `onDone(job)` runs once when it ends. */
export function trackJob(id, onDone) {
  tracked.set(id, onDone);
  poll();
}

/** Lists the latest jobs (newest first) with live updates while one is running. */
export async function mountRecentJobs(container) {
  if (!container) return;
  const draw = async () => {
    if (!container.isConnected) return;
    try {
      const { jobs } = await apiGet("/api/jobs");
      container.innerHTML = jobs.length ? jobs.slice(0, 20).map((job) => jobCard(job)).join("")
        : `<div class="empty-state"><p>Aucun transfert depuis le démarrage de Libris. L’historique complet est dans <a class="text-link" href="#activity" data-page="activity">Activité</a>.</p></div>`;
      if (jobs.some((job) => !finished(job))) setTimeout(draw, 900);
    } catch (error) {
      container.innerHTML = `<div class="empty-state"><p>${escapeHtml(error.message)}</p></div>`;
    }
  };
  container.addEventListener("click", (event) => {
    const cancel = event.target.closest("[data-cancel-job]");
    if (cancel) { cancel.disabled = true; cancelJob(cancel.dataset.cancelJob).then(draw); }
  });
  await draw();
}
