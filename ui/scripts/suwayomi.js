import { coverMarkup, escapeHtml, formatRelative, loadCatalog } from "./api.js";

const address = "http://127.0.0.1:4567";

async function isRunning() {
  try {
    // Opaque no-cors request: it resolves only when something answers on the port.
    await fetch(address, { mode: "no-cors", cache: "no-store", signal: AbortSignal.timeout(2500) });
    return true;
  } catch {
    return false;
  }
}

export async function initializeSuwayomi() {
  const pill = document.querySelector("#suwayomi-state");
  const check = document.querySelector("[data-suwayomi-check]");
  const open = document.querySelector("[data-suwayomi-open]");
  const imports = document.querySelector("#suwayomi-imports");
  if (!pill || !check || !imports) return;

  const refresh = async () => {
    check.disabled = true;
    pill.textContent = "Vérification…";
    pill.className = "status-pill muted-pill";
    const running = await isRunning();
    pill.textContent = running ? "En marche" : "Arrêté";
    pill.className = `status-pill ${running ? "success-pill" : "muted-pill"}`;
    open.hidden = !running;
    document.querySelector('[data-page="suwayomi"] .status-dot')?.classList.toggle("online", running);
    check.disabled = false;
  };
  check.addEventListener("click", refresh);
  refresh();

  try {
    const { items = [] } = await loadCatalog();
    const fromSuwayomi = items
      .map((item) => ({ item, copies: item.copies.filter((copy) => /(^|[\\/])suwayomi[\\/]/i.test(copy.relative_path) && copy.relative_path.toLowerCase().endsWith(".cbz")) }))
      .filter(({ copies }) => copies.length)
      .map(({ item, copies }) => ({ item, copies, added: Math.max(...copies.map((copy) => copy.modified_unix)) }))
      .sort((a, b) => b.added - a.added)
      .slice(0, 12);
    imports.innerHTML = fromSuwayomi.length
      ? `<div class="recent-list">${fromSuwayomi.map(({ item, copies, added }) => `<a class="recent-row" href="#library" data-page="library" data-library-focus="${escapeHtml(item.id)}"><span class="recent-cover">${coverMarkup(item)}</span><span class="recent-copy"><strong>${escapeHtml(item.title)}</strong><small>${copies.length} chapitre${copies.length > 1 ? "s" : ""} téléchargé${copies.length > 1 ? "s" : ""}</small></span><span class="recent-date">${escapeHtml(formatRelative(added))}</span></a>`).join("")}</div>`
      : `<div class="empty-state"><span data-icon="arrow-down-tray" aria-hidden="true"></span><strong>Aucun chapitre Suwayomi trouvé</strong><p>Ajoute le dossier de téléchargements Suwayomi dans les paramètres pour le voir ici.</p></div>`;
  } catch (error) {
    imports.innerHTML = `<div class="empty-state"><strong>Bibliothèque indisponible</strong><p>${escapeHtml(error.message)}</p></div>`;
  }
}
