export function initializeHelp() {
  const input = document.querySelector("[data-help-search]");
  const entries = document.querySelectorAll("[data-help-entry]");
  const none = document.querySelector("#help-empty");
  if (!input) return;
  input.addEventListener("input", () => {
    const query = input.value.trim().toLocaleLowerCase("fr");
    let shown = 0;
    entries.forEach((entry) => {
      const match = entry.textContent.toLocaleLowerCase("fr").includes(query);
      entry.hidden = !match;
      if (match) shown += 1;
      if (query && match && entry.tagName === "DETAILS") entry.open = true;
    });
    none.hidden = shown > 0;
  });
}
