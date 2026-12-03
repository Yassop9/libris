import { apiDelete, apiGet, apiPost, apiPostBytes, coverMarkup, escapeHtml, formatRelative, loadCatalog } from "./api.js";
import { metricCard } from "./components.js";
import { renderIcons } from "./icons.js";
import { toast, withBusy } from "./ui-kit.js";
import { mountTachimangaSettings } from "./tachimanga-settings.js";

const WEEKDAYS = ["Lun", "Mar", "Mer", "Jeu", "Ven", "Sam", "Dim"];

const VIEWS = [["koreader", "Liseuse (KOReader)"], ["tachimanga", "Tachimanga"], ["global", "Vue globale"]];

// Display choices that survive a redraw of one card.
const ui = { period: 30, offset: 0, metric: "seconds", worksMode: "dated", worksAll: false, timelineSort: "recent", timelineAll: false };
let ctx = { view: "koreader", koreader: null, tachimanga: null, covers: new Map() };

let calendar = { page: 0, selected: null, insights: null, details: null };

export async function initializeStatistics() {
  const root = document.querySelector("#statistics-content");
  if (!root) return;
  let view = "koreader";
  let koreader = null;
  let tachimanga = null;
  let covers = null;
  root.innerHTML = `<div class="stats-views" role="group" aria-label="Source des statistiques">${VIEWS.map(([id, label]) => `<button class="filter-chip" type="button" data-stats-view="${id}">${label}</button>`).join("")}</div><div id="stats-view" aria-live="polite"></div>`;
  const panel = root.querySelector("#stats-view");
  // Each source loads once per visit; a failure of one never hides the other.
  const loadKoreader = () => (koreader ||= apiGet("/api/stats").catch((error) => ({ available: false, message: error.message })));
  // Covers are decorative: a catalog failure falls back to placeholders.
  const loadCovers = () => (covers ||= loadCatalog().then((c) => new Map((c.items || []).map((item) => [item.id, item]))).catch(() => new Map()));
  const loadTachimanga = (force = false) => (!force && tachimanga) || (tachimanga = apiGet("/api/tachimanga"));
  const show = async () => {
    root.querySelectorAll("[data-stats-view]").forEach((button) => {
      const active = button.dataset.statsView === view;
      button.classList.toggle("active", active);
      button.setAttribute("aria-pressed", String(active));
    });
    panel.innerHTML = `<div class="empty-state">Lecture des statistiques…</div>`;
    const current = view;
    calendar = { page: 0, selected: null, insights: null, details: null };
    try {
      let html;
      ctx = { view, koreader: await loadKoreader(), tachimanga: view === "koreader" ? null : await loadTachimanga().catch(() => ({ imported: false })), covers: await loadCovers() };
      if (view === "koreader") {
        const data = ctx.koreader;
        html = data.available ? render(data, ctx.covers) : `<div class="empty-state"><strong>Statistiques indisponibles</strong><p>${escapeHtml(data.message || "Branche la liseuse pour lire tes statistiques KOReader.")}</p><button class="button" type="button" data-stats-retry>Réessayer</button></div>`;
      } else if (view === "tachimanga") {
        html = renderTachimanga(await loadTachimanga(), await loadKoreader());
      } else {
        html = renderGlobal(await loadKoreader(), await loadTachimanga().catch(() => ({ imported: false })));
      }
      if (current === view && panel.isConnected) {
        panel.innerHTML = html;
        renderIcons(panel);
        const settings = panel.querySelector("[data-tm-settings]");
        if (settings) mountTachimangaSettings(settings, { onChange: async () => { koreader = null; await loadTachimanga(true); await show(); } });
      }
    } catch (error) {
      tachimanga = null;
      if (panel.isConnected) panel.innerHTML = `<div class="empty-state"><strong>Lecture impossible</strong><p>${escapeHtml(error.message)}</p><button class="button" type="button" data-stats-retry>Réessayer</button></div>`;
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
    if (event.target.closest("[data-stats-retry]")) {
      koreader = null;
      tachimanga = null;
      return show();
    }
    const redraw = (card, html) => { panel.querySelector(`[data-card="${card}"]`).innerHTML = html; renderIcons(panel); };
    const period = event.target.closest("[data-period]");
    if (period) { ui.period = Number(period.dataset.period); ui.offset = 0; return redraw("activity", activityInner()); }
    const navPeriod = event.target.closest("[data-period-nav]");
    if (navPeriod) { ui.offset = Math.max(0, ui.offset + Number(navPeriod.dataset.periodNav)); return redraw("activity", activityInner()); }
    const metricChoice = event.target.closest("[data-metric]");
    if (metricChoice) { ui.metric = metricChoice.dataset.metric; return redraw("activity", activityInner()); }
    const worksMode = event.target.closest("[data-works-mode]");
    if (worksMode) { ui.worksMode = worksMode.dataset.worksMode; return redraw("works", worksInner()); }
    if (event.target.closest("[data-works-all]")) { ui.worksAll = !ui.worksAll; return redraw("works", worksInner()); }
    const sort = event.target.closest("[data-timeline-sort]");
    if (sort) { ui.timelineSort = sort.dataset.timelineSort; return redraw("timeline", timelineInner()); }
    if (event.target.closest("[data-timeline-all]")) { ui.timelineAll = !ui.timelineAll; return redraw("timeline", timelineInner()); }
    if (event.target.closest("[data-tm-file]")) return root.querySelector("[data-tm-input]").click();
    const link = event.target.closest("[data-tm-link]");
    if (link) return changeLink(link, () => apiPost("/api/tachimanga/link", { work_id: link.dataset.work, item_id: link.dataset.item || null }));
    const unlink = event.target.closest("[data-tm-unlink]");
    if (unlink) return changeLink(unlink, () => apiDelete("/api/tachimanga/link", { work_id: unlink.dataset.tmUnlink }));
  });
  root.addEventListener("click", (event) => {
    const nav = event.target.closest("[data-cal-nav]");
    if (nav) return redrawCalendar(root, Math.max(0, calendar.page + Number(nav.dataset.calNav)), calendar.selected, `[data-cal-nav="${nav.dataset.calNav}"]:not(:disabled), [data-cal-day][tabindex="0"]`);
    const cell = event.target.closest("[data-cal-day]");
    if (cell) return redrawCalendar(root, calendar.page, cell.dataset.calDay, `[data-cal-day="${cell.dataset.calDay}"]`);
    if (event.target.closest("[data-cal-close]")) redrawCalendar(root, calendar.page, null, `[data-cal-day="${calendar.selected}"]`);
  });
  root.addEventListener("keydown", (event) => {
    const cell = event.target.closest("[data-cal-day]");
    if (!cell) return;
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      return redrawCalendar(root, calendar.page, cell.dataset.calDay, `[data-cal-day="${cell.dataset.calDay}"]`);
    }
    // Cells are drawn week by week: ±1 is the next day, ±7 the next week.
    const step = { ArrowUp: -1, ArrowDown: 1, ArrowLeft: -7, ArrowRight: 7 }[event.key];
    if (!step) return;
    event.preventDefault();
    const cells = [...root.querySelectorAll("[data-cal-day]")];
    const next = cells[cells.indexOf(cell) + step];
    if (!next) return;
    cell.setAttribute("tabindex", "-1");
    next.setAttribute("tabindex", "0");
    next.focus();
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

function renderTachimanga(data, stats) {
  const settings = `<article class="chart-card"><div class="section-heading"><div><h2>Réglages Tachimanga</h2><p>Activation et dossier de sauvegardes surveillé</p></div></div><div class="tm-settings" data-tm-settings></div></article>`;
  if (data.active === false) {
    return `<div class="empty-state"><strong>Tachimanga est désactivé</strong><p>Son historique reste gardé mais n’apparaît pas dans les statistiques. Réactive-le ci-dessous.</p></div>${settings}`;
  }
  if (!data.imported) {
    return `<div class="empty-state"><strong>Aucune sauvegarde Tachimanga importée</strong><p>Importe une sauvegarde .tmb, ou choisis le dossier où Tachimanga les enregistre.</p>${importButton()}</div>${settings}`;
  }
  const days = dayItems(data);
  const since = data.by_day.length ? `Suivi quotidien depuis le ${formatDate(data.by_day[data.by_day.length - 1].day)} : un total par jour et par œuvre (ni heure, ni page, ni session).` : "";
  return `
    <section class="metric-grid">
      ${metric("Temps de lecture", formatDuration(data.total_seconds), `${formatNumber(days.length)} jours avec lecture`)}
      ${metric("Œuvres", formatNumber(data.works.length), "Lues dans Tachimanga")}
      ${metric("Chapitres lus", formatNumber(data.works.reduce((sum, work) => sum + work.chapters_read, 0)), "Cumul par œuvre")}
      <article class="metric-card">${importButton()}<span class="metric-foot">Les sauvegardes déjà importées sont ignorées.</span></article>
    </section>
    <section class="dashboard-bottom stats-layout">
      <article class="chart-card tm-works">
        ${heading("Œuvres lues", "Temps, chapitres et œuvre correspondante dans ta bibliothèque")}
        <div class="file-list">${data.works.slice(0, 100).map((work) => workRow(work, data.items)).join("")}</div>
      </article>
    </section>
    ${recentTiles(dailyMap())}
    <p class="chart-note">${escapeHtml(since)}</p>
    <article class="chart-card" data-card="activity">${activityInner()}</article>
    <article class="chart-card" data-card="timeline">${timelineInner()}</article>
    <article class="chart-card" data-card="works">${worksInner()}</article>
    ${settings}
    ${insightsBlock(stats.insights?.tachimanga, { kind: "tachimanga", tmDays: stats.tachimanga_days || [], topWork: data.works[0] && { title: data.works[0].title, seconds: data.works[0].seconds } })}`;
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
  const coverUrl = match && match.kind !== "suggestion" ? ctx.covers.get(match.item_id)?.cover_url : null;
  const cover = coverMarkup({ title: work.title, cover_url: coverUrl || (work.has_cover ? `/api/tachimanga/cover?work=${encodeURIComponent(work.work_id)}` : null) });
  return `<div><span class="recent-cover" aria-hidden="true">${cover}</span><span><strong>${escapeHtml(work.title)}</strong><small>${state}</small>${choose}</span><span class="file-size">${formatDuration(work.seconds)} · ${formatNumber(work.chapters_read)} ch.</span></div>`;
}

function renderGlobal(koreader, tachimanga) {
  if (!koreader.available && !tachimanga.imported) {
    return `<div class="empty-state"><strong>Rien à combiner pour l’instant</strong><p>Branche la Vivlio ou importe une sauvegarde Tachimanga pour voir tout ton temps de lecture.</p>${importButton()}</div>`;
  }
  const koTotal = koreader.available ? koreader.stats.total_seconds : 0;
  const ko = new Map((koreader.available ? koreader.stats.days : []).map((day) => [day.date, day.seconds]));
  const tm = new Map(dayItems(tachimanga).map((day) => [day.date, day.seconds]));
  return `
    <section class="metric-grid">
      ${metric("Temps total", formatDuration(koTotal + (tachimanga.total_seconds || 0)), "KOReader + Tachimanga")}
      ${metric("KOReader", formatDuration(koTotal), koreader.available ? "Livres sur la liseuse" : "Liseuse non disponible")}
      ${metric("Tachimanga", formatDuration(tachimanga.total_seconds || 0), tachimanga.imported ? "Mangas sur l’iPhone" : "Aucune sauvegarde importée")}
      <article class="metric-card">${importButton()}<span class="metric-foot">Ajoute une sauvegarde plus récente.</span></article>
    </section>
    <article class="chart-card">
      ${heading("Répartition par source", "Part du temps de lecture total")}
      ${shareRow("KOReader", koTotal, koTotal + (tachimanga.total_seconds || 0))}
      ${shareRow("Tachimanga", tachimanga.total_seconds || 0, koTotal + (tachimanga.total_seconds || 0))}
    </article>
    ${recentTiles(dailyMap())}
    <article class="chart-card" data-card="activity">${activityInner()}</article>
    <article class="chart-card" data-card="timeline">${timelineInner()}</article>
    <article class="chart-card" data-card="works">${worksInner()}</article>
    ${insightsBlock(koreader.insights?.global, { kind: "global", stats: koreader.available ? koreader.stats : null, tmDays: koreader.tachimanga_days || [], topWork: topOf(koreader, tachimanga) })}`;
}

function render(data, covers) {
  const stats = data.stats;
  const { sessions, streak, best_day: bestDay } = stats;
  const books = stats.books.filter((book) => book.seconds || book.pages);
  return `
    <section class="metric-grid">
      ${metric("Temps de lecture", formatDuration(stats.total_seconds), `${formatNumber(stats.days.length)} jours avec lecture`)}
      ${metric("Pages lues", formatNumber(stats.total_pages), "Pages distinctes")}
      ${metric("Série en cours", `${formatNumber(streak.current_days)} j`, `Record : ${formatNumber(streak.best_days)} jours`)}
      ${metric("Sessions", formatNumber(sessions.count), `≈ ${formatDuration(sessions.average_seconds)} en moyenne`)}
    </section>
    <section class="dashboard-bottom stats-layout">
      <article class="chart-card" data-card="activity">${activityInner()}</article>
      <article class="chart-card">
        ${heading("Livres les plus lus", "Temps et pages enregistrés")}
        <div class="file-list">${books.length ? books.slice(0, 10).map((book) => bookRow(book, covers.get(book.work_id))).join("") : `<div class="empty-state">Aucun livre suivi dans la base.</div>`}</div>
      </article>
    </section>
    ${recentTiles(dailyMap())}
    <article class="chart-card" data-card="works">${worksInner()}</article>
    <section class="dashboard-bottom">
      <article class="chart-card">
        ${heading("Records", "Tes meilleurs moments de lecture")}
        <div class="stats-records">
          ${record("Meilleur jour", bestDay ? `${formatDuration(bestDay.seconds)} · ${formatNumber(bestDay.pages)} p.` : "—", bestDay ? formatDate(bestDay.date) : "Pas encore de lecture")}
          ${record("Plus longue série", `${formatNumber(streak.best_days)} jours`, `En cours : ${formatNumber(streak.current_days)} j`)}
          ${record("Plus longue session", formatDuration(sessions.longest_seconds), `${formatNumber(sessions.count)} sessions au total`)}
        </div>
      </article>
    </section>
    ${insightsBlock(data.insights?.koreader, { kind: "koreader", stats, topWork: books[0] && { title: books[0].title, seconds: books[0].seconds } })}
    <p class="chart-note">${data.source === "history" ? "Liseuse débranchée : statistiques tirées de l’historique gardé par Libris. " : ""}Chaque page compte au plus ${formatNumber(stats.max_page_seconds)} s, comme dans KOReader. Une pause de plus de 10 min commence une nouvelle session ; une série compte les jours d’au moins 1 min de lecture.</p>`;
}

const ICONS = { "Temps de lecture": ["clock", "blue"], "Temps total": ["clock", "blue"], "Pages lues": ["book-open", "violet"], "Série en cours": ["arrow-trending-up", "green"], Sessions: ["sparkles", "amber"], KOReader: ["device-tablet", "green"], Tachimanga: ["book-open", "violet"], "Œuvres": ["book-open", "violet"], "Chapitres lus": ["arrow-trending-up", "green"] };

function metric(label, value, detail) {
  const [icon, tone] = ICONS[label] || ["clock", "blue"];
  return metricCard({ label, value, detail, icon, tone });
}

function heading(title, subtitle) {
  return `<div class="section-heading"><div><h2>${title}</h2><p>${subtitle}</p></div></div>`;
}

function bars(items, label, format = formatDuration) {
  const max = Math.max(1, ...items.map((item) => item.seconds));
  if (!items.some((item) => item.seconds)) return `<div class="empty-state">Aucune activité enregistrée.</div>`;
  return `<div class="bar-chart" role="img" aria-label="Temps de lecture">${items
    .map((item, index) => `<span title="${escapeHtml(item.date)} · ${escapeHtml(format(item.seconds))}" style="--bar:${item.seconds ? Math.max(3, (item.seconds / max) * 100) : 0}%"><i>${escapeHtml(String(label(item, index)))}</i></span>`)
    .join("")}</div>`;
}

function shareRow(label, seconds, total) {
  const percent = total ? Math.round((seconds / total) * 100) : 0;
  return `<div class="stats-share"><span class="badge badge-muted">${escapeHtml(label)}</span><span class="book-progress" role="progressbar" aria-label="${escapeHtml(label)}" aria-valuenow="${percent}" aria-valuemin="0" aria-valuemax="100"><i style="width:${percent}%"></i></span><span class="file-size">${formatDuration(seconds)} · ${percent} %</span></div>`;
}

function record(label, value, detail) {
  return `<div class="card-surface stats-record"><span class="metric-label">${escapeHtml(label)}</span><strong>${escapeHtml(value)}</strong><small>${escapeHtml(detail)}</small></div>`;
}

function bookRow(book, item) {
  // KOReader writes "N/A" when the book has no author.
  const authors = book.authors && book.authors !== "N/A" ? book.authors : "Auteur inconnu";
  const when = book.last_read_unix ? ` · ${formatRelative(book.last_read_unix)}` : "";
  const title = escapeHtml(book.title || "Titre inconnu");
  const name = book.work_id ? `<a class="text-link" href="#library/${encodeURIComponent(book.work_id)}">${title}</a>` : title;
  const cover = coverMarkup({ title: book.title || "?", cover_url: item?.cover_url });
  return `<div><span class="recent-cover" aria-hidden="true">${cover}</span><span><strong>${name}</strong><small>${escapeHtml(authors + when)}</small></span><span class="file-size">${formatDuration(book.seconds)} · ${formatNumber(book.pages)} p.</span></div>`;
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

// ---- Calendrier, habitudes et progression (calculés par le serveur, dessinés en SVG) ----

const WEEKDAY_NAMES = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
const LEVEL_LABELS = ["aucune", "moins de 15 min", "15–45 min", "45–90 min", "1 h 30 et plus"];
const daySeconds = (day) => day.koreader + day.tachimanga;
const shortDate = (iso) => new Date(`${iso}T12:00:00`).toLocaleDateString("fr-FR", { day: "numeric", month: "short", year: "numeric" });
const percent = (share) => `${Math.round(share * 100)} %`;

function topOf(koreader, tachimanga) {
  const book = koreader.available ? koreader.stats.books[0] : null;
  const work = tachimanga.imported ? tachimanga.works[0] : null;
  const best = [book, work].filter(Boolean).sort((a, b) => b.seconds - a.seconds)[0];
  return best && { title: best.title, seconds: best.seconds };
}

/** Books (KOReader) and works (Tachimanga) read on one day, per the current view. */
function dayDetails(context) {
  const koDays = new Map((context.stats?.days || []).map((day) => [day.date, day]));
  const tmDays = new Map((context.tmDays || []).map((day) => [day.day, day]));
  return (date) => [
    ...(context.kind !== "tachimanga" ? (koDays.get(date)?.books || []).map((book) => ({ title: book.title, seconds: book.seconds, pages: book.pages, source: "Liseuse" })) : []),
    ...(context.kind !== "koreader" ? (tmDays.get(date)?.titles || []).map(([title, seconds]) => ({ title, seconds, source: "Tachimanga" })) : []),
  ];
}

function insightsBlock(insights, context) {
  if (!insights) return "";
  if (!insights.total_seconds) return `<article class="chart-card"><div class="empty-state">Pas encore assez de lecture pour le calendrier et les habitudes.</div></article>`;
  calendar = { page: 0, selected: null, insights, details: dayDetails(context), kind: context.kind };
  return `
    <section class="stats-insights">
      <article class="chart-card" data-cal-card>${calendarCard()}</article>
      <div class="stats-duo">
        <article class="chart-card">${hoursCard(insights, context.kind)}</article>
        <article class="chart-card">${weekdayCard(insights)}</article>
      </div>
      <div class="stats-duo">
        <article class="chart-card">${habitsCard(insights, context)}</article>
        <article class="chart-card">${cumulativeCard(insights, context.kind)}</article>
      </div>
    </section>`;
}

/** Redraws the calendar card, then moves focus to `focus` (a selector) so keyboard users keep their place. */
function redrawCalendar(root, page, selected, focus) {
  const card = root.querySelector("[data-cal-card]");
  if (!card || !calendar.insights) return;
  calendar.page = page;
  calendar.selected = selected;
  card.innerHTML = calendarCard();
  card.querySelector(focus)?.focus();
}

function calendarCard() {
  const { insights, page, selected, kind } = calendar;
  const days = insights.calendar;
  const span = insights.calendar_weeks;
  const weeks = Math.ceil(days.length / 7);
  const endWeek = Math.max(1, weeks - page * span);
  const startWeek = Math.max(0, endWeek - span);
  const cells = days.slice(startWeek * 7, endWeek * 7);
  const read = cells.filter((day) => daySeconds(day) >= 60).length;
  const columns = endWeek - startWeek;
  const size = 14;
  const [left, top] = [30, 18];
  const focusDate = cells.some((day) => day.date === selected) ? selected : cells[cells.length - 1].date;
  const months = [];
  let lastMonth = -1;
  for (let column = 0; column < columns; column += 1) {
    const date = cells[column * 7].date;
    const month = Number(date.slice(5, 7));
    if (month !== lastMonth) {
      if (months.length && column - months[months.length - 1][0] < 3) months.pop();
      months.push([column, new Date(`${date}T12:00:00`).toLocaleDateString("fr-FR", { month: "short" })]);
      lastMonth = month;
    }
  }
  const label = (day) => {
    const parts = kind === "global" ? [`liseuse ${formatDuration(day.koreader)}`, `Tachimanga ${formatDuration(day.tachimanga)}`] : [daySeconds(day) ? formatDuration(daySeconds(day)) : "aucune lecture"];
    if (day.pages) parts.push(`${formatNumber(day.pages)} pages`);
    return `${formatDate(day.date)} : ${parts.join(", ")}`;
  };
  const rects = cells
    .map((day, index) => {
      const x = left + Math.floor(index / 7) * size;
      const y = top + (index % 7) * size;
      const text = escapeHtml(label(day));
      return `<rect class="cal-cell cal-l${day.level}${day.date === selected ? " is-selected" : ""}${day.date === insights.today ? " is-today" : ""}" x="${x}" y="${y}" width="${size - 3}" height="${size - 3}" rx="2.5" data-cal-day="${day.date}" role="button" tabindex="${day.date === focusDate ? 0 : -1}" aria-label="${text}" aria-pressed="${day.date === selected}"><title>${text}</title></rect>`;
    })
    .join("");
  const range = page ? `du ${shortDate(cells[0].date)} au ${shortDate(cells[cells.length - 1].date)}` : `sur les ${Math.round((columns * 7) / 30.44)} derniers mois`;
  const width = left + columns * size;
  return `
    <div class="section-heading stats-heading">
      <div><h2>Calendrier de lecture</h2><p><strong>${formatNumber(read)} jour${read > 1 ? "s" : ""} de lecture</strong> ${range} · choisis un jour pour le détail (flèches pour se déplacer)</p></div>
      <div class="stats-nav">
        <button class="filter-chip" type="button" data-cal-nav="1" aria-label="Période précédente" ${startWeek > 0 ? "" : "disabled"}>‹</button>
        <button class="filter-chip" type="button" data-cal-nav="-1" aria-label="Période suivante" ${page > 0 ? "" : "disabled"}>›</button>
      </div>
    </div>
    <div class="cal-scroll">
      <svg class="cal-svg" viewBox="0 0 ${width} ${top + 7 * size}" width="${width}" role="group" aria-label="Calendrier de lecture, ${read} jours de lecture ${range}">
        ${months.map(([column, name]) => `<text class="chart-axis" x="${left + column * size}" y="11">${escapeHtml(name)}</text>`).join("")}
        ${[[0, "lun"], [2, "mer"], [4, "ven"]].map(([row, name]) => `<text class="chart-axis" x="0" y="${top + row * size + 9}">${name}</text>`).join("")}
        ${rects}
      </svg>
    </div>
    <div class="cal-legend"><span>aucune</span>${LEVEL_LABELS.map((text, level) => `<i class="cal-cell cal-l${level}" title="${text}"></i>`).join("")}<span>plus de 1 h 30</span><small>nuances : moins de 15 min · 15–45 min · 45–90 min · 1 h 30 et plus</small></div>
    ${selected ? dayPanel(selected, cells.find((day) => day.date === selected)) : ""}`;
}

function dayPanel(date, day) {
  const items = calendar.details(date);
  const total = day ? daySeconds(day) : 0;
  const summary = total ? [formatDuration(total), day.pages ? `${formatNumber(day.pages)} pages` : "", `${items.length} titre${items.length > 1 ? "s" : ""}`].filter(Boolean).join(" · ") : "Aucune lecture ce jour-là.";
  return `<div class="card-surface cal-detail" aria-live="polite">
    <div class="stats-heading"><div><h3>${escapeHtml(formatDate(date))}</h3><small>${summary}</small></div><button class="filter-chip" type="button" data-cal-close aria-label="Fermer le détail du jour">Fermer</button></div>
    ${items.length ? `<div class="file-list">${items.map((item) => `<div><span><strong>${escapeHtml(item.title || "Titre inconnu")}</strong>${calendar.kind === "global" ? `<small><span class="badge badge-muted">${item.source}</span></small>` : ""}</span><span class="file-size">${formatDuration(item.seconds)}${item.pages != null ? ` · ${formatNumber(item.pages)} p.` : ""}</span></div>`).join("")}</div>` : ""}
  </div>`;
}

function barsSvg(values, labels, { highlight = () => false, peakIndex = -1, tip, aria }) {
  const width = 480;
  const height = 130;
  const step = width / values.length;
  const max = Math.max(1, ...values);
  const bars = values
    .map((value, index) => {
      const h = (value / max) * (height - 12);
      const tone = index === peakIndex ? "is-peak" : highlight(index) ? "is-range" : "";
      return h ? `<rect class="hab-bar ${tone}" x="${index * step + step * 0.15}" y="${height - h}" width="${step * 0.7}" height="${h}" rx="3"><title>${escapeHtml(tip(index, value))}</title></rect>` : "";
    })
    .join("");
  const axis = labels.map((text, index) => (text === "" ? "" : `<text class="chart-axis" x="${index * step + step / 2}" y="${height + 15}" text-anchor="middle">${text}</text>`)).join("");
  return { width, height, step, body: `<line class="chart-base" x1="0" x2="${width}" y1="${height}" y2="${height}"/>${bars}${axis}`, aria };
}

function hoursCard(insights, kind) {
  if (!insights.hours) return `${heading("À quelle heure je lis", "Tachimanga n’enregistre pas l’heure de lecture : ce graphique n’existe que pour la liseuse.")}`;
  const range = insights.usual_range;
  const total = insights.hours.reduce((sum, value) => sum + value, 0) || 1;
  const span = range ? (range.end - range.start + 24) % 24 || 24 : 0;
  const inRange = (hour) => range && (hour - range.start + 24) % 24 < span;
  const summary = range ? `plage habituelle ${range.start} h – ${range.end} h (${percent(range.share)} du temps) · pic à ${insights.peak_hour} h` : "";
  const chart = barsSvg(insights.hours, insights.hours.map((_, hour) => (hour % 6 === 0 || hour === 23 ? `${hour} h` : "")), {
    highlight: inRange,
    peakIndex: insights.peak_hour ?? -1,
    tip: (hour, value) => `${hour} h – ${hour + 1} h : ${formatDuration(value)} (${percent(value / total)})`,
  });
  const bands = range ? (range.start < range.end ? [[range.start, range.end - range.start]] : [[range.start, 24 - range.start], [0, range.end]]) : [];
  const note = kind === "global" ? " · liseuse uniquement (Tachimanga n’enregistre ni l’heure ni les sessions)" : "";
  return `${heading("À quelle heure je lis", escapeHtml(summary + note))}
    <svg class="hab-svg" viewBox="0 -4 ${chart.width} ${chart.height + 24}" role="img" aria-label="Temps de lecture selon l’heure. ${escapeHtml(summary)}">
      ${bands.map(([start, length]) => `<rect class="hab-band" x="${start * chart.step}" y="0" width="${length * chart.step}" height="${chart.height}" rx="4"/>`).join("")}
      ${chart.body}
    </svg>`;
}

function weekdayCard(insights) {
  const peak = insights.weekday_peak;
  const total = insights.weekdays.reduce((sum, value) => sum + value, 0) || 1;
  const summary = peak ? `tu lis le plus le ${WEEKDAY_NAMES[peak.day]} (${percent(peak.share)} du temps)` : "";
  const chart = barsSvg(insights.weekdays, WEEKDAYS, {
    peakIndex: peak ? peak.day : -1,
    highlight: () => true,
    tip: (day, value) => `${WEEKDAY_NAMES[day]} : ${formatDuration(value)} (${percent(value / total)})`,
  });
  return `${heading("Jour de la semaine", escapeHtml(summary))}
    <svg class="hab-svg" viewBox="0 -4 ${chart.width} ${chart.height + 24}" role="img" aria-label="Temps de lecture selon le jour de la semaine. ${escapeHtml(summary)}">${chart.body}</svg>`;
}

function habitsCard(insights, context) {
  const range = insights.usual_range;
  const middle = range ? (range.start + ((range.end - range.start + 24) % 24 || 24) / 2) % 24 : 0;
  const moment = middle >= 5 && middle < 12 ? "le matin" : middle >= 12 && middle < 17 ? "l’après-midi" : middle >= 17 && middle < 23 ? "le soir" : "la nuit";
  const last = (count) => insights.calendar.slice(-count);
  const read30 = last(30).filter((day) => daySeconds(day) >= 60).length;
  const perWeek = last(28).reduce((sum, day) => sum + daySeconds(day), 0) / 4;
  const sessions = context.stats?.sessions;
  const peak = insights.weekday_peak;
  const stats = context.stats;
  const rhythm = context.kind !== "tachimanga" && stats && stats.total_seconds >= 600 ? Math.round(stats.total_pages / (stats.total_seconds / 3600)) : null;
  const tmDays = context.kind === "tachimanga" ? (context.tmDays || []).filter((day) => day.works) : [];
  const items = [
    range && ["clock", "blue", `Tu lis surtout ${moment}`, `${range.start} h – ${range.end} h concentrent ${percent(range.share)} de ton temps de lecture${context.kind === "global" ? " sur la liseuse" : ""}.`],
    peak && ["arrow-trending-up", "green", `Ton jour : le ${WEEKDAY_NAMES[peak.day]}`, `${percent(peak.share)} de ta lecture tombe ce jour-là.`],
    sessions?.count && ["sparkles", "amber", `Une session dure ${formatDuration(sessions.average_seconds)}`, sessions.longest_start_unix ? `La plus longue : ${formatDuration(sessions.longest_seconds)}, le ${new Date(sessions.longest_start_unix * 1000).toLocaleDateString("fr-FR", { weekday: "long", day: "numeric", month: "long" })}.` : ""],
    ["arrow-trending-up", "green", `Régularité : ${read30} jour${read30 > 1 ? "s" : ""} sur 30`, `En moyenne ${formatDuration(perWeek)} par semaine sur les 4 dernières semaines.`],
    context.topWork && ["book-open", "violet", `Le plus lu : ${context.topWork.title}`, `${formatDuration(context.topWork.seconds)} au total.`],
    tmDays.length && ["book-open", "violet", `${(tmDays.reduce((sum, day) => sum + day.works, 0) / tmDays.length).toFixed(1).replace(".", ",")} œuvres par jour de lecture`, `Jusqu’à ${Math.max(...tmDays.map((day) => day.works))} œuvres le même jour.`],
    rhythm && ["device-tablet", "blue", `Rythme : ${rhythm} pages / heure`, "Sur la liseuse, toutes lectures confondues (un manga se tourne plus vite qu’un roman)."],
  ].filter(Boolean);
  return `${heading("Mes habitudes", "Calculées sur tes vraies données")}
    <ul class="hab-list">${items.map(([icon, tone, title, detail]) => `<li><span class="metric-icon ${tone}" data-icon="${icon}" aria-hidden="true"></span><span><strong>${escapeHtml(title)}</strong><small>${escapeHtml(detail)}</small></span></li>`).join("")}</ul>`;
}

function cumulativeCard(insights, kind) {
  const points = insights.cumulative;
  const last = points[points.length - 1];
  const width = 480;
  const height = 130;
  const max = Math.max(1, last.seconds);
  const x = (index) => (points.length > 1 ? (index / (points.length - 1)) * width : width);
  const y = (seconds) => height - (seconds / max) * (height - 8);
  const line = points.map((point, index) => `${index ? "L" : "M"}${x(index).toFixed(1)},${y(point.seconds).toFixed(1)}`).join(" ");
  const pages = last.pages ? ` et ${formatNumber(last.pages)} pages` : "";
  const summary = `${formatDuration(last.seconds)}${pages} depuis le ${formatDate(insights.first_day)}`;
  return `${heading("Progression cumulée", escapeHtml(summary))}
    <svg class="hab-svg" viewBox="0 -4 ${width} ${height + 24}" role="img" aria-label="Temps de lecture cumulé : ${escapeHtml(summary)}">
      <defs><linearGradient id="cumul-${kind}" x1="0" x2="0" y1="0" y2="1"><stop offset="0" stop-color="var(--accent)" stop-opacity=".35"/><stop offset="1" stop-color="var(--accent)" stop-opacity="0"/></linearGradient></defs>
      <path d="${line} L${width},${height} L0,${height} Z" fill="url(#cumul-${kind})"/>
      <path class="cumul-line" d="${line}"/>
      <line class="chart-base" x1="0" x2="${width}" y1="${height}" y2="${height}"/>
      <text class="chart-axis" x="0" y="${height + 15}">${escapeHtml(shortDate(insights.first_day))}</text>
      <text class="chart-axis" x="${width}" y="${height + 15}" text-anchor="end">aujourd’hui</text>
    </svg>`;
}


// ---- Recent figures, activity chart, timeline and per-work breakdown ----

const pad = (n) => String(n).padStart(2, "0");
const isoOf = (date) => `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
const addDays = (iso, n) => {
  const date = new Date(`${iso}T12:00:00`);
  date.setDate(date.getDate() + n);
  return isoOf(date);
};

/** date -> { seconds, pages } for the current view. */
function dailyMap() {
  const map = new Map();
  const add = (date, seconds, pages = 0) => {
    const old = map.get(date) || { seconds: 0, pages: 0 };
    map.set(date, { seconds: old.seconds + seconds, pages: old.pages + pages });
  };
  if (ctx.view !== "tachimanga" && ctx.koreader?.available) ctx.koreader.stats.days.forEach((d) => add(d.date, d.seconds, d.pages));
  if (ctx.view !== "koreader" && ctx.tachimanga?.imported) dayItems(ctx.tachimanga).forEach((d) => add(d.date, d.seconds));
  return map;
}

const sumRange = (map, from, to, key = "seconds") => {
  let total = 0;
  for (let day = from; day <= to; day = addDays(day, 1)) total += map.get(day)?.[key] || 0;
  return total;
};

function deltaText(current, previous, label) {
  if (!current && !previous) return "";
  if (!previous) return `nouveau (rien ${label})`;
  const pct = Math.round(((current - previous) / previous) * 100);
  return `${pct >= 0 ? "▲" : "▼"} ${Math.abs(pct)} % ${label}`;
}

function recentTiles(map) {
  const today = isoOf(new Date());
  const monday = addDays(today, -((new Date(`${today}T12:00:00`).getDay() + 6) % 7));
  const day = sumRange(map, today, today);
  const week = sumRange(map, monday, today);
  const avg = sumRange(map, addDays(today, -29), today) / 30;
  const tiles = [
    ["Aujourd’hui", formatDuration(day), deltaText(day, sumRange(map, addDays(today, -1), addDays(today, -1)), "vs hier")],
    ["Cette semaine", formatDuration(week), deltaText(week, sumRange(map, addDays(monday, -7), addDays(today, -7)), "vs la semaine dernière au même jour")],
    ["Moyenne par jour", formatDuration(avg), `sur 30 jours · ${deltaText(avg, sumRange(map, addDays(today, -59), addDays(today, -30)) / 30, "vs les 30 jours d’avant")}`],
  ];
  return `<section class="metric-grid metric-grid-three">${tiles.map(([label, value, detail]) => metric(label, value, detail)).join("")}</section>`;
}

/** Bars over a chosen period (30 days, 90 days, one year), by day or by week, with the change against the previous period. */
function activityInner() {
  const map = dailyMap();
  const koreaderOnly = ctx.view === "koreader";
  const metricKey = koreaderOnly ? ui.metric : "seconds";
  const today = isoOf(new Date());
  const end = addDays(today, -ui.offset * ui.period);
  const start = addDays(end, 1 - ui.period);
  const weekly = ui.period > 31;
  const items = [];
  for (let day = start; day <= end; ) {
    const length = weekly ? Math.min(7, ui.period - items.length * 7) : 1;
    const last = addDays(day, length - 1);
    items.push({ date: length > 1 ? `${day} → ${last}` : day, from: day, seconds: sumRange(map, day, last), pages: sumRange(map, day, last, "pages") });
    day = addDays(last, 1);
  }
  const total = items.reduce((sum, item) => sum + item[metricKey], 0);
  const previous = sumRange(map, addDays(start, -ui.period), addDays(start, -1), metricKey);
  let lastMonth = "";
  const label = (item) => {
    const month = item.from.slice(0, 7);
    if (weekly) {
      const first = month !== lastMonth;
      lastMonth = month;
      return first ? new Date(`${item.from}T12:00:00`).toLocaleDateString("fr-FR", { month: "short" }) : "";
    }
    return Number(item.from.slice(8)) % 5 === 0 ? Number(item.from.slice(8)) : "";
  };
  const amount = (value) => (metricKey === "pages" ? `${formatNumber(value)} pages` : formatDuration(value));
  const chips = [[30, "30 jours"], [90, "90 jours"], [365, "1 an"]].map(([n, text]) => `<button class="filter-chip${ui.period === n ? " active" : ""}" type="button" data-period="${n}" aria-pressed="${ui.period === n}">${text}</button>`).join("");
  const metrics = koreaderOnly ? [["seconds", "Temps"], ["pages", "Pages"]].map(([k, text]) => `<button class="filter-chip${ui.metric === k ? " active" : ""}" type="button" data-metric="${k}" aria-pressed="${ui.metric === k}">${text}</button>`).join("") : "";
  const nav = `<button class="filter-chip" type="button" data-period-nav="1" aria-label="Période précédente">‹</button><button class="filter-chip" type="button" data-period-nav="-1" aria-label="Période suivante" ${ui.offset ? "" : "disabled"}>›</button>`;
  return `<div class="section-heading stats-heading"><div><h2>${metricKey === "pages" ? "Pages lues" : "Temps de lecture"}</h2><p>${weekly ? "Par semaine" : "Par jour"} · du ${escapeHtml(shortDate(start))} au ${escapeHtml(shortDate(end))} · ${amount(total)} ${escapeHtml(deltaText(total, previous, "vs période précédente"))}</p></div><div class="stats-nav">${metrics}${chips}${nav}</div></div>
    ${bars(items.map((i) => ({ ...i, seconds: i[metricKey] })), (item) => label(item), amount)}
    <p class="chart-note">Les jours sans lecture restent vides.${ctx.view === "global" ? " Liseuse et Tachimanga sont additionnées." : ""}</p>`;
}

const workCover = (line) => coverMarkup({ title: line.name, cover_url: (line.item_id && ctx.covers.get(line.item_id)?.cover_url) || (line.cover_work ? `/api/tachimanga/cover?work=${encodeURIComponent(line.cover_work)}` : null) });

/** One row per work, reader and Tachimanga merged when linked to the same library item. */
function worksInner() {
  const breakdown = ctx.koreader?.works;
  if (!breakdown) return `${heading("Répartition par œuvre", "Indisponible : statistiques non chargées")}`;
  const view = ctx.view;
  const history = ui.worksMode === "history" && view !== "koreader";
  const value = (line) => (history ? (view === "tachimanga" ? line.tachimanga_cumulative : line.history) : view === "koreader" ? line.koreader : view === "tachimanga" ? line.tachimanga : line.seconds);
  const lines = breakdown.works.filter((line) => value(line) > 0).sort((a, b) => value(b) - value(a));
  const total = Math.max(1, lines.reduce((sum, line) => sum + value(line), 0));
  const shown = ui.worksAll ? lines : lines.slice(0, 8);
  const hasCumulative = view !== "koreader" && lines.some((line) => line.tachimanga_cumulative);
  const modes = hasCumulative ? [["dated", "Temps daté"], ["history", "Temps historique"]].map(([k, text]) => `<button class="filter-chip${(history ? "history" : "dated") === k ? " active" : ""}" type="button" data-works-mode="${k}" aria-pressed="${(history ? "history" : "dated") === k}">${text}</button>`).join("") : "";
  const subtitle = history ? "Part du temps historique (liseuse + cumul Tachimanga, avec ou sans date)" : "Part du temps daté jour par jour";
  if (!lines.length) return `${heading("Répartition par œuvre", "Aucune lecture")}`;
  const rows = shown.map((line) => {
    const share = Math.round((value(line) / total) * 100);
    const name = line.item_id ? `<a class="text-link" href="#library/${encodeURIComponent(line.item_id)}">${escapeHtml(line.name)}</a>` : escapeHtml(line.name);
    const badges = view === "global" ? `${line.koreader ? `<span class="badge badge-muted">Liseuse</span> ` : ""}${line.tachimanga || line.tachimanga_cumulative ? `<span class="badge badge-muted">Tachimanga</span>` : ""}` : "";
    const undated = history && line.undated > 60 ? ` · dont ${formatDuration(line.undated)} sans date` : "";
    const detail = [line.books ? `${line.books} livre(s) ou chapitre(s)` : "", line.pages ? `${formatNumber(line.pages)} pages` : ""].filter(Boolean).join(" · ");
    return `<li class="works-row"><span class="recent-cover" aria-hidden="true">${workCover(line)}</span><span class="works-name"><strong>${name}</strong> ${badges}<small>${escapeHtml(detail)}</small></span><span class="book-progress" role="progressbar" aria-label="${escapeHtml(line.name)}" aria-valuenow="${share}" aria-valuemin="0" aria-valuemax="100"><i style="width:${share}%"></i></span><span class="file-size">${formatDuration(value(line))}${escapeHtml(undated)} · ${share} %</span></li>`;
  }).join("");
  const more = lines.length > 8 ? `<button class="filter-chip" type="button" data-works-all>${ui.worksAll ? "Réduire" : `Afficher les ${lines.length} œuvres`}</button>` : "";
  return `<div class="section-heading stats-heading"><div><h2>Répartition par œuvre</h2><p>${lines.length} œuvre(s) · ${subtitle}</p></div><div class="stats-nav">${modes}</div></div><ul class="works-list">${rows}</ul>${more}`;
}

/** Periods in which each Tachimanga work was read, on one time scale (works linked to one library item are one line). */
function timelineInner() {
  const data = ctx.tachimanga;
  if (!data?.imported) return "";
  const groups = new Map();
  for (const work of data.works) {
    const match = work.match && work.match.kind !== "suggestion" ? work.match : null;
    const key = match ? match.item_id : work.work_id;
    const group = groups.get(key) || { name: match?.item_title || work.title, item_id: match?.item_id || null, cover_work: null, seconds: 0, dates: new Set() };
    group.seconds += work.seconds;
    work.dates.forEach((d) => group.dates.add(d));
    if (work.has_cover && !group.cover_work) group.cover_work = work.work_id;
    groups.set(key, group);
  }
  const all = [...groups.values()].filter((g) => g.dates.size).map((g) => {
    const dates = [...g.dates].sort();
    return { ...g, dates, first: dates[0], last: dates[dates.length - 1] };
  });
  if (!all.length) return "";
  all.sort((a, b) => (ui.timelineSort === "chrono" ? a.first.localeCompare(b.first) : b.last.localeCompare(a.last)));
  const today = isoOf(new Date());
  const origin = all.reduce((min, g) => (g.first < min ? g.first : min), today);
  const span = Math.max(1, (new Date(`${today}T12:00:00`) - new Date(`${origin}T12:00:00`)) / 864e5);
  const W = 1000;
  const x = (iso) => (((new Date(`${iso}T12:00:00`) - new Date(`${origin}T12:00:00`)) / 864e5) / span) * W;
  const years = [];
  for (let year = Number(origin.slice(0, 4)) + 1; year <= Number(today.slice(0, 4)); year += 1) years.push(year);
  const dot = Math.max(2, W / span);
  const rows = (ui.timelineAll ? all : all.slice(0, 15)).map((g) => {
    const range = g.first === g.last ? shortDate(g.first) : `${shortDate(g.first)} → ${shortDate(g.last)}`;
    const aria = `Lu du ${formatDate(g.first)} au ${formatDate(g.last)}, ${g.dates.length} jour${g.dates.length > 1 ? "s" : ""} de lecture`;
    const name = g.item_id ? `<a class="text-link" href="#library/${encodeURIComponent(g.item_id)}">${escapeHtml(g.name)}</a>` : escapeHtml(g.name);
    return `<li class="timeline-row" title="${escapeHtml(`${g.name} · ${formatDuration(g.seconds)} daté`)}"><span class="recent-cover" aria-hidden="true">${workCover(g)}</span><span class="timeline-name">${name}</span>
      <svg viewBox="0 0 ${W} 16" preserveAspectRatio="none" role="img" aria-label="${escapeHtml(aria)}"><line class="chart-base" x1="0" x2="${W}" y1="8" y2="8"/><line class="timeline-span" x1="${x(g.first)}" x2="${x(g.last) + dot}" y1="8" y2="8"/>${g.dates.map((d) => `<rect class="timeline-dot" x="${x(d)}" y="3" width="${dot}" height="10"/>`).join("")}</svg>
      <small class="timeline-dates">${escapeHtml(range)} · ${g.dates.length} j</small></li>`;
  }).join("");
  const axis = `<li class="timeline-row timeline-axis" aria-hidden="true"><span></span><span></span><svg viewBox="0 0 ${W} 16" preserveAspectRatio="none">${years.map((y) => `<line class="chart-base" x1="${x(`${y}-01-01`)}" x2="${x(`${y}-01-01`)}" y1="0" y2="16"/>`).join("")}</svg><small>${years.join(" · ")}</small></li>`;
  const sorts = [["recent", "Plus récentes"], ["chrono", "Ordre chronologique"]].map(([k, text]) => `<button class="filter-chip${ui.timelineSort === k ? " active" : ""}" type="button" data-timeline-sort="${k}" aria-pressed="${ui.timelineSort === k}">${text}</button>`).join("");
  const more = all.length > 15 ? `<button class="filter-chip" type="button" data-timeline-all>${ui.timelineAll ? "Réduire" : `Afficher les ${all.length} œuvres`}</button>` : "";
  return `<div class="section-heading stats-heading"><div><h2>Frise des œuvres</h2><p>${all.length} œuvre(s) · un trait par jour de lecture · du ${escapeHtml(shortDate(origin))} à aujourd’hui</p></div><div class="stats-nav">${sorts}</div></div><ol class="works-timeline">${axis}${rows}</ol>${more}`;
}
