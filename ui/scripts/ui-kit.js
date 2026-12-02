import { escapeHtml } from "./api.js";

/**
 * Asks for confirmation in a native modal dialog. Resolves to true only on the confirm
 * button; Escape, the cancel button and a click outside all resolve to false.
 */
export function confirmAction({ title, message, confirmLabel = "Confirmer", danger = false }) {
  return new Promise((resolve) => {
    const dialog = document.createElement("dialog");
    dialog.className = "dialog";
    dialog.setAttribute("aria-labelledby", "dialog-title");
    dialog.innerHTML = `<form method="dialog">
      <h2 id="dialog-title">${escapeHtml(title)}</h2>
      ${message ? `<p>${escapeHtml(message)}</p>` : ""}
      <div class="dialog-actions">
        <button class="button" value="cancel">Annuler</button>
        <button class="button ${danger ? "button-danger" : "button-primary"}" value="confirm">${escapeHtml(confirmLabel)}</button>
      </div></form>`;
    dialog.addEventListener("click", (event) => { if (event.target === dialog) dialog.close("cancel"); });
    dialog.addEventListener("close", () => { resolve(dialog.returnValue === "confirm"); dialog.remove(); });
    document.body.append(dialog);
    dialog.showModal();
    dialog.querySelector('[value="cancel"]').focus();
  });
}

/** Shows a short message at the bottom of the window; errors stay until dismissed. */
export function toast(message, tone = "success") {
  let region = document.querySelector(".toast-region");
  if (!region) {
    region = document.createElement("div");
    region.className = "toast-region";
    region.setAttribute("role", "status");
    region.setAttribute("aria-live", "polite");
    document.body.append(region);
  }
  const item = document.createElement("div");
  item.className = `toast toast-${tone}`;
  item.innerHTML = `<span>${escapeHtml(message)}</span><button type="button" aria-label="Fermer">×</button>`;
  item.querySelector("button").addEventListener("click", () => item.remove());
  region.append(item);
  if (tone !== "error") setTimeout(() => item.remove(), 4000);
}

/** Disables a button and shows `busyLabel` while `task` runs. */
export async function withBusy(button, busyLabel, task) {
  const label = button.innerHTML;
  button.disabled = true;
  button.setAttribute("aria-busy", "true");
  button.textContent = busyLabel;
  try {
    return await task();
  } finally {
    button.disabled = false;
    button.removeAttribute("aria-busy");
    button.innerHTML = label;
  }
}

/** "Page introuvable" state with a way back to the library. */
export function notFoundMarkup(message = "Cette page n’existe pas ou plus.") {
  return `<section class="empty-state"><strong>Page introuvable</strong><p>${escapeHtml(message)}</p><a class="button button-primary" href="#library" data-page="library">Retour à la bibliothèque</a></section>`;
}
