import { apiGet } from "./api.js";
import { initializeEpubReader } from "./reader-epub.js";
import { routeParam, routeSub } from "./navigation.js";

const RTL_KEY = "libris.reader.rtl";

/** Route param is `<source_id>/<relative path>` (see `#reader/...`). */
export async function initializeReader() {
  const root = document.querySelector("[data-reader]");
  if (!root) return;
  // `#reader/<source_id>/<encoded path>`: navigation decodes each part.
  const sourceId = routeParam();
  const path = routeSub();
  const $ = (name) => root.querySelector(`[data-reader-${name}]`);
  const image = $("image");
  const message = $("message");
  const rtlBox = $("rtl");
  const query = `source_id=${encodeURIComponent(sourceId)}&path=${encodeURIComponent(path)}`;
  const pageUrl = (index) => `/api/reader/page?${query}&index=${index}`;
  const progressKey = `libris.reader.page.${sourceId}/${path}`;
  $("title").textContent = path.split("/").pop() || "Lecture";
  const close = () => (history.state?.depth > 0 ? history.back() : (location.hash = "library"));
  if (/\.epub$/i.test(path)) return initializeEpubReader({ root, sourceId, path, query, close, $ });
  rtlBox.checked = localStorage.getItem(RTL_KEY) === "1";
  rtlBox.addEventListener("change", () => localStorage.setItem(RTL_KEY, rtlBox.checked ? "1" : "0"));

  $("close").addEventListener("click", close);

  let count = 0;
  let index = 0;
  try {
    count = (await apiGet(`/api/reader/pages?${query}`)).count;
  } catch (error) {
    message.textContent = error.message;
    return;
  }
  if (!count) {
    message.textContent = "Aucune image dans ce fichier.";
    return;
  }
  const saved = Number(localStorage.getItem(progressKey));
  index = Number.isInteger(saved) && saved >= 0 && saved < count ? saved : 0;

  const show = (target) => {
    index = Math.max(0, Math.min(count - 1, target));
    message.hidden = true;
    image.hidden = false;
    image.src = pageUrl(index);
    image.alt = `Page ${index + 1} sur ${count}`;
    $("counter").textContent = `${index + 1} / ${count}`;
    localStorage.setItem(progressKey, String(index));
    if (index + 1 < count) new Image().src = pageUrl(index + 1);
  };
  image.addEventListener("error", () => {
    image.hidden = true;
    message.hidden = false;
    message.textContent = "Cette page n’a pas pu être chargée.";
  });
  const step = (direction) => show(index + (rtlBox.checked ? -direction : direction));
  $("left").addEventListener("click", () => step(-1));
  $("right").addEventListener("click", () => step(1));

  const onKey = (event) => {
    if (!document.body.contains(root)) return document.removeEventListener("keydown", onKey);
    if (event.target.closest?.("input, textarea, dialog")) return;
    if (event.key === "ArrowLeft") step(-1);
    else if (event.key === "ArrowRight") step(1);
    else if (event.key === "Escape") close();
    else return;
    event.preventDefault();
  };
  document.addEventListener("keydown", onKey);
  show(index);
}
