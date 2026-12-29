// SPDX-License-Identifier: GPL-3.0-or-later
// Drawing the cables by hand, over the poles of a place: search for a street, a neighbourhood or a
// city and click along the way. Between two clicks the cable follows the streets.
//
// A drawn cable is a decision like the others (`pole.edit.routes`), so it is undone, saved and
// opened again with the project. It goes exactly where it was seen while drawing. The poles of each place are added to `pole.source` as they come.
'use strict';

const drawing = {
  points: [],      // the clicks: {at: [lon, lat], pole: ID or null}
  legs: [],        // the way to each click after the first: {coords, straight, wait}
  straight: false, // the next stretches go straight, not along the streets
  covered: [],     // the boxes whose poles are here already
  layer: null, over: null, work: Promise.resolve(), cover: Promise.resolve(),
};
const DRAW_VIEW_ZOOM = 16; // farther than this the view is too wide to fetch its poles

// ------------------------------------------------------------------ the poles of a place
const boxInside = (a, b) => a[0] >= b[0] && a[1] >= b[1] && a[2] <= b[2] && a[3] <= b[3];
const boxOf = coords => coords.reduce((b, [x, y]) => [Math.min(b[0], x), Math.min(b[1], y), Math.max(b[2], x), Math.max(b[3], y)], [Infinity, Infinity, -Infinity, -Infinity]);
function drawMerge(source, {poles, cities}) {
  const known = new Set(source.poles.map(item => item.id)), fresh = poles.filter(item => !known.has(item.id));
  if (!fresh.length) return false;
  source.poles = source.poles.concat(fresh);
  const all = new Map(source.cities.concat(cities).map(city => [city.code, city])), counts = new Map();
  source.poles.forEach(item => counts.set(item.mun, (counts.get(item.mun) || 0) + 1));
  source.cities = [...all.values()].map(city => ({...city, poles: counts.get(city.code) || 0})).sort((a, b) => b.poles - a.poles);
  return true;
}
// Fetches the poles of a box, one box at a time, unless they are here.
function drawCover(box) {
  const {source} = pole;
  const next = drawing.cover.then(async () => {
    if (pole.source !== source || drawing.covered.some(known => boxInside(box, known))) return;
    // Some more around, so a small step aside asks for nothing.
    const x = (box[2] - box[0]) / 4 + .001, y = (box[3] - box[1]) / 4 + .001, wide = [box[0] - x, box[1] - y, box[2] + x, box[3] + y];
    drawing.busy = true; polePaintBusy();
    try {
      const found = await api('poles/area', {area: wide});
      if (pole.source !== source) return;
      drawing.covered.push(wide);
      if (drawMerge(source, found)) { await poleSolve(false); poleKeep(); }
    } finally { drawing.busy = false; polePaintBusy(); }
  });
  drawing.cover = next.catch(() => {});
  return next;
}
let drawViewTimer;
function drawView() {
  clearTimeout(drawViewTimer);
  if (pole.tool !== 'draw' || !pole.source || polView.map.getZoom() < DRAW_VIEW_ZOOM) return;
  drawViewTimer = setTimeout(() => {
    if (pole.tool !== 'draw' || !pole.source) return;
    const b = polView.map.getBounds();
    drawCover([b.getWest(), b.getSouth(), b.getEast(), b.getNorth()]).catch(e => toast(e.message, true));
  }, 500);
}

// ------------------------------------------------------------------ starting from a place
const placeName = label => label.split(',')[0].trim();
async function drawStart({lat, lon, label}) {
  const stop = showPoleProgress();
  status($('#poles-status'), '', '');
  try {
    const box = [lon - .005, lat - .005, lon + .005, lat + .005];
    const found = await api('poles/area', {area: box}), name = placeName(label);
    await poleStart({file: name, lines: [], names: [], poles: found.poles, cities: found.cities, stops: []}, name);
    drawing.covered.push(box);
    polView.map.setView([lat, lon], 18, {animate: false});
    poleTool('draw');
    if (!found.poles.length) toast(t('draw.no_poles'), true);
  } catch (e) {
    status($('#poles-status'), 'warn', esc(e.message));
  } finally { stop(); }
}
async function drawFind() {
  const q = $('#poles-place').value.trim();
  if (!q) return $('#poles-place').focus();
  status($('#poles-status'), '', '');
  try {
    if (looksLikeCoord(q)) { const [lat, lon] = await parseCoord(q); return await drawStart({lat, lon, label: q}); }
    await drawStart((await api('geocode', {address: q})).place);
  } catch (e) { status($('#poles-status'), 'warn', esc(e.message)); }
}

// ------------------------------------------------------------------ the clicks
const drawCoords = () => drawing.legs.flatMap(leg => leg.coords)
  .filter((c, i, all) => !i || c[0] !== all[i - 1][0] || c[1] !== all[i - 1][1]);
const drawLength = coords => coords.reduce((sum, c, i) => i ? sum + latLng(c).distanceTo(latLng(coords[i - 1])) : 0, 0);
function drawClick(latlng) {
  const m = polView.map, near = poleNear(latlng, 11), last = drawing.points[drawing.points.length - 1];
  const at = near ? [near.lon, near.lat] : [latlng.lng, latlng.lat];
  // The second click of a double click, or the same pole again, is not another point.
  if (last && m.latLngToContainerPoint(latLng(last.at)).distanceTo(m.latLngToContainerPoint(latLng(at))) < 6) return;
  drawing.points.push({at, pole: near ? near.id : null});
  if (last) {
    const leg = {coords: [last.at, at], straight: drawing.straight, wait: !drawing.straight};
    drawing.legs.push(leg);
    if (leg.wait) drawing.work = drawing.work.then(() => drawWay(leg, last.at, at));
  }
  drawPaint();
}
// The way along the streets takes the place of the straight line drawn at first.
async function drawWay(leg, from, to) {
  if (!drawing.legs.includes(leg)) return;
  let line = null;
  try { line = (await api('poles/route', {ends: [from, to]})).line; } catch (e) { if (drawing.legs.includes(leg)) toast(e.message, true); }
  leg.wait = false;
  if (line && line.length > 1) leg.coords = line; else leg.straight = true;
  if (drawing.legs.includes(leg)) drawPaint();
}
function drawBack() { drawing.points.pop(); drawing.legs.pop(); drawPaint(); }
function drawClear() { drawing.points = []; drawing.legs = []; drawing.over = null; if (drawing.layer) drawing.layer.clearLayers(); drawPaint(); }

async function drawFinish() {
  if (drawing.points.length < 2) return toast(t('draw.two'), true);
  if (drawing.saving) return;
  const {points, legs} = drawing, {source} = pole;
  drawing.saving = true; drawPaint();
  try {
    await drawing.work;
    if (drawing.points !== points || pole.source !== source) return;
    const coords = drawCoords();
    if (coords.length < 2) return toast(t('draw.two'), true);
    // Without the register the cable is still worth keeping: the poles come when it answers.
    await drawCover(boxOf(coords)).catch(e => toast(e.message, true));
    if (drawing.points !== points || pole.source !== source) return;
    const taken = new Set((pole.edit.routes || []).map(route => route.key)); let n = 1;
    while (taken.has('D' + n)) n++;
    const key = 'D' + n, near = drawTowns(coords), held = [...new Set(points.map(p => p.pole).filter(id => id && pole.places.has(id)))];
    drawClear();
    await poleEdit(edit => {
      edit.routes = [...(edit.routes || []), {key, name: t('poles.unnamed', {n: pole.cables.length + 1}), coords, cities: near}];
      if (legs.some(leg => leg.straight)) setCable(edit, key, {drawn: true});
      // The poles that were clicked hold it, whatever the spans say.
      held.forEach(id => setPole(edit, id, {holds: key, banned: false}));
    }, {cut: true});
    const at = pole.shown.findIndex(cable => cable.key === key);
    if (at < 0) return;
    pole.tab = 'cables'; pole.cable = key; poleMark(); polePaint();
    toast(t('draw.done', {name: cableName(pole.shown[at]), n: poleNumber(cableHung(at)), m: poleMetres(drawLength(cablePath(at)))}), false, {label: t('poles.undo'), run: poleUndo});
  } finally { drawing.saving = false; drawPaint(); }
}
// The towns a drawn cable is in: their poles count even when that town was left out of the file.
function drawTowns(coords) {
  const [west, south, east, north] = boxOf(coords), more = .0005;
  return [...new Set(pole.source.poles.filter(p => p.lon >= west - more && p.lon <= east + more && p.lat >= south - more && p.lat <= north + more).map(p => p.mun))];
}

// ------------------------------------------------------------------ what is seen
function drawPaint() {
  const on = pole.tool === 'draw' && !!pole.source && !!pole.solved, bar = $('#poles-draw-bar'), {points, legs} = drawing;
  bar.hidden = !on;
  if (!drawing.layer) { if (!polView.map) return; drawing.layer = L.layerGroup(); }
  if (!on) { drawing.layer.remove(); return; }
  drawing.layer.addTo(polView.map).clearLayers();
  legs.forEach(leg => {
    drawing.layer.addLayer(L.polyline(leg.coords.map(latLng), {...MARK, color: '#fff', weight: 8, opacity: .85}));
    drawing.layer.addLayer(L.polyline(leg.coords.map(latLng), {...MARK, color: POLE_COLOR.cable, weight: 4, dashArray: leg.wait ? '6 6' : null}));
  });
  points.forEach(p => drawing.layer.addLayer(L.circleMarker(latLng(p.at), {...MARK, radius: p.pole ? 8 : 6, color: POLE_COLOR.cable, weight: 3, fillColor: p.pole ? POLE_COLOR.used : '#fff', fillOpacity: 1})));
  drawing.tail = null;
  $('#draw-what').innerHTML = points.length < 2 ? `<b>${esc(t(points.length ? 'draw.next' : 'draw.first'))}</b>`
    : `<b>${esc(poleMetres(drawLength(drawCoords())))}</b><span>${esc(t('draw.points', {n: poleNumber(points.length), poles: poleNumber(points.filter(p => p.pole).length)}))}</span>`;
  $$('#draw-way button').forEach(b => { const its = !!b.dataset.straight === drawing.straight; b.classList.toggle('on', its); b.setAttribute('aria-pressed', String(its)); });
  $('#draw-back').disabled = !points.length || !!drawing.saving; $('#draw-done').disabled = points.length < 2 || !!drawing.saving;
}
// From the last click to the pointer.
function drawMove(latlng) {
  const last = drawing.points[drawing.points.length - 1];
  if (!last || !drawing.layer) return;
  const near = poleNear(latlng, 11), ends = [latLng(last.at), near ? L.latLng(near.lat, near.lon) : latlng];
  if (drawing.tail) drawing.tail.setLatLngs(ends);
  else { drawing.tail = L.polyline(ends, {...MARK, color: '#fff', weight: 2.5, opacity: .9, dashArray: '3 7'}); drawing.layer.addLayer(drawing.tail); }
}

const DRAW_KEYS = {enter: drawFinish, backspace: drawBack};
$('#draw-back').onclick = drawBack;
$('#draw-done').onclick = e => { e.currentTarget.blur(); drawFinish(); };
$('#draw-close').onclick = () => poleTool('select');
$$('#draw-way button').forEach(b => b.onclick = () => { drawing.straight = !!b.dataset.straight; b.blur(); drawPaint(); });
autocomplete($('#draw-place'), $('#draw-places'), p => { polView.goTo(p.lat, p.lon); $('#draw-place').blur(); });
autocomplete($('#poles-place'), $('#poles-places'), p => drawStart(p));
$('#poles-place').addEventListener('keydown', e => { if (e.key === 'Enter') drawFind(); });
$('#poles-place-go').onclick = drawFind;
