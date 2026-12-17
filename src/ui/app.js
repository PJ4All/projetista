// SPDX-License-Identifier: GPL-3.0-or-later
// Projetista user interface.
'use strict';

const $ = s => document.querySelector(s);
const $$ = s => [...document.querySelectorAll(s)];
const esc = s => String(s ?? '').replace(/[&<>"]/g, c => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;'}[c]));
// In the desktop app (Tauri) the page talks to Rust directly and uses native
// dialogs; in a browser it talks to the local server.
const TAURI = window.__TAURI__ || null;
const invoke = (cmd, args) => TAURI.core.invoke(cmd, args);
if (TAURI) document.documentElement.classList.add('is-app');
const store = {
  get(k, d) { try { const v = localStorage.getItem('projetista.' + k); return v === null ? d : JSON.parse(v); } catch (e) { return d; } },
  set(k, v) { try { localStorage.setItem('projetista.' + k, JSON.stringify(v)); } catch (e) { /* private mode */ } },
};

// ------------------------------------------------------------------ settings
// Preferences live in one localStorage entry, merged over the defaults. The settings
// drawer (gear in the top bar) edits them; every change applies at once.
const DEFAULTS = {
  lang: 'system', theme: 'system', density: 'comfortable', glass: true,
  basemap: 'satellite', labels: 'md', coords: true, coordfmt: 'dd',
  datum: '', online: true, texts: true, step: '1',
  recent: true,
};
const settings = Object.assign({}, DEFAULTS, store.get('settings', {}));
if (store.get('settings') === undefined) {
  // 0.3 kept the language and the base map in keys of their own.
  const lang = store.get('lang'), basemap = store.get('basemap');
  if (lang === 'en' || lang === 'pt') settings.lang = lang;
  if (basemap) settings.basemap = basemap;
  try { localStorage.removeItem('projetista.lang'); localStorage.removeItem('projetista.basemap'); } catch (e) { /* private mode */ }
  if (lang || basemap) store.set('settings', settings);
}
const sysLang = () => (navigator.language || 'en').toLowerCase().startsWith('pt') ? 'pt' : 'en';
const darkMq = window.matchMedia('(prefers-color-scheme: dark)');
// Theme, density, label size and the coordinate readout: pure CSS switches on <html>.
function applyLook() {
  const h = document.documentElement;
  h.dataset.theme = settings.theme === 'system' ? (darkMq.matches ? 'dark' : 'light') : settings.theme;
  h.dataset.labels = settings.labels;
  h.classList.toggle('compact', settings.density === 'compact');
  h.classList.toggle('no-coords', !settings.coords);
  h.classList.toggle('no-glass', !settings.glass);
}
applyLook();
darkMq.addEventListener('change', () => settings.theme === 'system' && applyLook());
function recent() { return settings.recent ? store.get('recent', []) : []; }

// ------------------------------------------------------------------ i18n
let LANG = settings.lang === 'system' ? sysLang() : settings.lang;
const has = k => !!(I18N[LANG] && k in I18N[LANG]);
function t(key, vars = {}) {
  const s = (I18N[LANG] && I18N[LANG][key]) ?? I18N.en[key] ?? key;
  return s.replace(/(^|[^{])\{(\w+)\}(?!\})/g, (m, pre, k) => k in vars ? pre + vars[k] : m);
}
const rerenders = [];
function applyI18n() {
  document.documentElement.lang = LANG === 'pt' ? 'pt-BR' : 'en';
  $$('[data-i18n]').forEach(el => { el.textContent = t(el.dataset.i18n); });
  $$('[data-i18n-ph]').forEach(el => { el.placeholder = t(el.dataset.i18nPh); });
  $$('[data-i18n-html]').forEach(el => { el.innerHTML = t(el.dataset.i18nHtml); });
  $$('[data-i18n-title]').forEach(el => { el.title = t(el.dataset.i18nTitle); });
  $$('.drop').forEach(d => { d._paint && d._paint(); d._recent && d._recent(); });
  rerenders.forEach(f => { try { f(); } catch (e) { console.warn(e); } });
}

// ------------------------------------------------------------------ basics
$$('nav button').forEach(b => b.onclick = () => show(b.dataset.t));
function show(screen) {
  $$('nav button').forEach(x => x.classList.toggle('active', x.dataset.t === screen));
  $$('.screen').forEach(s => s.classList.toggle('active', s.id === screen));
  $$('#' + screen + ' .map').forEach(el => viewers[el.id] && el.offsetParent && viewers[el.id].ensure());
  [60, 400].forEach(ms => setTimeout(() => Object.values(viewers).forEach(v => v.map && v.map.invalidateSize()), ms));
}
const current = () => $('.screen.active').id;

// A short message at the bottom; `action` adds a button, e.g. "Show in folder".
function toast(msg, err, action) {
  const el = $('#toast');
  el.innerHTML = icon(err ? 'triangle-alert' : 'circle-check') + `<span>${esc(msg)}</span>`;
  if (action) { const b = document.createElement('button'); b.textContent = action.label; b.onclick = action.run; el.appendChild(b); }
  el.className = 'toast show' + (err ? ' err' : '');
  clearTimeout(el._h); el._h = setTimeout(() => el.className = 'toast' + (err ? ' err' : ''), err ? 7000 : action ? 6500 : 4200);
}

async function api(route, body = {}) {
  if (TAURI) {
    try { return await invoke('api', {route, body}); } catch (j) {
      const e = new Error(j && j.code && has('err.' + j.code) ? t('err.' + j.code) : (j && j.error) || String(j));
      e.code = j && j.code;
      throw e;
    }
  }
  let r;
  try { r = await fetch('/api/' + route, {method: 'POST', body: JSON.stringify(body)}); } catch (e) { throw new Error(t('err.server')); }
  const j = await r.json();
  if (!r.ok) {
    const e = new Error(j.code && has('err.' + j.code) ? t('err.' + j.code) : j.error || 'error');
    e.code = j.code;
    throw e;
  }
  return j;
}

async function busy(btn, fn) {
  const html = btn.innerHTML; btn.disabled = true; btn.innerHTML = `<span class="spin"></span> ${esc(t('common.working'))}`;
  try { return await fn(); } catch (e) { toast(e.message, true); } finally { btn.disabled = false; btn.innerHTML = html; }
}

const STATUS_ICON = {ok: 'circle-check', warn: 'triangle-alert', ask: 'map-pin'};
function status(el, kind, html) {
  const lead = kind === 'busy' ? '<span class="spin"></span>' : icon(STATUS_ICON[kind] || 'info');
  el.innerHTML = html ? `<div class="status ${kind}">${lead}<div>${html}</div></div>` : '';
}

function fmtBytes(n) { return n > 1048576 ? (n / 1048576).toFixed(2) + ' MB' : (n / 1024).toFixed(1) + ' KB'; }

// ------------------------------------------------------------------ files
const files = {};
const zones = {};
function readFile(f) {
  return new Promise((ok, fail) => {
    const r = new FileReader();
    r.onload = () => ok({name: f.name, b64: r.result.split(',')[1]});
    r.onerror = fail; r.readAsDataURL(f);
  });
}
function dropzone(id, onLoad) {
  const el = document.getElementById(id), accept = el.dataset.accept;
  let chosen = null;
  el._paint = () => {
    el.innerHTML = chosen
      ? `<span class="dz">${icon('file')}</span><div><b>${esc(chosen.name)}</b>${fmtBytes(chosen.size)} · ${esc(t('drop.change'))}</div>`
      : `<span class="dz">${icon('upload')}</span><div><b>${esc(t('drop.here'))}</b>${esc(t('drop.or_click'))} (${accept.replaceAll(',', ', ')})</div>`;
  };
  el._paint();
  // Desktop app: the last files, one click away. (A browser does not tell where a file is.)
  const last = document.createElement('div'); last.className = 'lately'; el.after(last);
  el._recent = () => {
    const list = TAURI && !chosen && settings.recent ? store.get('files', []).filter(f => accept.split(',').includes('.' + f.name.split('.').pop().toLowerCase())).slice(0, 4) : [];
    last.innerHTML = list.length ? `<small>${esc(t('drop.recent'))}</small>` + list.map((f, i) => `<button type="button" data-i="${i}" title="${esc(f.path)}">${icon('file')}<span>${esc(f.name)}</span></button>`).join('') : '';
    last.querySelectorAll('button').forEach(b => b.onclick = async () => {
      const path = list[b.dataset.i].path, f = await invoke('stat_file', {path});
      if (f) return use(f);
      store.set('files', store.get('files', []).filter(x => x.path !== path)); el._recent();
      toast(t('drop.gone'), true);
    });
  };
  el._recent();
  const inp = document.createElement('input'); inp.type = 'file'; inp.accept = accept; inp.hidden = true; document.body.appendChild(inp);
  // `f` is a browser File, or {name, path, size} from the desktop app (read by Rust).
  const use = async f => {
    if (!f) return;
    chosen = f;
    files[id] = f.path ? {name: f.name, path: f.path} : await readFile(f);
    if (f.path && settings.recent) store.set('files', [{name: f.name, path: f.path}, ...store.get('files', []).filter(x => x.path !== f.path)].slice(0, 12));
    el.classList.add('full'); el._paint(); el._recent();
    if (onLoad) try { await onLoad(files[id]); } catch (e) { toast(e.message, true); }
  };
  el.onclick = async () => {
    if (!TAURI) return inp.click();
    try { use(await invoke('open_file', {accept})); } catch (e) { toast(String(e.error || e), true); }
  };
  inp.onchange = () => { use(inp.files[0]); inp.value = ''; };
  el.ondragover = e => { e.preventDefault(); e.stopPropagation(); el.classList.add('over'); };
  el.ondragleave = () => el.classList.remove('over');
  el.ondrop = e => { e.preventDefault(); e.stopPropagation(); el.classList.remove('over'); $('#overlay').classList.remove('show'); use(e.dataTransfer.files[0]); };
  zones[id] = {use};
}
const baseName = p => p.split(/[\\/]/).pop();
async function save(a) {
  if (TAURI) {
    try {
      const path = await invoke('save_file', {name: a.name, b64: a.b64});
      if (path) toast(t('save.saved', {name: baseName(path)}), false, {label: t('save.show'), run: () => invoke('reveal', {path})});
    } catch (e) { toast(String(e.error || e), true); }
    return;
  }
  const bin = atob(a.b64), u = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) u[i] = bin.charCodeAt(i);
  const url = URL.createObjectURL(new Blob([u]));
  const l = document.createElement('a'); l.href = url; l.download = a.name; document.body.appendChild(l); l.click(); l.remove();
  setTimeout(() => URL.revokeObjectURL(url), 3000);
}
function offerDownload(sel, file, auto = true) {
  const el = $(sel);
  el.innerHTML = `<span class="fname">${icon('file')}<div><b>${esc(file.name)}</b><span class="muted">${fmtBytes(file.size || 0)}</span></div></span>`;
  const b = document.createElement('button'); b.className = 'btn sm'; b.innerHTML = icon('download') + esc(t(TAURI ? 'common.save' : 'common.download'));
  b.onclick = () => save(file); el.appendChild(b); el.classList.add('show');
  if (auto) save(file);
}

// Drop a file anywhere: route it to the right tool.
let dragDepth = 0;
window.addEventListener('dragenter', e => { if ([...(e.dataTransfer?.types || [])].includes('Files')) { dragDepth++; $('#overlay').classList.add('show'); } });
window.addEventListener('dragleave', () => { if (--dragDepth <= 0) { dragDepth = 0; $('#overlay').classList.remove('show'); } });
window.addEventListener('dragover', e => e.preventDefault());
window.addEventListener('drop', e => {
  e.preventDefault(); dragDepth = 0; $('#overlay').classList.remove('show');
  routeFile(e.dataTransfer.files[0]);
});
function routeFile(f) {
  if (!f) return;
  const ext = f.name.split('.').pop().toLowerCase();
  const kmz = current() === 'map' ? ['map', 'map-drop'] : ['edit', 'edit-drop'];
  const table = current() === 'ppt' ? ['ppt', 'ppt-data'] : ['tools', 'pt-drop'];
  const r = {dwg: ['cad', 'cad-drop'], dxf: ['cad', 'cad-drop'], kmz, kml: kmz, pptx: ['ppt', 'ppt-template'], csv: table, json: table, txt: table}[ext];
  if (!r) return toast(t('drop.unknown', {ext}), true);
  show(r[0]); zones[r[1]].use(f);
}
// Desktop app: the window receives the dropped files' paths.
if (TAURI) {
  const {listen} = TAURI.event;
  listen('tauri://drag-enter', () => $('#overlay').classList.add('show'));
  listen('tauri://drag-leave', () => $('#overlay').classList.remove('show'));
  listen('tauri://drag-drop', async e => {
    $('#overlay').classList.remove('show');
    const path = (e.payload.paths || [])[0];
    if (path) routeFile(await invoke('stat_file', {path}));
  });
  // Web links open in the default browser; no web-page context menu.
  document.addEventListener('click', e => {
    const a = e.target.closest('a[href^="https://"]');
    if (a) { e.preventDefault(); invoke('open_url', {url: a.href}).catch(() => {}); }
  });
  document.addEventListener('contextmenu', e => { if (!e.target.closest('input, textarea')) e.preventDefault(); });
}

// ------------------------------------------------------------------ map viewer
const ESRI = 'https://server.arcgisonline.com/ArcGIS/rest/services/';
// The same service under its other name. Browsers open only six connections per name, so the
// roads and names, asked for here, do not wait in line behind the photos.
const ESRI_NAMES = 'https://services.arcgisonline.com/ArcGIS/rest/services/';
const ESRI_ATTR = 'Imagery © Esri, Maxar, Earthstar Geographics';
const NO_IMAGE = 'data:image/gif;base64,R0lGODlhAQABAAAAACwAAAAAAQABAAA=';
// Map tiles that never leave a hole. Close to the ground, the photo of a farther zoom (always
// there, and shared by many tiles) is shown enlarged at once, and the sharpest one that exists
// replaces it when it arrives. Where there is none, common in the countryside, the enlarged one
// stays, instead of Esri's grey "Map data not yet available" picture.
const Tiles = typeof L === 'undefined' ? null : L.GridLayer.extend({
  // While a zoom animation runs only its end matters: no requests for the steps between.
  // `solid` is false for the layers of roads and names, drawn over the photo: no enlarging there.
  // `stretch` is how many zooms a tile may be enlarged: a blurred photo is still useful while the
  // sharp one loads, but writing turns into giant letters across the screen.
  options: {maxZoom: 21, maxNativeZoom: 19, sureZoom: 16, solid: true, stretch: Infinity, updateWhenZooming: false, keepBuffer: 2},
  initialize(url, o) { this._url = url; this._missing = new Set(); L.setOptions(this, o); },
  createTile(c, done) {
    const tile = document.createElement('div'), far = this.options.solid ? Math.max(0, c.z - this.options.sureZoom) : 0;
    tile.className = 'tile'; tile._imgs = new Set();
    let best = Infinity, ready = false;
    // Loads the tile `up` zooms farther and shows the part of it that this one covers.
    const load = (up, failed) => {
      const z = c.z - up, x = c.x >> up, y = c.y >> up, n = 2 ** up, img = new Image();
      tile._imgs.add(img); img.alt = '';
      img.style.cssText = `width:${n * 100}%;height:${n * 100}%;left:${(x * n - c.x) * 100}%;top:${(y * n - c.y) * 100}%`;
      img.onload = () => {
        tile._imgs.delete(img);
        if (up < best) { best = up; tile.replaceChildren(img); }
        if (!ready) { ready = true; done(null, tile); }
      };
      img.onerror = () => { tile._imgs.delete(img); failed(); };
      // With blankTile=false a missing image is an error, not a picture.
      img.src = L.Util.template(this._url, {z, x, y}) + (up < far ? '?blankTile=false' : '');
    };
    const sharper = up => {
      const key = `${c.z - up}/${c.x >> up}/${c.y >> up}`;
      if (up >= far || up >= best) return;
      if (this._missing.has(key)) return sharper(up + 1);
      load(up, () => { if (ready) this._missing.add(key); sharper(up + 1); });
    };
    const first = () => { if (!tile._gone) load(far, () => { if (!ready) { ready = true; done(new Error('tile'), tile); } }); };
    // The names and the sharper photos wait until the zoom has settled: the mouse wheel goes through
    // several zooms, and those of the ones in between would only hold back the last.
    const settled = fn => { if (this._map._animatingZoom) setTimeout(fn, 400); else queueMicrotask(fn); };
    if (this.options.solid) first(); else settled(first);
    // After the farther photos of all the tiles, which are few and cover the whole screen.
    settled(() => { if (!tile._gone) sharper(0); });
    tile._resume = () => { tile._gone = false; sharper(0); };
    return tile;
  },
  // Leaflet calls this when the zoom changes: stop everything still loading for the old one, also
  // the sharper photo of a tile that already shows something.
  _abortLoading() {
    for (const k in this._tiles) {
      const x = this._tiles[k];
      if (x.coords.z === this._tileZoom) { if (x.el._gone) x.el._resume(); continue; } // back to this zoom
      if (x.loaded) this._stop(x.el); else this._removeTile(k);
    }
  },
  _stop(tile) {
    tile._gone = true;
    tile._imgs.forEach(img => { img.onload = img.onerror = null; img.src = NO_IMAGE; });
    tile._imgs.clear();
  },
  _removeTile(k) {
    if (this._tiles[k]) this._stop(this._tiles[k].el);
    L.GridLayer.prototype._removeTile.call(this, k);
  },
  // Leaflet keeps the tiles of the old zoom, enlarged, until all the new ones arrive.
  _setZoomTransform(level, center, zoom) {
    L.GridLayer.prototype._setZoomTransform.call(this, level, center, zoom);
    level.el.style.display = zoom - level.zoom > this.options.stretch ? 'none' : '';
  },
  // Over a photo the old names would show through the new ones, so they are not kept.
  _retainParent(...a) { return this.options.solid && L.GridLayer.prototype._retainParent.apply(this, a); },
  _retainChildren(...a) { if (this.options.solid) L.GridLayer.prototype._retainChildren.apply(this, a); },
});
const tiles = (url, o = {}) => new Tiles((o.solid === false ? ESRI_NAMES : ESRI) + url + '/MapServer/tile/{z}/{y}/{x}', o);
const names = (url, o = {}) => tiles(url, {solid: false, stretch: 1, ...o});
// All from Esri's public tile services (no key needed): satellite with roads and place names, like
// Google Earth; a street map like Google Maps;
// a light map for checking colours; terrain.
const BASEMAPS = {
  satellite: {light: false, make: () => [tiles('World_Imagery', {attribution: ESRI_ATTR}),
    names('Reference/World_Transportation'),
    names('Reference/World_Boundaries_and_Places', {maxZoom: 17})]}, // nothing in it any closer
  map: {light: true, make: () => [tiles('World_Street_Map', {sureZoom: 19, stretch: 2, attribution: 'Tiles © Esri, HERE, Garmin, OpenStreetMap contributors'})]},
  // The light map ends at zoom 16; closer, the street map without its colours takes its place.
  light: {light: true, make: () => [tiles('Canvas/World_Light_Gray_Base', {maxZoom: 16, attribution: 'Tiles © Esri, HERE, Garmin, OpenStreetMap contributors'}),
    names('Canvas/World_Light_Gray_Reference', {maxZoom: 16}),
    tiles('World_Street_Map', {minZoom: 17, sureZoom: 19, stretch: 2, className: 'grey-tiles'})]},
  terrain: {light: true, make: () => [tiles('World_Topo_Map', {sureZoom: 19, stretch: 2, attribution: 'Tiles © Esri'})]},
};

// Geographic (SIRGAS 2000 / WGS84) -> UTM, for the cursor readout.
function toUtm(lat, lon) {
  const a = 6378137, f = 1 / 298.257222101, k0 = 0.9996, e2 = f * (2 - f), ep = e2 / (1 - e2);
  const zone = Math.min(60, Math.floor((lon + 180) / 6) + 1), lon0 = (zone - 1) * 6 - 177;
  const p = lat * Math.PI / 180, l = (lon - lon0) * Math.PI / 180, s = Math.sin(p), c = Math.cos(p);
  const N = a / Math.sqrt(1 - e2 * s * s), T = Math.tan(p) ** 2, C = ep * c * c, A = c * l;
  const M = a * ((1 - e2 / 4 - 3 * e2 ** 2 / 64 - 5 * e2 ** 3 / 256) * p - (3 * e2 / 8 + 3 * e2 ** 2 / 32 + 45 * e2 ** 3 / 1024) * Math.sin(2 * p)
    + (15 * e2 ** 2 / 256 + 45 * e2 ** 3 / 1024) * Math.sin(4 * p) - (35 * e2 ** 3 / 3072) * Math.sin(6 * p));
  const e = 500000 + k0 * N * (A + (1 - T + C) * A ** 3 / 6 + (5 - 18 * T + T * T + 72 * C - 58 * ep) * A ** 5 / 120);
  const n = k0 * (M + N * Math.tan(p) * (A * A / 2 + (5 - T + 9 * C + 4 * C * C) * A ** 4 / 24 + (61 - 58 * T + T * T + 600 * C - 330 * ep) * A ** 6 / 720));
  return {zone, south: lat < 0, e, n: lat < 0 ? n + 10000000 : n};
}
// 7394554.3 -> "7 394 554.3", the way coordinates are written on drawings.
const spaced = (v, d = 0) => v.toFixed(d).replace(/\B(?=(\d{3})+(?!\d))/g, ' ');
function dms(v, pos, neg) {
  const a = Math.abs(v), d = Math.floor(a), m = Math.floor((a - d) * 60), s = ((a - d) * 60 - m) * 60;
  return `${d}°${String(m).padStart(2, '0')}′${s.toFixed(2).padStart(5, '0')}″${v < 0 ? neg : pos}`;
}
const kindOf = g => { const k = g.kinds || {}; return Object.keys(k).sort((a, b) => k[b] - k[a])[0] || 'point'; };
const plain = s => String(s ?? '').normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase();
const latLonText = ll => settings.coordfmt === 'dms' ? `${dms(ll.lat, 'N', 'S')}  ${dms(ll.lng, 'E', 'W')}` : `${ll.lat.toFixed(6)}, ${ll.lng.toFixed(6)}`;
const utmText = ll => { const u = toUtm(ll.lat, ll.lng); return `${u.e.toFixed(2)} ${u.n.toFixed(2)} ${u.zone}${u.south ? 'S' : 'N'}`; };
async function copyText(s) {
  try { await navigator.clipboard.writeText(s); } catch (e) {
    const a = document.createElement('textarea'); a.value = s; a.style.cssText = 'position:fixed;opacity:0';
    document.body.appendChild(a); a.select(); document.execCommand('copy'); a.remove();
  }
  toast(t('viewer.copied', {text: s}));
}

// Points -> metres on a plane touching the ellipsoid at the first one (right to the centimetre
// over the distances people measure on a map).
function toPlane(pts) {
  const f = 1 / 298.257222101, e2 = f * (2 - f), p = pts[0].lat * Math.PI / 180, w = 1 - e2 * Math.sin(p) ** 2;
  const N = 6378137 / Math.sqrt(w), M = N * (1 - e2) / w, r = Math.PI / 180;
  return pts.map(q => [(q.lng - pts[0].lng) * r * N * Math.cos((q.lat + pts[0].lat) / 2 * r), (q.lat - pts[0].lat) * r * M]);
}
const metric = (v, unit, big, per) => (v >= per ? (v / per).toLocaleString(LANG === 'pt' ? 'pt-BR' : 'en', {maximumFractionDigits: 3}) + ' ' + big
  : v.toLocaleString(LANG === 'pt' ? 'pt-BR' : 'en', {maximumFractionDigits: v < 100 ? 2 : 1}) + ' ' + unit);

const viewers = {};
class Viewer {
  constructor(id) {
    this.id = id; this.el = document.getElementById(id); this.hidden = new Set(); this.override = null; this.labels = null; this.icons = null;
    this.blocked = () => false; // true while a click on the map means something else
    viewers[id] = this;
  }
  ensure() {
    if (this.map) return true;
    if (typeof L === 'undefined') { this.el.innerHTML = `<div class="map-empty">${esc(t('viewer.no_leaflet'))}</div>`; return false; }
    const m = L.map(this.el, {zoomControl: false, attributionControl: true, fadeAnimation: false});
    this.map = m;
    // The drawing has a pane and a canvas of its own, so it can be moved as one picture.
    m.createPane('drawing').style.zIndex = 400;
    this.pane = m.getPane('drawing'); this.pane.style.transformOrigin = '0 0';
    this.canvas = L.canvas({pane: 'drawing', padding: .2});
    m.createPane('tools').style.zIndex = 450;
    m.attributionControl.setPrefix('<a href="https://leafletjs.com">Leaflet</a>');
    L.control.zoom({position: 'topleft', zoomInText: icon('plus'), zoomOutText: icon('minus'), zoomInTitle: '+', zoomOutTitle: '−'}).addTo(m);
    // zoom to data, search, measure
    const Bar = L.Control.extend({onAdd: () => {
      const d = L.DomUtil.create('div', 'leaflet-bar map-tools');
      const add = (name, run) => {
        const a = L.DomUtil.create('a', '', d); a.href = '#'; a.innerHTML = icon(name); a.setAttribute('role', 'button');
        L.DomEvent.on(a, 'click', e => { L.DomEvent.stop(e); run(); });
        return a;
      };
      L.DomEvent.disableClickPropagation(d);
      this.fitBtn = add('scan', () => this.fit());
      this.findBtn = add('search', () => this.openSearch(!this.searchEl.classList.contains('show')));
      this.rulerBtn = add('ruler', () => this.measure(!this.measuring));
      return d;
    }});
    new Bar({position: 'topleft'}).addTo(m);
    this.makeSearch();
    // scale (bottom left)
    const Switch = L.Control.extend({onAdd: () => {
      this.switchEl = L.DomUtil.create('div', 'basemaps');
      L.DomEvent.disableClickPropagation(this.switchEl);
      return this.switchEl;
    }});
    L.control.scale({imperial: false, position: 'bottomleft'}).addTo(m);
    // cursor coordinates (bottom right, above the attribution)
    const Coords = L.Control.extend({onAdd: () => { this.coordsEl = L.DomUtil.create('div', 'coords'); return this.coordsEl; }});
    new Coords({position: 'bottomright'}).addTo(m);
    // basemap switcher in the corner, above the coordinates
    new Switch({position: 'bottomright'}).addTo(m);
    // The pointer is followed on the page itself: over a canvas, Leaflet reports only one move
    // every 32 ms and drops the others, even the last one.
    let at = null, queued = 0;
    this.onMove(e => {
      at = e.latlng;
      if (!queued) queued = requestAnimationFrame(() => { queued = 0; if (at) this.showCoords(at); });
    });
    // Not Leaflet's "mouseout", which also fires when the pointer leaves an object of the drawing.
    this.el.addEventListener('mouseleave', () => { at = null; this.coordsEl.innerHTML = ''; });
    m.on('contextmenu', e => this.menu(e.latlng));
    // layers panel (top right)
    const Layers = L.Control.extend({onAdd: () => {
      this.legendEl = L.DomUtil.create('div', 'legend-box' + (store.get('layers_collapsed', false) ? ' collapsed' : ''));
      this.legendEl.style.display = 'none';
      L.DomEvent.disableClickPropagation(this.legendEl); L.DomEvent.disableScrollPropagation(this.legendEl);
      return this.legendEl;
    }});
    new Layers({position: 'topright'}).addTo(m);
    this.hint = document.createElement('div'); this.hint.className = 'map-hint'; this.el.appendChild(this.hint);
    this.setBase(settings.basemap);
    const r = recent()[0];
    m.setView(r || [-15, -52], r ? 13 : 4);
    return true;
  }
  // Calls `fn({latlng})` for every move of the pointer; returns a function that stops it.
  onMove(fn) {
    const on = e => { if (!e.target.closest('.leaflet-control, .map-search')) fn({latlng: this.map.mouseEventToLatLng(e)}); };
    this.el.addEventListener('mousemove', on);
    return () => this.el.removeEventListener('mousemove', on);
  }
  setBase(name) {
    if (!BASEMAPS[name]) name = 'satellite';
    if (name === this.baseName) return;
    if (this.base) this.base.forEach(l => this.map.removeLayer(l));
    this.baseName = name;
    this.base = BASEMAPS[name].make();
    this.base.forEach(l => {
      l.on('tileerror', () => { if (!Viewer.warned) { Viewer.warned = true; toast(t('viewer.no_tiles')); } });
      l.addTo(this.map);
    });
    this.el.classList.toggle('light-base', BASEMAPS[name].light);
    this.paintSwitch();
  }
  paintSwitch() {
    if (!this.switchEl) return;
    this.switchEl.innerHTML = Object.keys(BASEMAPS).map(b => `<button data-b="${b}" class="${b === this.baseName ? 'on' : ''}">${esc(t('viewer.' + b))}</button>`).join('');
    this.switchEl.querySelectorAll('button').forEach(b => b.onclick = () => {
      setSetting('basemap', b.dataset.b);
    });
    this.fitBtn.title = t('viewer.fit') + ' (F)';
    this.findBtn.title = t('viewer.search') + ' (Ctrl+F)';
    this.rulerBtn.title = t('viewer.measure') + ' (M)';
    this.searchEl.querySelector('input').placeholder = t('viewer.search_ph');
  }
  showCoords(ll) {
    if (!settings.coords) return;
    const u = toUtm(ll.lat, ll.lng);
    const geo = settings.coordfmt === 'dms' ? `${dms(ll.lat, 'N', 'S')}  ${dms(ll.lng, 'E', 'W')}` : `${ll.lat.toFixed(6)}°  ${ll.lng.toFixed(6)}°`;
    this.coordsEl.innerHTML = `<span>${geo}</span><span>E ${spaced(u.e, 1)}  N ${spaced(u.n, 1)}</span><span class="z">${u.zone}${u.south ? 'S' : 'N'}</span>`;
  }
  setHint(text) { if (!this.ensure()) return; this.hint.textContent = text || ''; this.hint.classList.toggle('show', !!text); }

  // ---------- the drawing
  style(p) {
    const o = (this.override && this.override(p._group)) || {};
    return {color: o.color || p._color, weight: Math.max(2, o.width ?? p._width ?? 2), opacity: 1, lineCap: 'round', lineJoin: 'round',
      fillColor: o.color || p._fill || p._color, fillOpacity: o.fill_opacity ?? p._fill_opacity ?? .35};
  }
  featureStyle(f) {
    // L.geoJSON applies `style` to point markers too, so points get their own style here.
    return /Point/.test(f.geometry.type)
      ? {radius: this.many ? 3.5 : 5, color: '#000', opacity: .8, weight: 1, fillColor: this.style(f.properties).color, fillOpacity: 1}
      : this.style(f.properties);
  }
  show(geojson, groups, opts = {}) {
    if (!this.ensure()) return;
    this.el.querySelector('.map-empty')?.remove();
    if (opts.fit !== false) this.hidden.clear();
    this.data = geojson; this.groups = groups || this.groups || [];
    this.render();
    this.legend();
    if (opts.fit !== false) this.fit();
  }
  isHidden(name) { return this.hidden.has(name) || !!((this.override && this.override(name)) || {}).hidden; }
  // Builds the layers once, one Leaflet group per folder: showing, hiding or restyling a folder
  // afterwards does not touch the others.
  render() {
    if (this.layers) this.layers.forEach(l => this.map.removeLayer(l));
    this.layers = new Map(); this.index = null;
    this.pane.style.transform = '';
    if (!this.data) return;
    this.many = this.data.features.length > 1500;
    const by = new Map();
    this.data.features.forEach(f => { const g = f.properties._group; by.has(g) ? by.get(g).push(f) : by.set(g, [f]); });
    by.forEach((features, name) => {
      const layer = L.geoJSON({type: 'FeatureCollection', features}, {
        renderer: this.canvas,
        style: f => this.featureStyle(f),
        pointToLayer: (f, ll) => L.circleMarker(ll, {renderer: this.canvas}),
        onEachFeature: (f, l) => { l.eachLayer && l.eachLayer(x => { x.feature = f; }); this.label(f, l); },
      });
      layer.on('click', e => { if (!this.measuring && !this.blocked()) this.openFeature(e.layer.feature, e.latlng); });
      this.layers.set(name, layer);
      if (!this.isHidden(name)) layer.addTo(this.map);
    });
  }
  label(f, l) {
    const lab = this.labels && !this.many && this.labels(f.properties);
    if (l.getTooltip && l.getTooltip()) l.unbindTooltip();
    if (lab) l.bindTooltip(esc(lab), {permanent: true, direction: 'right', className: 'lbl', offset: [5, 0]});
  }
  // Applies a changed colour, width, label or visibility to one folder.
  refresh(name) {
    const layer = this.layers && this.layers.get(name);
    if (!layer) return;
    layer.setStyle(f => this.featureStyle(f));
    layer.eachLayer(l => l.feature && this.label(l.feature, l));
    this.visibility([name]);
  }
  visibility(names) {
    let added = false;
    names.forEach(n => {
      const l = this.layers.get(n); if (!l) return;
      const on = this.map.hasLayer(l), want = !this.isHidden(n);
      if (on && !want) this.map.removeLayer(l);
      if (!on && want) { l.addTo(this.map); added = true; }
    });
    // A folder shown again would cover the ones after it: put those back on top.
    if (added) { let after = false; this.layers.forEach((l, n) => { if (after && this.map.hasLayer(l)) l.bringToFront(); after = after || names.includes(n); }); }
  }
  openFeature(f, ll) {
    if (!f) return;
    const p = f.properties, rows = Object.entries(p).filter(([k]) => !k.startsWith('_'));
    L.popup({maxWidth: 360, autoPanPadding: [30, 60]}).setLatLng(ll).setContent(`<div class="attr-h"><b>${esc(p._name || '—')}</b><span>${esc(p._group)}</span></div>` +
      (rows.length ? `<div class="attr"><table>${rows.map(([k, v]) => `<tr><td>${esc(k)}</td><td>${esc(v)}</td></tr>`).join('')}</table></div>` : '')).openOn(this.map);
  }
  // The area of the drawing, without objects lost far away from it.
  mainBounds() {
    const boxes = [];
    this.layers.forEach((g, n) => this.isHidden(n) || this.noFit?.has(n) || g.eachLayer(l => {
      const b = l.getBounds ? l.getBounds() : L.latLngBounds([l.getLatLng()]);
      if (b.isValid()) boxes.push(b);
    }));
    const all = list => list.reduce((a, b) => a.extend(b), L.latLngBounds([]));
    if (boxes.length < 20) return all(boxes);
    const c = boxes.map(b => b.getCenter()), n = c.length, sorted = k => c.map(p => p[k]).sort((a, b) => a - b);
    const lat = sorted('lat'), lng = sorted('lng'), q = Math.floor(n / 10);
    const reach = 2 * Math.max(lat[n - 1 - q] - lat[q], lng[n - 1 - q] - lng[q]);
    const near = boxes.filter((b, i) => Math.max(Math.abs(c[i].lat - lat[n >> 1]), Math.abs(c[i].lng - lng[n >> 1])) <= reach);
    return all((n - near.length) * 20 > n ? boxes : near);
  }
  fit() { if (this.layers) this.fitTo(this.mainBounds()); }
  fitTo(bounds) {
    if (!bounds.isValid()) return;
    setTimeout(() => {
      this.map.invalidateSize();
      // Keep the data clear of the floating panel.
      const screen = this.el.parentElement, panel = screen.querySelector('.panel');
      const covered = panel && !screen.classList.contains('collapsed') && getComputedStyle(panel).position === 'absolute'
        ? panel.getBoundingClientRect().right - this.el.getBoundingClientRect().left : 0;
      this.map.fitBounds(bounds, {paddingTopLeft: [covered + 50, 60], paddingBottomRight: [50, 60], maxZoom: 19});
    }, 60);
  }

  // ---------- layers panel
  legend() {
    this.paintSwitch();
    const g = (this.groups || []).filter(x => !((this.override && this.override(x.name)) || {}).hidden);
    if (!g.length) { this.legendEl.style.display = 'none'; return; }
    this.legendEl.style.display = '';
    const filter = this.legendEl.querySelector('.lb-find')?.value || '', scroll = this.legendEl.querySelector('.lb-body')?.scrollTop || 0;
    const rows = g.map(x => {
      const o = (this.override && this.override(x.name)) || {}, name = o.rename || x.name;
      return `<label title="${esc(name)}"><input type="checkbox" data-g="${esc(x.name)}" ${this.hidden.has(x.name) ? '' : 'checked'}>` +
        `<span class="sw ${kindOf(x)}" style="--c:${o.color || x.color}"></span>` +
        ((this.icons && this.icons[x.name]) ? `<span class="li">${icon(this.icons[x.name])}</span>` : '') +
        `<span class="nm">${esc(name)}</span>` +
        `<button type="button" class="only" data-only="${esc(x.name)}">${esc(t('viewer.only'))}</button><span class="ct">${x.count}</span></label>`;
    }).join('');
    this.legendEl.innerHTML = `<div class="lb-head">${icon('layers')}${esc(t('viewer.layers'))} <span>${g.length}</span></div><div class="lb-in">` +
      (g.length > 1 ? `<div class="lb-tools">${g.length > 8 ? `<input type="text" class="lb-find" placeholder="${esc(t('viewer.filter'))}" value="${esc(filter)}">` : ''}` +
        `<button type="button" class="lb-all">${esc(t('viewer.all'))}</button><button type="button" class="lb-none">${esc(t('viewer.none'))}</button></div>` : '') +
      `<div class="lb-body">${rows}</div></div>`;
    const el = this.legendEl, boxes = [...el.querySelectorAll('.lb-body input')], names = boxes.map(b => b.dataset.g);
    el.querySelector('.lb-head').onclick = () => {
      const c = el.classList.toggle('collapsed'); store.set('layers_collapsed', c);
    };
    const apply = () => { boxes.forEach(b => { b.checked = !this.hidden.has(b.dataset.g); }); this.visibility(names); };
    boxes.forEach(c => c.onchange = () => { c.checked ? this.hidden.delete(c.dataset.g) : this.hidden.add(c.dataset.g); apply(); });
    el.querySelectorAll('.only').forEach(b => b.onclick = e => {
      e.preventDefault();
      names.forEach(n => n === b.dataset.only ? this.hidden.delete(n) : this.hidden.add(n)); apply();
    });
    // "All" and "None" act on the layers listed, so they follow the filter.
    const listed = () => boxes.filter(b => b.closest('label').style.display !== 'none').map(b => b.dataset.g);
    const all = el.querySelector('.lb-all'), find = el.querySelector('.lb-find');
    if (all) {
      all.onclick = () => { listed().forEach(n => this.hidden.delete(n)); apply(); };
      el.querySelector('.lb-none').onclick = () => { listed().forEach(n => this.hidden.add(n)); apply(); };
    }
    if (find) {
      find.oninput = () => boxes.forEach(b => { const l = b.closest('label'); l.style.display = plain(l.title).includes(plain(find.value.trim())) ? '' : 'none'; });
      find.oninput();
    }
    el.querySelector('.lb-body').scrollTop = scroll;
  }

  // ---------- search: objects of the drawing, coordinates and addresses
  makeSearch() {
    const el = this.searchEl = document.createElement('div'); el.className = 'map-search';
    el.innerHTML = `${icon('search')}<input type="text"><div class="ac-list"></div>`;
    L.DomEvent.disableClickPropagation(el); L.DomEvent.disableScrollPropagation(el);
    this.el.appendChild(el);
    const input = el.querySelector('input'), list = el.querySelector('.ac-list');
    let timer, seq = 0, items = [], cur = 0;
    const go = () => { items[cur].go(); list.classList.remove('show'); };
    const paint = () => {
      list.innerHTML = items.map((x, i) => `<div class="${i === cur ? 'cur' : ''}" data-i="${i}">${icon(x.icon)}<span>${esc(x.title)}<small>${esc(x.sub || '')}</small></span></div>`).join('');
      list.classList.toggle('show', items.length > 0);
      list.querySelectorAll('[data-i]').forEach(d => { d.onmousedown = e => { e.preventDefault(); cur = +d.dataset.i; go(); }; });
    };
    input.oninput = () => {
      clearTimeout(timer);
      const q = input.value.trim(), my = ++seq;
      items = q ? this.findObjects(q) : []; cur = 0; paint();
      const numbers = looksLikeCoord(q);
      if (!numbers && q.length < 4) return;
      timer = setTimeout(async () => {
        let more = [];
        try {
          if (numbers) {
            const [lat, lon] = await parseCoord(q);
            more = [{icon: 'crosshair', title: `${lat}, ${lon}`, sub: t('viewer.coordinate'), go: () => this.goTo(lat, lon)}];
          } else {
            more = (await api('geocode/suggest', {q})).places.map(p => ({icon: 'map-pin', title: p.label, sub: t('viewer.address'), go: () => this.goTo(p.lat, p.lon)}));
          }
        } catch (e) { /* offline, or not a coordinate */ }
        if (my === seq && more.length) { items = numbers ? more.concat(items) : items.concat(more); paint(); }
      }, numbers ? 150 : 500);
    };
    input.onfocus = input.onclick = () => list.classList.toggle('show', items.length > 0);
    input.onkeydown = e => {
      if (e.key === 'Escape') { e.stopPropagation(); this.openSearch(false); }
      if (e.key === 'Enter' && items[cur]) go();
      const d = {ArrowDown: 1, ArrowUp: -1}[e.key];
      if (d && items.length) { e.preventDefault(); cur = (cur + d + items.length) % items.length; paint(); list.querySelector('.cur').scrollIntoView({block: 'nearest'}); }
    };
  }
  openSearch(on) {
    this.searchEl.classList.toggle('show', on); this.findBtn.classList.toggle('on', on);
    const input = this.searchEl.querySelector('input');
    if (on) { input.focus(); input.select(); } else { input.blur(); if (this.pin) { this.map.removeLayer(this.pin); this.pin = null; } }
  }
  findObjects(q) {
    if (!this.layers) return [];
    if (!this.index) {
      this.index = [];
      this.layers.forEach(g => g.eachLayer(l => {
        const p = l.feature.properties, values = Object.entries(p).filter(([k]) => !k.startsWith('_')).map(([, v]) => plain(v));
        this.index.push({l, name: plain(p._name), values});
      }));
    }
    const s = plain(q), found = [[], [], [], []];
    for (const x of this.index) {
      const rank = x.name === s ? 0 : x.name.startsWith(s) ? 1 : x.name.includes(s) ? 2 : x.values.some(v => v.includes(s)) ? 3 : -1;
      if (rank >= 0 && found[rank].length < 8) found[rank].push(x.l);
    }
    return found.flat().slice(0, 8).map(l => {
      const p = l.feature.properties, hit = Object.entries(p).find(([k, v]) => !k.startsWith('_') && plain(v).includes(s));
      return {icon: {Point: 'map-pin', LineString: 'route'}[l.feature.geometry.type] || 'layers', title: p._name || '—',
        sub: p._group + (hit && !plain(p._name).includes(s) ? ` · ${hit[0]}: ${hit[1]}` : ''), go: () => {
          if (this.hidden.delete(p._group)) { this.visibility([p._group]); this.legend(); }
          const b = l.getBounds ? l.getBounds() : L.latLngBounds([l.getLatLng()]), c = b.getCenter();
          this.map.setView(c, Math.min(19, Math.max(17, Math.min(19, this.map.getBoundsZoom(b)))), {animate: false});
          this.mark(c); this.openFeature(l.feature, c);
        }};
    });
  }
  mark(ll) {
    if (this.pin) this.map.removeLayer(this.pin);
    this.pin = L.circleMarker(ll, {pane: 'tools', radius: 14, color: '#ff6a2b', weight: 4, fill: false, interactive: false}).addTo(this.map);
  }
  goTo(lat, lon) { const ll = L.latLng(lat, lon); this.map.setView(ll, Math.max(18, this.map.getZoom()), {animate: false}); this.mark(ll); }

  // ---------- right click: the coordinates of the spot, ready to paste
  menu(ll) {
    if (this.measuring) return;
    const el = document.createElement('div'); el.className = 'spot';
    const row = (key, text) => {
      const b = document.createElement('button'); b.type = 'button'; b.innerHTML = `<span>${esc(t(key))}</span><b>${esc(text)}</b>`;
      b.title = t('viewer.copy'); b.onclick = () => { copyText(text); this.map.closePopup(); }; el.appendChild(b);
    };
    row('viewer.latlon', latLonText(ll)); row('viewer.utm', utmText(ll));
    el.insertAdjacentHTML('beforeend', `<a href="https://maps.google.com/?q=${ll.lat.toFixed(7)},${ll.lng.toFixed(7)}" target="_blank" rel="noopener">${esc(t('tools.open_maps'))} ↗</a>`);
    L.popup({maxWidth: 320, minWidth: 250}).setLatLng(ll).setContent(el).openOn(this.map);
  }

  // ---------- measure distances and areas
  measure(on) {
    if (!this.ensure() || on === !!this.measuring) return;
    const m = this.map;
    this.el.classList.toggle('measuring', on); this.rulerBtn.classList.toggle('on', on);
    if (!on) {
      const s = this.measuring; this.measuring = null;
      m.off('click', s.click); s.stopMoves(); m.off('dblclick', s.end); m.doubleClickZoom.enable();
      m.removeLayer(s.layer); this.setHint(s.hint); return;
    }
    m.closePopup(); m.doubleClickZoom.disable();
    const opt = {pane: 'tools', color: '#ff6a2b', weight: 3, interactive: false};
    const line = L.polyline([], opt), area = L.polygon([], {...opt, weight: 0, fillOpacity: .18}), dots = L.layerGroup();
    const s = this.measuring = {pts: [], done: false, hint: this.hint.textContent, layer: L.layerGroup([area, line, dots]).addTo(m)};
    const paint = next => {
      const p = next ? [...s.pts, next] : s.pts;
      line.setLatLngs(p); area.setLatLngs(p.length > 2 ? p : []);
      if (p.length < 2) return this.setHint(t('viewer.measure_hint'));
      const q = toPlane(p); let len = 0, a = 0;
      q.forEach((v, i) => { if (i) len += Math.hypot(v[0] - q[i - 1][0], v[1] - q[i - 1][1]); const w = q[(i + 1) % q.length]; a += v[0] * w[1] - w[0] * v[1]; });
      this.setHint(t('viewer.length', {v: metric(len, 'm', 'km', 1000)}) + (p.length > 2 ? '  ·  ' + t('viewer.area', {v: metric(Math.abs(a) / 2, 'm²', 'ha', 10000)}) : '') + (s.done ? '' : '  ·  ' + t('viewer.measure_end')));
    };
    s.click = e => {
      if (s.done) { s.pts = []; s.done = false; dots.clearLayers(); }
      const last = s.pts[s.pts.length - 1];
      // The second click of a double click lands on the same spot.
      if (last && m.latLngToContainerPoint(last).distanceTo(m.latLngToContainerPoint(e.latlng)) < 3) return;
      s.pts.push(e.latlng);
      dots.addLayer(L.circleMarker(e.latlng, {...opt, radius: 4, color: '#fff', fillColor: '#ff6a2b', fillOpacity: 1, weight: 2}));
      paint();
    };
    s.move = e => { if (s.pts.length && !s.done) paint(e.latlng); };
    s.end = () => { s.done = true; paint(); };
    m.on('click', s.click); s.stopMoves = this.onMove(s.move); m.on('dblclick', s.end);
    paint();
  }
}

// Text that is a coordinate rather than an address: "-16.71, -49.27", DMS or UTM.
const looksLikeCoord = q => /^[-+\d]/.test(q) && (q.match(/\d+/g) || []).length > 1 && !/[a-z]{3}/i.test(q);
async function parseCoord(text) {
  const r = (await api('coord', {text, datum: settings.datum || 'sirgas2000', recent: recent(), timezone: Intl.DateTimeFormat().resolvedOptions().timeZone})).rows[0];
  return [+r.lat, +r.lon];
}

// Address autocomplete
function autocomplete(input, list, onPick) {
  let timer, seq = 0;
  input.addEventListener('input', () => {
    clearTimeout(timer);
    const q = input.value.trim();
    if (q.length < 4 || looksLikeCoord(q)) { list.classList.remove('show'); return; }
    timer = setTimeout(async () => {
      const my = ++seq;
      try {
        const j = await api('geocode/suggest', {q});
        if (my !== seq) return;
        list.innerHTML = j.places.map((p, i) => `<div data-i="${i}">${esc(p.label)}</div>`).join('');
        list.classList.toggle('show', j.places.length > 0);
        list.querySelectorAll('div').forEach(d => d.onmousedown = () => { const p = j.places[d.dataset.i]; input.value = p.label; list.classList.remove('show'); onPick(p); });
      } catch (e) { list.classList.remove('show'); }
    }, 450);
  });
  input.addEventListener('blur', () => setTimeout(() => list.classList.remove('show'), 150));
}

// ================================================================== CAD → KMZ
const cadView = new Viewer('cad-map');
const cad = {file: null, layers: [], selected: new Set(), report: null, res: null, base: null, T0: null,
  adj: {dx: 0, dy: 0, rot: 0, scale: 1}, adjusting: false, picking: false, matching: null, pairs: [], candidates: null};
function remember(lat, lon) {
  if (!settings.recent) return;
  const r = recent().filter(p => Math.hypot(p[0] - lat, p[1] - lon) > 0.01);
  r.unshift([+lat.toFixed(5), +lon.toFixed(5)]);
  store.set('recent', r.slice(0, 10));
}

async function paintVersion() {
  try { $('#set-version').textContent = $('#set-version2').textContent = (await api('status')).version; } catch (e) { /* ignore */ }
}

dropzone('cad-drop', async a => {
  cad.file = a; cad.T0 = null; cad.res = null; cad.applied = false; resetAdjust(false); exitAdjust(); paintCarimbo();
  $('#cad-skipfar').checked = false; $('#cad-far').style.display = 'none';
  $('#cad-res').classList.remove('show'); $('#cad-actions').style.display = 'none'; $('#cad-ask').style.display = 'none';
  status($('#cad-status'), 'busy', esc(t('cad.reading')));
  try {
    const j = await api('cad/layers', {file: a});
    cad.unit = j.unit_metres ?? null;
    cad.layers = j.layers; cad.selected = new Set(j.layers.map(l => l[0]));
    paintLayers();
  } catch (e) {
    status($('#cad-status'), 'warn', esc(e.message));
    return;
  }
  await locate();
});
function paintLayers() {
  $('#cad-layers-box').style.display = cad.layers.length ? '' : 'none';
  $('#cad-layers').innerHTML = cad.layers.map(([c, n]) => `<span class="chip ${cad.selected.has(c) ? 'on' : ''}" data-c="${esc(c)}">${esc(c)} <span class="muted">${n}</span></span>`).join('');
  $$('#cad-layers .chip').forEach(ch => ch.onclick = () => {
    cad.selected.has(ch.dataset.c) ? cad.selected.delete(ch.dataset.c) : cad.selected.add(ch.dataset.c);
    ch.classList.toggle('on');
  });
}
function cadBody(extra = {}) {
  const hem = $('#cad-hem').value;
  return Object.assign({
    file: cad.file,
    layers: cad.selected.size === cad.layers.length ? [] : [...cad.selected],
    skip_texts: $('#cad-skiptx').checked,
    skip_far: $('#cad-skipfar').checked,
    datum: $('#cad-datum').value || null,
    zone: $('#cad-zone').value || null,
    south: hem === '' ? null : hem === 'S',
    local: $('#cad-local').checked,
    online: $('#cad-online').checked,
    recent: recent(),
    timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
  }, extra);
}

async function locate(extra = {}) {
  if (!cad.file) return toast(t('err.NO_FILE'), true);
  status($('#cad-status'), 'busy', esc(t('cad.locating')));
  try {
    const j = await api('cad/locate', cadBody(extra));
    handleLocate(j, !!(extra.reference || extra.address || extra.zone));
  } catch (e) {
    status($('#cad-status'), 'warn', esc(e.message));
  }
}

function stepText(s) {
  if (LANG !== 'en' && has('step.' + s.key)) {
    const title = t('step.' + s.key, s.vars);
    const detailed = ['fit_reference', 'zone_given', 'geodata', 'zone_in_text', 'address_in_text', 'address_in_name', 'near_recent', 'from_timezone', 'single_zone', 'timezone_likely', 'geocode_failed'];
    return esc(title) + (detailed.includes(s.key) ? `<small>${esc(s.text)}</small>` : '');
  }
  return esc(s.text);
}
function stepsHtml(rep) {
  return `<details ${rep.needs_input ? 'open' : ''}><summary>${esc(t('cad.how'))}</summary><ul class="steps">` +
    rep.steps.map(s => `<li><span class="i ${s.ok ? 'y' : 'n'}">${s.ok ? '✓' : '·'}</span><span>${stepText(s)}</span></li>`).join('') + '</ul></details>';
}

function handleLocate(j, userGiven) {
  cad.report = j.report;
  const rep = j.report;
  const paint = () => {
    if (!cad.report) return;
    const r = cad.report;
    let kind = 'ok', msg = t('cad.located_' + r.confidence);
    if (r.needs_input) { kind = 'ask'; msg = t('cad.need_input'); } else if (r.confidence === 'low') kind = 'warn';
    status($('#cad-status'), kind, `<b>${esc(msg)}</b>${stepsHtml(r)}`);
  };
  paint(); cad.paintStatus = paint;
  cad.candidates = rep.candidates || [];
  if (rep.needs_input) {
    $('#cad-ask').style.display = '';
    $('#cad-actions').style.display = 'none';
    $('#cad-res').classList.remove('show');
    startPicking();
    return;
  }
  stopPicking();
  $('#cad-ask').style.display = 'none';
  showCadResult(j, true);
  if (rep.confidence !== 'low' || userGiven) remember(j.center[0], j.center[1]);
  if (rep.confidence === 'low' && cad.candidates.length > 1) drawCandidates();
}

function showCadResult(j, fresh) {
  cad.res = j;
  if (fresh) {
    cad.applied = false;
    cad.T0 = j.transform; cad.base = j.geojson; cad.center = j.center; cad.centerM = j.center_m;
    resetAdjust(false);
  }
  cadView.override = null;
  cadView.show(j.geojson, j.groups, {fit: fresh});
  $('#cad-actions').style.display = '';
  paintCarimbo(); paintFar();
  offerDownload('#cad-res', j.file, false);
}
// Objects lost far from the drawing: offer to leave them out of the KMZ.
function paintFar() {
  const n = (cad.res && cad.res.far) || 0;
  $('#cad-far').style.display = n ? '' : 'none';
  $('#cad-far-t').textContent = t('cad.far', {n});
}
$('#cad-skipfar').onchange = async () => {
  try {
    const j = await api('cad/export', {...cadBody(), transform: cad.res.transform});
    // After an applied adjustment, the starting point of the next one stays the same.
    if (!cad.applied) { cad.base = j.geojson; cad.center = j.center; cad.centerM = j.center_m; }
    showCadResult(j, false);
  } catch (e) { toast(e.message, true); }
};
rerenders.push(paintFar);

// The result summary, laid out like the title block (carimbo) of a drawing sheet.
const DATUM_NAMES = {sirgas2000: 'SIRGAS 2000', sad69: 'SAD69', corregoalegre: 'Córrego Alegre'};
const UNIT_NAMES = [[1, 'm'], [0.001, 'mm'], [0.01, 'cm'], [0.1, 'dm'], [1000, 'km'], [0.0254, 'in'], [0.3048, 'ft']];
function unitName(tr) {
  if (tr.geographic) return '°';
  // What was really used; the unit declared in the drawing is often wrong.
  const u = Math.hypot(tr.pre.a, tr.pre.b);
  const k = UNIT_NAMES.find(([f]) => Math.abs(u / f - 1) < 0.02);
  return k ? k[1] : `${u.toPrecision(4)} m`;
}
function paintCarimbo() {
  const j = cad.res, el = $('#cad-cb');
  if (!j) { el.innerHTML = ''; return; }
  const tr = j.transform, conf = (cad.report && cad.report.confidence) || 'high', c = j.center_m || [0, 0];
  const cell = (cls, key, val, vcls = '') => `<div class="${cls}"><span>${esc(t(key))}</span><b class="${vcls}" title="${esc(val)}">${esc(val)}</b></div>`;
  el.innerHTML = '<div class="cb">' +
    cell('w3', 'cb.file', cad.file ? cad.file.name : '—') +
    cell('', 'cb.datum', DATUM_NAMES[tr.datum] || tr.datum) +
    cell('', 'cb.zone', `${tr.zone}${tr.south ? 'S' : 'N'}`, 'acc') +
    cell('', 'cb.units', unitName(tr)) +
    cell('', 'cb.confidence', t('cb.conf_' + conf), conf) +
    cell('w2', 'cb.centre', `E ${spaced(c[0])}  N ${spaced(c[1])}`) + '</div>';
}
rerenders.push(paintCarimbo);

function drawCandidates() {
  if (!cadView.ensure()) return;
  if (cadView.cands) cadView.map.removeLayer(cadView.cands);
  cadView.cands = L.layerGroup(cad.candidates.map(c => L.marker([c.lat, c.lon], {icon: L.divIcon({className: 'zone-pin', html: `<span>${c.zone}${c.south ? 'S' : 'N'}</span>`, iconSize: [0, 0]}), title: `${t('cad.zone')} ${c.zone}${c.south ? 'S' : 'N'}`})
    .on('click', e => { L.DomEvent.stopPropagation(e); stopPicking(); locate({zone: String(c.zone), south: c.south}); }))).addTo(cadView.map);
  if (!cad.res) cadView.map.fitBounds(L.latLngBounds(cad.candidates.map(c => [c.lat, c.lon])).pad(.3));
}

function startPicking() {
  if (!cadView.ensure()) return;
  cad.picking = true;
  $('#cad-map').classList.add('picking');
  cadView.setHint(t('cad.pick_hint'));
  drawCandidates();
  if (!cad.candidates.length && !cad.res) {
    const r = recent()[0];
    cadView.map.setView(r || [-15, -50], r ? 11 : 4);
  }
}
function stopPicking() {
  cad.picking = false;
  $('#cad-map').classList.remove('picking');
  cadView.setHint('');
  if (cadView.cands) { cadView.map.removeLayer(cadView.cands); cadView.cands = null; }
}
cadView.ensure();
cadView.blocked = () => cad.picking || cad.adjusting;
cadView.map && cadView.map.on('click', e => {
  if (cadView.measuring) return;
  if (cad.picking) { stopPicking(); locate({reference: [e.latlng.lat, e.latlng.lng]}); return; }
  if (cad.matching) onMatchClick(e.latlng);
});
autocomplete($('#cad-address'), $('#cad-ac'), p => { stopPicking(); locate({reference: [p.lat, p.lon]}); });
$('#cad-address').addEventListener('keydown', async e => {
  const q = e.target.value.trim();
  if (e.key !== 'Enter' || !q) return;
  stopPicking();
  if (!looksLikeCoord(q)) return locate({address: q});
  try { locate({reference: await parseCoord(q)}); } catch (err) { toast(err.message, true); }
});
$('#cad-wrong').onclick = () => { exitAdjust(); $('#cad-ask').style.display = ''; startPicking(); $('#cad-address').focus(); };
$('#cad-rerun').onclick = () => locate();

// ---------- adjust (move / rotate / scale / match points)
const K = () => [111320 * Math.cos(cad.center[0] * Math.PI / 180), 110540];
const toLocal = ([lon, lat]) => { const [kx, ky] = K(); return [(lon - cad.center[1]) * kx, (lat - cad.center[0]) * ky]; };
const toLonLat = ([x, y]) => { const [kx, ky] = K(); return [cad.center[1] + x / kx, cad.center[0] + y / ky]; };
function adjPoint(p, a = cad.adj) {
  const r = a.rot * Math.PI / 180, c = Math.cos(r) * a.scale, s = Math.sin(r) * a.scale;
  return [c * p[0] - s * p[1] + a.dx, s * p[0] + c * p[1] + a.dy];
}
function mapCoords(g, f) {
  const m = c => typeof c[0] === 'number' ? f(c) : c.map(m);
  if (g.type === 'GeometryCollection') return {...g, geometries: g.geometries.map(x => mapCoords(x, f))};
  return {...g, coordinates: m(g.coordinates)};
}
function previewGeo() {
  return {type: 'FeatureCollection', features: cad.base.features.map(ft => ({...ft, geometry: mapCoords(ft.geometry, c => toLonLat(adjPoint(toLocal(c))))}))};
}
// While the drawing is dragged, turned or scaled, the picture already drawn is moved as a whole;
// it is drawn again only when the hand stops.
let raf = 0, settle = 0;
function preview() {
  paintAdjust();
  if (!cad.shown) cad.shown = {...cad.adj};
  clearTimeout(settle); settle = setTimeout(redrawAdjusted, 160);
  if (raf) return;
  raf = requestAnimationFrame(() => { raf = 0; if (cad.shown) cadView.pane.style.transform = shownTo(cad.adj); });
}
function redrawAdjusted() {
  clearTimeout(settle); settle = 0;
  if (!cad.base || !cad.res) return;
  cadView.data = previewGeo(); cadView.render();
  cad.shown = {...cad.adj}; keepStep(); paintMatch();
}
// The CSS transform that takes the picture drawn with `cad.shown` to another adjustment.
function shownTo(adj) {
  const m = cadView.map, o = m.getPixelOrigin();
  const at = (p, a) => { const [lon, lat] = toLonLat(adjPoint(p, a)); return m.project([lat, lon]).subtract(o); };
  const [q, r] = [cad.shown, adj].map(a => [[0, 0], [1000, 0], [0, 1000]].map(p => at(p, a)));
  const u = q[1].subtract(q[0]), v = q[2].subtract(q[0]), U = r[1].subtract(r[0]), V = r[2].subtract(r[0]), det = u.x * v.y - v.x * u.y;
  if (!det) return '';
  const a = (U.x * v.y - V.x * u.y) / det, c = (V.x * u.x - U.x * v.x) / det, b = (U.y * v.y - V.y * u.y) / det, d = (V.y * u.x - U.y * v.x) / det;
  return `matrix(${a},${b},${c},${d},${r[0].x - a * q[0].x - c * q[0].y},${r[0].y - b * q[0].x - d * q[0].y})`;
}
cadView.map && cadView.map.on('zoomstart', () => settle && redrawAdjusted());
// Undo: one step each time the hand stops.
function keepStep() {
  const s = JSON.stringify({adj: cad.adj, pairs: cad.pairs}), h = cad.steps = cad.steps || [];
  if (h[h.length - 1] !== s) h.push(s);
  $('#adj-undo').disabled = h.length < 2;
}
function undoAdjust() {
  if (settle) redrawAdjusted();
  if (!cad.steps || cad.steps.length < 2) return;
  cad.steps.pop();
  Object.assign(cad, JSON.parse(cad.steps[cad.steps.length - 1])); cad.matching = cad.pending = null;
  paintAdjust(); redrawAdjusted();
}
$('#adj-undo').onclick = undoAdjust;
function paintAdjust() {
  const a = cad.adj;
  $('#adj-rot').value = a.rot; $('#adj-rot-n').value = +a.rot.toFixed(3); $('#adj-rot-v').textContent = a.rot.toFixed(1) + '°';
  $('#adj-scale').value = +a.scale.toFixed(6);
  $('#adj-shift').textContent = t('adj.shift', {e: a.dx.toFixed(2), n: a.dy.toFixed(2)});
}
function resetAdjust(redraw = true) {
  cad.adj = {dx: 0, dy: 0, rot: 0, scale: 1}; cad.pairs = []; cad.matching = null; paintMatch();
  clearTimeout(settle); settle = 0;
  if (redraw && cad.base) { paintAdjust(); redrawAdjusted(); } else { cad.shown = null; cad.steps = []; paintAdjust(); }
}
function enterAdjust() {
  if (!cad.base) return;
  stopPicking(); cadView.measure(false); cadView.map.closePopup();
  cad.adjusting = true; $('#cad-adjust').classList.add('show'); $('#cad-map').classList.add('adjusting');
  cadView.setHint(t('adj.drag_hint'));
  paintAdjust(); redrawAdjusted();
}
function exitAdjust() {
  cad.adjusting = false; cad.matching = null; $('#cad-adjust').classList.remove('show'); $('#cad-map').classList.remove('adjusting');
  cadView.setHint(''); paintMatch();
}
$('#cad-adjust-btn').onclick = () => {
  if (!cad.adjusting) return enterAdjust();
  if (settle) redrawAdjusted();
  exitAdjust();
  // Back to what the KMZ has; opening the panel again brings the adjustment back.
  const a = cad.adj, changed = a.dx || a.dy || a.rot || a.scale !== 1;
  cadView.data = cad.res.geojson; cadView.render(); cad.shown = null;
  if (changed && !cad.applied) toast(t('adj.kept'));
};
$$('[data-nudge]').forEach(b => b.onclick = () => {
  const [x, y] = b.dataset.nudge.split(',').map(Number), step = +$('#adj-step').value;
  if (!x && !y) { cad.adj.dx = 0; cad.adj.dy = 0; } else { cad.adj.dx += x * step; cad.adj.dy += y * step; }
  preview();
});
$('#adj-rot').oninput = e => { cad.adj.rot = +e.target.value; preview(); };
$('#adj-rot-n').oninput = e => { cad.adj.rot = +e.target.value || 0; preview(); };
$('#adj-scale').oninput = e => { const v = +e.target.value; if (v > 0) { cad.adj.scale = v; preview(); } };
$('#adj-reset').onclick = () => resetAdjust();
document.addEventListener('keydown', e => {
  if (!cad.adjusting || current() !== 'cad' || ['INPUT', 'SELECT', 'TEXTAREA'].includes(document.activeElement.tagName)) return;
  const d = {ArrowUp: [0, 1], ArrowDown: [0, -1], ArrowLeft: [-1, 0], ArrowRight: [1, 0]}[e.key];
  if (!d) return;
  e.preventDefault();
  const step = +$('#adj-step').value * (e.shiftKey ? 10 : 1);
  cad.adj.dx += d[0] * step; cad.adj.dy += d[1] * step; preview();
});
// drag to move
(() => {
  const m = cadView.map; if (!m) return;
  let start = null;
  m.on('mousedown', e => {
    if (!cad.adjusting || cad.matching || cadView.measuring || (e.originalEvent && e.originalEvent.button)) return;
    start = {ll: e.latlng, dx: cad.adj.dx, dy: cad.adj.dy};
    m.dragging.disable();
  });
  cadView.onMove(e => {
    if (!start) return;
    const [kx, ky] = K();
    cad.adj.dx = start.dx + (e.latlng.lng - start.ll.lng) * kx;
    cad.adj.dy = start.dy + (e.latlng.lat - start.ll.lat) * ky;
    preview();
  });
  const end = () => { if (start) { start = null; m.dragging.enable(); } };
  window.addEventListener('mouseup', end); window.addEventListener('blur', end);
})();
// match points
function paintMatch() {
  const n = cad.pairs.length;
  let msg = '';
  if (cad.matching === 'src') msg = t('adj.match_src');
  else if (cad.matching === 'dst') msg = t('adj.match_dst');
  else if (n === 1) msg = t('adj.match_one');
  else if (n > 1) msg = t('adj.match_many', {n});
  $('#adj-match-info').textContent = msg;
  if (cad.adjusting) cadView.setHint(cad.matching ? msg : t('adj.drag_hint'));
  if (cadView.matchLayer) { cadView.map.removeLayer(cadView.matchLayer); cadView.matchLayer = null; }
  if (cadView.map && cad.base && (cad.pairs.length || cad.pending)) {
    const items = [];
    cad.pairs.forEach(p => {
      items.push(L.circleMarker(toLonLat(p.dst).reverse(), {pane: 'tools', interactive: false, radius: 7, color: '#10b981', weight: 3, fill: false}));
    });
    if (cad.pending) items.push(L.circleMarker(toLonLat(adjPoint(cad.pending)).reverse(), {pane: 'tools', interactive: false, radius: 7, color: '#ef4444', weight: 3, fill: false}));
    cadView.matchLayer = L.layerGroup(items).addTo(cadView.map);
  }
}
$('#adj-match').onclick = () => { cad.matching = cad.matching ? null : 'src'; cad.pending = null; paintMatch(); };
function onMatchClick(ll) {
  if (cad.matching === 'src') {
    // snap to the nearest drawing vertex (on screen)
    const click = cadView.map.latLngToContainerPoint(ll);
    let best = null, bd = 40;
    cad.base.features.forEach(ft => mapCoords(ft.geometry, c => {
      const loc = toLocal(c), [lon, lat] = toLonLat(adjPoint(loc));
      const d = click.distanceTo(cadView.map.latLngToContainerPoint([lat, lon]));
      if (d < bd) { bd = d; best = loc; }
      return c;
    }));
    if (!best) return toast(t('adj.no_vertex'));
    cad.pending = best; cad.matching = 'dst';
  } else if (cad.matching === 'dst') {
    cad.pairs.push({src: cad.pending, dst: toLocal([ll.lng, ll.lat])});
    cad.pending = null; cad.matching = null;
    fitPairs();
  }
  paintMatch();
}
function fitPairs() {
  const P = cad.pairs, a = cad.adj;
  if (P.length === 1) {
    const r = a.rot * Math.PI / 180, c = Math.cos(r) * a.scale, s = Math.sin(r) * a.scale, [x, y] = P[0].src;
    a.dx = P[0].dst[0] - (c * x - s * y); a.dy = P[0].dst[1] - (s * x + c * y);
  } else {
    const n = P.length; let sx = 0, sy = 0, tx = 0, ty = 0;
    P.forEach(p => { sx += p.src[0]; sy += p.src[1]; tx += p.dst[0]; ty += p.dst[1]; });
    sx /= n; sy /= n; tx /= n; ty /= n;
    let na = 0, nb = 0, den = 0;
    P.forEach(p => { const x = p.src[0] - sx, y = p.src[1] - sy, u = p.dst[0] - tx, v = p.dst[1] - ty; na += x * u + y * v; nb += x * v - y * u; den += x * x + y * y; });
    if (den < 1e-9) return;
    const A = na / den, B = nb / den;
    a.rot = Math.atan2(B, A) * 180 / Math.PI; a.scale = Math.hypot(A, B);
    a.dx = tx - (A * sx - B * sy); a.dy = ty - (B * sx + A * sy);
  }
  preview();
}
$('#adj-apply').onclick = e => busy(e.currentTarget, async () => {
  const a = cad.adj, [cx, cy] = cad.centerM, r = a.rot * Math.PI / 180;
  const A = a.scale * Math.cos(r), B = a.scale * Math.sin(r);
  const transform = {...cad.T0, adjust: {a: A, b: B, tx: cx - (A * cx - B * cy) + a.dx, ty: cy - (B * cx + A * cy) + a.dy}};
  const j = await api('cad/export', {...cadBody(), transform});
  cad.applied = true;
  exitAdjust();
  showCadResult(j, false);
  save(j.file);
  remember(j.center[0], j.center[1]);
  toast(t('adj.applied'));
});
rerenders.push(() => Object.values(viewers).forEach(v => v.map && v.legend()));
rerenders.push(() => { cad.paintStatus && cad.paintStatus(); if (cad.adjusting) paintMatch(); paintAdjust(); });

// ================================================================== KMZ editor
const edView = new Viewer('edit-map');
const ed = {file: null, info: null, edits: {}, previewing: false};
dropzone('edit-drop', async a => {
  ed.file = a; ed.edits = {}; ed.previewing = false;
  const j = await api('kmz/open', {file: a});
  ed.info = j;
  $('#edit-panel').style.display = '';
  $('#edit-name').value = j.name;
  $('#edit-res').classList.remove('show'); $('#edit-stats').innerHTML = '';
  paintEditInfo(); paintGroups(); paintFieldChips();
  edView.override = g => ed.edits[g];
  edView.labels = p => { const e = ed.edits[p._group]; return e && e.show_labels ? (e.label_field ? p[e.label_field] : p._name) : null; };
  edView.show(j.geojson, j.groups);
  drawLegend();
});
function paintEditInfo() {
  if (!ed.info) return;
  const j = ed.info, dropped = Object.entries(j.dropped || {});
  $('#edit-info').innerHTML = t('edit.info', {n: j.geojson.features.length, g: j.groups.length, size: fmtBytes(j.size)}) +
    (dropped.length ? `<div class="log"><div class="err">${esc(t('edit.dropped', {list: dropped.map(([k, n]) => `${n} ${k}`).join(', ')}))}</div></div>` : '');
}
function paintGroups() {
  if (!ed.info) return;
  $('#edit-groups').innerHTML = ed.info.groups.map((g, i) => {
    const e = ed.edits[g.name] || {}, kind = kindOf(g);
    const fieldOpts = `<option value="">${esc(t('edit.label_name'))}</option>` + g.fields.map(f => `<option ${e.label_field === f ? 'selected' : ''}>${esc(f)}</option>`).join('');
    return `<div class="group ${e.hidden ? 'hidden-g' : ''}">
      <div class="group-top">
        <input type="color" value="${e.color || g.color}" data-i="${i}" data-k="color" title="${esc(t('edit.color'))}">
        <input type="text" value="${esc(e.rename ?? g.name)}" data-i="${i}" data-k="rename">
        <label class="check" style="margin:0;flex:0 0 auto" title="${esc(t('edit.visible'))}"><input type="checkbox" data-i="${i}" data-k="visible" ${e.hidden ? '' : 'checked'}></label>
      </div>
      <div class="muted" style="margin-top:4px">${g.count} · ${Object.entries(g.kinds).map(([k, n]) => `${n} ${t('kind.' + k)}`).join(', ')}</div>
      <div class="mini">
        ${kind !== 'point' ? `<div><label>${esc(t('edit.width'))} <span>${e.width ?? g.width}</span></label><input type="range" min="0.5" max="10" step="0.5" value="${e.width ?? g.width}" data-i="${i}" data-k="width"></div>` : ''}
        ${kind === 'polygon' ? `<div><label>${esc(t('edit.fill'))} <span>${Math.round((e.fill_opacity ?? g.fill_opacity) * 100)}%</span></label><input type="range" min="0" max="1" step="0.05" value="${e.fill_opacity ?? g.fill_opacity}" data-i="${i}" data-k="fill_opacity"></div>` : ''}
        ${kind === 'point' ? `<div><label>${esc(t('edit.icon'))}</label><select data-i="${i}" data-k="icon"><option value="">${esc(t('edit.keep'))}</option>${ed.info.icons.map(ic => `<option ${e.icon === ic.name ? 'selected' : ''} value="${ic.name}">${esc(t('icon.' + ic.name))}</option>`).join('')}</select></div>` : ''}
        <div><label>${esc(t('edit.label'))}</label><select data-i="${i}" data-k="label_field">${fieldOpts}</select></div>
        <div><label class="check" style="margin-top:18px"><input type="checkbox" data-i="${i}" data-k="show_labels" ${e.show_labels === false ? '' : (e.show_labels ? 'checked' : '')}> ${esc(t('edit.show_labels'))}</label></div>
      </div></div>`;
  }).join('');
  $$('#edit-groups [data-k]').forEach(el => el.oninput = el.onchange = () => {
    const g = ed.info.groups[el.dataset.i], e = ed.edits[g.name] = ed.edits[g.name] || {}, k = el.dataset.k;
    if (k === 'visible') { e.hidden = !el.checked; el.closest('.group').classList.toggle('hidden-g', e.hidden); }
    else if (k === 'show_labels') e.show_labels = el.checked;
    else if (k === 'width' || k === 'fill_opacity') { e[k] = +el.value; const span = el.previousElementSibling.querySelector('span'); span.textContent = k === 'width' ? el.value : Math.round(el.value * 100) + '%'; }
    else if (k === 'rename') e.rename = el.value;
    else e[k] = el.value || undefined;
    edLive(g.name);
  });
}
function paintFieldChips() {
  if (!ed.info) return;
  const fields = Object.keys(ed.info.fields).filter(f => !f.startsWith('_'));
  ed.drop = ed.drop || new Set();
  $('#edit-fields').innerHTML = fields.length ? fields.map(f => `<span class="chip ${ed.drop.has(f) ? 'bad' : ''}" data-f="${esc(f)}">${esc(f)}</span>`).join('') : `<span class="muted">${esc(t('edit.no_fields'))}</span>`;
  $$('#edit-fields .chip').forEach(c => c.onclick = () => { ed.drop.has(c.dataset.f) ? ed.drop.delete(c.dataset.f) : ed.drop.add(c.dataset.f); c.classList.toggle('bad'); });
}
function edLive(group) {
  edView.override = g => ed.edits[g];
  if (ed.previewing) { ed.previewing = false; edView.show(ed.info.geojson, ed.info.groups, {fit: false}); } else edView.refresh(group);
  edView.legend(); drawLegend();
}
$('#simp').oninput = e => $('#simp-v').textContent = e.target.value + ' m';
['lg-on', 'lg-title', 'lg-pos'].forEach(id => document.getElementById(id).addEventListener('input', drawLegend));
function drawLegend() {
  const cv = $('#legend-canvas');
  if (!ed.info || !$('#lg-on').checked) { cv.style.display = 'none'; return; }
  cv.style.display = '';
  paintLegend(cv, 2);
}
// Google Earth shows the overlay at its native pixel size, so the exported image is drawn at 1×.
function legendPng() {
  const cv = document.createElement('canvas');
  paintLegend(cv, 1);
  return cv.toDataURL('image/png');
}
function paintLegend(cv, S) {
  const items = ed.info.groups.filter(g => !(ed.edits[g.name] || {}).hidden).map(g => {
    const e = ed.edits[g.name] || {};
    return {name: e.rename || g.name, color: e.color || g.color, kind: kindOf(g)};
  });
  const title = $('#lg-title').value, pad = 14, rowH = 24, font = '14px Segoe UI, Arial, sans-serif';
  const c = cv.getContext('2d'); c.font = font;
  const w = Math.ceil(Math.max(c.measureText(title).width + 10, ...items.map(i => c.measureText(i.name).width + 44), 120) + pad * 2);
  const h = pad * 2 + (title ? 26 : 0) + items.length * rowH;
  cv.width = w * S; cv.height = h * S; cv.style.width = w + 'px';
  c.scale(S, S);
  c.fillStyle = 'rgba(255,255,255,0.93)'; c.strokeStyle = '#cfd5e3'; c.lineWidth = 1;
  c.beginPath(); c.roundRect ? c.roundRect(.5, .5, w - 1, h - 1, 10) : c.rect(.5, .5, w - 1, h - 1); c.fill(); c.stroke();
  let y = pad;
  if (title) { c.fillStyle = '#151a2d'; c.font = 'bold 15px Segoe UI, Arial, sans-serif'; c.fillText(title, pad, y + 14); y += 26; }
  c.font = font;
  items.forEach(it => {
    const cy = y + rowH / 2;
    c.fillStyle = it.color; c.strokeStyle = it.color;
    if (it.kind === 'line') { c.lineWidth = 4; c.beginPath(); c.moveTo(pad, cy); c.lineTo(pad + 26, cy); c.stroke(); }
    else if (it.kind === 'polygon') { c.globalAlpha = .45; c.fillRect(pad + 2, cy - 8, 22, 16); c.globalAlpha = 1; c.lineWidth = 2; c.strokeRect(pad + 2, cy - 8, 22, 16); }
    else { c.beginPath(); c.arc(pad + 13, cy, 7, 0, Math.PI * 2); c.fill(); c.strokeStyle = '#fff'; c.lineWidth = 2; c.stroke(); }
    c.fillStyle = '#151a2d'; c.fillText(it.name, pad + 36, cy + 5);
    y += rowH;
  });
}
function editsBody() {
  const groups = {};
  Object.entries(ed.edits).forEach(([k, e]) => {
    const g = {...e};
    if (g.rename !== undefined && g.rename.trim() === k) delete g.rename;
    if (g.label_field === '') delete g.label_field;
    groups[k] = g;
  });
  return {
    name: $('#edit-name').value, groups,
    simplify_m: +$('#simp').value, decimals: +$('#decimals').value,
    drop_fields: [...(ed.drop || [])], drop_descriptions: $('#drop-desc').checked,
    legend: $('#lg-on').checked ? {title: $('#lg-title').value, position: $('#lg-pos').value, png_b64: legendPng()} : null,
  };
}
async function runEdit(download) {
  if (!ed.file) throw new Error(t('err.NO_FILE'));
  drawLegend();
  const j = await api('kmz/edit', {file: ed.file, edits: editsBody()});
  const r = j.report;
  $('#edit-stats').innerHTML = `<div class="cb">
    <div><span>${esc(t('edit.st_items'))}</span><b>${r.placemarks_in} → ${r.placemarks_out}</b></div>
    <div><span>${esc(t('edit.st_vertices'))}</span><b>${spaced(r.vertices_in)} → ${spaced(r.vertices_out)}</b></div>
    <div><span>${esc(t('edit.st_size'))}</span><b>${fmtBytes(j.size_in)} → ${fmtBytes(j.size_out)}</b></div></div>`;
  ed.previewing = true;
  edView.override = null; edView.hidden.clear();
  edView.show(j.geojson, j.groups, {fit: false});
  if (download) offerDownload('#edit-res', j.file);
}
$('#edit-preview').onclick = e => busy(e.currentTarget, () => runEdit(false));
$('#edit-go').onclick = e => busy(e.currentTarget, () => runEdit(true));
rerenders.push(() => { paintEditInfo(); paintGroups(); paintFieldChips(); });

// ================================================================== Rules mapper
const mapView = new Viewer('map-map');
const OPS = ['equals', 'not_equals', 'in', 'not_in', 'contains', 'starts_with', 'gt', 'lt', 'gte', 'lte', 'empty', 'regex'];
const PT_OPS = {igual: 'equals', diferente: 'not_equals', em: 'in', fora: 'not_in', contem: 'contains', comeca: 'starts_with', maior: 'gt', menor: 'lt', maior_igual: 'gte', menor_igual: 'lte', vazio: 'empty'};
const COLORS = ['#ef4444', '#f59e0b', '#10b981', '#3b82f6', '#8b5cf6', '#ec4899', '#14b8a6', '#f97316'];
let fieldsMap = {}, rules = [];
dropzone('map-drop', async a => {
  const j = await api('kmz/open', {file: a});
  fieldsMap = j.fields;
  $('#map-info').innerHTML = esc(t('map.info', {n: j.geojson.features.length, f: Object.keys(fieldsMap).length})) + ' ' +
    Object.keys(fieldsMap).map(c => `<span class="tag" style="margin:2px">${esc(c)}</span>`).join(' ');
  mapView.show(j.geojson, j.groups);
  if (!rules.length) newRule();
  paintRules();
});
function newRule() { rules.push({name: t('map.rule_n', {n: rules.length + 1}), color: COLORS[rules.length % COLORS.length], mode: 'all', label: '', conds: [{field: '', op: 'equals', value: ''}]}); }
function paintRules() {
  const names = Object.keys(fieldsMap);
  const fieldOpts = sel => `<option value="">${esc(t('map.field'))}</option>` + names.map(n => `<option ${n === sel ? 'selected' : ''}>${esc(n)}</option>`).join('') + (sel && !names.includes(sel) ? `<option selected>${esc(sel)}</option>` : '');
  $('#rules').innerHTML = rules.map((r, i) => `
  <div class="rule" style="border-left-color:${r.color}">
    <div class="rule-top">
      <input type="color" value="${r.color}" data-i="${i}" data-k="color">
      <input type="text" value="${esc(r.name)}" data-i="${i}" data-k="name">
      <button class="x" title="${esc(t('map.delete'))}" data-del="${i}">✕</button>
    </div>
    ${r.raw ? `<label class="f">${esc(t('map.raw'))}</label><textarea data-i="${i}" data-k="raw">${esc(JSON.stringify(r.raw, null, 1))}</textarea>` : `
    <div class="row" style="margin-top:8px">
      <select data-i="${i}" data-k="mode"><option value="all" ${r.mode === 'all' ? 'selected' : ''}>${esc(t('map.all'))}</option><option value="any" ${r.mode === 'any' ? 'selected' : ''}>${esc(t('map.any'))}</option></select>
      <select data-i="${i}" data-k="label"><option value="">${esc(t('map.label_orig'))}</option>${names.map(n => `<option ${n === r.label ? 'selected' : ''} value="${esc(n)}">${esc(t('map.label_field', {f: n}))}</option>`).join('')}</select>
    </div>
    ${r.conds.map((c, j) => `
      <div class="cond">
        <select data-i="${i}" data-j="${j}" data-k="field">${fieldOpts(c.field)}</select>
        <select data-i="${i}" data-j="${j}" data-k="op">${OPS.map(o => `<option value="${o}" ${o === c.op ? 'selected' : ''}>${esc(t('op.' + o))}</option>`).join('')}</select>
        ${c.op === 'empty' ? '<span></span>' : `<input type="text" list="vl-${i}-${j}" data-i="${i}" data-j="${j}" data-k="value" value="${esc(c.value)}" placeholder="${esc(c.op === 'in' || c.op === 'not_in' ? t('map.values') : t('map.value'))}">
        <datalist id="vl-${i}-${j}">${(fieldsMap[c.field] || []).map(v => `<option value="${esc(v)}">`).join('')}</datalist>`}
        <button class="x" data-i="${i}" data-dc="${j}" title="${esc(t('map.remove_cond'))}">✕</button>
      </div>`).join('')}
    <button class="btn sec sm" style="margin-top:9px" data-nc="${i}">${esc(t('map.add_cond'))}</button>`}
  </div>`).join('');
  $$('#rules [data-k]').forEach(el => el.oninput = el.onchange = () => {
    const r = rules[el.dataset.i], k = el.dataset.k;
    if (el.dataset.j !== undefined) { r.conds[el.dataset.j][k] = el.value; if (k !== 'value') paintRules(); }
    else if (k === 'raw') { try { r.raw = JSON.parse(el.value); el.style.borderColor = ''; } catch (e) { el.style.borderColor = 'var(--err)'; } }
    else { r[k] = el.value; if (k === 'color') el.closest('.rule').style.borderLeftColor = el.value; }
  });
  $$('[data-del]').forEach(b => b.onclick = () => { rules.splice(b.dataset.del, 1); paintRules(); });
  $$('[data-nc]').forEach(b => b.onclick = () => { rules[b.dataset.nc].conds.push({field: '', op: 'equals', value: ''}); paintRules(); });
  $$('[data-dc]').forEach(b => b.onclick = () => { rules[b.dataset.i].conds.splice(b.dataset.dc, 1); paintRules(); });
}
function condJson(c) {
  let v = c.value;
  if (c.op === 'in' || c.op === 'not_in') v = String(c.value).split(/[,;]/).map(s => s.trim()).filter(Boolean);
  else if (c.op === 'empty') v = true;
  else if (['gt', 'lt', 'gte', 'lte'].includes(c.op)) v = parseFloat(String(c.value).replace(',', '.'));
  return {field: c.field, [c.op]: v};
}
function rulesJson() {
  return {first_match: $('#map-first').checked, keep_unmatched: $('#map-rest').checked,
    rules: rules.map(r => ({name: r.name, color: r.color, label: r.label || undefined, if: r.raw || {[r.mode]: r.conds.filter(c => c.field).map(condJson)}}))};
}
function importRules(j) {
  $('#map-first').checked = !!(j.first_match ?? j.primeira_regra);
  $('#map-rest').checked = (j.keep_unmatched ?? j.manter_resto) !== false;
  const canon = k => ({e: 'all', ou: 'any', campo: 'field'}[k] || PT_OPS[k] || k);
  rules = (j.rules || j.regras || []).map((r, i) => {
    const color = r.color || r.cor;
    const base = {name: r.name || r.nome, color: color && color.startsWith('#') ? color : COLORS[i % COLORS.length], label: r.label || r.rotulo || '', mode: 'all', conds: []};
    const cond = r.if || r.se || {};
    const keys = Object.keys(cond).map(canon);
    const mode = keys.includes('all') ? 'all' : keys.includes('any') ? 'any' : null;
    const list = mode ? cond[Object.keys(cond)[keys.indexOf(mode)]] : [cond];
    const simple = Array.isArray(list) && list.every(c => Object.keys(c).length === 2 && Object.keys(c).map(canon).includes('field'));
    if (!simple) return {...base, raw: cond};
    base.mode = mode || 'all';
    base.conds = list.map(c => {
      const fk = Object.keys(c).find(k => canon(k) === 'field'), ok = Object.keys(c).find(k => k !== fk);
      return {field: c[fk], op: canon(ok), value: Array.isArray(c[ok]) ? c[ok].join(', ') : String(c[ok])};
    });
    return base;
  });
  paintRules();
}
$('#map-new').onclick = () => { newRule(); paintRules(); };
$('#map-save').onclick = () => save({name: 'rules.json', b64: btoa(unescape(encodeURIComponent(JSON.stringify(rulesJson(), null, 2))))});
$('#map-open').onclick = () => {
  const inp = document.createElement('input'); inp.type = 'file'; inp.accept = '.json';
  inp.onchange = async () => { try { importRules(JSON.parse(await inp.files[0].text())); toast(t('map.loaded')); } catch (e) { toast(t('map.bad_rules'), true); } };
  inp.click();
};
$('#map-go').onclick = e => busy(e.currentTarget, async () => {
  if (!files['map-drop']) throw new Error(t('err.NO_FILE'));
  const j = await api('map', {file: files['map-drop'], rules: rulesJson()});
  const color = Object.fromEntries(rules.map(r => [r.name, r.color]));
  $('#map-table').innerHTML = `<table><tr><th>${esc(t('map.rule'))}</th><th class="num">${esc(t('map.items'))}</th></tr>` +
    j.counts.map(([n, c]) => `<tr><td><span class="chip" style="cursor:default"><span class="dot" style="background:${color[n] || '#9e9e9e'}"></span>${esc(n === 'Unmatched' ? t('map.unmatched') : n)}</span></td><td class="num">${c}</td></tr>`).join('') + '</table>';
  mapView.show(j.geojson, j.groups);
  offerDownload('#map-res', j.file);
});
rerenders.push(() => { if (rules.length) paintRules(); });

// ================================================================== Poles
// A guided flow, one stage at a time: 1 load, 2 drop cables, 3 align to the streets,
// 4 link the poles to the cables, 5 check and export. The panel shows the stage; the map its drawing.
const polView = new Viewer('poles-map');
polView.blocked = () => true; // a click on the map belongs to this flow, not to the popup
dropzone('poles-cables', () => {});
const POLE_SECTIONS = ['poles-s1', 'poles-s2', 'poles-s3', 'poles-s4', 'poles-s5'];
const POLE_COLOR = {cable: '#2563eb', grey: '#9ca3af', orange: '#f97316', used: '#00c800', unused: '#ff0000'};
const pole = {
  stage: 1,
  all: {lines: [], names: [], poles: []}, // from poles/load, before the towns are chosen
  cities: [], chosen: new Set(),    // towns the poles are in, and the ones kept (IBGE codes)
  lines: [], names: [], poles: [],  // the cables and poles of the kept towns
  removed: new Set(), undo: [],     // stage 2: dropped cable indexes; one array per action
  kept: [], snapped: [], streets: 0, // stage 3: the kept cables and their aligned lines (same order)
  off: new Set(),                   // stage 3: positions in `snapped` the user dropped
  asDrawn: new Set(),               // stage 3: positions kept as drawn instead of aligned
  aligned: false,                   // stage 3: false when the cables were kept as drawn, unaligned
  fixing: false,                    // stage 3: 'Fix' mode, where clicks drop cables
  verdicts: [], bare: 0,            // stage 4: poles/link result
  overrides: new Map(),             // stage 4 and 5: manual pole flips, pole id -> used
  anchors: new Map(),               // stage 4: wires tied to their pole, cable index -> pole id
  anchorMode: false, anchorPending: null, // stage 4: 'Link a wire' mode, and the cable picked first
};

function poleNumber(value, maxDigits = 0) { return Number(value).toLocaleString(LANG === 'pt' ? 'pt-BR' : 'en', {maximumFractionDigits: maxDigits}); }
function poleKeptIndexes() { return pole.lines.map((coords, index) => index).filter(index => !pole.removed.has(index)); }
function poleAt(position) { return pole.asDrawn.has(position) ? pole.lines[pole.kept[position]] : pole.snapped[position]; }
function poleFinalLines() { return pole.snapped.map((coords, position) => poleAt(position)).filter((coords, position) => !pole.off.has(position)); }
// Final used flag of each pole: the manual flip if there is one, else the automatic verdict.
function poleUsedMap() {
  const auto = new Map(pole.verdicts.map(verdict => [verdict.id, verdict.used]));
  const usedMap = new Map();
  pole.poles.forEach(item => usedMap.set(item.id, pole.overrides.has(item.id) ? pole.overrides.get(item.id) : !!auto.get(item.id)));
  return usedMap;
}
function poleLine(coords, properties) { return {type: 'Feature', geometry: {type: 'LineString', coordinates: coords}, properties}; }
function poleDot(item, used) {
  return {type: 'Feature', geometry: {type: 'Point', coordinates: [item.lon, item.lat]},
    properties: {kind: 'pole', index: item.id, _name: t('poles.pole') + ' ' + item.id, _group: t(used ? 'poles.used' : 'poles.unused'),
      _color: used ? POLE_COLOR.used : POLE_COLOR.unused, _width: 1}};
}

// Draws the features and wires the clicks: Leaflet layers are rebuilt on every show.
// The icon of each pole layer in the layers panel, by its translation key.
const POLE_ICONS = {cables: 'route', removed: 'x', original: 'route', adjusted: 'move', as_drawn: 'route', dropped: 'x', used: 'circle-check', unused: 'x', cities: 'map'};
function poleShow(features, groupNames, fit) {
  polView.icons = Object.fromEntries(Object.entries(POLE_ICONS).map(([key, ic]) => [t('poles.' + key), ic]));
  polView.noFit = new Set([t('poles.cities')]);
  const groups = groupNames.map(name => ({name, count: features.filter(feature => feature.properties._group === name).length, kinds: {}}));
  polView.show({type: 'FeatureCollection', features}, groups, {fit: fit && features.length > 0});
  if (polView.layers) polView.layers.forEach(layer => layer.on('click', event => poleClick(event.layer.feature)));
}
const POLE_CITY = '#8b5cf6';
function poleCityFeatures() {
  if (pole.cities.length < 2) return [];
  return pole.cities.filter(city => city.outline.length).map(city => {
    const kept = pole.chosen.has(city.code);
    return {type: 'Feature', geometry: {type: 'Polygon', coordinates: city.outline},
      properties: {kind: 'city', index: city.code, _name: city.name + (city.uf ? ' - ' + city.uf : ''), _group: t('poles.cities'),
        _color: kept ? POLE_CITY : POLE_COLOR.grey, _width: kept ? 2 : 1, _fill_opacity: kept ? .07 : 0}};
  });
}
function poleDrawCables(fit) {
  const features = poleCityFeatures();
  features.push(...pole.lines.map((coords, index) => {
    const removed = pole.removed.has(index);
    return poleLine(coords, {kind: 'cable', index, _name: pole.names[index] || '', _group: t(removed ? 'poles.removed' : 'poles.cables'),
      _color: removed ? POLE_COLOR.grey : POLE_COLOR.cable, _width: 2});
  }));
  poleShow(features, [t('poles.cables'), t('poles.removed'), ...(pole.cities.length > 1 ? [t('poles.cities')] : [])], fit);
}
// A cable kept as drawn shows only its original line, in blue; an aligned one the grey original
// under the orange aligned line. A click on either switches it.
function poleDrawAlign(fit) {
  const features = [];
  pole.kept.forEach((index, position) => {
    if (pole.asDrawn.has(position) || pole.off.has(position)) return;
    features.push(poleLine(pole.lines[index], {kind: 'original', index: position, _name: pole.names[index] || '',
      _group: t('poles.original'), _color: POLE_COLOR.grey, _width: 1.5}));
  });
  pole.kept.forEach((index, position) => {
    const dropped = pole.off.has(position), asDrawn = pole.asDrawn.has(position);
    const group = dropped ? 'poles.dropped' : asDrawn ? 'poles.as_drawn' : 'poles.adjusted';
    features.push(poleLine(poleAt(position), {kind: 'adjusted', index: position, _name: pole.names[index] || '', _group: t(group),
      _color: dropped ? POLE_COLOR.grey : asDrawn ? POLE_COLOR.cable : POLE_COLOR.orange, _width: 3}));
  });
  poleShow(features, [t('poles.original'), t('poles.adjusted'), t('poles.as_drawn'), t('poles.dropped')], fit);
  const all = pole.kept.length > 0 && pole.kept.every((index, position) => pole.asDrawn.has(position) || pole.off.has(position));
  $('#poles-revert-all span').textContent = t(all ? 'poles.align_all' : 'poles.revert_all');
}
function poleDrawLinked(fit) {
  const verify = pole.stage === 5;
  const usedMap = poleUsedMap();
  const features = poleFinalLines().map((coords, index) => poleLine(coords, {kind: 'cable', index, _name: '',
    _group: t(verify ? 'poles.cables' : 'poles.adjusted'), _color: verify ? POLE_COLOR.grey : POLE_COLOR.orange,
    _width: pole.anchorPending === index || pole.anchors.has(index) ? 5 : 2.5}));
  pole.poles.forEach(item => features.push(poleDot(item, usedMap.get(item.id))));
  poleShow(features, [t(verify ? 'poles.cables' : 'poles.adjusted'), t('poles.used'), t('poles.unused')], fit);
}

// Redraws the stage. `fit` frames the drawing; clicks pass false so the view stays where it is.
function poleRefresh(fit) {
  if (pole.lines.length) {
    if (pole.stage <= 2) poleDrawCables(fit);
    else if (pole.stage === 3) poleDrawAlign(fit);
    else if (pole.snapped.length) poleDrawLinked(fit);
  }
  poleInfo();
}
function poleInfo() {
  const stage = pole.stage;
  let text = '';
  if (stage === 1 && pole.lines.length) text = t('poles.info_loaded', {cables: poleNumber(pole.lines.length), poles: poleNumber(pole.poles.length)});
  if (stage === 2) text = t('poles.info_cables', {kept: poleNumber(poleKeptIndexes().length), removed: poleNumber(pole.removed.size)}) +
    (pole.cities.length > 1 ? ' · ' + t('poles.info_poles', {poles: poleNumber(pole.poles.length)}) : '');
  if (stage === 3) text = t('poles.info_streets', {streets: poleNumber(pole.streets), dropped: poleNumber(pole.off.size)}) +
    ' · ' + t('poles.info_as_drawn', {n: poleNumber(pole.asDrawn.size)});
  if (stage === 4 && pole.anchorMode) {
    text = pole.anchorPending != null ? t('poles.anchor_pending') : t('poles.anchor_on', {linked: poleNumber(pole.anchors.size)});
  } else if (stage >= 4 && pole.verdicts.length) {
    const usedMap = poleUsedMap();
    const used = [...usedMap.values()].filter(Boolean).length;
    text = t('poles.info_link', {used: poleNumber(used), unused: poleNumber(usedMap.size - used), bare: poleNumber(pole.bare)});
  }
  $('#poles-info').textContent = text;
  $$('#poles-steps li').forEach((item, position) => {
    item.querySelector('.n').classList.toggle('y', position + 1 <= stage);
    if (position + 1 === stage) item.setAttribute('aria-current', 'step');
    else item.removeAttribute('aria-current');
  });
  $('#poles-fix').classList.toggle('on', pole.fixing);
  $('#poles-anchor').classList.toggle('on', pole.anchorMode);
}
function poleGo(stage) {
  pole.stage = stage;
  if (stage !== 3) pole.fixing = false;
  if (stage !== 4) { pole.anchorMode = false; pole.anchorPending = null; }
  POLE_SECTIONS.forEach((id, position) => { $('#' + id).style.display = position + 1 === stage ? '' : 'none'; });
  poleRefresh(true);
}

// Clicks on the map, by what was clicked and the stage.
function poleClick(feature) {
  if (!feature) return;
  const kind = feature.properties.kind, index = feature.properties.index;
  if (pole.stage === 2 && kind === 'cable') {
    if (pole.removed.has(index)) pole.removed.delete(index);
    else { pole.removed.add(index); pole.undo.push([index]); }
    return poleRefresh(false);
  }
  if (pole.stage === 3 && pole.fixing && kind === 'adjusted') {
    // The cable indexes change when a cable is dropped: the links made so far no longer apply.
    pole.anchors.clear(); pole.anchorPending = null;
    if (pole.off.has(index)) pole.off.delete(index); else pole.off.add(index);
    return poleRefresh(false);
  }
  if (pole.stage === 3 && !pole.fixing && (kind === 'adjusted' || kind === 'original') && !pole.off.has(index)) {
    // Through hills or woods there is no street to follow: that cable stays as it was drawn.
    if (pole.asDrawn.has(index)) pole.asDrawn.delete(index); else pole.asDrawn.add(index);
    return poleRefresh(false);
  }
  if (pole.stage === 4 && pole.anchorMode) {
    // A wire is picked, then the pole it hangs from. Picking a linked wire again unlinks it.
    if (kind === 'cable') {
      if (pole.anchors.has(index)) pole.anchors.delete(index);
      else pole.anchorPending = pole.anchorPending === index ? null : index;
      return poleRefresh(false);
    }
    if (kind === 'pole' && pole.anchorPending != null) {
      pole.anchors.set(pole.anchorPending, index);
      pole.anchorPending = null;
      return poleRefresh(false);
    }
    return;
  }
  if ((pole.stage === 4 || pole.stage === 5) && kind === 'pole') {
    pole.overrides.set(index, !poleUsedMap().get(index));
    poleRefresh(false);
  }
}
async function poleSnap(offset) {
  const kept = poleKeptIndexes();
  const j = await api('poles/snap', {lines: kept.map(index => pole.lines[index]), offset_m: offset});
  // Centring again keeps the cables kept as drawn or dropped; new cables start over.
  const same = kept.length === pole.kept.length && kept.every((index, position) => pole.kept[position] === index);
  Object.assign(pole, {kept, snapped: j.lines, streets: j.streets, aligned: true, fixing: false, verdicts: [], bare: 0, overrides: new Map(),
    off: same ? pole.off : new Set(), asDrawn: same && pole.aligned ? pole.asDrawn : new Set(),
    anchors: new Map(), anchorMode: false, anchorPending: null});
}
// Skips aligning: every cable stays as drawn.
function poleKeepAsDrawn() {
  const kept = poleKeptIndexes();
  Object.assign(pole, {kept, snapped: kept.map(index => pole.lines[index]), streets: 0, aligned: false, off: new Set(),
    asDrawn: new Set(kept.map((index, position) => position)), fixing: false, verdicts: [], bare: 0, overrides: new Map(),
    anchors: new Map(), anchorMode: false, anchorPending: null});
}

// The towns: only the poles in the kept towns, and the cables cut at their limits.
function poleCitiesList() {
  const box = $('#poles-cities');
  box.hidden = pole.cities.length < 2;
  if (box.hidden) return;
  $('#poles-cities-list').innerHTML = pole.cities.map(city =>
    `<label class="check"><input type="checkbox" data-city="${city.code}" ${pole.chosen.has(city.code) ? 'checked' : ''}>` +
    `<span>${esc(city.name)}${city.uf ? ' - ' + esc(city.uf) : ''} <span class="muted">· ${esc(t('poles.city_poles', {n: poleNumber(city.poles)}))}</span></span></label>`).join('');
  $$('#poles-cities-list input').forEach(input => input.onchange = () => {
    const code = Number(input.dataset.city), chosen = new Set(pole.chosen);
    if (input.checked) chosen.add(code); else chosen.delete(code);
    poleChooseCities(chosen);
  });
}
async function poleChooseCities(chosen) {
  if (!chosen.size) { toast(t('err.NO_CITY'), true); return poleCitiesList(); }
  const all = pole.cities.every(city => chosen.has(city.code));
  let lines = pole.all.lines, names = pole.all.names;
  if (!all) {
    try {
      const j = await api('poles/clip', {lines: pole.all.lines, cities: [...chosen]});
      lines = j.pieces.map(piece => piece.coords);
      names = j.pieces.map(piece => pole.all.names[piece.source] || '');
    } catch (e) { toast(e.message, true); return poleCitiesList(); }
  }
  const poles = all ? pole.all.poles : pole.all.poles.filter(item => chosen.has(item.mun));
  Object.assign(pole, {chosen, lines, names, poles, removed: new Set(), undo: [], kept: [], snapped: [], off: new Set(), asDrawn: new Set(),
    verdicts: [], bare: 0, overrides: new Map(), anchors: new Map()});
  poleCitiesList();
  poleRefresh(true);
}

// Stage 1: load
// The load request stays open until the poles are read, so the bar asks the server how far it got.
function showPoleProgress() {
  const bar = $('#poles-progress'), text = $('#poles-progress-text'), pct = $('#poles-progress-pct'), fill = $('#poles-progress-fill');
  let stopped = false;
  const tick = async () => {
    let p;
    try { p = await api('poles/progress', {}); } catch (e) { return; }
    if (stopped) return;
    text.textContent = p.stage ? t('poles.progress.' + p.stage) : t('poles.progress.start');
    if (p.total > 0) {
      const share = Math.min(1, p.done / p.total);
      fill.classList.remove('indet'); fill.style.width = (share * 100).toFixed(1) + '%';
      pct.textContent = Math.floor(share * 100) + '%';
    } else {
      fill.classList.add('indet'); fill.style.width = ''; pct.textContent = '';
    }
  };
  bar.hidden = false;
  tick();
  const timer = setInterval(tick, 300);
  return () => {
    stopped = true; clearInterval(timer); bar.hidden = true;
    fill.classList.remove('indet'); fill.style.width = '0%'; pct.textContent = '';
  };
}

$('#poles-load').onclick = click => busy(click.currentTarget, async () => {
  if (!files['poles-cables']) throw new Error(t('err.NO_FILE'));
  const stop = showPoleProgress();
  let j;
  try { j = await api('poles/load', {cables: files['poles-cables']}); } finally { stop(); }
  const cities = j.cities || [];
  Object.assign(pole, {all: {lines: j.lines, names: j.names || [], poles: j.poles}, cities, chosen: new Set(cities.map(city => city.code)),
    lines: j.lines, names: j.names || [], poles: j.poles, removed: new Set(), undo: [], kept: [], snapped: [],
    streets: 0, off: new Set(), asDrawn: new Set(), aligned: false, fixing: false, verdicts: [], bare: 0, overrides: new Map(),
    anchors: new Map(), anchorMode: false, anchorPending: null});
  poleCitiesList();
  poleGo(2);
});
// Stage 2: cables to remove
$('#poles-filter-go').onclick = () => {
  const prefix = $('#poles-filter').value.trim().toLowerCase();
  if (!prefix) return;
  const hits = poleKeptIndexes().filter(index => String(pole.names[index] || '').toLowerCase().startsWith(prefix));
  if (!hits.length) return toast(t('poles.no_match'), true);
  hits.forEach(index => pole.removed.add(index));
  pole.undo.push(hits);
  poleRefresh(false);
};
$('#poles-undo').onclick = () => {
  const batch = pole.undo.pop();
  if (!batch) return;
  batch.forEach(index => pole.removed.delete(index));
  poleRefresh(false);
};
$('#poles-cities-all').onclick = () => {
  const every = pole.cities.every(city => pole.chosen.has(city.code));
  if (!every) poleChooseCities(new Set(pole.cities.map(city => city.code)));
};
$('#poles-s2-back').onclick = () => poleGo(1);
$('#poles-align').onclick = click => busy(click.currentTarget, async () => { await poleSnap(null); poleGo(3); });
$('#poles-asis').onclick = () => { poleKeepAsDrawn(); poleGo(4); };
// Stage 3: check the aligned cables
$('#poles-fix').onclick = () => { pole.fixing = !pole.fixing; poleRefresh(false); };
$('#poles-center').onclick = click => busy(click.currentTarget, async () => { await poleSnap(0); poleRefresh(true); });
$('#poles-revert-all').onclick = () => {
  const open = pole.kept.map((index, position) => position).filter(position => !pole.off.has(position));
  const all = open.length > 0 && open.every(position => pole.asDrawn.has(position));
  pole.asDrawn = all ? new Set() : new Set(open);
  pole.anchors.clear(); pole.anchorPending = null;
  poleRefresh(false);
};
$('#poles-s3-back').onclick = () => poleGo(2);
$('#poles-ok').onclick = () => poleGo(4);
// Stage 4: link the poles
$('#poles-s4-back').onclick = () => poleGo(pole.aligned ? 3 : 2);
$('#poles-anchor').onclick = () => {
  pole.anchorMode = !pole.anchorMode; pole.anchorPending = null;
  poleRefresh(false);
};
$('#poles-link').onclick = click => busy(click.currentTarget, async () => {
  const anchors = [...pole.anchors].map(([cable, id]) => ({cable, pole: id}));
  const j = await api('poles/link', {lines: poleFinalLines(), poles: pole.poles, anchors,
    reach_m: Number($('#poles-tol').value) || 30});
  Object.assign(pole, {verdicts: j.verdicts, bare: j.bare_m, overrides: new Map()});
  poleRefresh(true);
});
$('#poles-confirm').onclick = () => {
  if (!pole.verdicts.length) return toast(t('poles.need_link'), true);
  poleGo(5);
};
// Stage 5: verify and export
$('#poles-s5-back').onclick = () => poleGo(4);
$('#poles-export').onclick = click => busy(click.currentTarget, async () => {
  const usedMap = poleUsedMap();
  const verdicts = pole.verdicts.map(verdict => ({id: verdict.id, used: usedMap.get(verdict.id) ?? false, cable_distance_m: verdict.cable_distance_m}));
  const j = await api('poles/export', {poles: pole.poles, verdicts});
  offerDownload('#poles-res', j.file);
});

// ================================================================== Presentations
let placeholders = [], columns = [];
function checkPlaceholders() {
  if (!placeholders.length) return;
  const cols = new Set([...columns.map(c => c.toLowerCase()), '_n', 'total_items', 'total_itens']);
  $('#ppt-ph').innerHTML = `<p class="muted" style="margin-top:10px">${esc(t(columns.length ? 'ppt.ph_check' : 'ppt.ph'))}</p><div class="chips">` +
    placeholders.map(m => `<span class="chip ${columns.length && !cols.has(m.toLowerCase()) ? 'bad' : 'on'}">{{${esc(m)}}}</span>`).join('') + '</div>';
}
dropzone('ppt-template', async a => {
  const j = await api('slides/info', {template: a});
  placeholders = j.placeholders;
  $('#ppt-slide').innerHTML = Array.from({length: j.slides}, (_, i) => `<option value="${i + 1}" ${i === Math.min(1, j.slides - 1) ? 'selected' : ''}>${i + 1}</option>`).join('');
  if (!placeholders.length) $('#ppt-ph').innerHTML = `<div class="log"><div class="err">${esc(t('ppt.no_ph'))}</div></div>`;
  checkPlaceholders();
});
dropzone('ppt-data', async a => {
  const j = await api('data/info', {data: a});
  columns = j.columns;
  $('#ppt-cols').innerHTML = `<p class="muted" style="margin-top:10px">${esc(t('ppt.rows', {n: j.rows}))}</p><div class="chips">` + columns.map(c => `<span class="chip">${esc(c)}</span>`).join('') + '</div>';
  checkPlaceholders();
});
$$('[name=ppt-mode]').forEach(r => r.onchange = () => {
  const rep = $('[name=ppt-mode]:checked').value === 'rep';
  $('#ppt-op-rep').style.display = rep ? '' : 'none'; $('#ppt-op-many').style.display = rep ? 'none' : '';
});
$('#ppt-go').onclick = e => busy(e.currentTarget, async () => {
  if (!files['ppt-template']) throw new Error(t('ppt.need_template'));
  if (!files['ppt-data']) throw new Error(t('ppt.need_data'));
  const rep = $('[name=ppt-mode]:checked').value === 'rep';
  const j = await api('slides', {template: files['ppt-template'], data: files['ppt-data'], repeat_slide: rep ? +$('#ppt-slide').value : 0, name: $('#ppt-name').value});
  const list = j.files.length > 6 ? [...j.files.slice(0, 5), t('ppt.more', {n: j.files.length - 5})] : j.files;
  $('#ppt-log').innerHTML = `<div class="ok">${esc(rep ? t('ppt.done_rep', {n: j.count}) : t('ppt.done_many', {n: j.count}))}</div>` + list.map(f => `<div>${esc(f)}</div>`).join('');
  offerDownload('#ppt-res', j.file);
});
rerenders.push(checkPlaceholders);

// ================================================================== Tools
const coordTable = rows => `<table style="margin-top:14px"><tr><th>Datum</th><th>Lat / Lon</th><th>UTM</th><th>EPSG</th></tr>` +
  rows.map(l => `<tr><td><b>${esc(l.datum)}</b></td><td>${l.lat}<br>${l.lon}</td><td>${esc(l.utm)}</td><td>${l.epsg}</td></tr>`).join('') + '</table>';
const mapsLink = (lat, lon) => `<p class="muted"><a href="https://maps.google.com/?q=${lat},${lon}" target="_blank">${esc(t('tools.open_maps'))} ↗</a></p>`;
$('#co-go').onclick = e => busy(e.currentTarget, async () => {
  const j = await api('coord', {text: $('#co-text').value, datum: $('#co-datum').value,
    recent: recent(), timezone: Intl.DateTimeFormat().resolvedOptions().timeZone});
  $('#co-res').innerHTML = (j.zone_step ? `<p class="muted" style="margin-top:14px">${stepText(j.zone_step)}</p>` : '') +
    coordTable(j.rows) + mapsLink(j.rows[0].lat, j.rows[0].lon);
});
$('#co-text').onkeydown = e => e.key === 'Enter' && $('#co-go').click();
async function geocodeShow(address) {
  const j = await api('geocode', {address});
  $('#ge-res').innerHTML = `<p class="muted" style="margin-top:14px">${esc(j.place.label)}</p>` + coordTable(j.rows) + mapsLink(j.place.lat, j.place.lon);
}
$('#ge-go').onclick = e => busy(e.currentTarget, () => geocodeShow($('#ge-address').value));
autocomplete($('#ge-address'), $('#ge-ac'), p => geocodeShow(p.label).catch(err => toast(err.message, true)));
$('#ge-address').addEventListener('keydown', e => e.key === 'Enter' && $('#ge-go').click());

dropzone('qt-drop');
$('#qt-go').onclick = e => busy(e.currentTarget, async () => {
  if (!files['qt-drop']) throw new Error(t('err.NO_FILE'));
  const j = await api('takeoff', {file: files['qt-drop'], scale: +$('#qt-scale').value || null});
  const n = v => v ? v.toLocaleString(LANG === 'pt' ? 'pt-BR' : 'en', {maximumFractionDigits: 2}) : '';
  $('#qt-res').innerHTML = `<table style="margin-top:14px"><tr><th>${esc(t('tools.layer'))}</th><th>${esc(t('tools.block'))}</th><th class="num">${esc(t('tools.count'))}</th><th class="num">${esc(t('tools.length'))}</th><th class="num">${esc(t('tools.area'))}</th></tr>` +
    j.rows.map(r => `<tr><td>${esc(r.layer)}</td><td>${esc(r.block)}</td><td class="num">${r.count}</td><td class="num">${n(r.length_m)}</td><td class="num">${n(r.area_m2)}</td></tr>`).join('') + '</table>';
  const b = document.createElement('button'); b.className = 'btn sec sm'; b.style.marginTop = '12px'; b.textContent = t('tools.csv');
  b.onclick = () => save(j.file); $('#qt-res').appendChild(b);
});

const ptView = new Viewer('pt-map');
dropzone('pt-drop', async a => {
  const j = await api('data/info', {data: a});
  const opts = (sel, none) => (none ? `<option value="">${esc(none)}</option>` : '') + j.columns.map(c => `<option ${c === sel ? 'selected' : ''}>${esc(c)}</option>`).join('');
  const find = re => j.columns.find(c => re.test(c)) || '';
  $('#pt-op').style.display = '';
  const reE = /^(e|x|este|leste|east|easting|utm_?e|coord_?e)$/i, reN = /^(n|y|norte|north|northing|utm_?n|coord_?n)$/i;
  const utm = !find(/^lat/i) && find(reE);
  $('#pt-type').value = utm ? 'utm' : 'geo'; ptType();
  $('#pt-a').innerHTML = opts(utm ? find(reE) : find(/^lat/i));
  $('#pt-b').innerHTML = opts(utm ? find(reN) : find(/^(lon|lng|long)/i));
  $('#pt-name').innerHTML = opts(find(/^(nome|name|id|codigo|código|code)$/i), t('tools.row_number'));
  $('#pt-group').innerHTML = opts('', t('tools.no_group'));
});
function ptType() {
  const utm = $('#pt-type').value === 'utm';
  $('#pt-utm').style.display = utm ? '' : 'none';
  $('#pt-la').textContent = t(utm ? 'tools.col_e' : 'tools.col_lat');
  $('#pt-lb').textContent = t(utm ? 'tools.col_n' : 'tools.col_lon');
}
$('#pt-type').onchange = ptType;
$('#pt-go').onclick = e => busy(e.currentTarget, async () => {
  if (!files['pt-drop']) throw new Error(t('err.NO_FILE'));
  const utm = $('#pt-type').value === 'utm';
  const j = await api('points', {file: files['pt-drop'], col_a: $('#pt-a').value, col_b: $('#pt-b').value,
    utm, zone: utm ? $('#pt-zone').value : '', hemisphere: utm ? $('#pt-hem').value : '', datum: $('#pt-datum').value, name: $('#pt-name').value, group_by: $('#pt-group').value,
    recent: recent(), timezone: Intl.DateTimeFormat().resolvedOptions().timeZone});
  $('#pt-log').innerHTML = `<div class="ok">${esc(j.message)}${j.zone_step ? `<br><small>${stepText(j.zone_step)}</small>` : ''}</div>`;
  $('#pt-map').style.display = '';
  ptView.show(j.geojson, j.groups);
  offerDownload('#pt-res', j.file);
});
rerenders.push(() => $('#pt-op').style.display !== 'none' && ptType());

// ------------------------------------------------------------------ quit + start
$('#quit').onclick = async () => {
  if (!confirm(t('side.quit_confirm'))) return;
  try { await api('quit'); } catch (e) { /* server already gone */ }
  document.body.innerHTML = `<div style="margin:auto;text-align:center;color:var(--muted);font:600 15px var(--f-head);text-transform:uppercase;letter-spacing:.1em">${esc(t('side.closed'))}</div>`;
};

// ------------------------------------------------------------------ settings drawer
function setSetting(k, v) {
  settings[k] = v;
  store.set('settings', settings);
  if (k === 'lang') { LANG = v === 'system' ? sysLang() : v; applyI18n(); }
  if (['theme', 'density', 'labels', 'coords', 'glass'].includes(k)) applyLook();
  if (k === 'basemap') Object.values(viewers).forEach(w => w.map && w.setBase(v));
  if (['datum', 'online', 'texts', 'step'].includes(k)) applyDrawingDefaults();
  paintSettings();
}
// Defaults for every new drawing; the CAD options can still override them per drawing.
function applyDrawingDefaults() {
  $('#cad-datum').value = settings.datum;
  $('#cad-online').checked = settings.online;
  $('#cad-skiptx').checked = !settings.texts;
  $('#adj-step').value = settings.step;
}
function paintSettings() {
  $$('#settings select').forEach(el => { el.value = String(settings[el.id.slice(4)]); });
  $$('#settings .switch input').forEach(el => { el.checked = !!settings[el.id.slice(4)]; });
  $$('#settings .seg').forEach(g => g.querySelectorAll('button').forEach(b => {
    const on = b.dataset.v === settings[g.id.slice(4)];
    b.classList.toggle('on', on); b.setAttribute('aria-checked', on);
  }));
  const saved = store.get('recent', []).length, opened = store.get('files', []).length;
  $('#set-saved-n').textContent = t('set.saved_n', {n: saved}) + (opened ? ' · ' + t('set.files_n', {n: opened}) : '');
  $('#set-clear').disabled = !saved && !opened;
}
$$('#settings select').forEach(el => el.onchange = () => setSetting(el.id.slice(4), el.value));
$$('#settings .switch input').forEach(el => el.onchange = () => setSetting(el.id.slice(4), el.checked));
$$('#settings .seg button').forEach(b => { b.setAttribute('role', 'radio'); b.onclick = () => setSetting(b.parentElement.id.slice(4), b.dataset.v); });
$('#set-clear').onclick = () => {
  ['recent', 'files'].forEach(k => { try { localStorage.removeItem('projetista.' + k); } catch (e) { /* private mode */ } });
  $$('.drop').forEach(d => d._recent && d._recent());
  paintSettings(); toast(t('set.cleared'));
};
$('#set-reset').onclick = () => {
  if (!confirm(t('set.reset_confirm'))) return;
  ['settings', 'recent', 'files', 'layers_collapsed'].forEach(k => { try { localStorage.removeItem('projetista.' + k); } catch (e) { /* private mode */ } });
  location.reload();
};
const settingsOpen = () => document.documentElement.classList.contains('settings-open');
function openSettings(open) {
  document.documentElement.classList.toggle('settings-open', open);
  $('#settings').setAttribute('aria-hidden', String(!open));
  if (open) { paintSettings(); setTimeout(() => $('#settings-close').focus(), 60); } else $('#settings-btn').focus();
}
$('#settings-btn').onclick = () => openSettings(!settingsOpen());
$('#settings-close').onclick = () => openSettings(false);
$('#settings-scrim').onclick = () => openSettings(false);
document.addEventListener('keydown', e => {
  if (e.key === 'Escape' && settingsOpen()) { e.stopImmediatePropagation(); openSettings(false); }
}, true);
rerenders.push(paintSettings);

// Hide or show the floating panel to see the whole map.
$$('.panel-toggle').forEach(b => b.onclick = () => {
  b.parentElement.classList.toggle('collapsed');
  setTimeout(() => Object.values(viewers).forEach(v => v.map && v.map.invalidateSize()), 320);
});

// ------------------------------------------------------------------ keyboard
const OPENS = {cad: 'cad-drop', edit: 'edit-drop', map: 'map-drop', poles: 'poles-cables', ppt: 'ppt-template'};
const SAVES = {edit: '#edit-go', map: '#map-go', ppt: '#ppt-go'};
$$('[data-open]').forEach(b => b.onclick = () => document.getElementById(b.dataset.open).click());
document.addEventListener('keydown', e => {
  if (settingsOpen() || e.altKey) return;
  const screen = current(), view = Object.values(viewers).find(v => v.map && v.el.closest('.screen').id === screen && v.el.offsetParent);
  const typing = /^(INPUT|SELECT|TEXTAREA)$/.test(document.activeElement.tagName) && !/^(checkbox|radio|range|color)$/.test(document.activeElement.type);
  const key = e.key.toLowerCase();
  let run = null;
  if (e.ctrlKey || e.metaKey) {
    if (key === 'o' && OPENS[screen]) run = () => document.getElementById(OPENS[screen]).click();
    else if (key === 's') run = () => {
      if (screen !== 'cad') return SAVES[screen] && $(SAVES[screen]).click();
      if (cad.adjusting) $('#adj-apply').click(); else if (cad.res) save(cad.res.file);
    };
    else if (key === 'f' && view) run = () => view.openSearch(true);
    else if (key === 'z' && screen === 'cad' && cad.adjusting && !typing) run = undoAdjust;
    else if (/^[1-6]$/.test(key)) run = () => show($$('nav button')[key - 1].dataset.t);
  } else if (view && key === 'escape') {
    if (view.measuring) run = () => view.measure(false);
    else if (screen === 'cad' && cad.matching) run = () => { cad.matching = cad.pending = null; paintMatch(); };
  } else if (view && !typing) {
    if (key === 'f') run = () => view.fit();
    if (key === 'm') run = () => view.measure(!view.measuring);
    if (key === 'enter' && view.measuring) run = view.measuring.end;
  }
  if (run) { e.preventDefault(); if (!e.repeat || key === 'z') run(); }
});

applyDrawingDefaults();
paintIcons();
applyI18n();
paintVersion();
