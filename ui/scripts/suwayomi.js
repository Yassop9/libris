import { apiGet, apiPost, escapeHtml } from "./api.js";
import { confirmAction, toast, withBusy } from "./ui-kit.js";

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
  const stopButton = $("[data-suwayomi-stop]");
  const accessApply = $("[data-suwayomi-access-apply]");
  let currentAccess = "local";

  const updateImportButton = () => {
    const count = box.querySelectorAll("input[data-chapter]:checked").length;
    importButton.disabled = count === 0 || !rootSelect.value;
    importButton.textContent = count ? `Importer ${plural(count, "chapitre", "chapitres")}` : "Importer dans la bibliothèque";
  };

  const chapterRow = (chapter) => `<div><label class="suwayomi-check"><input type="checkbox" data-chapter="${escapeHtml(chapter.id)}"${chapter.new ? " checked" : ""} /><span><strong>${escapeHtml(chapter.name)}</strong><small>${escapeHtml(chapter.source)}</small></span></label>${chapter.new ? `<span class="badge badge-success">nouveau</span>` : `<span class="badge badge-muted">déjà présent</span>`}</div>`;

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

  const renderRepos = (status) => {
    const box = $("#suwayomi-repos");
    $("#suwayomi-ext-note").textContent = status.running
      ? `${plural(status.extensions.length, "extension installée", "extensions installées")}${status.extensions.length ? " : " + status.extensions.map((e) => `${e.name} (${e.lang})`).slice(0, 8).join(", ") + (status.extensions.length > 8 ? "…" : "") : ""}.`
      : "Démarre Suwayomi pour gérer ses dépôts.";
    box.innerHTML = !status.running
      ? empty("Suwayomi est arrêté", "Les dépôts se lisent et se modifient pendant qu’il tourne.")
      : status.repos.length
        ? status.repos.map((url) => `<div class="connector-row"><div class="connector-info"><small>${escapeHtml(url)}</small></div><button class="button button-danger" type="button" data-suwayomi-repo-remove="${escapeHtml(url)}">Retirer</button></div>`).join("")
        : empty("Aucun dépôt");
    $("[data-suwayomi-repo-form]").querySelector("button").disabled = !status.running;
  };

  const renderAccess = (status) => {
    currentAccess = status.access;
    for (const radio of document.querySelectorAll('input[name="suwayomi-access"]')) radio.checked = radio.value === status.access;
    $("#suwayomi-auth-note").textContent = status.auth.enabled
      ? `Basic Auth activé (identifiant : ${status.auth.username}).${status.bind_ip ? ` Adresse d’écoute : ${status.bind_ip}.` : ""}`
      : "Aucune authentification : le serveur n’est accessible que depuis cet ordinateur.";
    updateAccessButton();
  };
  const chosenAccess = () => document.querySelector('input[name="suwayomi-access"]:checked')?.value || "local";
  const updateAccessButton = () => {
    accessApply.disabled = chosenAccess() === currentAccess;
    $("#suwayomi-access-warning").hidden = chosenAccess() === "local";
  };
  document.querySelectorAll('input[name="suwayomi-access"]').forEach((radio) => radio.addEventListener("change", updateAccessButton));

  accessApply.addEventListener("click", async () => {
    const access = chosenAccess();
    if (access !== "local") {
      const ok = await confirmAction({
        title: access === "lan" ? "Ouvrir Suwayomi au réseau local ?" : "Ouvrir Suwayomi au Tailnet ?",
        message: "Les autres appareils de ce réseau pourront contacter le serveur. Libris active l’authentification Basic Auth avec un mot de passe généré. N’active ceci que sur un réseau de confiance.",
        confirmLabel: "Ouvrir l’accès",
      });
      if (!ok) return;
    }
    try {
      toast((await withBusy(accessApply, "Application…", () => apiPost("/api/suwayomi/access", { access }))).message);
      await refresh();
    } catch (error) {
      toast(error.message, "error");
    }
  });

  $("[data-suwayomi-credentials]").addEventListener("click", async (event) => {
    const ok = await confirmAction({ title: "Régénérer les identifiants ?", message: "Le plugin KOReader devra recevoir le nouveau mot de passe. Il s’applique au prochain démarrage de Suwayomi.", confirmLabel: "Régénérer" });
    if (!ok) return;
    try {
      await withBusy(event.currentTarget, "Génération…", () => apiPost("/api/suwayomi/credentials"));
      toast("Nouveaux identifiants générés.");
      await refresh();
    } catch (error) {
      toast(error.message, "error");
    }
  });

  const koreaderButton = $("[data-suwayomi-koreader]");
  koreaderButton.addEventListener("click", () => withBusy(koreaderButton, "Lecture…", async () => {
    const box = $("#suwayomi-koreader");
    try {
      const { config } = await apiGet("/api/suwayomi/koreader");
      const rows = [["Adresse du serveur", config.url], ["Authentification", config.method], ["Identifiant", config.username], ["Mot de passe", config.password]];
      box.innerHTML = rows.map(([label, value]) => `<div class="connector-row"><div class="connector-info"><small>${label}</small><strong>${label === "Mot de passe" ? `<span data-secret data-value="${escapeHtml(value)}">••••••••••••</span>` : escapeHtml(value)}</strong></div><button class="button button-subtle" type="button" data-copy="${escapeHtml(value)}">Copier</button>${label === "Mot de passe" ? `<button class="button button-subtle" type="button" data-reveal>Afficher</button>` : ""}</div>`).join("") + `<p class="ln-meta">Sur la liseuse : KOReader → menu Outils → Suwayomi → paramètres du serveur. La liseuse doit être sur le même réseau (ou le même Tailnet) que cet ordinateur.</p>`;
      box.hidden = false;
    } catch (error) {
      box.hidden = true;
      toast(error.message, "error");
    }
  }));
  $("#suwayomi-koreader").addEventListener("click", async (event) => {
    const reveal = event.target.closest("[data-reveal]");
    if (reveal) {
      const secret = $("#suwayomi-koreader [data-secret]");
      const shown = reveal.textContent === "Masquer";
      secret.textContent = shown ? "••••••••••••" : secret.dataset.value;
      reveal.textContent = shown ? "Afficher" : "Masquer";
    }
    const copy = event.target.closest("[data-copy]");
    if (copy) {
      try {
        await navigator.clipboard.writeText(copy.dataset.copy);
        toast("Copié.");
      } catch {
        toast("Copie impossible : sélectionne le texte à la main.", "error");
      }
    }
  });

  $("[data-suwayomi-repo-form]").addEventListener("submit", async (event) => {
    event.preventDefault();
    const form = event.currentTarget;
    try {
      await withBusy(form.querySelector("button"), "Vérification…", () => apiPost("/api/suwayomi/repos", { action: "add", url: form.elements.url.value }));
      form.reset();
      toast("Dépôt ajouté ; la liste des extensions est actualisée.");
      await refresh();
    } catch (error) {
      toast(error.message, "error");
    }
  });
  $("#suwayomi-repos").addEventListener("click", async (event) => {
    const button = event.target.closest("[data-suwayomi-repo-remove]");
    if (!button) return;
    const ok = await confirmAction({ title: "Retirer ce dépôt ?", message: `${button.dataset.suwayomiRepoRemove}\nLes extensions déjà installées restent installées.`, confirmLabel: "Retirer", danger: true });
    if (!ok) return;
    try {
      await apiPost("/api/suwayomi/repos", { action: "remove", url: button.dataset.suwayomiRepoRemove });
      await refresh();
    } catch (error) {
      toast(error.message, "error");
    }
  });

  stopButton.addEventListener("click", () => withBusy(stopButton, "Arrêt…", async () => {
    try {
      toast((await apiPost("/api/suwayomi/stop")).message);
      await refresh();
    } catch (error) {
      toast(error.message, "error");
    }
  }));

  const refresh = async () => {
    pill.textContent = "Vérification…";
    pill.className = "badge badge-muted";
    try {
      const status = await apiGet("/api/suwayomi");
      const running = status.running;
      pill.textContent = running ? "Connecté" : "Arrêté";
      pill.className = `badge ${running ? "badge-success" : "badge-muted"}`;
      $("#suwayomi-url").textContent = status.url.replace("http://", "");
      $("#suwayomi-note").textContent = running
        ? `Version ${status.version}, ${plural(status.library_size, "manga suivi", "mangas suivis")}.`
        : status.installed ? "Le serveur ne répond pas. Tu peux le démarrer d’ici." : "Suwayomi est introuvable dans ~/Applications : installe-le pour l’utiliser.";
      startButton.hidden = running || !status.installed;
      stopButton.hidden = !(running && status.started_by_libris);
      renderRepos(status);
      renderAccess(status);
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
