/** "Nouveaux chapitres": volumes and chapters on the Mac that the reader lacks, over the whole library. */
import { apiGet, apiPost, escapeHtml, formatSize } from "./api.js";
import { toast, withBusy } from "./ui-kit.js";

const plural = (n, word) => `${n.toLocaleString("fr-FR")} ${word}${n > 1 ? "s" : ""}`;

function summaryText(news) {
  const parts = [
    news.safe.length && `${plural(news.safe.length, "élément")} sûr${news.safe.length > 1 ? "s" : ""} à envoyer`,
    news.ambiguous.length && `${news.ambiguous.length} à valider`,
    news.only_on_reader.length && `${plural(news.only_on_reader.length, "fichier")} seulement sur la liseuse`,
    news.suwayomi?.new && `${plural(news.suwayomi.new, "chapitre")} Suwayomi à importer`,
  ];
  return parts.filter(Boolean).join(" · ");
}

async function sendSelected(news, entries) {
  const byItem = new Map();
  for (const entry of entries) {
    const list = byItem.get(entry.item_id) || [];
    list.push({ source_id: entry.source_id, relative_path: entry.relative_path });
    byItem.set(entry.item_id, list);
  }
  const count = { Copied: 0, AlreadyPresent: 0, Failed: 0 };
  for (const [item_id, copies] of byItem) {
    const report = await apiPost("/api/device/send", { item_id, copies, policy: "ignore", optimize_epub: false });
    if (report.error) throw new Error(report.error);
    for (const file of report.files) if (file.status in count) count[file.status] += 1;
  }
  return count;
}

function openDialog(news, onDone) {
  const dialog = document.createElement("dialog");
  dialog.className = "dialog news-dialog";
  dialog.setAttribute("aria-labelledby", "news-title");
  const all = [...news.safe, ...news.ambiguous];
  const row = (entry, index, checked) => `<li class="transfer-row"><label><input type="checkbox" value="${index}" ${checked ? "checked" : ""}>
    <span><strong>${escapeHtml(entry.series)}</strong> · ${escapeHtml(entry.label)}</span></label><small>${formatSize(entry.size_bytes)}</small>
    ${entry.reason ? `<small class="news-reason">${escapeHtml(entry.reason)}</small>` : ""}</li>`;
  const list = (title, entries, offset, checked) => entries.length
    ? `<h3>${title}</h3><ul class="transfer-list">${entries.map((entry, i) => row(entry, offset + i, checked)).join("")}</ul>` : "";
  const readerOnly = news.only_on_reader.length
    ? `<h3>Seulement sur la liseuse</h3><p class="note-empty">À récupérer depuis la page Liseuse.</p><ul class="transfer-list">${news.only_on_reader.map((entry) => `<li class="transfer-row"><span><strong>${escapeHtml(entry.series)}</strong> · ${escapeHtml(entry.label)}</span><small>${formatSize(entry.size_bytes)}</small></li>`).join("")}</ul>` : "";
  dialog.innerHTML = `<form method="dialog"><h2 id="news-title">Nouveaux chapitres</h2>
    <p class="note-empty">Séries déjà présentes sur la liseuse. Les éléments à valider ne sont pas cochés.</p>
    ${list("Sûrs", news.safe, 0, true)}${list("À valider", news.ambiguous, news.safe.length, false)}${readerOnly}
    ${all.length ? "" : `<div class="empty-state"><strong>Rien à envoyer</strong></div>`}
    <div class="dialog-actions"><button class="button" value="cancel">Fermer</button>
    ${all.length ? `<button class="button button-primary" type="button" data-news-send ${news.device_connected ? "" : "disabled title=\"Branche la Vivlio pour envoyer des livres.\""}>Envoyer la sélection</button>` : ""}</div></form>`;
  dialog.addEventListener("click", (event) => { if (event.target === dialog) dialog.close(); });
  dialog.addEventListener("close", () => dialog.remove());
  dialog.querySelector("[data-news-send]")?.addEventListener("click", (event) => {
    const picked = [...dialog.querySelectorAll("input[type=checkbox]:checked")].map((box) => all[Number(box.value)]);
    if (!picked.length) return toast("Choisis au moins un élément.", "error");
    withBusy(event.currentTarget, "Envoi…", async () => {
      try {
        const count = await sendSelected(news, picked);
        toast([count.Copied && `${count.Copied} envoyé(s)`, count.AlreadyPresent && `${count.AlreadyPresent} déjà présent(s)`, count.Failed && `${count.Failed} en échec`].filter(Boolean).join(" · ") || "Rien à envoyer.", count.Failed ? "error" : "success");
        dialog.close();
        onDone();
      } catch (error) { toast(error.message || String(error), "error"); }
    });
  });
  document.body.append(dialog);
  dialog.showModal();
}

/** Fills `section` (hidden when there is nothing to report). */
export async function mountNews(section) {
  let news;
  try { news = await apiGet("/api/library/news"); } catch { section.hidden = true; return; }
  if (!section.isConnected) return;
  const text = summaryText(news);
  section.hidden = !text;
  if (!text) return;
  section.innerHTML = `<div class="callout"><span><strong>Nouveaux chapitres</strong><small>${escapeHtml(text)}</small></span>
    ${news.suwayomi?.new ? `<a class="button" href="#suwayomi" data-page="suwayomi">Ouvrir Suwayomi</a>` : ""}
    ${news.safe.length + news.ambiguous.length + news.only_on_reader.length ? `<button class="button button-primary" type="button" data-news-open>Voir le détail…</button>` : ""}</div>`;
  section.querySelector("[data-news-open]")?.addEventListener("click", () => openDialog(news, () => mountNews(section)));
}
