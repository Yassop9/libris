import { apiGet, apiPost, escapeHtml } from "./api.js";
import { toast, withBusy } from "./ui-kit.js";

const empty = (title, text = "") =>
  `<div class="empty-state"><strong>${escapeHtml(title)}</strong>${text ? `<p>${escapeHtml(text)}</p>` : ""}</div>`;
const plural = (n, one, many) => `${n} ${n > 1 ? many : one}`;

export async function initializeSuwayomi() {
  const $ = (selector) => document.querySelector(selector);
  const pill = $("#suwayomi-state");
  const box = $("#suwayomi-chapters");
  if (!pill || !box) return;
  const importButton = $("[data-suwayomi-import]");
  const rootSelect = $("#suwayomi-root");
  const startButton = $("[data-suwayomi-start]");

  const updateImportButton = () => {
    const count = box.querySelectorAll("input[data-chapter]:checked").length;
    importButton.disabled = count === 0 || !rootSelect.value;
    importButton.textContent = count ? `Importer ${plural(count, "chapitre", "chapitres")}` : "Importer dans la bibliothèque";
  };

  const chapterRow = (chapter) => `<div><label class="suwayomi-check"><input type="checkbox" data-chapter="${escapeHtml(chapter.id)}"${chapter.new ? " checked" : ""} /><span><strong>${escapeHtml(chapter.name)}</strong><small>${escapeHtml(chapter.source)}</small></span></label>${chapter.new ? `<span class="status-pill success-pill">nouveau</span>` : `<span class="status-pill muted-pill">déjà présent</span>`}</div>`;

  const loadChapters = async () => {
    box.innerHTML = empty("Lecture des téléchargements…");
    try {
      const data = await apiGet("/api/suwayomi/chapters");
      if (!data.configured) {
        box.innerHTML = empty("Choisis le dossier de téléchargements", "Libris en a besoin pour lister les chapitres.");
      } else if (!data.chapters.length) {
        box.innerHTML = empty("Aucun chapitre téléchargé", "Télécharge des chapitres dans Suwayomi, puis reviens ici.");
      } else {
        const series = new Map();
        for (const chapter of data.chapters) {
          if (!series.has(chapter.series)) series.set(chapter.series, []);
          series.get(chapter.series).push(chapter);
        }
        box.innerHTML = [...series].map(([name, chapters]) => {
          const fresh = chapters.filter((chapter) => chapter.new).length;
          const extra = fresh ? ` · ${plural(fresh, "nouveau", "nouveaux")}` : "";
          return `<details class="suwayomi-series"${fresh ? " open" : ""}><summary><strong>${escapeHtml(name)}</strong><small>${plural(chapters.length, "chapitre", "chapitres")}${extra}</small></summary><div class="file-list">${chapters.map(chapterRow).join("")}</div></details>`;
        }).join("");
      }
    } catch (error) {
      box.innerHTML = empty("Lecture impossible", error.message);
    }
    updateImportButton();
  };

  const refresh = async () => {
    pill.textContent = "Vérification…";
    pill.className = "status-pill muted-pill";
    try {
      const status = await apiGet("/api/suwayomi");
      const running = status.running;
      pill.textContent = running ? "Connecté" : "Arrêté";
      pill.className = `status-pill ${running ? "success-pill" : "muted-pill"}`;
      $("#suwayomi-url").textContent = status.url.replace("http://", "");
      $("#suwayomi-note").textContent = running
        ? `Version ${status.version}, ${plural(status.library_size, "manga suivi", "mangas suivis")}.`
        : status.installed ? "Le serveur ne répond pas. Tu peux le démarrer d’ici." : "Suwayomi est introuvable dans ~/Applications : installe-le pour l’utiliser.";
      startButton.hidden = running || !status.installed;
      $("[data-suwayomi-open]").hidden = !running;
      document.querySelector('[data-page="suwayomi"] .status-dot')?.classList.toggle("online", running);
      $("#suwayomi-path").textContent = status.downloads || "Aucun dossier choisi.";
      rootSelect.innerHTML = status.roots.length
        ? status.roots.map((root) => `<option value="${escapeHtml(root.id)}">${escapeHtml(root.name)}</option>`).join("")
        : `<option value="">Aucun dossier de bibliothèque</option>`;
    } catch (error) {
      pill.textContent = "Indisponible";
      $("#suwayomi-note").textContent = error.message;
    }
    updateImportButton();
  };

  $("[data-suwayomi-check]").addEventListener("click", refresh);
  box.addEventListener("change", updateImportButton);
  rootSelect.addEventListener("change", updateImportButton);

  startButton.addEventListener("click", () => withBusy(startButton, "Démarrage…", async () => {
    try {
      toast((await apiPost("/api/suwayomi/start")).message);
    } catch (error) {
      toast(error.message, "error");
    }
  }));

  const folderButton = $("[data-suwayomi-folder]");
  folderButton.addEventListener("click", () => withBusy(folderButton, "Choix…", async () => {
    try {
      const result = await apiPost("/api/suwayomi/downloads/select");
      if (result.cancelled) return;
      await refresh();
      await loadChapters();
    } catch (error) {
      toast(error.message, "error");
    }
  }));

  importButton.addEventListener("click", async () => {
    const ids = [...box.querySelectorAll("input[data-chapter]:checked")].map((input) => input.dataset.chapter);
    try {
      const report = await withBusy(importButton, "Import…", () => apiPost("/api/suwayomi/import", { ids, root_id: rootSelect.value }));
      const failed = report.entries.filter((entry) => entry.status === "Failed");
      const done = report.entries.length - failed.length;
      toast(
        failed.length ? `${done} importé(s), ${failed.length} en échec : ${failed[0].message}` : `${plural(done, "chapitre importé", "chapitres importés")}.`,
        failed.length ? "error" : "success",
      );
    } catch (error) {
      toast(error.message, "error");
    }
    await loadChapters();
  });

  await refresh();
  await loadChapters();
}
