import { apiDelete, apiGet, apiPost, escapeHtml } from "./api.js";
import { exporterAnna } from "./anna-export.js";
import { confirmAction, toast, withBusy } from "./ui-kit.js";

const enabledKey = "libris-connectors";
const annaKey = "libris-anna-import";
const annaSite = "https://annas-archive.gd";

/** Connectors are off until the user turns them on; the choice is stored by the server (connectors/enabled.json). */
let enabledCache = {};
const isEnabled = (id) => enabledCache[id] === true;
async function setEnabled(id, on) {
  await apiPost("/api/connectors/enabled", { id, enabled: on });
  enabledCache = { ...enabledCache, [id]: on };
}

/** Loads the connector list and the server's enabled map; pushes a pre-server localStorage choice once. */
async function loadConnectors() {
  const data = await apiGet("/api/connectors");
  enabledCache = data.enabled || {};
  try {
    const old = JSON.parse(localStorage.getItem(enabledKey));
    if (old && typeof old === "object") {
      for (const [id, on] of Object.entries(old)) {
        if (!(id in enabledCache)) await setEnabled(id, on === true);
      }
    }
    localStorage.removeItem(enabledKey);
  } catch {
    // Server unreachable or bad value: keep localStorage and retry next time.
  }
  return data.connectors || [];
}

const normalize = (text) => String(text || "").normalize("NFD").replace(/\p{Diacritic}/gu, "").toLocaleLowerCase("fr").replace(/[^\p{L}\p{N}]+/gu, " ").trim();

function loadAnna() {
  try {
    return JSON.parse(localStorage.getItem(annaKey));
  } catch {
    return null;
  }
}

/** Search sources for enabled connectors, shaped like the built-in catalogs of search.js. */
export async function connectorSources() {
  const connectors = await loadConnectors().catch(() => []);
  const sources = connectors.filter((c) => isEnabled(c.id)).map((c) => ({
    id: `connector:${c.id}`,
    name: c.name,
    async search(query) {
      const { results } = await apiGet(`/api/connectors/search?id=${encodeURIComponent(c.id)}&q=${encodeURIComponent(query)}`);
      return results.map((r) => ({ ...r, source: c.name, downloadLabel: "Télécharger" }));
    },
  }));
  if (isEnabled("anna")) {
    sources.push({
      id: "connector:anna",
      name: "Anna's Archive",
      // Only records the user imported from their own browser; nothing is requested from the site.
      async search(query) {
        const tokens = normalize(query).split(" ").filter(Boolean);
        return (loadAnna()?.results || [])
          .filter((r) => tokens.every((t) => normalize(`${r.title} ${r.author} ${r.isbn || ""}`).includes(t)))
          .map((r) => ({ title: r.title, author: r.author, detail: r.detail, cover: r.cover, link: r.link, source: "Anna's Archive" }));
      },
    });
  }
  return sources;
}

function connectorRow(c) {
  const on = isEnabled(c.id);
  return `<article class="connector-row" data-connector="${escapeHtml(c.id)}">
    <div class="connector-info"><strong>${escapeHtml(c.name)}</strong>${c.builtin ? ` <span class="badge badge-muted">Exemple</span>` : ""}
      <small>${escapeHtml(c.description || new URL(c.search_url.replace("{query}", "x")).hostname)}</small></div>
    <button class="toggle-switch${on ? " on" : ""}" type="button" role="switch" aria-checked="${on}" aria-label="Activer ${escapeHtml(c.name)}" data-connector-toggle><i></i></button>
    ${c.builtin ? "" : `<button class="button button-danger" type="button" data-connector-delete>Supprimer</button>`}
  </article>`;
}

export function initializeConnectors(root) {
  const list = root.querySelector("#connector-list");
  if (!list) return;
  const form = root.querySelector("#connector-form");
  const error = form.querySelector(".connector-error");
  let connectors = [];

  const render = () => {
    list.innerHTML = connectors.length ? connectors.map(connectorRow).join("") : `<div class="empty-state"><strong>Aucun connecteur</strong></div>`;
  };
  const refresh = async () => {
    try {
      connectors = await loadConnectors();
      render();
    } catch (e) {
      list.innerHTML = `<div class="empty-state"><strong>Connecteurs indisponibles</strong><p>${escapeHtml(e.message)}</p></div>`;
    }
  };

  list.addEventListener("click", async (event) => {
    const row = event.target.closest("[data-connector]");
    if (!row) return;
    const connector = connectors.find((c) => c.id === row.dataset.connector);
    if (event.target.closest("[data-connector-toggle]")) {
      try {
        await setEnabled(connector.id, !isEnabled(connector.id));
        render();
      } catch (e) {
        toast(e.message, "error");
      }
    } else if (event.target.closest("[data-connector-delete]")) {
      const ok = await confirmAction({ title: `Supprimer « ${connector.name} » ?`, message: "Le fichier du connecteur sera supprimé de cet ordinateur.", confirmLabel: "Supprimer", danger: true });
      if (!ok) return;
      try {
        await apiDelete("/api/connectors", { id: connector.id });
        await setEnabled(connector.id, false).catch(() => {});
        toast("Connecteur supprimé.");
        await refresh();
      } catch (e) {
        toast(e.message, "error");
      }
    }
  });

  root.querySelector("#connector-add-open").addEventListener("click", () => {
    form.hidden = !form.hidden;
    if (!form.hidden) form.elements.text.focus();
  });
  form.querySelector("[data-connector-cancel]").addEventListener("click", () => {
    form.hidden = true;
    error.hidden = true;
  });
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    error.hidden = true;
    try {
      await withBusy(form.querySelector("[type=submit]"), "Vérification…", async () => {
        const { connector } = await apiPost("/api/connectors", { text: form.elements.text.value });
        toast(`« ${connector.name} » ajouté, désactivé par défaut.`);
        form.reset();
        form.hidden = true;
        await refresh();
      });
    } catch (e) {
      error.textContent = e.message;
      error.hidden = false;
    }
  });
  // The Anna toggle needs the enabled map, so it starts once the first load is done.
  refresh().then(() => initializeAnna(root));
}

async function initializeAnna(root) {
  const panel = root.querySelector("#anna-section");
  const toggle = root.querySelector("[data-anna-toggle]");
  const status = panel.querySelector("#anna-status");
  const query = panel.querySelector("[name=anna-query]");
  const open = panel.querySelector("#anna-open");
  const paste = panel.querySelector("[name=anna-html]");
  const file = panel.querySelector("[name=anna-file]");
  const showStatus = () => {
    const on = isEnabled("anna");
    toggle.classList.toggle("on", on);
    toggle.setAttribute("aria-checked", String(on));
    const saved = loadAnna();
    status.textContent = saved ? `${saved.results.length} fiche${saved.results.length > 1 ? "s" : ""} importée${saved.results.length > 1 ? "s" : ""} (${new Date(saved.date).toLocaleDateString("fr-FR")}).` : "Aucune page importée.";
  };
  toggle.addEventListener("click", async () => {
    try {
      await setEnabled("anna", !isEnabled("anna"));
      showStatus();
    } catch (e) {
      toast(e.message, "error");
    }
  });
  // The query only builds a link: Libris never contacts Anna's Archive itself.
  const syncLink = () => {
    open.href = `${annaSite}/search?q=${encodeURIComponent(query.value.trim())}`;
  };
  query.addEventListener("input", syncLink);
  syncLink();
  // Copying a results page puts its HTML on the clipboard, record links included; its plain text has none.
  paste.addEventListener("paste", (event) => {
    const html = event.clipboardData?.getData("text/html");
    if (!html) return;
    event.preventDefault();
    paste.value = html;
    status.textContent = "Page collée avec ses liens : clique « Importer les fiches ».";
  });
  file.addEventListener("change", async () => {
    if (file.files[0]) paste.value = await file.files[0].text();
  });
  panel.querySelector("#anna-import").addEventListener("click", (event) => withBusy(event.currentTarget, "Analyse…", async () => {
    try {
      const { results } = await apiPost("/api/connectors/anna/import", { html: paste.value });
      localStorage.setItem(annaKey, JSON.stringify({ date: Date.now(), query: query.value.trim(), results }));
      paste.value = "";
      file.value = "";
      toast(`${results.length} fiche${results.length > 1 ? "s" : ""} importée${results.length > 1 ? "s" : ""}.`);
      showStatus();
    } catch (e) {
      toast(e.message, "error");
    }
  }));
  showStatus();

  // Bookmarklet: the opened page carries the cards in the hash (`#sources/anna-import=<json>`); nothing leaves the machine.
  const bookmarklet = panel.querySelector("#anna-bookmarklet");
  if (bookmarklet) bookmarklet.href = `javascript:(${exporterAnna.toString()})(${JSON.stringify(`${location.origin}/`)})`;
  const marker = "#sources/anna-import=";
  if (location.hash.startsWith(marker)) {
    const raw = location.hash.slice(marker.length);
    history.replaceState(null, "", "#sources");
    try {
      const { html } = JSON.parse(decodeURIComponent(raw));
      const { results } = await apiPost("/api/connectors/anna/import", { html });
      localStorage.setItem(annaKey, JSON.stringify({ date: Date.now(), query: "", results }));
      panel.open = true;
      toast(`${results.length} fiche${results.length > 1 ? "s" : ""} reçue${results.length > 1 ? "s" : ""} depuis le favori.`);
      showStatus();
    } catch (e) {
      toast(e.message, "error");
    }
  }
}
