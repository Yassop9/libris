import { apiDelete, apiGet, apiPost, escapeHtml } from "./api.js";
import { toast, withBusy } from "./ui-kit.js";

const when = (unix) => new Date(unix * 1000).toLocaleString("fr-FR", { day: "numeric", month: "long", year: "numeric", hour: "2-digit", minute: "2-digit" });

function report(done) {
  if (!done) return "";
  const problems = done.errors?.length ? ` ${done.errors.length} sauvegarde(s) illisible(s) : ${done.errors.slice(0, 3).join(" · ")}` : "";
  const cloud = done.in_cloud ? ` ${done.in_cloud} sauvegarde(s) encore dans iCloud : elles seront importées après leur téléchargement.` : "";
  return done.imported
    ? `${done.imported} sauvegarde(s) importée(s) : ${done.new_works} nouvelle(s) œuvre(s), ${done.changed_days} jour(s) mis à jour.${problems}${cloud}`
    : `Aucune nouvelle sauvegarde parmi les ${done.found} trouvée(s).${problems}${cloud}`;
}

function markup(s, last) {
  const folder = s.folder
    ? `<div class="path-field">${escapeHtml(s.folder)}</div>${s.folder_reachable === false ? `<p class="tm-warning" role="alert">Ce dossier est introuvable (disque débranché ou iCloud indisponible).</p>` : ""}`
    : `<p class="tm-note">Aucun dossier surveillé. Choisis celui où Tachimanga enregistre ses sauvegardes (.tmb) : Libris y importe les nouvelles sauvegardes, en lecture seule.</p>`;
  const latest = s.latest_backup ? `Dernière sauvegarde importée : ${escapeHtml(when(s.latest_backup))}.` : "Aucune sauvegarde importée pour l’instant.";
  const late = s.late ? `<p class="tm-warning" role="alert">Aucune sauvegarde plus récente depuis plus de ${s.late_days} jours : lance une sauvegarde dans Tachimanga pour garder les statistiques à jour.</p>` : "";
  return `<div class="tm-switch"><button class="toggle-switch${s.active ? " on" : ""}" type="button" role="switch" aria-checked="${s.active}" aria-labelledby="tm-active-label" data-tm-active><i></i></button><span id="tm-active-label"><strong>Ajouter Tachimanga aux statistiques</strong><small>Désactivé, l’historique reste gardé mais n’apparaît plus.</small></span></div>
    ${folder}
    <div class="tm-actions">
      <button class="button button-subtle" type="button" data-tm-folder="select">${s.folder ? "Changer de dossier…" : "Choisir le dossier…"}</button>
      ${!s.folder && s.default_folder ? `<button class="button button-subtle" type="button" data-tm-folder="default">Utiliser le dossier iCloud de Tachimanga</button>` : ""}
      ${s.folder ? `<button class="button button-subtle" type="button" data-tm-folder="import">Importer maintenant</button><button class="button button-subtle" type="button" data-tm-folder="clear">Ne plus surveiller</button>` : ""}
    </div>
    <p class="tm-note" aria-live="polite">${latest} ${escapeHtml(last)}</p>${late}`;
}

/** Tachimanga options (on/off, watched `.tmb` folder) drawn into `container`; `onChange` runs after each change. */
export async function mountTachimangaSettings(container, { onChange } = {}) {
  let lastReport = "";
  const draw = async () => {
    try {
      container.innerHTML = markup(await apiGet("/api/tachimanga/settings"), lastReport);
    } catch (error) {
      container.innerHTML = `<p class="tm-warning" role="alert">${escapeHtml(error.message)}</p>`;
    }
  };
  const act = async (button, task) => {
    try {
      const result = button.matches("[data-tm-active]") ? await task() : await withBusy(button, "En cours…", task);
      if (result?.cancelled) return;
      if (result?.report) {
        lastReport = report(result.report);
        toast(lastReport);
      }
      await draw();
      await onChange?.();
    } catch (error) {
      toast(error.message, "error");
    }
  };
  container.addEventListener("click", (event) => {
    const toggle = event.target.closest("[data-tm-active]");
    if (toggle) return act(toggle, () => apiPost("/api/tachimanga/settings", { active: toggle.getAttribute("aria-checked") !== "true" }));
    const folder = event.target.closest("[data-tm-folder]");
    if (!folder) return;
    const tasks = {
      select: () => apiPost("/api/tachimanga/folder/select"),
      default: () => apiPost("/api/tachimanga/folder/select", { use_default: true }),
      import: () => apiPost("/api/tachimanga/folder/import"),
      clear: () => apiDelete("/api/tachimanga/folder"),
    };
    return act(folder, tasks[folder.dataset.tmFolder]);
  });
  await draw();
}
