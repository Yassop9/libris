const paths = {
  "bars-3":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M3.75 6.75h16.5M3.75 12h16.5m-16.5 5.25h16.5"/>',
  "arrow-left":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M10.5 19.5 3 12m0 0 7.5-7.5M3 12h18"/>',
  folder:
    '<path stroke-linecap="round" stroke-linejoin="round" d="M2.25 12.75V12A2.25 2.25 0 0 1 4.5 9.75h15A2.25 2.25 0 0 1 21.75 12v.75m-8.69-6.44-2.12-2.12a1.5 1.5 0 0 0-1.061-.44H4.5A2.25 2.25 0 0 0 2.25 6v12a2.25 2.25 0 0 0 2.25 2.25h15A2.25 2.25 0 0 0 21.75 18V9a2.25 2.25 0 0 0-2.25-2.25h-5.379a1.5 1.5 0 0 1-1.06-.44Z"/>',
  "folder-plus":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M12 10.5v6m3-3H9m4.06-7.19-2.12-2.12a1.5 1.5 0 0 0-1.061-.44H4.5A2.25 2.25 0 0 0 2.25 6v12a2.25 2.25 0 0 0 2.25 2.25h15A2.25 2.25 0 0 0 21.75 18V9a2.25 2.25 0 0 0-2.25-2.25h-5.379a1.5 1.5 0 0 1-1.06-.44Z"/>',
  "cog-6-tooth":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M9.594 3.94c.09-.542.56-.94 1.11-.94h2.593c.55 0 1.02.398 1.11.94l.213 1.281c.063.374.313.686.645.87.074.04.147.083.22.127.325.196.72.257 1.075.124l1.217-.456a1.125 1.125 0 0 1 1.37.49l1.296 2.247a1.125 1.125 0 0 1-.26 1.431l-1.003.827c-.293.241-.438.613-.43.992a7.723 7.723 0 0 1 0 .255c-.008.378.137.75.43.991l1.004.827c.424.35.534.955.26 1.43l-1.298 2.247a1.125 1.125 0 0 1-1.369.491l-1.217-.456c-.355-.133-.75-.072-1.076.124a6.47 6.47 0 0 1-.22.128c-.331.183-.581.495-.644.869l-.213 1.281c-.09.543-.56.94-1.11.94h-2.594c-.55 0-1.019-.398-1.11-.94l-.213-1.281c-.062-.374-.312-.686-.644-.87a6.52 6.52 0 0 1-.22-.127c-.325-.196-.72-.257-1.076-.124l-1.217.456a1.125 1.125 0 0 1-1.369-.49l-1.297-2.247a1.125 1.125 0 0 1 .26-1.431l1.004-.827c.292-.24.437-.613.43-.991a6.932 6.932 0 0 1 0-.255c.007-.38-.138-.751-.43-.992l-1.004-.827a1.125 1.125 0 0 1-.26-1.43l1.297-2.247a1.125 1.125 0 0 1 1.37-.491l1.216.456c.356.133.751.072 1.076-.124.072-.044.146-.086.22-.128.332-.183.582-.495.644-.869l.214-1.28Z"/><path stroke-linecap="round" stroke-linejoin="round" d="M15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z"/>',
  "arrow-top-right-on-square":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M13.5 6H5.25A2.25 2.25 0 0 0 3 8.25v10.5A2.25 2.25 0 0 0 5.25 21h10.5A2.25 2.25 0 0 0 18 18.75V10.5m-10.5 6L21 3m0 0h-5.25M21 3v5.25"/>',
  home: '<path stroke-linecap="round" stroke-linejoin="round" d="m2.25 12 8.954-8.955a1.125 1.125 0 0 1 1.592 0L21.75 12M4.5 9.75v10.125c0 .621.504 1.125 1.125 1.125H9.75v-4.875c0-.621.504-1.125 1.125-1.125h2.25c.621 0 1.125.504 1.125 1.125V21h4.125c.621 0 1.125-.504 1.125-1.125V9.75"/>',
  "book-open":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M12 7.5v13.5m0-13.5C10.5 6.25 8.25 5.625 3.75 6v13.5c4.5-.375 6.75.25 8.25 1.5m0-13.5c1.5-1.25 3.75-1.875 8.25-1.5v13.5c-4.5-.375-6.75.25-8.25 1.5"/>',
  "device-tablet":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M10.5 3.75h3m-3 16.5h3m-7.5-17.25h12c.621 0 1.125.504 1.125 1.125v15.75c0 .621-.504 1.125-1.125 1.125h-12c-.621 0-1.125-.504-1.125-1.125V4.125c0-.621.504-1.125 1.125-1.125Z"/>',
  "arrows-right-left":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M7.5 7.5h13.5m0 0-3-3m3 3-3 3m-1.5 6H3m0 0 3 3m-3-3 3-3"/>',
  "magnifying-glass":
    '<path stroke-linecap="round" stroke-linejoin="round" d="m21 21-4.35-4.35m1.35-5.4a6.75 6.75 0 1 1-13.5 0 6.75 6.75 0 0 1 13.5 0Z"/>',
  "chart-pie":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M21 12a9 9 0 1 1-9-9v9h9Zm-5.25-7.5A9 9 0 0 1 21 9.75h-5.25V4.5Z"/>',
  clock:
    '<path stroke-linecap="round" stroke-linejoin="round" d="M12 6v6l4 2m5-2a9 9 0 1 1-18 0 9 9 0 0 1 18 0Z"/>',
  "arrow-trending-up":
    '<path stroke-linecap="round" stroke-linejoin="round" d="m2.25 18 8.25-8.25 4.5 4.5L21.75 7.5M15.75 7.5h6v6"/>',
  "puzzle-piece":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M14.25 6.75a2.25 2.25 0 1 0-4.5 0v.75H7.5A2.25 2.25 0 0 0 5.25 9.75V12h.75a2.25 2.25 0 1 1 0 4.5h-.75v2.25A2.25 2.25 0 0 0 7.5 21h2.25v-.75a2.25 2.25 0 1 1 4.5 0V21h2.25a2.25 2.25 0 0 0 2.25-2.25V16.5H18a2.25 2.25 0 1 1 0-4.5h.75V9.75A2.25 2.25 0 0 0 16.5 7.5h-2.25v-.75Z"/>',
  "circle-stack":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M20.25 6.375c0 1.864-3.694 3.375-8.25 3.375s-8.25-1.511-8.25-3.375S7.444 3 12 3s8.25 1.511 8.25 3.375Zm0 0v5.25c0 1.864-3.694 3.375-8.25 3.375s-8.25-1.511-8.25-3.375v-5.25m16.5 5.25v5.25C20.25 18.739 16.556 20.25 12 20.25S3.75 18.739 3.75 16.875v-5.25"/>',
  "question-mark-circle":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M9.75 9a2.25 2.25 0 1 1 4.5 0c0 1.5-2.25 1.5-2.25 3m0 3h.008v.008H12V15Zm9-3a9 9 0 1 1-18 0 9 9 0 0 1 18 0Z"/>',
  "cog-6-tooth":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M9.594 3.94a.75.75 0 0 1 .727-.56h3.358a.75.75 0 0 1 .727.56l.455 1.71a7.5 7.5 0 0 1 1.165.674l1.67-.574a.75.75 0 0 1 .885.329l1.679 2.908a.75.75 0 0 1-.159.932l-1.214 1.136a7.5 7.5 0 0 1 0 1.35l1.214 1.136a.75.75 0 0 1 .159.932l-1.679 2.908a.75.75 0 0 1-.885.329l-1.67-.574a7.5 7.5 0 0 1-1.165.674l-.455 1.71a.75.75 0 0 1-.727.56h-3.358a.75.75 0 0 1-.727-.56l-.455-1.71a7.5 7.5 0 0 1-1.165-.674l-1.67.574a.75.75 0 0 1-.885-.329L3.74 14.54a.75.75 0 0 1 .159-.932l1.214-1.136a7.5 7.5 0 0 1 0-1.35L3.9 9.986a.75.75 0 0 1-.159-.932L5.42 6.146a.75.75 0 0 1 .885-.329l1.67.574a7.5 7.5 0 0 1 1.165-.674l.455-1.71Z"/><path stroke-linecap="round" stroke-linejoin="round" d="M15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z"/>',
  "arrow-path":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M16.023 9.348h4.992V4.356M20.985 9.348A8.25 8.25 0 0 0 6.17 5.793M7.977 14.652H2.985v4.992m-.962-4.992a8.25 8.25 0 0 0 14.815 3.555"/>',
  sun: '<path stroke-linecap="round" stroke-linejoin="round" d="M12 3v2.25m6.364.386-1.591 1.591M21 12h-2.25m-.386 6.364-1.591-1.591M12 18.75V21m-6.364-2.636 1.591-1.591M3 12h2.25m.386-6.364 1.591 1.591M15.75 12a3.75 3.75 0 1 1-7.5 0 3.75 3.75 0 0 1 7.5 0Z"/>',
  moon: '<path stroke-linecap="round" stroke-linejoin="round" d="M21.752 15.002A9.718 9.718 0 0 1 18 15.75c-5.385 0-9.75-4.365-9.75-9.75 0-1.33.266-2.598.748-3.752A9.753 9.753 0 1 0 21.752 15Z"/>',
  plus: '<path stroke-linecap="round" stroke-linejoin="round" d="M12 4.5v15m7.5-7.5h-15"/>',
  "arrow-right":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M17.25 8.25 21 12m0 0-3.75 3.75M21 12H3"/>',
  "chevron-down":
    '<path stroke-linecap="round" stroke-linejoin="round" d="m19.5 8.25-7.5 7.5-7.5-7.5"/>',
  check:
    '<path stroke-linecap="round" stroke-linejoin="round" d="m4.5 12.75 6 6 9-13.5"/>',
  "arrow-down-tray":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M3 16.5v2.25c0 .621.504 1.125 1.125 1.125h15.75c.621 0 1.125-.504 1.125-1.125V16.5M7.5 10.5 12 15m0 0 4.5-4.5M12 15V3"/>',
  sparkles:
    '<path stroke-linecap="round" stroke-linejoin="round" d="m9.813 15.904-1.21 3.724a.75.75 0 0 1-1.426 0l-1.21-3.724a4.5 4.5 0 0 0-2.853-2.853l-3.724-1.21a.75.75 0 0 1 0-1.426l3.724-1.21a4.5 4.5 0 0 0 2.853-2.853l1.21-3.724a.75.75 0 0 1 1.426 0l1.21 3.724a4.5 4.5 0 0 0 2.853 2.853l3.724 1.21a.75.75 0 0 1 0 1.426l-3.724 1.21a4.5 4.5 0 0 0-2.853 2.853Z"/>',
  "folder-open":
    '<path stroke-linecap="round" stroke-linejoin="round" d="M2.25 12.75V6.375A2.625 2.625 0 0 1 4.875 3.75h4.19c.696 0 1.363.276 1.855.768l1.28 1.28c.492.492 1.159.768 1.855.768h5.07A2.625 2.625 0 0 1 21.75 9.19v.56M2.25 12.75l1.154 6.923a1.5 1.5 0 0 0 1.48 1.252h14.232a1.5 1.5 0 0 0 1.48-1.252l1.154-6.923a1.5 1.5 0 0 0-1.48-1.748H3.73a1.5 1.5 0 0 0-1.48 1.748Z"/>',
  "archive-box":
    '<path stroke-linecap="round" stroke-linejoin="round" d="m20.25 7.5-.625 10.625A2.25 2.25 0 0 1 17.378 20.25H6.622a2.25 2.25 0 0 1-2.247-2.125L3.75 7.5m16.5 0A1.5 1.5 0 0 0 18.75 6h-13.5a1.5 1.5 0 0 0-1.5 1.5m16.5 0v1.125c0 .621-.504 1.125-1.125 1.125H4.875A1.125 1.125 0 0 1 3.75 8.625V7.5m7.5 4.5h3"/>',
};

export function renderIcons(root = document) {
  root.querySelectorAll("[data-icon]").forEach((container) => {
    const path = paths[container.dataset.icon];
    if (!path) return;
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("fill", "none");
    svg.setAttribute("stroke", "currentColor");
    svg.setAttribute("stroke-width", "1.5");
    svg.setAttribute("aria-hidden", "true");
    svg.classList.add("heroicon");
    svg.innerHTML = path;
    container.replaceChildren(svg);
  });
}
