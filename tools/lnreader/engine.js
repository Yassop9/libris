#!/usr/bin/env node
// LNReader plugin engine: runs ONE LNReader v3 plugin for ONE command, then exits.
//   node engine.js <plugin id> <command> '<JSON args>'      (plugin source is read from stdin)
//   commands: info | popular {page} | search {q, page} | novel {path} | chapter {path} | image {url}
// Output: one JSON line on stdout ({ok:true, result, plugin} or {ok:false, error}).
//
// Adapted from the Gestionnaire Vivlio prototype. The LNReader "@libs" shims below are adapted from
// LNReader/lnreader-plugins (src/lib), MIT License, Copyright (c) LNReader contributors -- see LICENSE-LNREADER.
//
// Isolation (defence in depth, the real boundary is the sandbox-exec profile built by the Rust caller):
//  - the plugin runs in a separate vm context without process/fs/child_process/eval; only cheerio,
//    htmlparser2, dayjs and the shims are provided;
//  - all network goes through fetchApi: HTTPS only, and the destination IP is validated at connect time
//    (the address actually used), so a DNS rebinding answer pointing to localhost/LAN is refused.
'use strict';
const fs = require('fs');
const vm = require('vm');
const path = require('path');
const dns = require('dns');
const net = require('net');
const { fetch: undiciFetch, Agent } = require('undici');

const UA = 'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36';
const DELAI_REQUETE = 20000;
const MAX_REPONSE = 15 * 1024 * 1024;

function ipInterdite(ip) {
  if (net.isIPv4(ip)) {
    const [a, b] = ip.split('.').map(Number);
    return a === 0 || a === 10 || a === 127 || (a === 169 && b === 254) || (a === 172 && b >= 16 && b <= 31) ||
      (a === 192 && b === 168) || (a === 100 && b >= 64 && b <= 127) || a >= 224;
  }
  const x = ip.toLowerCase();
  return x === '::1' || x === '::' || x.startsWith('fc') || x.startsWith('fd') || x.startsWith('fe80') ||
    (x.startsWith('::ffff:') && (x.includes('.') ? ipInterdite(x.slice(7)) : true));  // hex-form mapped v4: refuse
}

// Validates the scheme/host syntax; the resolved address is validated in `lookupSure` at connect time.
function verifierUrl(u) {
  const url = new URL(u);
  if (url.protocol !== 'https:') throw new Error('Protocole refusé (HTTPS uniquement) : ' + url.protocol);
  const hote = url.hostname.replace(/^\[|\]$/g, '');
  if (hote === 'localhost' || hote.endsWith('.local') || hote.endsWith('.localhost')) throw new Error('Adresse locale refusée');
  if (net.isIP(hote) && ipInterdite(hote)) throw new Error('Adresse privée ou locale refusée : ' + hote);
  return url;
}

// DNS lookup used by the socket itself: the checked address is the one connected to (no check/use gap).
function lookupSure(hostname, options, cb) {
  dns.lookup(hostname, { ...options, all: true }, (err, addrs) => {
    if (err) return cb(err);
    const bad = addrs.find(a => ipInterdite(a.address));
    if (bad || !addrs.length) return cb(new Error('Adresse privée ou locale refusée : ' + hostname));
    if (options && options.all) return cb(null, addrs);
    cb(null, addrs[0].address, addrs[0].family);
  });
}
const agent = new Agent({ connect: { lookup: lookupSure } });

async function fetchApi(u, init = {}) {
  let url = verifierUrl(String(u));
  const headers = { 'Accept': '*/*', 'Accept-Language': 'fr,en;q=0.8', 'User-Agent': UA };
  const h = init.headers instanceof Headers ? Object.fromEntries(init.headers.entries()) : (init.headers || {});
  for (const [k, v] of Object.entries(h)) if (v !== undefined) headers[k] = v;
  // Redirections suivies à la main pour revérifier chaque destination.
  for (let i = 0; i < 6; i++) {
    const r = await undiciFetch(url, { dispatcher: agent, method: init.method || 'GET', body: init.body, headers, redirect: 'manual',
      signal: AbortSignal.timeout(DELAI_REQUETE) });
    if (r.status >= 300 && r.status < 400 && r.headers.get('location')) {
      url = verifierUrl(new URL(r.headers.get('location'), url).href);
      continue;
    }
    const taille = Number(r.headers.get('content-length') || 0);
    if (taille > MAX_REPONSE) throw new Error('Réponse trop volumineuse');
    return r;
  }
  throw new Error('Trop de redirections');
}
async function fetchText(u, init, encodage) {
  try { const r = await fetchApi(u, init); if (!r.ok) return ''; return new TextDecoder(encodage).decode(await r.arrayBuffer()); }
  catch (e) { return ''; }
}

class Stockage {  // même comportement que src/lib/storage.ts (mémoire seulement, rien n'est écrit sur disque)
  constructor() { this.db = {}; }
  set(k, value, expires) { this.db[k] = { created: new Date(), value, expires: expires instanceof Date ? expires.getTime() : expires }; }
  get(k, raw) { const it = this.db[k]; if (it && it.expires && Date.now() > it.expires) { delete this.db[k]; return undefined; } return raw ? it : it && it.value; }
  getAllKeys() { return Object.keys(this.db); }
  delete(k) { delete this.db[k]; }
  clearAll() { this.db = {}; }
}

const NovelStatus = { Unknown: 'Unknown', Ongoing: 'Ongoing', Completed: 'Completed', Licensed: 'Licensed',
  PublishingFinished: 'Publishing Finished', Cancelled: 'Cancelled', OnHiatus: 'On Hiatus', STUB: 'STUB', Inactive: 'Inactive' };
const FilterTypes = { TextInput: 'Text', Picker: 'Picker', CheckboxGroup: 'Checkbox', Switch: 'Switch', ExcludableCheckboxGroup: 'XCheckbox' };
const defaultCover = 'https://github.com/LNReader/lnreader-plugins/blob/main/icons/src/coverNotAvailable.jpg?raw=true';

const stockage = new Stockage();
const MODULES = {
  'cheerio': require('cheerio'),
  'htmlparser2': require('htmlparser2'),
  'dayjs': require('dayjs'),
  '@libs/fetch': { fetchApi, fetchText, fetchProto: async () => { throw new Error('fetchProto non pris en charge'); } },
  '@libs/novelStatus': { NovelStatus },
  '@libs/filterInputs': { FilterTypes },
  '@libs/defaultCover': { defaultCover },
  '@libs/storage': { storage: stockage, localStorage: new Stockage(), sessionStorage: new Stockage() },
  '@/types/constants': { NovelStatus, defaultCover },
};

function chargerPlugin(nom) {
  // Le code arrive par l'entrée standard : le moteur n'a besoin d'aucun accès en lecture aux données de l'utilisateur.
  const code = fs.readFileSync(0, 'utf8');
  const fichier = nom;
  const module = { exports: {} };
  const ctx = vm.createContext({
    module, exports: module.exports,
    require: nom => { if (nom in MODULES) return MODULES[nom]; throw new Error('Module refusé dans le bac à sable : ' + nom); },
    console: { log() {}, warn() {}, error() {}, info() {}, debug() {} },
    URL, URLSearchParams, TextDecoder, TextEncoder, Headers, FormData, Date, Math, JSON, Promise,
    setTimeout, clearTimeout, atob, btoa, encodeURIComponent, decodeURIComponent, encodeURI, decodeURI, escape, unescape,
    Buffer: undefined, process: undefined, globalThis: undefined,
  }, { codeGeneration: { strings: false, wasm: false } });  // pas d'eval / new Function dans le plugin
  vm.runInContext(code, ctx, { filename: path.basename(fichier), timeout: 5000 });
  const p = module.exports.default || module.exports;
  if (!p || typeof p.searchNovels !== 'function') throw new Error('Ce fichier n’est pas un plugin LNReader v3');
  return p;
}

const limite = (promesse, ms, quoi) => Promise.race([promesse,
  new Promise((_, rej) => setTimeout(() => rej(new Error(`${quoi} : délai dépassé (${ms / 1000} s)`)), ms))]);

// Full novel: parseNovel + every parsePage (sequential, 1 s apart), duplicates removed (same path or same title).
async function fullNovel(p, path) {
  const novel = (await limite(p.parseNovel(path), 90000, 'Fiche')) || {};
  let chapters = [...(novel.chapters || [])];
  for (let n = chapters.length ? 2 : 1; n <= Math.min(novel.totalPages || 1, 60); n++) {
    await new Promise(r => setTimeout(r, 1000));
    const pg = await limite(p.parsePage(path, String(n)), 60000, 'Page de chapitres');
    chapters = chapters.concat((pg && pg.chapters) || []);
  }
  const seen = new Set();
  novel.chapters = chapters.filter(c => {
    const k1 = c.path, k2 = String(c.name || '').toLowerCase().replace(/\W/g, '');
    if (!k1 || seen.has(k1) || (k2 && seen.has(k2))) return false;
    seen.add(k1); if (k2) seen.add(k2); return true;
  });
  return novel;
}

async function principal() {
  const [fichier, commande, brut] = process.argv.slice(2);
  const a = brut ? JSON.parse(brut) : {};
  const p = chargerPlugin(fichier);
  const info = { id: p.id, name: p.name, site: p.site, version: p.version };
  let resultat;
  if (commande === 'info') resultat = info;
  else if (commande === 'popular') resultat = await limite(p.popularNovels(a.page || 1, { showLatestNovels: false, filters: p.filters ? Object.fromEntries(Object.entries(p.filters).map(([k, f]) => [k, { type: f.type, value: f.value }])) : undefined }), 60000, 'Populaires');
  else if (commande === 'search') resultat = await limite(p.searchNovels(a.q, a.page || 1), 60000, 'Recherche');
  else if (commande === 'novel') resultat = await fullNovel(p, a.path);
  else if (commande === 'chapter') resultat = await limite(p.parseChapter(a.path), 60000, 'Chapitre');
  else if (commande === 'image') {  // cover: same network checks; written to a file inside the sandbox's writable dir
    const r = await limite(fetchApi(a.url), 30000, 'Image');
    if (!r.ok) throw new Error('Image : HTTP ' + r.status);
    const buf = Buffer.from(await limite(r.arrayBuffer(), 30000, 'Image'));
    if (buf.length > 8e6) throw new Error('Image trop volumineuse');
    fs.writeFileSync(a.out, buf);
    resultat = buf.length;
  }
  else throw new Error('Commande inconnue : ' + commande);
  return { ok: true, plugin: info, result: resultat };
}

principal()
  .then(r => process.stdout.write(JSON.stringify(r) + '\n'))
  .catch(e => { const c = e && e.cause ? ` (${e.cause.code || e.cause.message || e.cause})` : '';
    process.stdout.write(JSON.stringify({ ok: false, error: String(e && e.message || e) + c }) + '\n'); })
  .finally(() => setTimeout(() => process.exit(0), 50));
