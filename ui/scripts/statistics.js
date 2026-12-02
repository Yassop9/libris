import { apiDelete, apiGet, apiPost, apiPostBytes, escapeHtml, formatRelative } from "./api.js";
import { toast, withBusy } from "./ui-kit.js";

const WEEKDAYS = ["Lun", "Mar", "Mer", "Jeu", "Ven", "Sam", "Dim"];

const VIEWS = [["koreader", "Liseuse (KOReader)"], ["tachimanga", "Tachimanga"], ["global", "Vue globale"]];

export async function initializeStatistics() {
  const root = document.querySelector("#statistics-content");
  if (!root) return;
  let view = "koreader";
  let koreader = null;
  let tachimanga = null;
  root.innerHTML = `<div class="stats-views" role="group" aria-label="Source des statistiques">${VIEWS.map(([id, label]) => `<button class="filter-chip" type="button" data-stats-view="${id}">${label}</button>`).join("")}</div><div id="stats-view" aria-live="polite"></div>`;
  const panel = root.querySelector("#stats-view");
  // Each source loads once per visit; a failure of one never hides the other.
  const loadKoreader = () => (koreader ||= apiGet("/api/stats").catch((error) => ({ available: false, message: error.message })));
  const loadTachimanga = (force = false) => (!force && tachimanga) || (tachimanga = apiGet("/api/tachimanga"));
  const show = async () => {
    root.querySelectorAll("[data-stats-view]").forEach((button) => {
      const active = button.dataset.statsView === view;
      button.classList.toggle("active", active);
      button.setAttribute("aria-pressed", String(active));
    });
    panel.innerHTML = `<div class="empty-state">Lecture des statistiques…</div>`;
    const current = view;
    try {
      let html;
      if (view === "koreader") {
        const data = await loadKoreader();
        html = data.available ? render(data.stats) : `<div class="empty-state"><strong>Statistiques indisponibles</strong><p>${escapeHtml(data.message)}</p></div>`;
      } else if (view === "tachimanga") {
        html = renderTachimanga(await loadTachimanga());
      } else {
        html = renderGlobal(await loadKoreader(), await loadTachimanga());
      }
      if (current === view && panel.isConnected) panel.innerHTML = html;
    } catch (error) {
      tachimanga = null;
      if (panel.isConnected) panel.innerHTML = `<div class="empty-state"><strong>Lecture impossible</strong><p>${escapeHtml(error.message)}</p></div>`;
    }
  };
  async function changeLink(control, task) {
    control.disabled = true;
    try {
      await task();
      await loadTachimanga(true);
      await show();
    } catch (error) {
      control.disabled = false;
      toast(error.message, "error");
    }
  }
  root.addEventListener("click", async (event) => {
    const tab = event.target.closest("[data-stats-view]");
    if (tab) {
      view = tab.dataset.statsView;
      return show();
    }
    if (event.target.closest("[data-tm-file]")) return root.querySelector("[data-tm-input]").click();
    const link = event.target.closest("[data-tm-link]");
    if (link) return changeLink(link, () => apiPost("/api/tachimanga/link", { work_id: link.dataset.work, item_id: link.dataset.item || null }));
    const unlink = event.target.closest("[data-tm-unlink]");
    if (unlink) return changeLink(unlink, () => apiDelete("/api/tachimanga/link", { work_id: unlink.dataset.tmUnlink }));
  });
  root.addEventListener("change", async (event) => {
    const input = event.target.closest("[data-tm-input]");
    if (input?.files[0]) {
      const file = input.files[0];
      input.value = "";
      const button = root.querySelector("[data-tm-file]");
      try {
        const report = await withBusy(button, "Import en cours…", () => apiPostBytes("/api/tachimanga/import", file));
        toast(report.already_imported ? "Cette sauvegarde était déjà importée." : `Import terminé : ${report.new_works} nouvelle(s) œuvre(s), ${report.changed_days} jour(s) mis à jour.`);
        await loadTachimanga(true);
        await show();
      } catch (error) {
        toast(error.message, "error");
      }
      return;
    }
    const select = event.target.closest("[data-tm-select]");
    if (select?.value) await changeLink(select, () => apiPost("/api/tachimanga/link", { work_id: select.dataset.tmSelect, item_id: select.value }));
  });
  await show();
}

const MATCH_LABELS = { user_link: "Associé par toi", tracker: "Même identifiant AniList/MAL", source_url: "Même adresse source" };

function importButton() {
  return `<input type="file" accept=".tmb" hidden data-tm-input /><button class="button button-primary" type="button" data-tm-file>Importer une sauvegarde .tmb</button>`;
}

function dayItems(data) {
  return data.imported ? data.by_day.map((day) => ({ date: day.day, seconds: day.seconds })) : [];
}

function renderTachimanga(data) {
  if (!data.imported) {
    return `<div class="empty-state"><strong>Aucune sauvegarde Tachimanga importée</strong><p>Importe une sauvegarde .tmb pour voir ton temps de lecture de mangas.</p>${importButton()}</div>`;
  }
  const days = dayItems(data);
  return `
    <section class="metric-grid">
      ${metric("Temps de lecture", formatDuration(data.total_seconds), `${formatNumber(days.length)} jours avec lecture`)}
      ${metric("Œuvres", formatNumber(data.works.length), "Lues dans Tachimanga")}
      ${metric("Chapitres lus", formatNumber(data.works.reduce((sum, work) => sum + work.chapters_read, 0)), "Cumul par œuvre")}
      <article class="metric-card">${importButton()}<span class="metric-foot">Les sauvegardes déjà importées sont ignorées.</span></article>
    </section>
    <section class="dashboard-bottom stats-layout">
      <article class="chart-card">
        ${heading("Temps de lecture", "Tachimanga · par jour · 30 derniers jours")}
        ${bars(lastDays(days, 30), (day, index) => (index % 5 === 4 ? Number(day.date.slice(8)) : ""))}
        <p class="chart-note">Les jours sont ceux enregistrés par Tachimanga, dans le fuseau de l’iPhone.</p>
      </article>
      <article class="chart-card tm-works">
        ${heading("Œuvres lues", "Temps, chapitres et œuvre correspondante dans ta bibliothèque")}
        <div class="file-list">${data.works.slice(0, 100).map((work) => workRow(work, data.items)).join("")}</div>
      </article>
    </section>`;
}

function workRow(work, items) {
  const match = work.match;
  const libraryLink = (title) => `<a class="text-link" href="#library/${encodeURIComponent(match.item_id)}">${escapeHtml(title || "Œuvre de la bibliothèque")}</a>`;
  let state = `<small>Aucune œuvre correspondante</small>`;
  if (match && match.kind !== "suggestion") {
    state = `${libraryLink(match.item_title)} <small>${MATCH_LABELS[match.kind]}</small>${match.kind === "user_link" ? ` <button class="filter-chip" type="button" data-tm-unlink="${escapeHtml(work.work_id)}">Dissocier</button>` : ""}`;
  } else if (match) {
    const attrs = `data-work="${escapeHtml(work.work_id)}"`;
    state = `<span>Peut-être : ${libraryLink(match.item_title)}</span> <button class="filter-chip" type="button" data-tm-link ${attrs} data-item="${escapeHtml(match.item_id)}">Associer</button> <button class="filter-chip" type="button" data-tm-link ${attrs}>Ce n’est pas la même œuvre</button>`;
  }
  const choose = `<select data-tm-select="${escapeHtml(work.work_id)}" aria-label="Associer ${escapeHtml(work.title)} à une œuvre de la bibliothèque"><option value="">Associer à…</option>${items.map((item) => `<option value="${escapeHtml(item.id)}">${escapeHtml(item.title)}</option>`).join("")}</select>`;
  return `<div><span><strong>${escapeHtml(work.title)}</strong><small>${state}</small>${choose}</span><span class="file-size">${formatDuration(work.seconds)} · ${formatNumber(work.chapters_read)} ch.</span></div>`;
}

function renderGlobal(koreader, tachimanga) {
  if (!koreader.available && !tachimanga.imported) {
    return `<div class="empty-state"><strong>Rien à combiner pour l’instant</strong><p>Branche la Vivlio ou importe une sauvegarde Tachimanga pour voir tout ton temps de lecture.</p>${importButton()}</div>`;
  }
  const koTotal = koreader.available ? koreader.stats.total_seconds : 0;
  const ko = new Map((koreader.available ? koreader.stats.days : []).map((day) => [day.date, day.seconds]));
  const tm = new Map(dayItems(tachimanga).map((day) => [day.date, day.seconds]));
  // Separate apps, so the two durations add up without overlap.
  const combined = lastDays([], 30).map(({ date }) => {
    const [a, b] = [ko.get(date) || 0, tm.get(date) || 0];
    return { date: `${date} · KOReader ${formatDuration(a)} · Tachimanga ${formatDuration(b)}`, day: date, seconds: a + b };
  });
  return `
    <section class="metric-grid">
      ${metric("Temps total", formatDuration(koTotal + (tachimanga.total_seconds || 0)), "KOReader + Tachimanga")}
      ${metric("KOReader", formatDuration(koTotal), koreader.available ? "Livres sur la liseuse" : "Liseuse non disponible")}
      ${metric("Tachimanga", formatDuration(tachimanga.total_seconds || 0), tachimanga.imported ? "Mangas sur l’iPhone" : "Aucune sauvegarde importée")}
      <article class="metric-card">${importButton()}<span class="metric-foot">Ajoute une sauvegarde plus récente.</span></article>
    </section>
    <article class="chart-card">
      ${heading("Temps de lecture combiné", "KOReader + Tachimanga · par jour · 30 derniers jours")}
      ${bars(combined, (day, index) => (index % 5 === 4 ? Number(day.day.slice(8)) : ""))}
      <p class="chart-note">Survole une barre pour voir la part de chaque source. Les jours KOReader sont en heure locale du Mac ; ceux de Tachimanga sont ceux de l’iPhone, donc un jour peut différer autour de minuit.</p>
    </article>`;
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
