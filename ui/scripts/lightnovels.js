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

const GROUP = 50;

/** Address of the novel on its site, or "" when it would not be a plain web page. */
function pageUrl(novel) {
  const url = /^https?:\/\//.test(novel.path) ? novel.path : `${(novel.site || "").replace(/\/$/, "")}/${novel.path.replace(/^\//, "")}`;
  return /^https?:\/\//.test(url) ? url : "";
}

function novelPanel(novel, roots, exported = new Set()) {
  const total = novel.chapters.length;
  const unit = novel.kind === "volumes" ? "volume" : "chapitre";
  const meta = [novel.author, novel.status, novel.genres].filter(Boolean).map(escapeHtml).join(" · ");
  const done = novel.chapters.filter((c) => exported.has(c.path)).length;
  const groups = [];
  for (let a = 1; a <= total; a += GROUP) groups.push([a, Math.min(total, a + GROUP - 1)]);
  const page = pageUrl(novel);
  return `<div class="ln-novel-head"><span class="search-result-cover">${coverMarkup({ title: novel.title, author: novel.author })}${novel.cover ? `<img class="cover-image" src="${escapeHtml(novel.cover)}" alt="" referrerpolicy="no-referrer" onerror="this.remove()" />` : ""}</span>
    <div><h3>${escapeHtml(novel.title)}</h3><p class="ln-meta">${meta}</p><p class="ln-summary">${escapeHtml(novel.summary || "Pas de résumé.")}</p><p class="ln-meta">${plural(total, unit)} disponible${total > 1 ? "s" : ""}${done ? ` · ${done} déjà exporté${done > 1 ? "s" : ""}` : ""}</p></div></div>
  ${total ? `<div class="ln-download" data-ln-download>
    <div class="ln-presets" role="group" aria-label="Sélection rapide">
      <button class="filter-chip" type="button" data-ln-select="all">Tout</button><button class="filter-chip" type="button" data-ln-select="none">Aucun</button>${done ? `<button class="filter-chip" type="button" data-ln-select="new">Non exportés</button>` : ""}
      ${groups.length > 1 ? groups.map(([a, b]) => `<button class="filter-chip" type="button" data-ln-group="${a}-${b}">${a}–${b}</button>`).join("") : ""}
    </div>
    <div class="ln-download-row">
      <label>Du n°<input name="from" type="number" min="1" max="${total}" value="1" /></label>
      <label>au n°<input name="to" type="number" min="1" max="${total}" value="${Math.min(total, 10)}" /></label>
      <button class="button" type="button" data-ln-add>Sélectionner</button>
      <label>Dossier de la bibliothèque<select name="root">${roots.map((root) => `<option value="${escapeHtml(root.id)}">${escapeHtml(root.name)}</option>`).join("")}</select></label>
    </div>
  </div>
  <ol class="ln-chapters">${novel.chapters.map((c, i) => `<li><label><input type="checkbox" data-ln-pick="${i + 1}" /><span>${i + 1}.</span> ${escapeHtml(chapterName(c.name))}${exported.has(c.path) ? ` <span class="badge badge-success">Exporté</span>` : ""}</label></li>`).join("")}</ol>
  <div class="ln-foot"><span class="ln-meta" data-ln-info aria-live="polite"></span>${page ? `<a class="button button-subtle" href="${escapeHtml(page)}" target="_blank" rel="noopener noreferrer">Page du site</a>` : ""}<button class="button button-primary" type="button" data-ln-submit disabled>Télécharger</button></div>
  <p class="ln-meta" data-ln-progress aria-live="polite">${roots.length ? "Fichiers rangés dans Light Novels/ de ce dossier. Maj + clic coche toute une plage." : "Ajoute d’abord un dossier de bibliothèque dans les réglages."}</p>` : `<div class="empty-state"><strong>Aucun ${unit} trouvé</strong></div>`}`;
}

/** Selected positions as consecutive runs, each at most MAX_CHAPTERS long: one EPUB per run. */
function chunks(selected) {
  const out = [];
  for (const n of [...selected].sort((a, b) => a - b)) {
    const last = out[out.length - 1];
    if (last && n === last[1] + 1 && n - last[0] < MAX_CHAPTERS) last[1] = n;
    else out.push([n, n]);
  }
  return out;
}

/** Reflects the selection: ticked rows, group chips, count, time estimate and button label. */
function syncSelection(panel, novel, selected) {
  const unit = novel.kind === "volumes" ? "volume" : "chapitre";
  const n = selected.size;
  const parts = chunks(selected).length;
  panel.querySelectorAll("[data-ln-pick]").forEach((box) => { box.checked = selected.has(Number(box.dataset.lnPick)); });
  panel.querySelectorAll("[data-ln-group]").forEach((chip) => {
    const [a, b] = chip.dataset.lnGroup.split("-").map(Number);
    let all = true;
    for (let i = a; i <= b && all; i++) all = selected.has(i);
    chip.classList.toggle("active", all);
  });
  const info = panel.querySelector("[data-ln-info]");
  if (info) info.textContent = n ? `${plural(n, unit)} sélectionné${n > 1 ? "s" : ""}${unit === "chapitre" ? ` · environ ${Math.max(1, Math.round((n * 2.5) / 60))} min` : ""}` : `Coche des ${unit}s, une plage ou un groupe.`;
  const button = panel.querySelector("[data-ln-submit]");
  if (button) {
    button.textContent = n ? `Télécharger ${plural(n, unit)}${parts > 1 && unit === "chapitre" ? ` (${parts} EPUB)` : ""}` : "Télécharger";
    button.disabled = !n || !panel.querySelector("select[name=root]")?.options.length;
  }
}

async function pollProgress(label, signal) {
  while (!signal.stopped) {
    await new Promise((resolve) => setTimeout(resolve, 1500));
    if (signal.stopped) break;
    try {
      const { progress } = await apiGet("/api/lightnovels/status");
      if (progress) label.textContent = `${signal.prefix || ""}${progress.done}/${progress.total} · ${progress.current}${progress.reused ? " (déjà récupéré)" : ""}`;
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
        current = { source, url, novel, exported: new Set(exported), selected: new Set(), anchor: 0 };
        panel.innerHTML = novelPanel(novel, roots, current.exported);
        panel.hidden = false;
        syncSelection(panel, novel, current.selected);
        panel.scrollIntoView({ behavior: "smooth", block: "start" });
      } catch (error) {
        toast(error.message, "error");
      }
    });
  });

  panel.addEventListener("click", (event) => {
    if (!current?.selected) return;
    const { novel, selected } = current;
    const total = novel.chapters.length;
    const range = (a, b, on) => { for (let i = a; i <= b; i++) on ? selected.add(i) : selected.delete(i); };
    const pick = event.target.closest("[data-ln-pick]");
    const choice = event.target.closest("[data-ln-select]")?.dataset.lnSelect;
    const group = event.target.closest("[data-ln-group]")?.dataset.lnGroup;
    if (pick) {
      const n = Number(pick.dataset.lnPick);
      if (event.shiftKey && current.anchor) range(Math.min(current.anchor, n), Math.max(current.anchor, n), pick.checked);
      else pick.checked ? selected.add(n) : selected.delete(n);
      current.anchor = n;
    } else if (choice) {
      selected.clear();
      if (choice === "all") range(1, total, true);
      if (choice === "new") novel.chapters.forEach((c, i) => { if (!current.exported.has(c.path)) selected.add(i + 1); });
    } else if (group) {
      const [a, b] = group.split("-").map(Number);
      let all = true;
      for (let i = a; i <= b && all; i++) all = selected.has(i);
      range(a, b, !all);
    } else if (event.target.closest("[data-ln-add]")) {
      const inputs = panel.querySelector("[data-ln-download]");
      let [a, b] = [Number(inputs.querySelector("[name=from]").value), Number(inputs.querySelector("[name=to]").value)];
      if (!a || !b) return toast("Indique deux numéros.", "error");
      if (a > b) [a, b] = [b, a];
      range(Math.max(1, a), Math.min(total, b), true);
    } else if (event.target.closest("[data-ln-submit]")) {
      return download(event.target.closest("[data-ln-submit]"));
    } else return;
    syncSelection(panel, novel, selected);
  });

  async function download(button) {
    const { novel, selected } = current;
    const unit = novel.kind === "volumes" ? "volume" : "chapitre";
    const parts = chunks(selected);
    const count = selected.size;
    const again = [...selected].filter((n) => current.exported.has(novel.chapters[n - 1].path)).length;
    if (count > CONFIRM_ABOVE || parts.length > 1 || again || novel.kind === "volumes") {
      const ok = await confirmAction({
        title: `Télécharger ${plural(count, unit)} ?`,
        message: [
          unit === "chapitre" ? `Environ ${Math.max(1, Math.round((count * 2.5) / 60))} min : une requête à la fois, avec une pause entre deux.` : "Un volume à la fois, depuis le serveur du site.",
          unit === "chapitre" && parts.length > 1 ? `La sélection n’est pas d’un seul tenant (ou dépasse ${MAX_CHAPTERS} chapitres) : ${parts.length} EPUB seront créés.` : "",
          again ? `${again} ${unit}${again > 1 ? "s" : ""} déjà exporté${again > 1 ? "s" : ""} : ${again > 1 ? "ils seront" : "il sera"} dans le nouveau fichier.` : "",
          "Ne télécharge que ce que tu as le droit de lire hors ligne.",
        ].filter(Boolean).join(" "),
        confirmLabel: "Télécharger",
      });
      if (!ok) return;
    }
    const label = panel.querySelector("[data-ln-progress]");
    const rootId = panel.querySelector("select[name=root]").value;
    const signal = { stopped: false, prefix: "" };
    pollProgress(label, signal);
    await withBusy(button, "Téléchargement…", async () => {
      const files = [];
      const failed = [];
      let exportedCount = 0;
      try {
        for (const [i, [from, to]] of parts.entries()) {
          signal.prefix = parts.length > 1 ? `EPUB ${i + 1}/${parts.length} · ` : "";
          const report = await apiPost("/api/lightnovels/download", { source: current.source, url: current.url, chapters: [from, to], root_id: rootId });
          files.push(...report.files);
          failed.push(...report.failed);
          exportedCount += report.exported;
          for (let n = from; n <= to; n++) current.exported.add(novel.chapters[n - 1].path);
        }
        toast(`${plural(exportedCount, unit)} ${exportedCount > 1 ? "exportés" : "exporté"} : ${files.join(", ")}${failed.length ? ` (${failed.length} ignoré${failed.length > 1 ? "s" : ""})` : ""}`, failed.length ? "error" : "success");
        label.textContent = failed.length ? `Ignorés : ${failed.join(" ; ")}` : "Terminé. Le livre apparaît dans la bibliothèque après actualisation.";
      } catch (error) {
        toast(error.message, "error");
        label.textContent = files.length ? `${error.message} (déjà créés : ${files.join(", ")})` : error.message;
      } finally {
        signal.stopped = true;
      }
    });
  }
}
