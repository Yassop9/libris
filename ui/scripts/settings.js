import { apiDelete, apiGet, apiPost, escapeHtml, formatSize, loadCatalog } from "./api.js";
import { confirmAction, toast, withBusy } from "./ui-kit.js";
import { renderIcons } from "./icons.js";
import { refreshDeviceSummary } from "./device.js";
import { updateThemeChoices } from "./theme.js";
import { openMigration, releaseOldFolder } from "./migration.js";
import { openFolder } from "./library-files.js";
import { mountEpubBackups, mountOptimSettings } from "./epub-optim.js";
import { mountAppControls } from "./app-settings.js";
import { mountTachimangaSettings } from "./tachimanga-settings.js";

export async function initializeSettings() {
  const list = document.querySelector("#library-roots");
  const addButton = document.querySelector("[data-add-library-root]");
  if (!list || !addButton) return;

  updateThemeChoices();
  initializeAbout();
  const sectionLinks = document.querySelectorAll("[data-scroll-to]");
  const setActive = (id) => sectionLinks.forEach((item) => {
    const on = item.dataset.scrollTo === id;
    item.classList.toggle("selected", on);
    if (on) item.setAttribute("aria-current", "true"); else item.removeAttribute("aria-current");
  });
  // A clicked section stays selected even when the page end stops it below the top.
  let clickedAt = 0;
  sectionLinks.forEach((link) => link.addEventListener("click", () => {
    const smooth = !matchMedia("(prefers-reduced-motion: reduce)").matches;
    document.getElementById(link.dataset.scrollTo)?.scrollIntoView({ behavior: smooth ? "smooth" : "auto", block: "start" });
    setActive(link.dataset.scrollTo);
    clickedAt = Date.now();
  }));
  // Highlight the section crossing the upper part of the viewport while scrolling.
  const spy = new IntersectionObserver((entries) => {
    if (Date.now() - clickedAt < 1200) return;
    const hit = entries.find((entry) => entry.isIntersecting);
    if (hit) setActive(hit.target.id);
  }, { rootMargin: "-10% 0px -75% 0px" });
  document.querySelectorAll(".settings-section").forEach((section) => spy.observe(section));

  async function renderRoots() {
    const data = await apiGet("/api/library/roots");
    list.innerHTML = data.roots.length
      ? data.roots
          .map(
            (root) =>
              `<div><span class="file-type" data-icon="folder" aria-hidden="true"></span><span><strong>${escapeHtml(root.name)}</strong><small>${escapeHtml(root.path)}</small></span><button class="button button-subtle" type="button" data-move-library-root="${escapeHtml(root.id)}" aria-label="Déplacer le dossier ${escapeHtml(root.name)}">Déplacer…</button><button class="button button-subtle" type="button" data-remove-library-root="${escapeHtml(root.id)}" aria-label="Retirer le dossier ${escapeHtml(root.name)}">Retirer</button></div>`,
          )
          .join("")
      : `<div><span><strong>Aucun dossier ajouté</strong><small>Ajoute le dossier de ta bibliothèque ou d’un disque externe.</small></span></div>`;
    renderIcons(list);
    list.querySelectorAll("[data-move-library-root]").forEach((button) => {
      button.addEventListener("click", () => {
        const root = data.roots.find((item) => item.id === button.dataset.moveLibraryRoot);
        openMigration(root, () => { loadCatalog({ force: true }).catch(() => {}); renderRoots(); });
      });
    });
    list.querySelectorAll("[data-remove-library-root]").forEach((button) => {
      button.addEventListener("click", async () => {
        try {
          button.disabled = true;
          await apiDelete("/api/library/roots", { id: button.dataset.removeLibraryRoot });
          loadCatalog({ force: true }).catch(() => {});
          await renderRoots();
        } catch (error) {
          showMessage(list, error.message);
        }
      });
    });
  }

  addButton.addEventListener("click", async () => {
    addButton.disabled = true;
    try {
      const result = await apiPost("/api/library/roots/select");
      if (!result.cancelled) {
        loadCatalog({ force: true }).catch(() => {});
        await renderRoots();
      }
    } catch (error) {
      showMessage(list, error.message);
    } finally {
      addButton.disabled = false;
    }
  });

  const selectDevice = document.querySelector("[data-select-vivlio]");
  const deviceStatus = document.querySelector("#device-settings-status");
  selectDevice?.addEventListener("click", async () => {
    selectDevice.disabled = true;
    try {
      const result = await apiPost("/api/device/select");
      if (result.cancelled) return;
      deviceStatus.textContent = result.path || "Vivlio détectée";
      loadCatalog({ force: true }).catch(() => {});
      await refreshDeviceSummary();
    } catch (error) {
      showMessage(deviceStatus, error.message);
    } finally {
      selectDevice.disabled = false;
    }
  });

  mountBackups();
  const tachimangaPanel = document.querySelector("#tachimanga-settings-panel");
  if (tachimangaPanel) mountTachimangaSettings(tachimangaPanel);
  const known = document.querySelector("#known-folders");
  apiGet("/api/system/folders").then(({ folders }) => {
    known.innerHTML = folders.map((f) => `<div><span class="file-type" data-icon="folder" aria-hidden="true"></span><span><strong>${escapeHtml(f.label)}</strong><small>${escapeHtml(f.path)}</small></span><button class="button button-subtle" type="button" data-open-folder="${escapeHtml(f.id)}">Ouvrir</button></div>`).join("");
    renderIcons(known);
  }).catch((error) => showMessage(known, error.message));
  // After a library move the old folder stays until the user frees it (verified, to the Trash).
  apiGet("/api/library/migrate/status").then((s) => {
    if (s.state !== "done" || !s.switched || s.released || !s.source) return;
    known.insertAdjacentHTML("afterbegin", `<div data-old-folder><span><strong>Ancien dossier de bibliothèque</strong><small>${escapeHtml(s.source)}</small></span><button class="button button-subtle" type="button" data-release-old>Libérer…</button></div>`);
  }).catch(() => {});
  known.addEventListener("click", async (event) => {
    const old = event.target.closest("[data-release-old]");
    if (old && await releaseOldFolder(old, old.previousElementSibling.querySelector("small").textContent)) old.closest("[data-old-folder]").remove();
    const button = event.target.closest("[data-open-folder]");
    if (button) withBusy(button, "Ouverture…", () => openFolder(button.dataset.openFolder));
  });
  mountOptimSettings(document.querySelector("#optim-form"));
  mountEpubBackups(document.querySelector("#epub-backups"));

  try {
    await renderRoots();
    const device = await apiGet("/api/device");
    deviceStatus.textContent = device.connected
      ? `${device.name || "Vivlio"} · ${device.path}`
      : "Aucune liseuse détectée. Branche-la ou choisis son dossier.";
  } catch (error) {
    showMessage(list, error.message);
  }
}

const REASONS = { automatic: "Automatique", manual: "Manuelle", "before-restore": "Avant restauration" };

async function mountBackups() {
  const list = document.querySelector("#backup-list");
  const create = document.querySelector("[data-create-backup]");
  if (!list || !create) return;
  const load = async () => {
    try {
      const { backups } = await apiGet("/api/backups");
      list.innerHTML = backups.length
        ? backups.map((b) => {
            const files = Object.values(b.files);
            const size = formatSize(files.reduce((sum, f) => sum + f.size, 0));
            return `<div data-backup="${escapeHtml(b.id)}"><span><strong>${escapeHtml(REASONS[b.reason] || b.reason)} · ${escapeHtml(new Date(b.created * 1000).toLocaleString("fr-FR"))}</strong><small>${files.length} fichier${files.length > 1 ? "s" : ""} · ${escapeHtml(size)}</small></span><button class="button button-subtle" type="button" data-verify-backup>Vérifier</button><button class="button button-subtle" type="button" data-restore-backup>Restaurer</button><button class="button button-subtle" type="button" data-restore-missing>Restaurer les manquants</button></div>`;
          }).join("")
        : `<div><small>Aucune sauvegarde pour l’instant.</small></div>`;
    } catch (error) {
      list.innerHTML = `<div><small>${escapeHtml(error.message)}</small></div>`;
    }
  };
  create.addEventListener("click", () => withBusy(create, "Sauvegarde…", async () => {
    try {
      await apiPost("/api/backups");
      toast("Sauvegarde créée.");
      await load();
    } catch (error) {
      toast(error.message, "error");
    }
  }));
  list.addEventListener("click", async (event) => {
    const button = event.target.closest("[data-verify-backup], [data-restore-backup], [data-restore-missing]");
    if (!button) return;
    const onlyMissing = button.hasAttribute("data-restore-missing");
    const id = button.closest("[data-backup]").dataset.backup;
    try {
      if (button.hasAttribute("data-verify-backup")) {
        await withBusy(button, "Vérification…", () => apiPost("/api/backups/verify", { id }));
        toast("Sauvegarde intacte.");
      } else {
        const ok = await confirmAction({
          title: onlyMissing ? "Restaurer les fichiers manquants ?" : "Restaurer cette sauvegarde ?",
          message: onlyMissing
            ? "Seuls les fichiers absents sont remis en place : ceux qui existent déjà ne sont pas touchés. L’état actuel est sauvegardé d’abord."
            : "Une sauvegarde de l’état actuel est faite d’abord (elle reste disponible pour revenir en arrière), puis les données de Libris sont remplacées par celles de cette sauvegarde. Rien n’est supprimé.",
          confirmLabel: "Restaurer",
          danger: !onlyMissing,
        });
        if (!ok) return;
        await withBusy(button, "Restauration…", () => apiPost("/api/backups/restore", { id, only_missing: onlyMissing }));
        toast("Sauvegarde restaurée. Recharge Libris pour tout relire.");
        await load();
      }
    } catch (error) {
      toast(error.message, "error");
    }
  });
  await load();
  mountExport(load);
}

/** Copy of the settings (and optionally the books) to a chosen folder; the book copy runs in the background. */
function mountExport(reload) {
  const status = document.querySelector("#backup-export-status");
  const buttons = document.querySelectorAll("[data-export-backup]");
  if (!status || !buttons.length) return;
  let timer = null;
  const show = (job) => {
    const r = job.report || {};
    const copy = job.settings_copy ? `Réglages copiés dans ${job.settings_copy}. ` : "";
    if (job.state === "running") status.textContent = `${copy}Copie des livres en cours : ${r.copied || 0} copié(s), ${r.unchanged || 0} déjà à jour sur ${r.files || 0} vu(s)…`;
    else if (job.state === "error") status.textContent = `${copy}Copie des livres impossible : ${job.error}`;
    else if (job.state === "done") status.textContent = `${copy}${r.files ? `Livres : ${r.copied} copié(s) et vérifié(s), ${r.unchanged} déjà à jour, ${r.replaced} remplacé(s) (anciennes versions gardées dans .remplaces).${r.errors?.length ? ` ${r.errors.length} erreur(s) : ${r.errors.slice(0, 3).join(" · ")}` : ""}` : ""}`;
    return job.state === "running";
  };
  const poll = async () => {
    try {
      if (show(await apiGet("/api/backups/export/status"))) timer = setTimeout(poll, 1000);
      else reload();
    } catch (error) {
      status.textContent = error.message;
    }
  };
  buttons.forEach((button) => button.addEventListener("click", async () => {
    const withLibrary = button.dataset.exportBackup === "library";
    if (withLibrary && !await confirmAction({ title: "Copier la bibliothèque ?", message: "Choisis ensuite le dossier de destination (un disque de sauvegarde). Les fichiers de tes livres sont copiés puis relus pour vérification ; rien n’est supprimé ni modifié dans ta bibliothèque ni à destination. La copie peut durer longtemps : tu peux continuer à utiliser Libris.", confirmLabel: "Choisir le dossier…" })) return;
    try {
      const job = await withBusy(button, "Copie…", () => apiPost("/api/backups/export", { with_library: withLibrary }));
      if (job.cancelled) return;
      clearTimeout(timer);
      if (show(job)) timer = setTimeout(poll, 1000);
      else reload();
    } catch (error) {
      toast(error.message, "error");
    }
  }));
  poll();
}

function showMessage(root, message) {
  root.innerHTML = `<div class="empty-state"><strong>Action impossible</strong><p>${escapeHtml(message)}</p></div>`;
}

/** Version badge and "Quitter Libris" in Paramètres > À propos. */
function initializeAbout() {
  mountAppControls();
  const version = document.querySelector("[data-app-version]");
  if (version) {
    apiGet("/api/app").then((app) => { version.textContent = `Préversion · ${app.version}`; }).catch(() => {});
  }
  document.querySelector("[data-quit-app]")?.addEventListener("click", async () => {
    const confirmed = await confirmAction({
      title: "Quitter Libris ?",
      message: "Le serveur local s’arrête : cet onglet ne fonctionnera plus. Relance Libris depuis tes applications.",
      confirmLabel: "Quitter",
      danger: true,
    });
    if (!confirmed) return;
    try { await apiPost("/api/app/quit"); } catch (error) { return toast(error.message, "error"); }
    document.body.innerHTML = "<p style='padding:2rem;font-family:sans-serif'>Libris est arrêté. Tu peux fermer cet onglet.</p>";
  });
}
