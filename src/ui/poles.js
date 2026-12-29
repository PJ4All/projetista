// SPDX-License-Identifier: GPL-3.0-or-later
// Poles: cables on their streets and the poles they hang from.
//
// The page keeps only what the user decided (`pole.edit`). After every decision the whole project
// is worked out again by Rust (`poles/solve`), so undo and redo are the earlier or later decisions
// sent once more, and a saved project is the file it came from plus the decisions.
'use strict';

const polView = new Viewer('poles-map');
polView.blocked = () => true; // clicks belong to the tools below, not to the attribute popup
const POLE_COLOR = {cable: '#ff6a2b', drawn: '#3b82f6', original: '#cbd5e1', used: '#22c55e', unused: '#94a3b8', city: '#8b5cf6'};
const POLE_TOOLS = {select: 'v', pull: 'p', move: 'g', add: 'a', draw: 'd'};
const POLE_OPTIONS = {kerb: true, reach: 30, span: 45, share: 1, path: 'street', unused: true, original: false,
  format: 'kmz', out_unused: true, out_drawn: false};
const newEdit = () => ({cities: null, cables: {}, poles: {}, added: [], routes: [], options: {...POLE_OPTIONS}});
const pole = {
  source: null,          // {file, lines, names, poles, cities}: only gains the poles of the places drawn on
  title: '', edit: newEdit(), undo: [], redo: [],
  cables: [],            // the cables of the kept cities: {key, name, coords}
  solved: null,          // the answer to `edit`, one entry for each cable of `active()`
  shown: [],             // the cables behind `solved.cables`, in its order
  places: new Map(),     // pole ID -> {id, lon, lat, used, cables, registered, ...} as drawn now
  tool: 'select', cable: null, pole: null, tab: 'cables', working: false, priced: -1,
};
const poleClone = value => JSON.parse(JSON.stringify(value));
const poleNumber = (value, digits = 0) => Number(value).toLocaleString(LANG === 'pt' ? 'pt-BR' : 'en', {maximumFractionDigits: digits});
const poleMetres = value => value >= 1000 ? routeMetres(value) : metric(value >= 100 ? Math.round(value) : value, 'm', 'km', 1000);
const cableEdit = key => pole.edit.cables[key] || {};
const cableName = cable => cableEdit(cable.key).name || cable.name;
const cableColor = cable => cableEdit(cable.key).color || (cableEdit(cable.key).drawn ? POLE_COLOR.drawn : POLE_COLOR.cable);
// A cable that goes up a street and back passes by the same pole twice: it is one pole.
const cableHung = at => new Set(pole.solved.cables[at].poles).size;
const cablePath = at => pole.solved.cables[at][pole.edit.options.path === 'poles' ? 'strung' : 'line'];
const poleLabel = item => (pole.edit.poles[item.id] || {}).name || item.id;

// ------------------------------------------------------------------ the project
async function poleStart(source, title, edit) {
  drawing.covered = []; drawClear();
  Object.assign(checkWalk, {on: false, id: null});
  Object.assign(pole, {source, title, edit: edit || newEdit(), undo: [], redo: [], cable: null, pole: null, solved: null, tab: 'cables'});
  // A project saved by an older version may lack the newer options.
  pole.edit.options = {...POLE_OPTIONS, ...pole.edit.options};
  await poleCut();
  poleTool('select');
  await poleSolve(true);
}
function poleClose() {
  drawing.covered = []; drawClear(); poleTool('select');
  Object.assign(checkWalk, {on: false, id: null});
  Object.assign(pole, {source: null, edit: newEdit(), undo: [], redo: [], solved: null, shown: [], cables: [], places: new Map(), cable: null, pole: null});
  polView.map && polView.map.closePopup();
  if (polView.map) { polView.show({type: 'FeatureCollection', features: []}, [], {fit: false}); polView.setHint(''); }
  poleMarks.clearLayers(); poleCosts.draw(null);
  polePaint();
  poleLast();
}
// The cables inside the cities that were kept. A cable that leaves a city and comes back gives
// several pieces, each with a key of its own.
const poleCuts = new Map();
async function poleCut() {
  await poleCutFile();
  // What was drawn here is kept whole.
  pole.cables = pole.cables.concat((pole.edit.routes || []).map(({key, name, coords}) => ({key, name, coords, drawnHere: true})));
}
async function poleCutFile() {
  const {source, edit} = pole;
  const plainCables = () => source.lines.map((coords, at) => ({key: String(at), name: source.names[at] || t('poles.unnamed', {n: at + 1}), coords}));
  if (!edit.cities || !source.lines.length) { pole.cables = plainCables(); return; }
  const wanted = [...edit.cities].sort().join();
  let pieces = poleCuts.get(source) && poleCuts.get(source)[wanted];
  if (!pieces) {
    pieces = (await api('poles/clip', {lines: source.lines, cities: edit.cities})).pieces;
    poleCuts.set(source, {...poleCuts.get(source), [wanted]: pieces});
  }
  const seen = {};
  pole.cables = pieces.map(({source: from, coords}) => {
    const n = seen[from] = (seen[from] || 0) + 1;
    return {key: n > 1 ? `${from}.${n}` : String(from), coords,
      name: (source.names[from] || t('poles.unnamed', {n: from + 1})) + (n > 1 ? ` (${n})` : '')};
  });
}
function polesNow() {
  const {source, edit} = pole;
  const inside = edit.cities && new Set([...edit.cities, ...(edit.routes || []).flatMap(route => route.cities)]);
  return source.poles.filter(item => !inside || inside.has(item.mun)).concat(edit.added)
    .filter(item => !(edit.poles[item.id] || {}).gone)
    .map(item => {
      const e = edit.poles[item.id] || {}, fixed = !!e.at || !!item.added;
      return {...item, lon: e.at ? e.at[0] : item.lon, lat: e.at ? e.at[1] : item.lat, fixed, banned: !!e.banned, seen: !!e.ok || !!(e.holds && !cableEdit(e.holds).gone)};
    });
}

// The boxes of the file beside the cables that are kept, in the order they are sent.
const BOX_NEAR_M = 60;
function boxesNow(shown) {
  return boxesOf(pole.source).filter(({at: [lon, lat]}) => {
    const k = 111195, w = k * Math.cos(lat * Math.PI / 180), xy = c => L.point((c[0] - lon) * w, (c[1] - lat) * k), here = L.point(0, 0);
    return shown.some(cable => cable.coords.some((c, i) => i && L.LineUtil.pointToSegmentDistance(here, xy(cable.coords[i - 1]), xy(c)) < BOX_NEAR_M));
  });
}

// Works the project out. Only the last request counts when several are waiting.
let poleTurn = 0;
async function poleSolve(fit) {
  const turn = ++poleTurn, {edit} = pole;
  const shown = pole.cables.filter(cable => !cableEdit(cable.key).gone), poles = polesNow();
  const boxes = prices.on ? boxesNow(shown) : [];
  pole.priced = priceTurn;
  pole.working = true; polePaintBusy();
  try {
    const answer = shown.length ? await api('poles/solve', {
      cables: shown.map(cable => ({coords: cable.coords, as_drawn: cableEdit(cable.key).drawn ?? !!cable.drawnHere, pulls: cableEdit(cable.key).pulls || []})),
      poles, kerb: edit.options.kerb, reach_m: edit.options.reach, span_m: edit.options.span, share: edit.options.share,
      price: priceSent(pole.source, {boxes, own: shown.map(cable => cableEdit(cable.key).fibres || 0), names: shown.map(cableName)}),
    }) : {cables: [], moved: [], issues: [], bare_m: 0};
    if (turn !== poleTurn) return false;
    const moved = new Map(answer.moved.map(item => [item.id, item])), users = new Map();
    answer.cables.forEach((cable, at) => cable.poles.forEach(id => {
      if (!users.has(id)) users.set(id, []);
      if (!users.get(id).includes(at)) users.get(id).push(at);
    }));
    const registered = new Map(pole.source.poles.map(item => [item.id, item]));
    pole.places = new Map(poles.map(item => {
      const at = moved.get(item.id) || item, first = registered.get(item.id);
      const away = first && (first.lon !== at.lon || first.lat !== at.lat);
      return [item.id, {...item, lon: at.lon, lat: at.lat, cables: users.get(item.id) || [], used: users.has(item.id),
        registered: away ? [first.lon, first.lat] : null}];
    }));
    Object.assign(pole, {solved: answer, shown, boxes});
    if (pole.cable !== null && !shown.some(cable => cable.key === pole.cable)) pole.cable = null;
    if (pole.pole !== null && !pole.places.has(pole.pole)) pole.pole = null;
    poleDraw(fit); polePaint(); poleKeep();
    return true;
  } finally {
    if (turn === poleTurn) { pole.working = false; polePaintBusy(); }
  }
}

// Changes the decisions: `change(edit)` edits a copy. Everything that goes through here can be undone.
async function poleEdit(change, {cut = false, fit = false, say = ''} = {}) {
  const before = pole.edit, next = poleClone(before);
  if (change(next) === false) return;
  const {undo, redo} = pole;
  Object.assign(pole, {edit: next, undo: [...undo.slice(-99), before], redo: []});
  await poleApply({cut, fit}, () => Object.assign(pole, {edit: before, undo, redo}));
  if (say) toast(say, false, {label: t('poles.undo'), run: poleUndo});
}
async function poleApply({cut, fit}, restore) {
  pole.working = true; polePaintBusy();
  try {
    if (cut) await poleCut();
    await poleSolve(fit);
  } catch (e) {
    restore();
    if (cut) await poleCut().catch(() => {});
    pole.working = false; polePaint(); toast(e.message, true);
  }
}
function poleStep(from, to) {
  if (!pole.source || !pole[from].length || pole.working) return;
  const before = {edit: pole.edit, undo: pole.undo, redo: pole.redo}, next = pole[from][pole[from].length - 1];
  Object.assign(pole, {[from]: pole[from].slice(0, -1), [to]: [...pole[to], pole.edit], edit: next});
  polView.map.closePopup();
  return poleApply({cut: ['cities', 'routes'].some(key => JSON.stringify(before.edit[key]) !== JSON.stringify(next[key])), fit: false}, () => Object.assign(pole, before));
}
const poleUndo = () => poleStep('undo', 'redo');
const poleRedo = () => poleStep('redo', 'undo');
const setCable = (edit, key, change) => { edit.cables[key] = {...edit.cables[key], ...change}; };
const setPole = (edit, id, change) => { edit.poles[id] = {...edit.poles[id], ...change}; };

// Kept on this computer after every change, so closing the app loses nothing.
let poleTimer;
const poleFile = () => ({projetista: 'poles', version: 1, title: pole.title, saved: new Date().toISOString(), source: pole.source, edit: pole.edit, prices: priceFile()});
function poleKeep() {
  clearTimeout(poleTimer);
  if (!settings.recent) return;
  poleTimer = setTimeout(() => pole.source && api('poles/keep', {project: poleFile()}).catch(() => {}), 1200);
}
// Clearing the history in Settings takes the kept project too.
async function poleForget() {
  clearTimeout(poleTimer);
  await api('poles/keep', {project: null}).catch(() => {});
  $('#poles-last').hidden = true;
}
const poleLast = () => paintLast('poles');
// The project a screen had when the app was closed, one click away.
async function paintLast(screen) {
  const box = $(`#${screen}-last`);
  let last = null;
  if (settings.recent) try { last = (await api('poles/last', {screen})).project; } catch (e) { /* none */ }
  box.hidden = !last;
  if (last) $(`#${screen}-last-name`).textContent = `${last.title} · ${new Date(last.saved).toLocaleString(localeNow(), {dateStyle: 'short', timeStyle: 'short'})}`;
}
const startSaved = project => {
  if (project.projetista === 'project') return routeStart(project);
  priceOpen(project.prices);
  return poleStart(project.source, project.title, project.edit);
};
async function openLast(screen) {
  const stop = showPoleProgress(screen);
  try {
    const {project} = await api('poles/last', {screen, whole: true});
    if (project) await startSaved(project);
  } catch (e) { savedFailed(screen, e); } finally { stop(); }
}
// A saved project opens on the screen it was made on, wherever the file was dropped.
async function openSaved(file, screen) {
  let stop = showPoleProgress(screen);
  status($(`#${screen}-status`), '', '');
  try {
    const {project} = await api('poles/open', {file});
    const home = project.projetista === 'project' ? 'project' : 'poles';
    if (home !== screen) { stop(); show(home); stop = showPoleProgress(screen = home); }
    await startSaved(project);
  } catch (e) { savedFailed(screen, e); } finally { stop(); }
}
function savedFailed(screen, e) {
  if (screen === 'project') { if (!routes.answer) routes.source = null; routePaint(); } else { if (!pole.solved) pole.source = null; polePaint(); }
  status($(`#${screen}-status`), 'warn', esc(e.message));
}

// ------------------------------------------------------------------ the map
const poleMarks = typeof L === 'undefined' ? {clearLayers() {}} : L.layerGroup(); // selection and drags, above the drawing
const lineFeature = (coords, name, group, color, width) => ({type: 'Feature', geometry: {type: 'LineString', coordinates: coords},
  properties: {_name: name, _group: group, _color: color, _width: width}});
function poleDraw(fit) {
  const {options} = pole.edit, features = [];
  if (pole.source.cities.length > 1) pole.source.cities.filter(city => city.outline.length).forEach(city => {
    const kept = !pole.edit.cities || pole.edit.cities.includes(city.code);
    features.push({type: 'Feature', geometry: {type: 'Polygon', coordinates: city.outline}, properties: {_name: city.name, _group: t('poles.cities'),
      _color: kept ? POLE_COLOR.city : POLE_COLOR.unused, _width: kept ? 2 : 1, _fill_opacity: kept ? .06 : 0}});
  });
  if (options.original) pole.shown.forEach(cable => features.push(lineFeature(cable.coords, cableName(cable), t('poles.original'), POLE_COLOR.original, 1.5)));
  pole.shown.forEach((cable, at) => features.push(lineFeature(cablePath(at), cableName(cable), t('poles.cables'), cableColor(cable), 3)));
  const dots = [...pole.places.values()].filter(item => item.used || options.unused);
  dots.sort((a, b) => a.used - b.used).forEach(item => features.push({type: 'Feature', geometry: {type: 'Point', coordinates: [item.lon, item.lat]},
    properties: {_name: poleLabel(item), _group: t(item.used ? 'poles.used' : 'poles.unused'), _color: item.used ? POLE_COLOR.used : POLE_COLOR.unused, _width: 1}}));
  polView.icons = {[t('poles.cables')]: 'route', [t('poles.original')]: 'route', [t('poles.used')]: 'circle-check', [t('poles.unused')]: 'map-pin', [t('poles.cities')]: 'map'};
  polView.noFit = new Set([t('poles.cities'), t('poles.unused')]);
  const groups = ['cables', 'used', 'unused', 'original', 'cities'].map(key => t('poles.' + key))
    .map(name => ({name, count: features.filter(f => f.properties._group === name).length, kinds: {}, color: (features.find(f => f.properties._group === name) || {properties: {}}).properties._color}))
    .filter(group => group.count);
  polView.show({type: 'FeatureCollection', features}, groups, {fit: !!fit && features.length > 0});
  // Unused poles are the background; used ones stand out.
  poleDots(true);
  poleMark();
  poleCosts.draw(pole.solved.cost);
}
const poleCosts = new CostMarks(polView);
// From far away thousands of unused poles only hide the city: they appear up close.
const POLE_CLOSE = 17;
const unusedShown = () => pole.edit.options.unused && polView.map.getZoom() >= POLE_CLOSE;
function poleDots(fresh) {
  if (!pole.solved || !polView.layers) return;
  const close = polView.map.getZoom() >= POLE_CLOSE, faint = polView.layers.get(t('poles.unused')), strong = polView.layers.get(t('poles.used'));
  if (!fresh && poleDots.close === close) return;
  poleDots.close = close;
  if (faint) {
    faint.setStyle({radius: 3.5, color: '#1e293b', opacity: .6, fillOpacity: .9});
    const show = close && !polView.isHidden(t('poles.unused'));
    if (show && !polView.map.hasLayer(faint)) { faint.addTo(polView.map); if (strong && polView.map.hasLayer(strong)) strong.bringToFront(); }
    if (!show) faint.remove();
  }
  if (strong) strong.setStyle(close ? {radius: 5.5, color: '#fff', opacity: 1, weight: 1.5} : {radius: 3, color: '#14532d', opacity: 1, weight: 1});
}
const latLng = ([lon, lat]) => L.latLng(lat, lon);
const MARK = {pane: 'tools', interactive: false};
// What is selected, over the drawing.
function poleMark() {
  if (!polView.map) return;
  poleMarks.addTo(polView.map).clearLayers();
  const at = pole.shown.findIndex(cable => cable.key === pole.cable);
  if (at >= 0) {
    const path = cablePath(at).map(latLng);
    poleMarks.addLayer(L.polyline(path, {...MARK, color: '#fff', weight: 8, opacity: .9}));
    poleMarks.addLayer(L.polyline(path, {...MARK, color: cableColor(pole.shown[at]), weight: 4}));
    [path[0], path[path.length - 1]].forEach(end => poleMarks.addLayer(L.circleMarker(end, {...MARK, radius: 6, color: cableColor(pole.shown[at]), weight: 3, fillColor: '#fff', fillOpacity: 1})));
  }
  // The poles cables were pulled through.
  pole.shown.forEach(cable => (cableEdit(cable.key).pulls || []).forEach(id => {
    const item = pole.places.get(id);
    if (item) poleMarks.addLayer(L.circleMarker([item.lat, item.lon], {...MARK, radius: 9, color: POLE_COLOR.cable, weight: 3, fill: false}));
  }));
  const chosen = pole.places.get(pole.pole);
  if (chosen) {
    poleMarks.addLayer(L.circleMarker([chosen.lat, chosen.lon], {...MARK, radius: 11, color: '#fff', weight: 3, fill: false}));
    if (chosen.registered) poleMarks.addLayer(L.polyline([latLng(chosen.registered), [chosen.lat, chosen.lon]], {...MARK, color: '#fff', weight: 2, dashArray: '4 4'}));
  }
  checkMarks();
}

// The closest pole or cable to a place of the screen, in pixels.
function poleNear(latlng, pixels) {
  const m = polView.map, p = m.latLngToContainerPoint(latlng), a = m.containerPointToLatLng([p.x - pixels, p.y + pixels]), b = m.containerPointToLatLng([p.x + pixels, p.y - pixels]);
  let best = null, gap = pixels;
  pole.places.forEach(item => {
    if (item.lat < a.lat || item.lat > b.lat || item.lon < a.lng || item.lon > b.lng || (!item.used && !unusedShown())) return;
    const d = m.latLngToContainerPoint([item.lat, item.lon]).distanceTo(p);
    if (d < gap) { gap = d; best = item; }
  });
  return best;
}
function cableNear(latlng, pixels, only = null) {
  const m = polView.map, p = m.latLngToContainerPoint(latlng);
  let best = null, gap = pixels;
  pole.shown.forEach((cable, at) => {
    if (only !== null && cable.key !== only) return;
    let before = null;
    cablePath(at).forEach((c, i) => {
      const q = m.latLngToContainerPoint([c[1], c[0]]);
      if (before) {
        const foot = L.LineUtil.closestPointOnSegment(p, before, q), d = foot.distanceTo(p);
        if (d < gap) { gap = d; best = {at, key: cable.key, segment: i, foot: m.containerPointToLatLng(foot)}; }
      }
      before = q;
    });
  });
  return best;
}

// ------------------------------------------------------------------ tools
function poleTool(tool) {
  if (tool === 'draw') checkStop();
  if (tool !== pole.tool) drawClear();
  pole.tool = tool;
  $$('#poles-tools [data-tool]').forEach(b => { b.classList.toggle('on', b.dataset.tool === tool); b.setAttribute('aria-pressed', String(b.dataset.tool === tool)); });
  drawPaint();
  if (!polView.map) return;
  polView.map.doubleClickZoom[tool === 'draw' ? 'disable' : 'enable']();
  if (tool === 'draw') drawView();
  polView.el.classList.toggle('picking', tool !== 'select' && !!pole.source);
  const cable = pole.shown.find(item => item.key === pole.cable);
  polView.setHint(!pole.source || tool === 'select' || tool === 'draw' ? '' : tool === 'pull' && cable ? t('poles.hint_pull_one', {name: cableName(cable)}) : t('poles.hint_' + tool));
  // Poles are needed to work on: come close enough to see them.
  if (tool !== 'select' && pole.source && polView.map.getZoom() < POLE_CLOSE) toast(t('poles.zoom_in'));
}
function poleSelect(kind, value) {
  pole.cable = kind === 'cable' ? value : pole.tool === 'pull' ? pole.cable : null;
  pole.pole = kind === 'pole' ? value : null;
  if (kind === 'cable') pole.tab = 'cables';
  poleMark(); polePaint();
  if (pole.tool === 'pull') poleTool('pull');
  if (kind === 'cable') { const row = $(`#poles-list [data-key="${value}"]`); if (row) row.scrollIntoView({block: 'nearest'}); }
}
// Sends a cable through a pole and on to its end.
async function polePull(id, key) {
  const item = pole.places.get(id);
  if (!item) return;
  key = key ?? pole.cable;
  if (key === null || !pole.shown.some(cable => cable.key === key)) {
    const near = cableNear(L.latLng(item.lat, item.lon), Infinity);
    if (!near) return;
    key = near.key;
  }
  const cable = pole.shown.find(other => other.key === key), at = pole.shown.indexOf(cable), before = pole.solved.cables[at].length_m;
  if ((cableEdit(key).pulls || []).includes(id)) return toast(t('poles.already', {name: cableName(cable)}));
  polView.map.closePopup();
  await poleEdit(edit => {
    setCable(edit, key, {pulls: [...(cableEdit(key).pulls || []), id]});
    if ((edit.poles[id] || {}).banned) setPole(edit, id, {banned: false});
  });
  const now = pole.shown.findIndex(other => other.key === key);
  if (now < 0 || !(cableEdit(key).pulls || []).includes(id)) return;
  const change = pole.solved.cables[now].length_m - before;
  toast(t('poles.pulled', {name: cableName(cable), pole: poleLabel(item), change: (change < 0 ? '−' : '+') + poleMetres(Math.abs(change))}), false, {label: t('poles.undo'), run: poleUndo});
}
function poleRelease(id, key) {
  polView.map.closePopup();
  return poleEdit(edit => Object.keys(edit.cables).forEach(k => {
    if ((key === undefined || k === key) && edit.cables[k].pulls) edit.cables[k].pulls = edit.cables[k].pulls.filter(other => other !== id);
  }));
}
function poleBan(id, banned) {
  polView.map.closePopup();
  return poleEdit(edit => {
    setPole(edit, id, {banned, wrong: false});
    if (banned) Object.values(edit.cables).forEach(cable => { if (cable.pulls) cable.pulls = cable.pulls.filter(other => other !== id); });
  });
}
function poleRemove(id) {
  const name = poleLabel(pole.places.get(id));
  polView.map.closePopup();
  return poleEdit(edit => {
    edit.added = edit.added.filter(item => item.id !== id);
    setPole(edit, id, {gone: true});
    Object.values(edit.cables).forEach(cable => { if (cable.pulls) cable.pulls = cable.pulls.filter(other => other !== id); });
  }, {say: t('poles.pole_gone', {name})});
}
function polePlace(id, latlng) {
  const seen = checkWalk.on && checkWalk.id === id;
  if (seen) poleTool('select');
  return poleEdit(edit => setPole(edit, id, {at: [latlng.lng, latlng.lat], ...(seen ? {ok: true} : {})}));
}
function poleAdd(latlng, seen = false) {
  let n = 1;
  while (pole.edit.added.some(item => item.id === 'N' + n) || pole.edit.poles['N' + n]) n++;
  const id = 'N' + n, near = [...pole.places.values()].reduce((best, item) => {
    const d = (item.lon - latlng.lng) ** 2 + (item.lat - latlng.lat) ** 2;
    return d < best[0] ? [d, item.mun] : best;
  }, [Infinity, 0]);
  return poleEdit(edit => { edit.added.push({id, lon: latlng.lng, lat: latlng.lat, mun: near[1], added: true}); if (seen) setPole(edit, id, {ok: true}); });
}

function polePopup(item) {
  const e = pole.edit.poles[item.id] || {}, el = document.createElement('div');
  const pulled = pole.shown.filter(cable => (cableEdit(cable.key).pulls || []).includes(item.id));
  const city = (pole.source.cities.find(c => c.code === item.mun) || {}).name || '';
  const moved = item.registered ? L.latLng(item.registered[1], item.registered[0]).distanceTo([item.lat, item.lon]) : 0;
  const state = item.used ? t('poles.used_by', {names: item.cables.map(at => cableName(pole.shown[at])).join(', ')}) : t(e.banned ? 'poles.is_banned' : 'poles.no_cable');
  el.className = 'pole-card';
  el.innerHTML = `<div class="attr-h"><b>${esc(poleLabel(item))}</b><span><i class="pdot ${item.used ? 'used' : ''}"></i>${esc(state)}</span></div>
    <div class="pole-acts">${pulled.length ? `<button class="btn sm sec" data-do="release">${icon('undo-2')}${esc(t('poles.release'))}</button>` : `<button class="btn sm" data-do="pull">${icon('route')}${esc(t('poles.pull_here'))}</button>`}
      <button class="btn sm sec" data-do="ban">${esc(t(e.banned ? 'poles.allow' : 'poles.ban'))}</button></div>
    <label class="f">${esc(t('poles.name'))}<input type="text" data-in="name" value="${esc(e.name || '')}" placeholder="${esc(item.id)}"></label>
    <label class="f">${esc(t('poles.note'))}<input type="text" data-in="note" value="${esc(e.note || '')}"></label>
    <div class="pole-data">${city ? `<span>${esc(city)}</span>` : ''}<span>${item.lat.toFixed(6)}, ${item.lon.toFixed(6)}</span>${moved > .3 ? `<span>${esc(t(e.at ? 'poles.moved_by_you' : 'poles.moved_to_kerb', {m: poleNumber(moved, 1)}))}</span>` : ''}</div>
    <div class="pole-more"><button data-do="move">${icon('move')}${esc(t('poles.move'))}</button>${e.at ? `<button data-do="back">${icon('rotate-ccw')}${esc(t('poles.put_back'))}</button>` : ''}
      <button data-do="maps">${icon('external-link')}Street View</button><button class="danger" data-do="gone">${icon('trash-2')}${esc(t('poles.delete'))}</button></div>`;
  const acts = {pull: () => polePull(item.id), release: () => poleRelease(item.id), ban: () => poleBan(item.id, !e.banned), gone: () => poleRemove(item.id),
    move: () => { polView.map.closePopup(); pole.pole = item.id; poleMark(); poleTool('move'); },
    back: () => { polView.map.closePopup(); poleEdit(edit => { delete edit.poles[item.id].at; }); },
    maps: () => openPlace(streetViewUrl(item))};
  el.querySelectorAll('[data-do]').forEach(b => { b.type = 'button'; b.onclick = acts[b.dataset.do]; });
  el.querySelectorAll('[data-in]').forEach(input => {
    input.onchange = () => poleEdit(edit => setPole(edit, item.id, {[input.dataset.in]: input.value.trim()}));
    input.onkeydown = ev => { if (ev.key === 'Enter') { input.blur(); polView.map.closePopup(); } };
  });
  L.popup({minWidth: 270, maxWidth: 300, autoPanPadding: [30, 70], offset: [0, -4]}).setLatLng([item.lat, item.lon]).setContent(el).openOn(polView.map);
}

let poleGrab = null, poleClickEaten = false;
function poleWire() {
  if (!polView.ensure() || poleWire.done) return;
  poleWire.done = true;
  const m = polView.map, busyHere = () => !pole.source || !pole.solved || polView.measuring;
  L.DomEvent.disableClickPropagation($('#poles-tools'));
  m.on('zoomend', () => { const close = poleDots.close; poleDots(false); if (pole.solved && close !== poleDots.close) poleMark(); });
  // Rendered again by the layers panel: the unused poles still wait for the zoom.
  const visibility = polView.visibility.bind(polView);
  polView.visibility = names => { visibility(names); poleDots(true); };
  m.on('click', e => {
    if (poleClickEaten) { poleClickEaten = false; return; }
    if (busyHere()) return;
    if (pole.tool === 'draw') return drawClick(e.latlng);
    if (pole.tool === 'add' && checkWalk.on) { poleTool('select'); return checkCount(e.latlng); }
    if (pole.tool === 'add') return poleAdd(e.latlng);
    if (pole.tool === 'move') {
      const item = poleNear(e.latlng, 14);
      if (item) { pole.pole = item.id; return poleMark(); }
      return pole.pole !== null ? polePlace(pole.pole, e.latlng) : undefined;
    }
    const item = poleNear(e.latlng, pole.tool === 'pull' ? 24 : 11);
    if (item && pole.tool === 'pull') return polePull(item.id);
    if (item) { poleSelect('pole', item.id); return polePopup(item); }
    const cable = cableNear(e.latlng, 10);
    poleSelect(cable ? 'cable' : null, cable && cable.key);
  });
  m.on('dblclick', () => pole.tool === 'draw' && drawing.points.length > 1 && drawFinish());
  m.on('moveend', drawView);
  // Dragging: a cable onto a pole, or a pole to its place.
  m.on('mousedown', e => {
    if (busyHere() || (e.originalEvent && e.originalEvent.button) || pole.tool === 'add' || pole.tool === 'draw') return;
    const item = poleNear(e.latlng, 12);
    if (pole.tool === 'move') { if (!item) return; poleGrab = {pole: item}; }
    else {
      if (item && pole.tool === 'select') return;
      const cable = cableNear(e.latlng, 8, pole.tool === 'pull' ? pole.cable : null);
      if (!cable) return;
      poleGrab = {cable};
    }
    poleGrab.start = m.latLngToContainerPoint(e.latlng); poleGrab.layer = L.layerGroup().addTo(m);
    m.dragging.disable();
  });
  const hover = L.circleMarker([0, 0], {...MARK, radius: 13, color: POLE_COLOR.cable, weight: 3, fill: false});
  polView.onMove(e => {
    if (busyHere()) return;
    if (pole.tool === 'draw') return drawMove(e.latlng);
    if (!poleGrab) {
      const item = pole.tool === 'pull' && poleNear(e.latlng, 24);
      if (item) hover.setLatLng([item.lat, item.lon]).addTo(m); else hover.remove();
      return;
    }
    if (!poleGrab.moved && m.latLngToContainerPoint(e.latlng).distanceTo(poleGrab.start) < 5) return;
    poleGrab.moved = true; poleGrab.to = e.latlng; poleGrab.layer.clearLayers(); hover.remove();
    const line = {...MARK, color: POLE_COLOR.cable, weight: 3, dashArray: '6 6'};
    if (poleGrab.pole) {
      poleGrab.layer.addLayer(L.polyline([[poleGrab.pole.lat, poleGrab.pole.lon], e.latlng], line));
      poleGrab.layer.addLayer(L.circleMarker(e.latlng, {...MARK, radius: 7, color: '#fff', weight: 2, fillColor: POLE_COLOR.used, fillOpacity: 1}));
      return;
    }
    const target = poleGrab.target = poleNear(e.latlng, 28), path = cablePath(poleGrab.cable.at), i = poleGrab.cable.segment;
    const tip = target ? L.latLng(target.lat, target.lon) : e.latlng;
    poleGrab.layer.addLayer(L.polyline([latLng(path[i - 1]), tip, latLng(path[i])], line));
    if (target) poleGrab.layer.addLayer(L.circleMarker(tip, {...MARK, radius: 13, color: POLE_COLOR.cable, weight: 3, fillColor: '#fff', fillOpacity: .5}));
    polView.setHint(t(target ? 'poles.hint_drop' : 'poles.hint_drag', {pole: target ? poleLabel(target) : ''}));
  });
  const end = drop => {
    if (!poleGrab) return;
    const grab = poleGrab; poleGrab = null;
    grab.layer.remove(); m.dragging.enable();
    if (!grab.moved) return;
    // The click that follows a drag is not a click.
    poleClickEaten = true; setTimeout(() => { poleClickEaten = false; }, 60);
    poleTool(pole.tool);
    if (!drop) return;
    if (grab.pole) polePlace(grab.pole.id, grab.to);
    else if (grab.target) polePull(grab.target.id, grab.cable.key);
  };
  window.addEventListener('mouseup', () => end(true)); window.addEventListener('blur', () => end(false));
  poleWire.cancel = () => end(false);
}

// ------------------------------------------------------------------ the panel
function polePaintBusy() {
  $('#poles-busy').hidden = !((pole.working || drawing.busy) && pole.source);
  $('#poles-undo').disabled = !pole.undo.length || pole.working;
  $('#poles-redo').disabled = !pole.redo.length || pole.working;
}
function poleIssues() {
  // A cable outside every street that was kept as drawn is meant to be there.
  return pole.solved ? pole.solved.issues.filter(issue => issue.kind !== 'away' || !cableEdit(pole.shown[issue.cable].key).drawn) : [];
}
function polePaint() {
  const on = !!(pole.source && pole.solved);
  $('#poles-start').hidden = on; $('#poles-work').hidden = !on; $('#poles-tools').hidden = !on;
  polePaintBusy(); checkPaintBar(); drawPaint();
  if (!on) return;
  $('#poles-export span').textContent = t(pole.edit.options.format === 'csv' ? 'poles.export_csv' : 'poles.export');
  if (document.activeElement !== $('#poles-title')) $('#poles-title').value = pole.title;
  const {cables, bare_m: bare} = pole.solved, used = [...pole.places.values()].filter(item => item.used).length;
  const paths = cables.map((c, at) => cablePath(at).reduce((sum, p, i, all) => i ? sum + latLng(p).distanceTo(latLng(all[i - 1])) : 0, 0));
  cables.forEach((c, at) => { c.shown_m = paths[at]; });
  const spans = cables.reduce((sum, c) => sum + Math.max(0, c.poles.length - 1), 0);
  const spanned = cables.reduce((sum, c) => sum + c.poles.slice(1).reduce((s, id, i) => {
    const a = pole.places.get(c.poles[i]), b = pole.places.get(id);
    return s + L.latLng(a.lat, a.lon).distanceTo([b.lat, b.lon]);
  }, 0), 0);
  const cell = (key, value, cls = '') => `<div><span>${esc(t('poles.' + key))}</span><b class="${cls}">${esc(value)}</b></div>`;
  $('#poles-stats').innerHTML = cell('stat_cable', poleMetres(paths.reduce((a, b) => a + b, 0))) + cell('stat_poles', poleNumber(used)) +
    cell('stat_span', spans ? poleMetres(Math.round(spanned / spans)) : '—') ;
  const {seen, order} = checkTotals();
  $('#poles-check-go').hidden = !order.length;
  $('#poles-check-go span').textContent = seen ? t('check.progress', {n: poleNumber(seen), all: poleNumber(order.length)}) : t('check.open');
  const trouble = pole.solved.trouble;
  $('#poles-trouble').hidden = !trouble;
  if (trouble) $('#poles-trouble-text').textContent = t('err.' + trouble);
  $$('#poles-out [data-out]').forEach(input => { input.checked = input.dataset.out === 'csv' ? pole.edit.options.format === 'csv' : pole.edit.options[input.dataset.out]; });
  const issues = poleIssues();
  $('#poles-issue-count').textContent = issues.length ? poleNumber(issues.length) : '';
  $$('#poles-tabs button').forEach(b => { b.classList.toggle('on', b.dataset.tab === pole.tab); b.setAttribute('aria-selected', String(b.dataset.tab === pole.tab)); });
  ['cables', 'poles', 'check', 'issues', 'options', 'cost'].forEach(tab => { $('#poles-tab-' + tab).hidden = tab !== pole.tab; });
  ({cables: polePaintCables, poles: polePaintPoles, check: polePaintCheck, issues: () => polePaintIssues(issues, bare), options: polePaintOptions, cost: polePaintCost})[pole.tab]();
}

function polePaintCities() {
  const {cities} = pole.source, box = $('#poles-cities');
  box.hidden = cities.length < 2 || !pole.source.lines.length; // drawn cables are not cut to a city
  if (box.hidden) return;
  $('#poles-cities-list').innerHTML = cities.map(city => `<button type="button" class="chip ${!pole.edit.cities || pole.edit.cities.includes(city.code) ? 'on' : ''}" data-city="${city.code}" aria-pressed="${!pole.edit.cities || pole.edit.cities.includes(city.code)}">${esc(city.name)}${city.uf ? ' - ' + esc(city.uf) : ''} <span class="muted">${poleNumber(city.poles)}</span></button>`).join('');
  $$('#poles-cities-list button').forEach(b => b.onclick = () => {
    const code = Number(b.dataset.city), chosen = new Set(pole.edit.cities || cities.map(city => city.code));
    if (chosen.has(code)) chosen.delete(code); else chosen.add(code);
    if (!chosen.size) return toast(t('err.NO_CITY'), true);
    poleEdit(edit => { edit.cities = chosen.size === cities.length ? null : [...chosen]; }, {cut: true, fit: true});
  });
}
const cableFilter = () => plain($('#poles-filter').value.trim());
const cableHits = () => pole.cables.filter(cable => plain(cableName(cable)).includes(cableFilter()));
function polePaintCables() {
  polePaintCities();
  const hits = cableHits(), filter = cableFilter(), live = hits.filter(cable => !cableEdit(cable.key).gone);
  $('#poles-bulk').hidden = !filter || !live.length;
  $('#poles-bulk-text').textContent = t('poles.found', {n: poleNumber(live.length)});
  const list = $('#poles-list'), scroll = list.scrollTop;
  list.innerHTML = hits.map(cable => {
    const e = cableEdit(cable.key), at = pole.shown.indexOf(cable), open = pole.cable === cable.key, s = at >= 0 ? pole.solved.cables[at] : null;
    return `<div class="cable ${open ? 'open' : ''} ${e.gone ? 'gone' : ''}" data-key="${esc(cable.key)}">
      <div class="cable-row"><button type="button" class="cable-main" aria-expanded="${open}"><span class="line" style="--c:${esc(e.gone ? POLE_COLOR.unused : cableColor(cable))}"></span>
        <span class="nm">${esc(cableName(cable))}</span><span class="meta">${s ? `${poleMetres(s.shown_m)} · ${t('poles.n_poles', {n: poleNumber(cableHung(at))})}` : esc(t('poles.left_out'))}</span></button>
        <button type="button" class="x-btn" data-do="gone" title="${esc(t(e.gone ? 'poles.bring_back' : 'poles.leave_out'))}" aria-label="${esc(t(e.gone ? 'poles.bring_back' : 'poles.leave_out'))}">${icon(e.gone ? 'rotate-ccw' : 'x')}</button></div>
      ${open && s ? `<div class="cable-more">
        <div class="seg wide" role="group"><button type="button" data-drawn="" class="${e.drawn ? '' : 'on'}">${esc(t('poles.on_street'))}</button><button type="button" data-drawn="1" class="${e.drawn ? 'on' : ''}">${esc(t('poles.as_drawn'))}</button></div>
        <div class="row name"><input type="text" data-in="name" aria-label="${esc(t('poles.name'))}" value="${esc(cableName(cable))}"><input type="color" data-in="color" aria-label="${esc(t('poles.color'))}" value="${esc(cableColor(cable))}"></div>
        ${pole.solved.cost ? `<div class="price-row"><span>${esc(t('budget.fibres'))}</span>${fibreSelect(pole.solved.cost.fibres[at], cableName(cable))}</div>` : ''}
        <input type="text" data-in="note" placeholder="${esc(t('poles.note'))}" aria-label="${esc(t('poles.note'))}" value="${esc(e.note || '')}">
        ${(e.pulls || []).length ? `<div class="pulls"><small>${esc(t('poles.goes_by'))}</small>${e.pulls.map(id => `<span class="chip on">${esc(pole.places.has(id) ? poleLabel(pole.places.get(id)) : id)}<button type="button" data-release="${esc(id)}" aria-label="${esc(t('poles.release'))}">${icon('x')}</button></span>`).join('')}</div>` : ''}
        <button type="button" class="btn sm sec block" data-do="pull">${icon('route')}${esc(t('poles.pull_cable'))}</button></div>` : ''}</div>`;
  }).join('') || `<p class="muted none">${esc(t(pole.cables.length ? 'poles.no_match' : 'draw.none'))}</p>`;
  list.scrollTop = scroll;
  list.querySelectorAll('.cable').forEach(row => {
    const key = row.dataset.key;
    row.querySelector('.cable-main').onclick = () => {
      if (cableEdit(key).gone) return;
      const open = pole.cable === key;
      poleSelect(open ? null : 'cable', key);
      const at = pole.shown.findIndex(cable => cable.key === key);
      if (!open) polView.fitTo(L.latLngBounds(cablePath(at).map(latLng)));
    };
    row.querySelector('[data-do=gone]').onclick = () => poleEdit(edit => setCable(edit, key, {gone: !cableEdit(key).gone}));
    row.querySelectorAll('[data-drawn]').forEach(b => b.onclick = () => poleEdit(edit => { if (!!cableEdit(key).drawn === !!b.dataset.drawn) return false; setCable(edit, key, {drawn: !!b.dataset.drawn}); }));
    row.querySelectorAll('[data-in]').forEach(input => {
      input.onchange = () => poleEdit(edit => setCable(edit, key, {[input.dataset.in]: input.value.trim()}));
      input.onkeydown = e => { if (e.key === 'Enter') input.blur(); };
    });
    row.querySelectorAll('[data-release]').forEach(b => b.onclick = () => poleRelease(b.dataset.release, key));
    const fibres = row.querySelector('[data-fibres]');
    if (fibres) fibres.onchange = () => poleEdit(edit => setCable(edit, key, {fibres: Number(fibres.value)}));
    const pull = row.querySelector('[data-do=pull]');
    if (pull) pull.onclick = () => poleTool('pull');
  });
}
function polePaintCost() {
  const {cost, cables} = pole.solved;
  priceHost($('#poles-values'));
  $('#poles-values').hidden = !prices.on;
  $('#poles-bill').hidden = !cost;
  if (cost) $('#poles-bill-in').innerHTML = `<div class="route-cost"><b>${money(cost.total)}</b><small>${esc(t('project.cost_s', {build: money(cost.build), rent: money(cost.rent_month)}))}</small></div>${costBill(cost, cables.reduce((sum, cable) => sum + cable.length_m, 0))}`;
}
const POLES_LISTED = 150;
function polePaintPoles() {
  const find = plain($('#poles-find').value.trim()), show = $('#poles-show').value;
  const edited = item => item.added || Object.values(pole.edit.poles[item.id] || {}).some(Boolean);
  const all = [...pole.places.values()].filter(item => (show === 'used' ? item.used : show === 'edited' ? edited(item) : show === 'shared' ? item.cables.length > 1 : true) &&
    (!find || plain(item.id).includes(find) || plain(poleLabel(item)).includes(find) || plain((pole.edit.poles[item.id] || {}).note).includes(find)));
  $('#poles-count').textContent = t('poles.found_poles', {n: poleNumber(all.length)}) + (all.length > POLES_LISTED ? ' · ' + t('poles.first', {n: POLES_LISTED}) : '');
  $('#poles-pole-list').innerHTML = all.slice(0, POLES_LISTED).map(item => `<button type="button" class="pole-row ${pole.pole === item.id ? 'on' : ''}" data-id="${esc(item.id)}"><i class="pdot ${item.used ? 'used' : ''}"></i><span class="nm">${esc(poleLabel(item))}</span><span class="meta">${esc(item.cables.map(at => cableName(pole.shown[at])).join(', '))}</span></button>`).join('');
  $$('#poles-pole-list button').forEach(b => b.onclick = () => {
    const item = pole.places.get(b.dataset.id);
    polView.map.setView([item.lat, item.lon], Math.max(19, polView.map.getZoom()), {animate: false});
    pole.pole = item.id; poleMark(); polePopup(item); polePaint();
  });
}
function polePaintIssues(issues) {
  $('#poles-issues').innerHTML = issues.length ? issues.map((issue, at) => `<button type="button" class="issue" data-at="${at}">${icon({span: 'ruler', bare: 'triangle-alert', away: 'navigation'}[issue.kind])}
    <span><b>${esc(t('poles.issue_' + issue.kind, {m: poleMetres(Math.round(issue.metres))}))}</b><small>${esc(cableName(pole.shown[issue.cable]))}</small></span></button>`).join('')
    : `<div class="all-good">${icon('circle-check')}<b>${esc(t('poles.no_issues'))}</b><span>${esc(t('poles.no_issues_sub'))}</span></div>`;
  $$('#poles-issues button').forEach(b => b.onclick = () => {
    const issue = issues[b.dataset.at], ends = [issue.from, issue.to].map(latLng);
    pole.cable = pole.shown[issue.cable].key; poleMark();
    poleMarks.addLayer(L.polyline(ends, {...MARK, color: '#ef4444', weight: 5, dashArray: '2 9', lineCap: 'round'}));
    ends.forEach(end => poleMarks.addLayer(L.circleMarker(end, {...MARK, radius: 8, color: '#ef4444', weight: 3, fill: false})));
    polView.fitTo(L.latLngBounds(ends).pad(.6));
    $$('#poles-issues button').forEach(x => x.classList.toggle('on', x === b));
  });
}
function polePaintOptions() {
  const {options} = pole.edit;
  $$('#poles-tab-options [data-opt]').forEach(input => {
    if (input === document.activeElement && input.type === 'number') return;
    if (input.type === 'checkbox') input.checked = options[input.dataset.opt]; else input.value = options[input.dataset.opt];
  });
  $$('#poles-path button').forEach(b => b.classList.toggle('on', b.dataset.path === options.path));
}

// ------------------------------------------------------------------ opening
function showPoleProgress(screen = 'poles') {
  const part = name => $(`#${screen}-${name}`), bar = part('progress'), text = part('progress-text'), pct = part('progress-pct'), fill = part('progress-fill'), start = part('start');
  let stopped = false;
  const tick = async () => {
    let p;
    try { p = await api('poles/progress', {}); } catch (e) { return; }
    if (stopped) return;
    text.textContent = t('poles.progress.' + (p.stage || 'start'));
    fill.classList.toggle('indet', !(p.total > 0));
    fill.style.width = p.total > 0 ? (Math.min(1, p.done / p.total) * 100).toFixed(1) + '%' : '';
    pct.textContent = p.total > 0 ? Math.floor(Math.min(1, p.done / p.total) * 100) + '%' : '';
  };
  bar.hidden = false; start.classList.add('loading'); tick();
  const timer = setInterval(tick, 300);
  return () => { stopped = true; clearInterval(timer); bar.hidden = true; start.classList.remove('loading'); };
}
async function poleOpen(file) {
  if (/\.projetista$/i.test(file.name)) return openSaved(file, 'poles');
  const stop = showPoleProgress();
  status($('#poles-status'), '', '');
  try {
    const j = await api('poles/load', {cables: file});
    const source = {file: file.name, lines: j.lines, names: j.names || [], poles: j.poles, cities: j.cities || [], stops: j.stops || []};
    await poleStart(source, file.name.replace(/\.[^.]+$/, ''));
  } catch (e) {
    if (!pole.solved) pole.source = null;
    status($('#poles-status'), 'warn', esc(e.message));
    polePaint();
  } finally { stop(); }
}
dropzone('poles-cables', file => poleOpen(file));
$('#poles-continue').onclick = () => openLast('poles');

// ------------------------------------------------------------------ saving
const base64 = text => { const bytes = new TextEncoder().encode(text); let s = ''; for (let i = 0; i < bytes.length; i += 32768) s += String.fromCharCode(...bytes.subarray(i, i + 32768)); return btoa(s); };
$('#poles-save').onclick = () => save({name: (pole.title || 'postes') + '.projetista', b64: base64(JSON.stringify(poleFile()))});
const poleOut = all => {
  const cities = new Map(pole.source.cities.map(city => [city.code, city.name]));
  return [...pole.places.values()].filter(item => item.used || all).map(item => {
    const e = pole.edit.poles[item.id] || {};
    return {id: item.id, name: e.name || '', lon: item.lon, lat: item.lat, used: item.used, city: cities.get(item.mun) || '', note: e.note || '',
      cables: item.cables.map(at => cableName(pole.shown[at])), registered: item.registered, checked: checkState(item.id) === 'ok', view: item.used ? streetViewUrl(item) : ''};
  });
};
$('#poles-export').onclick = click => busy(click.currentTarget, async () => {
  const {options} = pole.edit;
  const cables = pole.shown.map((cable, at) => ({name: cableName(cable), coords: cablePath(at), drawn: options.out_drawn ? cable.coords : null, note: cableEdit(cable.key).note || '',
    poles: cableHung(at), longest_m: pole.solved.cables[at].longest_m, color: cableColor(cable)}));
  const j = await api('poles/export', {title: pole.title || 'postes', lang: LANG, format: options.format, cables, poles: poleOut(options.out_unused), points: outPoints(pole.solved.cost, pole.boxes, pole.shown.map(cableName))});
  offerDownload('#poles-res', j.file);
});
$('#poles-budget').onclick = click => busy(click.currentTarget, () => budgetExport('#poles-res', {title: pole.title, name: '', source: pole.source, cost: pole.solved.cost, files: pole.boxes, poles: poleOut(false),
  cables: pole.shown.map((cable, at) => { const {length_m: way, poles, longest_m: longest} = pole.solved.cables[at]; return {name: cableName(cable), way, poles: poles.length, longest}; })}));

// ------------------------------------------------------------------ wiring
$('#poles-undo').onclick = poleUndo;
$('#poles-redo').onclick = poleRedo;
$('#poles-new').onclick = poleClose;
$('#poles-title').onchange = e => { pole.title = e.target.value.trim() || pole.source.file.replace(/\.[^.]+$/, ''); e.target.value = pole.title; poleKeep(); };
$('#poles-retry').onclick = () => poleSolve(false).catch(e => toast(e.message, true));
$$('#poles-tools [data-tool]').forEach(b => b.onclick = () => poleTool(b.dataset.tool));
$$('#poles-tabs button').forEach(b => b.onclick = () => { pole.tab = b.dataset.tab; poleMark(); polePaint(); });
$('#poles-filter').oninput = polePaintCables;
$('#poles-find').oninput = polePaintPoles;
$('#poles-show').onchange = polePaintPoles;
const poleBulk = change => () => { const keys = cableHits().filter(cable => !cableEdit(cable.key).gone).map(cable => cable.key); poleEdit(edit => keys.forEach(key => setCable(edit, key, change))); };
$('#poles-bulk-out').onclick = poleBulk({gone: true});
$('#poles-bulk-drawn').onclick = poleBulk({drawn: true});
$('#poles-bulk-street').onclick = poleBulk({drawn: false});
$$('#poles-tab-options [data-opt]').forEach(input => input.onchange = () => {
  const key = input.dataset.opt, low = Number(input.min), high = Number(input.max);
  let value = input.type === 'checkbox' ? input.checked : input.type === 'number' || key === 'share' ? Number(input.value) : input.value;
  if (input.type === 'number') { value = Math.min(high, Math.max(low, value || POLE_OPTIONS[key])); input.value = value; }
  poleEdit(edit => { edit.options[key] = value; });
});
$$('#poles-out [data-out]').forEach(input => input.onchange = () => {
  // These change only the file, not the project, so there is nothing to work out or undo.
  if (input.dataset.out === 'csv') pole.edit.options.format = input.checked ? 'csv' : 'kmz'; else pole.edit.options[input.dataset.out] = input.checked;
  $('#poles-export span').textContent = t(pole.edit.options.format === 'csv' ? 'poles.export_csv' : 'poles.export');
  poleKeep();
});
$$('#poles-path button').forEach(b => b.onclick = () => poleEdit(edit => { if (edit.options.path === b.dataset.path) return false; edit.options.path = b.dataset.path; }));
document.addEventListener('keydown', e => {
  if (current() !== 'poles' || !pole.source || settingsOpen() || e.altKey) return;
  const typing = /^(INPUT|SELECT|TEXTAREA)$/.test(document.activeElement.tagName) && !/^(checkbox|radio|color)$/.test(document.activeElement.type), key = e.key.toLowerCase();
  let run = null;
  if (e.ctrlKey || e.metaKey) {
    if (!typing && key === 'z') run = e.shiftKey ? poleRedo : drawing.points.length ? drawBack : poleUndo;
    if (!typing && key === 'y') run = poleRedo;
  } else if (key === 'escape') {
    run = () => { if (poleGrab) return poleWire.cancel(); polView.map.closePopup(); if (drawing.points.length) return drawClear(); if (pole.tool !== 'select') { poleTool('select'); return checkPaintBar(); } if (checkWalk.on) return checkStop(); poleSelect(null); };
  } else if (!typing && pole.tool === 'draw' && DRAW_KEYS[key]) {
    if (key !== 'enter' || document.activeElement.tagName !== 'BUTTON') run = DRAW_KEYS[key];
  } else if (!typing && checkWalk.on && CHECK_KEYS[key]) {
    // Enter on a button presses that button.
    if (key !== 'enter' || document.activeElement.tagName !== 'BUTTON') run = CHECK_KEYS[key];
  } else if (!typing) {
    const tool = Object.keys(POLE_TOOLS).find(name => POLE_TOOLS[name] === key);
    if (tool) run = () => poleTool(tool);
    if (key === 'delete' && pole.pole !== null) run = () => poleRemove(pole.pole);
  }
  if (run) { e.preventDefault(); run(); }
});
onShow.poles = () => { poleWire(); if (!pole.source) poleLast(); else if (pole.solved) { if (pole.tab === 'cost') polePaintCost(); priceApply(); } };
rerenders.push(() => { if (pole.source && pole.solved) { poleDraw(false); polePaint(); poleTool(pole.tool); } });

// ------------------------------------------------------------------ start of the whole page
applyDrawingDefaults();
paintIcons();
applyI18n();
paintVersion();
