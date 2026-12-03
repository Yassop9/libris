/** Online light novels: pick a source, search, choose chapters, download an EPUB into a library folder. */
import { apiGet, apiPost, coverMarkup, escapeHtml } from "./api.js";
import { renderIcons } from "./icons.js";
import { confirmAction, toast, withBusy } from "./ui-kit.js";

const MAX_CHAPTERS = 500;
const CONFIRM_ABOVE = 50;
const plural = (n, word) => `${n} ${word}${n > 1 ? "s" : ""}`;

function setupBanner(status) {
  const problems = [];
  if (!status.node) problems.push(`Node.js est introuvable. ${status.node_hint}`);
  else if (!status.deps) problems.push(`Le moteur n’est pas installé. ${status.deps_hint}`);
  if (!status.sandbox) problems.push("L’isolation des plugins (bac à sable macOS ou AppContainer Windows) est indisponible : les sources LNReader sont désactivées.");
  const plugins = status.plugins
    ? ""
    : `<button class="button button-primary" type="button" data-ln-plugins>Télécharger les plugins LNReader</button>`;
  if (!problems.length && !plugins) return "";
  return `<div class="search-warning">${problems.map(escapeHtml).join("<br>")}${plugins ? `${problems.length ? "<br>" : ""}Les plugins des sources LNReader ne sont pas encore téléchargés (dépôt officiel, HTTPS). Yarashii fonctionne sans eux. ${plugins}` : ""}</div>`;
}

const STATES = {
  available: ["Disponible", "badge-success"],
  protected: ["Protégée par une vérification anti-robot", "badge-muted"],
  broken: ["Plugin à mettre à jour", "badge-muted"],
  unavailable: ["Temporairement indisponible", "badge-muted"],
};

function sourceRow(source) {
  const [label, tone] = source.check ? STATES[source.check.state] || STATES.unavailable : ["Pas encore vérifiée", "badge-muted"];
  const when = source.check ? ` · ${new Date(source.check.checked * 1000).toLocaleString("fr-FR", { dateStyle: "short", timeStyle: "short" })}` : "";
  const detail = source.check?.message && source.check.state !== "available" ? `<small>${escapeHtml(source.check.message)}</small>` : "";
  return `<article class="connector-row" data-ln-source="${escapeHtml(source.id)}">
    <div class="connector-info"><strong>${escapeHtml(source.name)}</strong> <span class="badge ${tone}">${escapeHtml(label)}</span><small>${escapeHtml(source.site)}${escapeHtml(when)}</small>${detail}</div>
    <button class="button button-subtle" type="button" data-ln-check>Vérifier</button>
    <button class="toggle-switch${source.enabled ? " on" : ""}" type="button" role="switch" aria-checked="${source.enabled}" aria-label="Utiliser ${escapeHtml(source.name)}" data-ln-enable><i></i></button>
  </article>`;
}

function resultCard(hit, sourceName) {
  const cover = coverMarkup({ title: hit.name, author: "" }) + (hit.cover ? `<img class="cover-image" src="${escapeHtml(hit.cover)}" alt="" loading="lazy" referrerpolicy="no-referrer" onerror="this.remove()" />` : "");
  return `<article class="search-result"><span class="search-result-cover">${cover}</span><div class="search-result-info"><strong>${escapeHtml(hit.name)}</strong><span class="search-result-meta"><span class="source-tag">${escapeHtml(sourceName)}</span></span><span class="search-result-actions"><button class="button button-subtle" type="button" data-ln-open="${escapeHtml(hit.path)}" data-ln-source-id="${escapeHtml(hit.source)}">Voir la fiche</button></span></div></article>`;
}

// "Chapitre 138 - Chapitre 138" → "Chapitre 138".
const chapterName = (name) => {
  const [head, ...rest] = name.split(" - ");
  return rest.length && rest.join(" - ").trim() === head.trim() ? head.trim() : name;
};

function novelPanel(novel, roots, exported = new Set()) {
  const total = novel.chapters.length;
  const volumes = novel.kind === "volumes";
  const unit = volumes ? "volume" : "chapitre";
  const last = Math.min(total, CONFIRM_ABOVE);
  const meta = [novel.author, novel.status, novel.genres].filter(Boolean).map(escapeHtml).join(" · ");
  const done = novel.chapters.filter((c) => exported.has(c.path)).length;
  const next = novel.chapters.findIndex((c) => !exported.has(c.path)) + 1;
  const presets = [
    [`Les ${last} premiers`, 1, last],
    ...(done && next ? [[`Reprendre au n° ${next}`, next, Math.min(total, next + CONFIRM_ABOVE - 1)]] : []),
    ...(total > CONFIRM_ABOVE ? [[`Les ${CONFIRM_ABOVE} derniers`, total - CONFIRM_ABOVE + 1, total]] : []),
    [total > MAX_CHAPTERS ? `Les ${MAX_CHAPTERS} premiers` : `Tout (${total})`, 1, Math.min(total, MAX_CHAPTERS)],
  ];
  return `<div class="ln-novel-head"><span class="search-result-cover">${coverMarkup({ title: novel.title, author: novel.author })}${novel.cover ? `<img class="cover-image" src="${escapeHtml(novel.cover)}" alt="" referrerpolicy="no-referrer" onerror="this.remove()" />` : ""}</span>
    <div><h3>${escapeHtml(novel.title)}</h3><p class="ln-meta">${meta}</p><p class="ln-summary">${escapeHtml(novel.summary || "Pas de résumé.")}</p><p class="ln-meta">${plural(total, unit)} disponible${total > 1 ? "s" : ""}${done ? ` · ${done} déjà exporté${done > 1 ? "s" : ""}` : ""}</p></div></div>
  ${total ? `<form class="ln-download" data-ln-download>
    <div class="ln-presets" role="group" aria-label="Choix rapide">${presets.map(([label, a, b]) => `<button class="filter-chip" type="button" data-ln-range="${a}-${b}">${escapeHtml(label)}</button>`).join("")}</div>
    <div class="ln-download-row">
      <label>Du n°<input name="from" type="number" min="1" max="${total}" value="${done && next ? next : 1}" required /></label>
      <label>au n°<input name="to" type="number" min="1" max="${total}" value="${done && next ? Math.min(total, next + CONFIRM_ABOVE - 1) : last}" required /></label>
      <label>Dossier de la bibliothèque<select name="root" required>${roots.map((root) => `<option value="${escapeHtml(root.id)}">${escapeHtml(root.name)}</option>`).join("")}</select></label>
      <button class="button button-primary" type="submit" data-ln-submit ${roots.length ? "" : "disabled"}>Télécharger</button>
    </div>
  </form>
  <p class="ln-meta" data-ln-progress aria-live="polite">${roots.length ? "Fichiers rangés dans Light Novels/ de ce dossier." : "Ajoute d’abord un dossier de bibliothèque dans les réglages."}</p>
  <p class="ln-hint">Clique un ${unit} pour commencer là, Maj + clic pour finir là.</p>
  <ol class="ln-chapters">${novel.chapters.map((c, i) => `<li><button type="button" data-ln-pick="${i + 1}"><span>${i + 1}.</span> ${escapeHtml(chapterName(c.name))}${exported.has(c.path) ? ` <span class="badge badge-success">Exporté</span>` : ""}</button></li>`).join("")}</ol>` : `<div class="empty-state"><strong>Aucun ${unit} trouvé</strong></div>`}`;
}

/** Reflects the chosen range: highlighted rows, button label, and the first row scrolled into view. */
function syncRange(panel, novel, scroll) {
  const form = panel.querySelector("[data-ln-download]");
  if (!form) return;
  const total = novel.chapters.length;
  const from = Number(form.elements.from.value);
  const to = Number(form.elements.to.value);
  const valid = from >= 1 && to >= from && to <= total;
  const count = valid ? to - from + 1 : 0;
  const unit = novel.kind === "volumes" ? "volume" : "chapitre";
  const button = form.querySelector("[data-ln-submit]");
  button.textContent = !valid ? "Plage invalide" : count > MAX_CHAPTERS ? `${MAX_CHAPTERS} ${unit}s au plus` : `Télécharger ${plural(count, unit)}`;
  button.disabled = !valid || count > MAX_CHAPTERS || !form.elements.root.options.length;
  panel.querySelectorAll("[data-ln-pick]").forEach((row) => {
    const n = Number(row.dataset.lnPick);
    row.classList.toggle("selected", valid && n >= from && n <= to);
  });
  panel.querySelectorAll("[data-ln-range]").forEach((chip) => chip.classList.toggle("active", chip.dataset.lnRange === `${from}-${to}`));
  if (scroll && valid) {
    const row = panel.querySelector(`[data-ln-pick="${from}"]`);
    // .ln-chapters is positioned, so offsetTop is already relative to the list.
    row?.parentElement.parentElement.scrollTo({ top: row.parentElement.offsetTop - 4, behavior: "smooth" });
  }
}

async function pollProgress(label, signal) {
  while (!signal.stopped) {
    await new Promise((resolve) => setTimeout(resolve, 1500));
    if (signal.stopped) break;
    try {
      const { progress } = await apiGet("/api/lightnovels/status");
      if (progress) label.textContent = `${progress.done}/${progress.total} · ${progress.current}${progress.reused ? " (déjà récupéré)" : ""}`;
    } catch {}
  }
}

export async function initializeLightNovels(root) {
  const section = root.querySelector("[data-ln-online]");
  if (!section) return;
  const [setup, form, results, panel, sourcesBox, sourcesToggle] = ["[data-ln-setup]", "[data-ln-form]", "#ln-results", "[data-ln-novel]", "[data-ln-sources]", "[data-ln-sources-toggle]"].map((selector) => section.querySelector(selector));
  let sources = [];
  let current = null;
  let polling = false;

  const drawSources = (checking) => {
    sourcesBox.innerHTML = `<div class="section-heading"><div><h3>État des sources</h3><p>Désactive une source pour l’ignorer dans la recherche. « Vérifier » envoie une requête de test (90 s au plus).</p></div><button class="button" type="button" data-ln-check-all${checking ? " disabled" : ""}>${checking ? "Vérification en cours…" : "Vérifier toutes les sources"}</button></div>${sources.length ? sources.map(sourceRow).join("") : `<div class="empty-state"><strong>Aucune source</strong></div>`}`;
  };
  const drawForm = (selected = form.elements.source.value) => {
    const active = sources.filter((s) => s.enabled);
    form.elements.source.innerHTML = `<option value="">Toutes les sources actives</option>${active.map((s) => `<option value="${escapeHtml(s.id)}">${escapeHtml(s.name)}${s.kind === "volumes" ? " (volumes)" : ""}</option>`).join("")}`;
    if (active.some((s) => s.id === selected)) form.elements.source.value = selected;
    form.elements.source.disabled = false;
  };
  const loadSources = async () => {
    const data = await apiGet("/api/lightnovels/sources");
    sources = data.sources;
    setup.innerHTML = setupBanner(data.status);
    drawForm();
    drawSources(data.checking);
    if (data.checking && !polling) pollChecks();
  };
  // While a full check runs in the background, refresh the list until it ends.
  const pollChecks = async () => {
    polling = true;
    try {
      for (;;) {
        await new Promise((resolve) => setTimeout(resolve, 2500));
        const data = await apiGet("/api/lightnovels/sources");
        sources = data.sources;
        drawSources(data.checking);
        if (!data.checking) break;
      }
    } catch (error) {
      toast(`Suivi de la vérification interrompu : ${error.message}`, "error");
      drawSources(false);
    }
    polling = false;
    drawForm();
  };
  sourcesToggle.addEventListener("click", () => {
    sourcesBox.hidden = !sourcesBox.hidden;
    sourcesToggle.setAttribute("aria-expanded", String(!sourcesBox.hidden));
  });
  sourcesBox.addEventListener("click", async (event) => {
    const row = event.target.closest("[data-ln-source]");
    try {
      if (event.target.closest("[data-ln-check-all]")) {
        await apiPost("/api/lightnovels/sources/check", {});
        drawSources(true);
        pollChecks();
      } else if (row && event.target.closest("[data-ln-enable]")) {
        const source = sources.find((s) => s.id === row.dataset.lnSource);
        ({ sources } = await apiPost("/api/lightnovels/sources/enabled", { id: source.id, enabled: !source.enabled }));
        drawSources(false);
        drawForm();
      } else if (row && event.target.closest("[data-ln-check]")) {
        const button = event.target.closest("[data-ln-check]");
        await withBusy(button, "Vérification…", async () => {
          ({ sources } = await apiPost("/api/lightnovels/sources/check", { id: row.dataset.lnSource }));
        });
        drawSources(false);
      }
    } catch (error) {
      toast(error.message, "error");
    }
  });
  try {
    await loadSources();
  } catch (error) {
    setup.innerHTML = `<div class="search-warning">${escapeHtml(error.message)}</div>`;
    return;
  }

  setup.addEventListener("click", (event) => {
    const button = event.target.closest("[data-ln-plugins]");
    if (!button) return;
    withBusy(button, "Téléchargement…", async () => {
      try {
        const { report } = await apiPost("/api/lightnovels/plugins/update");
        toast(`${plural(report.installed, "plugin")} installé${report.installed > 1 ? "s" : ""}${report.failed.length ? `, ${report.failed.length} en échec` : ""}.`);
        await loadSources();
      } catch (error) {
        toast(error.message, "error");
      }
    });
  });

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const source = form.elements.source.value;
    const query = form.elements.q.value.trim();
    if (!query) return;
    panel.hidden = true;
    results.innerHTML = `<div class="empty-state">Recherche de « ${escapeHtml(query)} »…</div>`;
    try {
      const data = await apiGet(`/api/lightnovels/search?source=${encodeURIComponent(source)}&q=${encodeURIComponent(query)}`);
      const hits = data.results.map((hit) => ({ ...hit, source: hit.source || source, source_name: hit.source_name || sources.find((s) => s.id === source)?.name || source }));
      const notes = [
        ...(data.errors || []).map((e) => `${e.source} : ${e.message}`),
        ...(data.ignored?.length ? [`Ignorée${data.ignored.length > 1 ? "s" : ""} (vérification anti-robot, jamais contournée) : ${data.ignored.join(", ")}`] : []),
      ];
      const warning = notes.length ? `<p class="search-warning">${notes.map(escapeHtml).join("<br>")}</p>` : "";
      results.innerHTML = hits.length
        ? `${warning}<p class="search-count">${plural(hits.length, "résultat")}</p><div class="search-results">${hits.map((hit) => resultCard(hit, hit.source_name)).join("")}</div>`
        : `${warning}<div class="empty-state"><strong>Aucun résultat</strong><p>Essaie un autre titre ou une autre source.</p></div>`;
      current = { hits };
      renderIcons(results);
      loadSources().catch(() => {}); // the search refreshed each source's state
    } catch (error) {
      results.innerHTML = `<div class="search-warning">${escapeHtml(error.message)}</div>`;
    }
  });

  results.addEventListener("click", (event) => {
    const button = event.target.closest("[data-ln-open]");
    if (!button) return;
    withBusy(button, "Ouverture…", async () => {
      try {
        const url = button.dataset.lnOpen;
        const source = button.dataset.lnSourceId;
        const [{ novel, exported }, { roots }] = await Promise.all([
          apiGet(`/api/lightnovels/novel?source=${encodeURIComponent(source)}&url=${encodeURIComponent(url)}`),
          apiGet("/api/library/roots"),
        ]);
        current = { source, url, novel };
        panel.innerHTML = novelPanel(novel, roots, new Set(exported));
        panel.hidden = false;
        syncRange(panel, novel, true);
        panel.scrollIntoView({ behavior: "smooth", block: "start" });
      } catch (error) {
        toast(error.message, "error");
      }
    });
  });

  panel.addEventListener("input", (event) => {
    if (event.target.closest("[data-ln-download]")) syncRange(panel, current.novel, event.target.name === "from");
  });
  panel.addEventListener("click", (event) => {
    const form = panel.querySelector("[data-ln-download]");
    const chip = event.target.closest("[data-ln-range]");
    const pick = event.target.closest("[data-ln-pick]");
    if (!form || (!chip && !pick)) return;
    if (chip) {
      [form.elements.from.value, form.elements.to.value] = chip.dataset.lnRange.split("-");
    } else {
      const n = Number(pick.dataset.lnPick);
      const from = Number(form.elements.from.value);
      if (event.shiftKey && n >= from) form.elements.to.value = n;
      else {
        // Keep the size of the current range when moving its start.
        const size = Math.max(1, Number(form.elements.to.value) - from + 1);
        form.elements.from.value = n;
        form.elements.to.value = Math.min(current.novel.chapters.length, n + Math.min(size, MAX_CHAPTERS) - 1);
      }
    }
    syncRange(panel, current.novel, Boolean(chip));
  });

  panel.addEventListener("submit", async (event) => {
    event.preventDefault();
    const data = new FormData(event.target);
    const [from, to] = [Number(data.get("from")), Number(data.get("to"))];
    const { novel } = current;
    const unit = novel.kind === "volumes" ? "volume" : "chapitre";
    if (!(from >= 1 && to >= from && to <= novel.chapters.length)) return toast("Plage invalide.", "error");
    if (to - from + 1 > MAX_CHAPTERS) return toast(`${plural(MAX_CHAPTERS, unit)} au maximum par téléchargement.`, "error");
    const count = to - from + 1;
    if (count > CONFIRM_ABOVE || novel.kind === "volumes") {
      const ok = await confirmAction({
        title: `Télécharger ${plural(count, unit)} ?`,
        message: "Cela peut prendre plusieurs minutes (une pause est faite entre deux requêtes). Ne télécharge que ce que tu as le droit de lire hors ligne.",
        confirmLabel: "Télécharger",
      });
      if (!ok) return;
    }
    const label = panel.querySelector("[data-ln-progress]");
    const signal = { stopped: false };
    pollProgress(label, signal);
    await withBusy(event.target.querySelector("button[type=submit]"), "Téléchargement…", async () => {
      try {
        const report = await apiPost("/api/lightnovels/download", { source: current.source, url: current.url, chapters: [from, to], root_id: data.get("root") });
        const where = report.files[0] || "";
        toast(`${plural(report.exported, unit)} ${report.exported > 1 ? "exportés" : "exporté"} : ${where}${report.failed.length ? ` (${report.failed.length} ignoré${report.failed.length > 1 ? "s" : ""})` : ""}`, report.failed.length ? "error" : "success");
        label.textContent = report.failed.length ? `Ignorés : ${report.failed.join(" ; ")}` : "Terminé. Le livre apparaît dans la bibliothèque après actualisation.";
      } catch (error) {
        toast(error.message, "error");
        label.textContent = error.message;
      } finally {
        signal.stopped = true;
      }
    });
  });
}
