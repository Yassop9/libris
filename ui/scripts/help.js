import { apiGet, escapeHtml } from "./api.js";

/** Documentation pages come from the server already rendered and escaped (Markdown -> safe HTML). */
async function loadDocs() {
  const section = document.querySelector("#help-docs");
  const list = document.querySelector("[data-docs-list]");
  const article = document.querySelector("[data-docs-article]");
  if (!section) return;
  let docs;
  try { docs = (await apiGet("/api/docs")).docs; } catch { return; }
  if (!docs.length) return;
  section.hidden = false;
  list.innerHTML = docs.map((d) => `<button type="button" class="help-card" data-help-entry data-doc="${escapeHtml(d.name)}"><span><strong>${escapeHtml(d.title)}</strong><small>${escapeHtml(d.category)}</small></span></button>`).join("");
  const open = async (name) => {
    try {
      const page = await apiGet(`/api/docs/page?name=${encodeURIComponent(name)}`);
      article.innerHTML = page.html; // server-escaped
      article.hidden = false;
      article.scrollIntoView({ block: "start" });
    } catch (error) { article.textContent = error.message; article.hidden = false; }
  };
  section.addEventListener("click", (event) => {
    const link = event.target.closest("[data-doc]");
    if (!link) return;
    event.preventDefault();
    open(link.dataset.doc);
  });
}

export function initializeHelp() {
  const input = document.querySelector("[data-help-search]");
  const entries = () => document.querySelectorAll("[data-help-entry]");
  const none = document.querySelector("#help-empty");
  loadDocs();
  if (!input) return;
  input.addEventListener("input", () => {
    const query = input.value.trim().toLocaleLowerCase("fr");
    let shown = 0;
    entries().forEach((entry) => {
      const match = entry.textContent.toLocaleLowerCase("fr").includes(query);
      entry.hidden = !match;
      if (match) shown += 1;
      if (query && match && entry.tagName === "DETAILS") entry.open = true;
    });
    none.hidden = shown > 0;
  });
}
