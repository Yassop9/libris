import { apiGet, escapeHtml } from "./api.js";

export async function initializeLibrary() {
  const list = document.querySelector("#library-books");
  const status = document.querySelector("#library-status");
  const count = document.querySelector("#library-count");
  const search = document.querySelector("[data-library-search]");
  if (!list || !status || !count || !search) return;

  try {
    const inventory = await apiGet("/api/library");
    const roots = inventory.roots || [];
    const files = roots.flatMap((source) =>
      (source.files || []).map((file) => ({ ...file, source: source.root.name })),
    );
    count.textContent = `${files.length.toLocaleString("fr-FR")} fichier${files.length > 1 ? "s" : ""}`;
    status.innerHTML = roots
      .map((source) => {
        const issueCount = (source.issues || []).length;
        const label = source.available
          ? `${source.files.length.toLocaleString("fr-FR")} livres trouvés`
          : "Dossier indisponible";
        return `<div class="recent-row"><span class="status-dot ${source.available ? "online" : "muted"}"></span><span><strong>${escapeHtml(source.root.name)}</strong><small>${escapeHtml(source.root.path)} · ${label}${issueCount ? ` · ${issueCount} problème(s) d’accès` : ""}</small></span></div>`;
      })
      .join("");

    const render = (query = "") => {
      const normalized = query.toLocaleLowerCase("fr");
      const filtered = files.filter((file) =>
        `${file.title} ${file.series} ${file.source} ${file.relative_path}`
          .toLocaleLowerCase("fr")
          .includes(normalized),
      );
      list.innerHTML = filtered.length
        ? filtered
            .map(
              (file) =>
                `<div><span class="file-type">${escapeHtml(file.extension.toUpperCase())}</span><span><strong>${escapeHtml(file.title)}</strong><small>${escapeHtml(file.series)} · ${escapeHtml(file.source)}</small></span><span class="file-size">${formatSize(file.size_bytes)}</span></div>`,
            )
            .join("")
        : `<div class="empty-state"><strong>Aucun livre trouvé</strong><p>Essaie avec un autre titre ou auteur.</p></div>`;
      count.textContent = `${filtered.length.toLocaleString("fr-FR")} fichier${filtered.length > 1 ? "s" : ""}`;
    };
    render();
    search.addEventListener("input", () => render(search.value.trim()));
  } catch (error) {
    status.innerHTML = `<div class="empty-state"><strong>Impossible de lire les dossiers</strong><p>${escapeHtml(error.message)}</p></div>`;
  }
}

function formatSize(bytes) {
  if (!Number.isFinite(bytes)) return "";
  const units = ["o", "Ko", "Mo", "Go", "To"];
  let value = bytes;
  let index = 0;
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024;
    index += 1;
  }
  return `${value.toLocaleString("fr-FR", { maximumFractionDigits: 1 })} ${units[index]}`;
}
