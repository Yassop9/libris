import { apiGet } from "./api.js";

const SIZE_KEY = "libris.reader.epub.size";
// `zoom` also scales books whose own CSS fixes sizes in px (a root font-size would not).
const STYLE = (size) => `body{zoom:${size / 100} !important}
body{max-width:42em;margin:0 auto !important;padding:1em 1.2em !important;line-height:1.6;background:#fbf9f4 !important;color:#222 !important}
img,svg{max-width:100%;height:auto}
@media (prefers-color-scheme:dark){body{background:#16181c !important;color:#ddd !important}a{color:#8ab4f8}}`;

/** EPUB reader: one chapter per sandboxed iframe (no scripts); fixed-layout books render as-is. */
export async function initializeEpubReader({ root, sourceId, path, query, close, $ }) {
  const frame = $("frame");
  const message = $("message");
  const progressKey = `libris.reader.epub.${sourceId}/${path}`;
  root.classList.add("reader-epub");
  root.querySelectorAll("[data-reader-epub-only]").forEach((el) => (el.hidden = false));
  root.querySelectorAll("[data-reader-cbz-only]").forEach((el) => (el.hidden = true));
  $("close").addEventListener("click", close);

  let spine;
  try {
    const info = await apiGet(`/api/reader/epub?${query}`);
    spine = info.spine;
    if (info.title) $("title").textContent = info.title;
  } catch (error) {
    message.textContent = error.message;
    return;
  }
  if (!spine.length) {
    message.textContent = "Aucun chapitre dans ce livre.";
    return;
  }
  const base = `/api/reader/epub/file/${encodeURIComponent(sourceId)}/${encodeURIComponent(path)}/`;
  const urlOf = (href) => base + href.split("/").map(encodeURIComponent).join("/");

  let size = Number(localStorage.getItem(SIZE_KEY)) || 100;
  let saved = {};
  try {
    saved = JSON.parse(localStorage.getItem(progressKey)) || {};
  } catch {}
  let index = Number.isInteger(saved.chapter) && saved.chapter >= 0 && saved.chapter < spine.length ? saved.chapter : 0;
  let pendingScroll = Number(saved.scroll) || 0;
  let style = null;

  const save = () => {
    const win = frame.contentWindow;
    localStorage.setItem(progressKey, JSON.stringify({ chapter: index, scroll: win ? Math.round(win.scrollY) : 0 }));
  };
  const applySize = () => {
    if (style) style.textContent = STYLE(size);
    $("size").textContent = `${size} %`;
  };
  const show = (target, scroll = 0) => {
    index = Math.max(0, Math.min(spine.length - 1, target));
    pendingScroll = scroll;
    message.hidden = true;
    frame.hidden = false;
    frame.src = urlOf(spine[index].href);
    $("counter").textContent = `Chapitre ${index + 1} / ${spine.length}`;
    $("prev").disabled = index === 0;
    $("next").disabled = index === spine.length - 1;
    save();
  };
  function onKey(event) {
    if (!document.body.contains(root)) return document.removeEventListener("keydown", onKey);
    if (event.target.closest?.("input, textarea, dialog")) return;
    if (event.key === "ArrowLeft") show(index - 1);
    else if (event.key === "ArrowRight") show(index + 1);
    else if (event.key === "Escape") close();
    else return;
    event.preventDefault();
  }
  frame.addEventListener("load", () => {
    const doc = frame.contentDocument;
    if (!doc) return;
    style = doc.createElement("style");
    (doc.head || doc.documentElement).append(style);
    applySize();
    frame.contentWindow.scrollTo(0, pendingScroll);
    let timer;
    frame.contentWindow.addEventListener("scroll", () => {
      clearTimeout(timer);
      timer = setTimeout(save, 300);
    });
    doc.addEventListener("keydown", onKey);
  });
  $("prev").addEventListener("click", () => show(index - 1));
  $("next").addEventListener("click", () => show(index + 1));
  const resize = (delta) => {
    size = Math.max(60, Math.min(220, size + delta));
    localStorage.setItem(SIZE_KEY, String(size));
    applySize();
  };
  $("smaller").addEventListener("click", () => resize(-10));
  $("larger").addEventListener("click", () => resize(10));
  document.addEventListener("keydown", onKey);
  show(index, pendingScroll);
}
