const themeKey = "libris-theme";

export function initializeTheme() {
  const stored = localStorage.getItem(themeKey);
  if (stored === "light" || stored === "dark")
    document.documentElement.dataset.theme = stored;
  updateThemeChoices();

  document.addEventListener("click", (event) => {
    const preset = event.target.closest("[data-set-theme]");
    const toggle = event.target.closest("[data-theme-toggle]");
    if (!preset && !toggle) return;

    const next =
      preset?.dataset.setTheme ||
      (document.documentElement.dataset.theme === "dark" ? "light" : "dark");
    document.documentElement.dataset.theme = next;
    localStorage.setItem(themeKey, next);
    updateThemeChoices();
  });
}

export function updateThemeChoices() {
  document.querySelectorAll("[data-set-theme]").forEach((button) => {
    const selected = button.dataset.setTheme === document.documentElement.dataset.theme;
    button.classList.toggle("selected", selected);
    button.setAttribute("aria-pressed", String(selected));
  });
}
