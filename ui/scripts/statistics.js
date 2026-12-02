import { apiGet, escapeHtml, formatRelative } from "./api.js";

const WEEKDAYS = ["Lun", "Mar", "Mer", "Jeu", "Ven", "Sam", "Dim"];

export async function initializeStatistics() {
  const root = document.querySelector("#statistics-content");
  if (!root) return;
  root.innerHTML = `<div class="empty-state">Lecture des statistiques de la Vivlio…</div>`;
  try {
    const data = await apiGet("/api/stats");
    if (!data.available) {
      root.innerHTML = `<div class="empty-state"><strong>Statistiques indisponibles</strong><p>${escapeHtml(data.message)}</p></div>`;
      return;
    }
    root.innerHTML = render(data.stats);
  } catch (error) {
    root.innerHTML = `<div class="empty-state"><strong>Lecture impossible</strong><p>${escapeHtml(error.message)}</p></div>`;
  }
}

function render(stats) {
  const { sessions, streak, best_day: bestDay } = stats;
  const books = stats.books.filter((book) => book.seconds || book.pages);
  return `
    <section class="metric-grid">
      ${metric("Temps de lecture", formatDuration(stats.total_seconds), `${formatNumber(stats.days.length)} jours avec lecture`)}
      ${metric("Pages lues", formatNumber(stats.total_pages), "Pages distinctes")}
      ${metric("Série en cours", `${formatNumber(streak.current_days)} <small>j</small>`, `Record : ${formatNumber(streak.best_days)} jours`)}
      ${metric("Sessions", formatNumber(sessions.count), `≈ ${formatDuration(sessions.average_seconds)} en moyenne`)}
    </section>
    <section class="dashboard-bottom stats-layout">
      <article class="chart-card">
        ${heading("Temps de lecture", "Par jour · 30 derniers jours")}
        ${bars(lastDays(stats.days, 30), (day, index) => (index % 5 === 4 ? Number(day.date.slice(8)) : ""))}
        <p class="chart-note">${bestDay ? `Meilleur jour : ${escapeHtml(formatDate(bestDay.date))} · ${formatDuration(bestDay.seconds)} · ${formatNumber(bestDay.pages)} pages. ` : ""}Session la plus longue : ${formatDuration(sessions.longest_seconds)}.</p>
      </article>
      <article class="chart-card">
        ${heading("Livres les plus lus", "Temps et pages enregistrés")}
        <div class="file-list">${books.length ? books.slice(0, 10).map(bookRow).join("") : `<div class="empty-state">Aucun livre suivi dans la base.</div>`}</div>
      </article>
    </section>
    <section class="dashboard-bottom">
      <article class="chart-card">
        ${heading("Heures de lecture", "Total par heure de la journée")}
        ${bars(stats.hours.map((seconds, hour) => ({ seconds, date: `${hour} h` })), (item, index) => (index % 3 ? "" : index))}
      </article>
      <article class="chart-card">
        ${heading("Jours de la semaine", "Total par jour")}
        ${bars(stats.weekdays.map((seconds, index) => ({ seconds, date: WEEKDAYS[index] })), (item) => item.date)}
      </article>
    </section>
    <p class="chart-note">Chaque page compte au plus ${formatNumber(stats.max_page_seconds)} s, comme dans KOReader. Une pause de plus de 10 min commence une nouvelle session ; une série compte les jours d’au moins 1 min de lecture.</p>`;
}

function metric(label, value, foot) {
  return `<article class="metric-card"><span class="metric-label">${label}</span><strong>${value}</strong><span class="metric-foot">${escapeHtml(foot)}</span></article>`;
}

function heading(title, subtitle) {
  return `<div class="section-heading"><div><h2>${title}</h2><p>${subtitle}</p></div></div>`;
}

function bars(items, label) {
  const max = Math.max(1, ...items.map((item) => item.seconds));
  if (!items.some((item) => item.seconds)) return `<div class="empty-state">Aucune activité enregistrée.</div>`;
  return `<div class="bar-chart" role="img" aria-label="Temps de lecture">${items
    .map((item, index) => `<span title="${escapeHtml(item.date)} · ${formatDuration(item.seconds)}" style="--bar:${item.seconds ? Math.max(3, (item.seconds / max) * 100) : 0}%"><i>${escapeHtml(String(label(item, index)))}</i></span>`)
    .join("")}</div>`;
}

function bookRow(book) {
  // KOReader writes "N/A" when the book has no author.
  const authors = book.authors && book.authors !== "N/A" ? book.authors : "Auteur inconnu";
  const when = book.last_read_unix ? ` · ${formatRelative(book.last_read_unix)}` : "";
  const title = escapeHtml(book.title || "Titre inconnu");
  const name = book.work_id ? `<a class="text-link" href="#library/${encodeURIComponent(book.work_id)}">${title}</a>` : title;
  return `<div><span><strong>${name}</strong><small>${escapeHtml(authors + when)}</small></span><span class="file-size">${formatDuration(book.seconds)} · ${formatNumber(book.pages)} p.</span></div>`;
}

/** Fills days without reading so the chart shows real gaps. */
function lastDays(days, count) {
  const byDate = new Map(days.map((day) => [day.date, day]));
  const result = [];
  for (let offset = count - 1; offset >= 0; offset -= 1) {
    const date = new Date();
    date.setDate(date.getDate() - offset);
    const key = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
    result.push(byDate.get(key) || { date: key, seconds: 0, pages: 0 });
  }
  return result;
}

function formatDate(isoDate) {
  return new Date(`${isoDate}T12:00:00`).toLocaleDateString("fr-FR", { day: "numeric", month: "long", year: "numeric" });
}

function formatNumber(value) {
  return Number(value || 0).toLocaleString("fr-FR");
}

function formatDuration(seconds) {
  const minutes = Math.floor(Number(seconds || 0) / 60);
  const hours = Math.floor(minutes / 60);
  return hours ? `${formatNumber(hours)} h ${String(minutes % 60).padStart(2, "0")} min` : `${formatNumber(minutes)} min`;
}
