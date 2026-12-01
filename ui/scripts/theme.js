const themeKey = "libris-theme";

export function initializeTheme() {
  const stored = localStorage.getItem(themeKey);
  if (stored === "light" || stored === "dark")
    document.documentElement.dataset.theme = stored;

  document.addEventListener("click", (event) => {
    const preset = event.target.closest("[data-set-theme]");
    const toggle = event.target.closest("[data-theme-toggle]");
    if (!preset && !toggle) return;

    const next =
      preset?.dataset.setTheme ||
      (document.documentElement.dataset.theme === "dark" ? "light" : "dark");
    document.documentElement.dataset.theme = next;
    localStorage.setItem(themeKey, next);
    document
      .querySelectorAll("[data-set-theme]")
      .forEach((button) =>
        button.classList.toggle("selected", button.dataset.setTheme === next),
      );
  });
}
