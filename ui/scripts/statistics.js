import { apiGet, escapeHtml } from "./api.js";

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
    const stats = data.stats;
    const days = stats.days.slice(0, 30).reverse();
    const maxSeconds = Math.max(1, ...days.map((day) => day.seconds));
    const books = stats.books.filter((book) => book.seconds || book.pages);
    root.innerHTML = `
      <section class="metric-grid metric-grid-three">
        <article class="metric-card"><span class="metric-label">Temps de lecture total</span><strong>${formatDuration(stats.total_seconds)}</strong><span class="metric-foot">D’après KOReader</span></article>
        <article class="metric-card"><span class="metric-label">Pages lues</span><strong>${formatNumber(stats.total_pages)}</strong><span class="metric-foot">Pages distinctes enregistrées</span></article>
        <article class="metric-card"><span class="metric-label">Jours avec lecture</span><strong>${formatNumber(stats.days.length)}</strong><span class="metric-foot">Depuis le début du suivi</span></article>
      </section>
      <section class="dashboard-bottom stats-layout">
        <article class="chart-card">
          <div class="section-heading"><div><h2>Temps de lecture</h2><p>Minutes par jour · 30 derniers jours</p></div><span class="chart-legend"><i></i> Lecture</span></div>
          <div class="bar-chart" aria-label="Temps de lecture par jour">${days.length ? days.map((day) => `<span title="${escapeHtml(day.date)} · ${formatDuration(day.seconds)}" style="--bar:${Math.max(3, day.seconds / maxSeconds * 100)}%"><i>${escapeHtml(day.date.slice(8))}</i></span>`).join("") : `<div class="empty-state">Aucune activité enregistrée.</div>`}</div>
        </article>
        <article class="chart-card reading-now">
          <div class="section-heading"><div><h2>Livres suivis</h2><p>Temps et pages enregistrés</p></div></div>
          <div class="file-list">${books.length ? books.slice(0, 12).map((book) => `<div><span><strong>${escapeHtml(book.title || "Titre inconnu")}</strong><small>${escapeHtml(book.authors || "Auteur inconnu")}</small></span><span class="file-size">${formatDuration(book.seconds)} · ${formatNumber(book.pages)} p.</span></div>`).join("") : `<div class="empty-state">Aucun livre suivi dans la base.</div>`}</div>
        </article>
      </section>`;
  } catch (error) {
    root.innerHTML = `<div class="empty-state"><strong>Lecture impossible</strong><p>${escapeHtml(error.message)}</p></div>`;
  }
}

function formatNumber(value) {
  return Number(value || 0).toLocaleString("fr-FR");
}

function formatDuration(seconds) {
  const minutes = Math.floor(Number(seconds || 0) / 60);
  const hours = Math.floor(minutes / 60);
  return hours ? `${formatNumber(hours)} h ${String(minutes % 60).padStart(2, "0")} min` : `${formatNumber(minutes)} min`;
}
