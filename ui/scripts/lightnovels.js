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
  if (!status.sandbox) problems.push("Le bac à sable macOS (sandbox-exec) est absent : les sources LNReader sont désactivées.");
  const plugins = status.plugins
    ? ""
    : `<button class="button button-primary" type="button" data-ln-plugins>Télécharger les plugins LNReader</button>`;
  if (!problems.length && !plugins) return "";
  return `<div class="search-warning">${problems.map(escapeHtml).join("<br>")}${plugins ? `${problems.length ? "<br>" : ""}Les plugins des sources LNReader ne sont pas encore téléchargés (dépôt officiel, HTTPS). Yarashii fonctionne sans eux. ${plugins}` : ""}</div>`;
}

function resultCard(hit, sourceName) {
  const cover = coverMarkup({ title: hit.name, author: "" }) + (hit.cover ? `<img class="cover-image" src="${escapeHtml(hit.cover)}" alt="" loading="lazy" referrerpolicy="no-referrer" onerror="this.remove()" />` : "");
  return `<article class="search-result"><span class="search-result-cover">${cover}</span><div class="search-result-info"><strong>${escapeHtml(hit.name)}</strong><span class="search-result-meta"><span class="source-tag">${escapeHtml(sourceName)}</span></span><span class="search-result-actions"><button class="button button-subtle" type="button" data-ln-open="${escapeHtml(hit.path)}">Voir la fiche</button></span></div></article>`;
}

function novelPanel(novel, roots) {
  const total = novel.chapters.length;
  const volumes = novel.kind === "volumes";
  const unit = volumes ? "volume" : "chapitre";
  const last = Math.min(total, CONFIRM_ABOVE);
  const meta = [novel.author, novel.status, novel.genres].filter(Boolean).map(escapeHtml).join(" · ");
  return `<div class="ln-novel-head"><span class="search-result-cover">${coverMarkup({ title: novel.title, author: novel.author })}${novel.cover ? `<img class="cover-image" src="${escapeHtml(novel.cover)}" alt="" referrerpolicy="no-referrer" onerror="this.remove()" />` : ""}</span>
    <div><h3>${escapeHtml(novel.title)}</h3><p class="ln-meta">${meta}</p><p class="ln-summary">${escapeHtml(novel.summary || "Pas de résumé.")}</p><p class="ln-meta">${plural(total, unit)} disponible${total > 1 ? "s" : ""}</p></div></div>
  ${total ? `<form class="ln-download" data-ln-download>
    <label>Du ${unit} n°<input name="from" type="number" min="1" max="${total}" value="1" required /></label>
    <label>au n°<input name="to" type="number" min="1" max="${total}" value="${last}" required /></label>
    <label>Dossier de la bibliothèque<select name="root" required>${roots.map((root) => `<option value="${escapeHtml(root.id)}">${escapeHtml(root.name)}</option>`).join("")}</select></label>
    <button class="button button-primary" type="submit" ${roots.length ? "" : "disabled"}>${volumes ? "Télécharger les volumes" : "Télécharger en EPUB"}</button>
  </form>
  <p class="ln-meta" data-ln-progress aria-live="polite">${roots.length ? "Fichiers rangés dans Light Novels/ de ce dossier." : "Ajoute d’abord un dossier de bibliothèque dans les réglages."}</p>
  <ul class="ln-chapters">${novel.chapters.map((c, i) => `<li><span>${i + 1}.</span> ${escapeHtml(c.name)}</li>`).join("")}</ul>` : `<div class="empty-state"><strong>Aucun ${unit} trouvé</strong></div>`}`;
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
  const [setup, form, results, panel] = ["[data-ln-setup]", "[data-ln-form]", "#ln-results", "[data-ln-novel]"].map((selector) => section.querySelector(selector));
  let sources = [];
  let current = null;

  const loadSources = async () => {
    const data = await apiGet("/api/lightnovels/sources");
    sources = data.sources;
    setup.innerHTML = setupBanner(data.status);
    form.elements.source.innerHTML = sources.map((s) => `<option value="${escapeHtml(s.id)}">${escapeHtml(s.name)}${s.kind === "volumes" ? " (volumes)" : ""}</option>`).join("");
    form.elements.source.disabled = !sources.length;
  };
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
    if (!source || !query) return;
    panel.hidden = true;
    results.innerHTML = `<div class="empty-state">Recherche de « ${escapeHtml(query)} »…</div>`;
    try {
      const { results: hits } = await apiGet(`/api/lightnovels/search?source=${encodeURIComponent(source)}&q=${encodeURIComponent(query)}`);
      const name = sources.find((s) => s.id === source)?.name || source;
      results.innerHTML = hits.length
        ? `<p class="search-count">${plural(hits.length, "résultat")}</p><div class="search-results">${hits.map((hit) => resultCard({ ...hit, source }, name)).join("")}</div>`
        : `<div class="empty-state"><strong>Aucun résultat</strong><p>Essaie un autre titre ou une autre source.</p></div>`;
      current = { source };
      renderIcons(results);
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
        const [{ novel }, { roots }] = await Promise.all([
          apiGet(`/api/lightnovels/novel?source=${encodeURIComponent(current.source)}&url=${encodeURIComponent(url)}`),
          apiGet("/api/library/roots"),
        ]);
        current = { source: current.source, url, novel };
        panel.innerHTML = novelPanel(novel, roots);
        panel.hidden = false;
        panel.scrollIntoView({ behavior: "smooth", block: "start" });
      } catch (error) {
        toast(error.message, "error");
      }
    });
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
