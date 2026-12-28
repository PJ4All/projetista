// SPDX-License-Identifier: GPL-3.0-or-later
// Homes: how many there are in a neighbourhood, a street, a block, an area drawn on the map or along
// a network. Rust keeps the addresses (homes/mod.rs); the page keeps only what is chosen.
'use strict';

const homesView = new Viewer('homes-map');
homesView.blocked = () => true; // a click counts a block
const homes = {
  open: null,          // {towns, census, classes, network} of what is open
  pick: {kind: 'all'}, // what is counted, as Rust takes it
  name: '',            // and how it is called
  tally: null, tab: 'hood', rows: [], names: new Map(), reach: 50, drawing: null, turn: 0,
};
const homesNumber = (value, digits = 0) => Number(value).toLocaleString(LANG === 'pt' ? 'pt-BR' : 'en', {maximumFractionDigits: digits});
const homesTown = town => town.uf ? `${town.name} – ${town.uf}` : town.name;
const homesTitle = () => homes.open.towns.map(homesTown).join(', ');
const homesPoint = ([lon, lat]) => [lat, lon];
const homesBox = b => L.latLngBounds([b[1], b[0]], [b[3], b[2]]);

// ------------------------------------------------------------------ opening
async function homesOpen(body) {
  const stop = homes.open ? () => {} : showPoleProgress('homes');
  status($('#homes-status'), '', ''); $('#homes-busy').hidden = false;
  try {
    const j = await api('homes/open', body);
    homesStopDrawing(); homes.names.clear();
    homes.open = j; homes.near = null;
    $('#homes-start').hidden = true; $('#homes-work').hidden = $('#homes-tools').hidden = $('#homes-legend').hidden = false;
    $('#homes-res').classList.remove('show'); $('#homes-find').value = '';
    const one = j.towns.length === 1 && j.towns[0];
    if (one && settings.recent) store.set('homes', [{code: one.code, name: one.name, uf: one.uf}, ...store.get('homes', []).filter(x => x.code !== one.code)].slice(0, 4));
    if (!homesView.ensure()) return;
    homesWire();
    homesView.el.querySelector('.map-empty')?.remove();
    homesDrawFile();
    const file = j.network.lines.length || j.network.areas.length;
    homes.tab = file ? 'near' : homes.tab === 'near' ? 'hood' : homes.tab;
    homesPaintAll();
    await Promise.all([homesList(), file ? homesNear(true) : homesPick({kind: 'all'}, '', true)]);
    if (!j.census) toast(t('homes.no_census'), true);
  } catch (e) {
    if (homes.open) toast(e.message, true); else status($('#homes-status'), 'warn', esc(e.message));
  } finally { stop(); $('#homes-busy').hidden = true; }
}
dropzone('homes-drop', file => homesOpen({file}));
$('#homes-net').onclick = () => $('#homes-drop').click();
$('#homes-new').onclick = () => {
  homesStopDrawing(); homes.open = null; homes.tally = null;
  Object.values(homesLayers).forEach(layer => layer.clearLayers());
  zones['homes-drop'].clear();
  $('#homes-start').hidden = false; $('#homes-work').hidden = $('#homes-tools').hidden = $('#homes-legend').hidden = true;
  homesRecent(); $('#homes-town').value = ''; $('#homes-town').focus();
};
function homesRecent() {
  const list = settings.recent ? store.get('homes', []) : [];
  $('#homes-recent').innerHTML = list.length ? `<small>${esc(t('drop.recent'))}</small>` + list.map((x, i) => `<button type="button" data-i="${i}">${icon('house')}<span>${esc(homesTown(x))}</span></button>`).join('') : '';
  $$('#homes-recent button').forEach(b => b.onclick = () => homesOpen({codes: [list[b.dataset.i].code]}));
}
// The cities, while the name is typed.
{
  const input = $('#homes-town'), list = $('#homes-towns');
  let found = [], cur = 0, timer = 0, turn = 0;
  const shown = on => { list.classList.toggle('show', on); input.setAttribute('aria-expanded', String(on)); };
  const paint = () => {
    list.innerHTML = found.map((x, i) => `<div role="option" id="homes-town-${i}" aria-selected="${i === cur}" class="${i === cur ? 'cur' : ''}" data-i="${i}">${esc(homesTown(x))}</div>`).join('');
    if (found.length) input.setAttribute('aria-activedescendant', 'homes-town-' + cur); else input.removeAttribute('aria-activedescendant');
    shown(found.length > 0);
    list.querySelectorAll('div').forEach(d => { d.onmousedown = e => { e.preventDefault(); go(Number(d.dataset.i)); }; });
  };
  const go = i => { if (!found[i]) return; input.value = homesTown(found[i]); shown(false); homesOpen({codes: [found[i].code]}); };
  const look = async () => {
    const my = ++turn;
    try {
      const {towns} = await api('homes/towns', {q: input.value});
      if (my === turn) { found = towns; cur = 0; paint(); status($('#homes-status'), '', ''); }
    } catch (e) { if (my === turn) status($('#homes-status'), 'warn', esc(e.message)); }
  };
  input.oninput = () => { clearTimeout(timer); timer = setTimeout(look, 180); };
  input.onblur = () => shown(false);
  input.onfocus = () => shown(found.length > 0 && !!input.value);
  input.onkeydown = e => {
    const step = {ArrowDown: 1, ArrowUp: -1}[e.key];
    if (step && found.length) { e.preventDefault(); cur = (cur + step + found.length) % found.length; paint(); }
    if (e.key === 'Enter') { e.preventDefault(); go(cur); }
    if (e.key === 'Escape') shown(false);
  };
}

// ------------------------------------------------------------------ counting
// Counts `pick`; only the answer to the last question is shown.
async function homesPick(pick, name, fit) {
  const turn = ++homes.turn;
  homes.pick = pick; homes.name = name;
  homesPaintRows();
  $('#homes-busy').hidden = false;
  try {
    const j = await api('homes/count', {pick});
    if (turn !== homes.turn || !homes.open) return;
    homes.tally = j.tally;
    if (pick.kind === 'near') homes.near = j.tally;
    if (pick.kind === 'area') homes.name = t('homes.area', {ha: homesNumber(j.tally.area_ha, 1)});
    homesMark(j); homesPaintNow();
    if (fit && j.tally.box) homesView.fitTo(homesBox(j.tally.box));
  } catch (e) { if (turn === homes.turn) toast(e.message, true); } finally { if (turn === homes.turn) $('#homes-busy').hidden = true; }
}
const homesPicked = by => homes.pick.kind === 'some' && homes.pick.by === by ? homes.pick.ids : [];
function homesChoose(by, id, name, add, fit) {
  let ids = [id];
  homes.names.set(by + id, name);
  if (add) { const before = homesPicked(by); ids = before.includes(id) ? before.filter(x => x !== id) : [...before, id]; }
  if (!ids.length) return homesPick({kind: 'all'}, '');
  return homesPick({kind: 'some', by, ids}, ids.length > 1 ? t('homes.many', {n: ids.length}) : homes.names.get(by + ids[0]), fit);
}
function homesNear(fit) {
  const {lines} = homes.open.network;
  return homesPick({kind: 'near', reach: homes.reach}, lines.length ? t('homes.near', {m: homesNumber(homes.reach)}) : t('homes.inside'), fit);
}
const homesNearSoon = latest(() => homes.open && homesNear(false));

// ------------------------------------------------------------------ the panel
const homesCell = (label, value, title = '') => `<div${title ? ` title="${esc(title)}"` : ''}><span>${esc(label)}</span><b>${esc(value)}</b></div>`;
const homesPer100 = x => x.length_m >= 50 ? x.homes / x.length_m * 100 : null;
function homesPaintNow() {
  const x = homes.tally, all = homes.pick.kind === 'all';
  if (!x) { $('#homes-now').innerHTML = ''; return; }
  const cells = [homesCell(t('homes.houses'), homesNumber(x.houses + x.condos)), homesCell(t('homes.flats'), homesNumber(x.flats))];
  if (x.length_m !== null) cells.push(homesCell(t('homes.per100'), homesPer100(x) === null ? '—' : homesNumber(homesPer100(x), 1), t('homes.per100_t')));
  else cells.push(homesCell(t('homes.density'), x.density === null ? '—' : homesNumber(x.density, 1), t('homes.density_t')));
  if (homes.open.census) cells.push(homesCell(t('homes.people'), homesNumber(x.people), t('homes.people_t')), homesCell(t('homes.income'), x.income === null ? '—' : 'R$ ' + homesNumber(x.income), t('homes.income_t')));
  cells.push(homesCell(t('homes.shops'), homesNumber(x.shops)));
  if (x.sites) cells.push(homesCell(t('homes.sites'), homesNumber(x.sites)));
  $('#homes-now').innerHTML = `<div class="what" title="${esc(homes.name)}">${esc(all ? t('homes.all') : homes.name || t('homes.no_name'))}</div>
    <div class="big"><b>${homesNumber(x.homes)}</b><span class="muted">${esc(t('homes.homes'))}</span></div><div class="cb">${cells.join('')}</div>`;
  $('#homes-clear').disabled = all;
  const {metres, lines} = homes.open.network;
  if (homes.near) $('#homes-near-stats').innerHTML = [homesCell(t('homes.passed'), homesNumber(homes.near.homes))].concat(lines.length
    ? [homesCell(t('homes.cable'), poleMetres(metres)), homesCell(t('homes.per_km'), metres ? homesNumber(homes.near.homes / metres * 1000) : '—')] : []).join('');
}
function homesPaintTabs() {
  $$('#homes-tabs button').forEach(b => { b.classList.toggle('on', b.dataset.tab === homes.tab); b.setAttribute('aria-selected', String(b.dataset.tab === homes.tab)); });
  const near = homes.tab === 'near', {lines, areas} = homes.open.network;
  if (!near) $('#homes-tab-list').setAttribute('aria-labelledby', 'homes-by-' + homes.tab);
  $('#homes-tab-list').hidden = near; $('#homes-tab-near').hidden = !near;
  $('#homes-near').hidden = !lines.length && !areas.length;
  $$('#homes-near label, #homes-near .row').forEach(el => { el.hidden = !lines.length; });
  $('#homes-net span').textContent = t(lines.length || areas.length ? 'homes.net_other' : 'homes.net_open');
  $('#homes-reach').value = $('#homes-reach-range').value = homes.reach;
}
function homesPaintAll() {
  $('#homes-name').textContent = $('#homes-name').title = homesTitle();
  homesPaintTabs(); homesPaintNow(); homesPaintLegend();
}
let homesListTurn = 0;
async function homesList() {
  if (homes.tab === 'near' || !homes.open) return;
  const turn = ++homesListTurn, by = homes.tab, q = $('#homes-find').value.trim();
  try {
    const j = await api('homes/list', {by, q, dense: $('#homes-sort').value === 'dense', limit: 200});
    if (turn !== homesListTurn || !homes.open) return;
    homes.rows = j.rows; homes.rowsBy = by;
    $('#homes-total').textContent = t('homes.found', {n: homesNumber(j.total), h: homesNumber(j.homes)});
    $('#homes-sum').hidden = !q || j.total < 2;
    homesPaintRows(j.total);
    $('#homes-list').scrollTop = 0;
  } catch (e) { toast(e.message, true); }
}
function homesPaintRows(total = homes.rowsTotal) {
  homes.rowsTotal = total;
  const by = homes.rowsBy, on = homesPicked(by), list = $('#homes-list'), had = list.contains(document.activeElement) && [document.activeElement.closest('.homes-row')?.dataset.id, document.activeElement.tagName];
  if (!by) return;
  list.innerHTML = homes.rows.map(r => {
    const name = r.name || t('homes.no_name'), rate = by === 'street' ? homesPer100(r) : r.density;
    return `<div class="homes-row ${on.includes(r.id) ? 'on' : ''}" data-id="${r.id}"><input type="checkbox" ${on.includes(r.id) ? 'checked' : ''} aria-label="${esc(t('homes.choose', {name}))}">
      <button type="button" title="${esc(name)}"><span class="nm">${esc(name)}${r.place ? `<small>${esc(r.place)}</small>` : ''}</span>
      <span class="n">${homesNumber(r.homes)}<small>${rate === null ? '—' : homesNumber(rate, 1) + (by === 'street' ? '/100 m' : '/ha')}</small></span></button></div>`;
  }).join('') + (homes.rows.length < total ? `<p class="muted none">${esc(t('homes.more', {n: homes.rows.length}))}</p>` : '') || `<p class="muted none">${esc(t('homes.none'))}</p>`;
  // Painted again under the keyboard: the focus stays where it was.
  if (had && had[0]) list.querySelector(`[data-id="${had[0]}"] ${had[1].toLowerCase()}`)?.focus({preventScroll: true});
}
$('#homes-list').addEventListener('click', e => {
  const row = e.target.closest('.homes-row');
  if (!row) return;
  const id = Number(row.dataset.id), r = homes.rows.find(x => x.id === id), box = e.target.matches('input');
  if (!box && !e.target.closest('button')) return;
  homesStopDrawing();
  homesChoose(homes.rowsBy, id, r.name || t('homes.no_name'), box || e.ctrlKey || e.metaKey, !box);
});
const homesListSoon = latest(homesList);
$('#homes-find').oninput = homesListSoon;
$('#homes-sort').onchange = homesList;
$('#homes-sum').onclick = () => { const q = $('#homes-find').value.trim(); homesStopDrawing(); homesPick({kind: 'found', by: homes.tab, q}, t('homes.search_of', {q}), true); };
$$('#homes-tabs button').forEach(b => b.onclick = () => {
  homes.tab = b.dataset.tab; homesPaintTabs(); homesList();
  const {lines, areas} = homes.open.network;
  if (homes.tab === 'near' && homes.pick.kind !== 'near' && (lines.length || areas.length)) { homesStopDrawing(); homesNear(true); }
});
['#homes-reach', '#homes-reach-range'].forEach(id => { $(id).oninput = e => {
  const m = Number(e.target.value);
  if (!(m >= 1)) return;
  homes.reach = Math.min(2000, m);
  ['#homes-reach', '#homes-reach-range'].filter(x => x !== id).forEach(x => { $(x).value = homes.reach; });
  homesNearSoon();
}; });

// ------------------------------------------------------------------ the map
const homesLayers = {};
let homesWired = false;
function homesWire() {
  if (homesWired) return;
  homesWired = true;
  const m = homesView.map;
  ['shapes', 'marks', 'file', 'area'].forEach(name => { homesLayers[name] = L.layerGroup().addTo(m); });
  m.on('moveend', homesLook);
  m.on('click', e => homes.drawing && homesCorner(e.latlng));
  m.on('dblclick', () => homes.drawing && homesFinish());
  homesView.fit = () => { const b = homes.tally && homes.tally.box; if (b) homesView.fitTo(homesBox(b)); };
}
const homesLook = latest(async () => {
  if (!homes.open || current() !== 'homes') return;
  const m = homesView.map, b = m.getBounds().pad(.1);
  let j;
  try { j = await api('homes/view', {box: [b.getWest(), b.getSouth(), b.getEast(), b.getNorth()], zoom: m.getZoom()}); } catch (e) { return toast(e.message, true); }
  if (!homes.open) return;
  const layer = homesLayers.shapes, renderer = homesView.canvas;
  layer.clearLayers();
  j.shapes.forEach(s => {
    const shape = L.polygon(s.ring.map(homesPoint), {renderer, color: j.cell ? homes.open.classes[s.class].color : '#fff', weight: j.cell ? 0 : 1, opacity: .8, fillColor: homes.open.classes[s.class].color, fillOpacity: j.cell ? .6 : .55});
    shape.bindTooltip(esc(t('homes.block_tip', {h: homesNumber(s.homes), d: homesNumber(s.density, 1)})), {sticky: true});
    shape.on('click', e => {
      if (homes.drawing || homesView.measuring) return;
      if (s.id === null) return m.setView(e.latlng, m.getZoom() + 2);
      homesChoose('block', s.id, t('homes.block_tip', {h: homesNumber(s.homes), d: homesNumber(s.density, 1)}), e.originalEvent.ctrlKey || e.originalEvent.metaKey);
    });
    layer.addLayer(shape);
  });
  j.doors.forEach(d => layer.addLayer(L.circleMarker(homesPoint(d.at), {renderer, radius: d.homes > 1 ? 6 : 4, color: '#14161d', weight: 1, fillColor: d.homes ? '#fff' : '#3b82f6', fillOpacity: 1})
    .bindTooltip(`<b>${esc(d.name)}</b><br>${[d.homes && t('homes.door_tip', {h: d.homes}), d.others && t('homes.door_other', {n: d.others})].filter(Boolean).map(esc).join(' · ')}`)));
  homes.cell = j.cell;
  Object.values(homesLayers).slice(1).forEach(l => l.eachLayer(x => x.bringToFront && x.bringToFront()));
  homesPaintLegend();
});
function homesMark(j) {
  const layer = homesLayers.marks, renderer = homesView.canvas;
  layer.clearLayers();
  j.rings.forEach(ring => layer.addLayer(L.polygon(ring.map(homesPoint), {renderer, color: '#22d3ee', weight: 3, fill: false, interactive: false})));
  j.spots.forEach(p => layer.addLayer(L.circleMarker(homesPoint(p), {renderer, radius: 3.5, color: '#083344', weight: 1, fillColor: '#22d3ee', fillOpacity: 1, interactive: false})));
  if (homes.pick.kind !== 'area') homesLayers.area.clearLayers();
}
function homesDrawFile() {
  const layer = homesLayers.file, {lines, areas} = homes.open.network, look = {renderer: homesView.canvas, color: '#2563eb', weight: 4, interactive: false};
  layer.clearLayers();
  lines.forEach(l => layer.addLayer(L.polyline(l.map(homesPoint), look)));
  // Areas are only an outline when the cables are what counts.
  areas.forEach(a => layer.addLayer(L.polygon(a.map(homesPoint), {...look, weight: lines.length ? 1.5 : 3, fill: false})));
}
function homesPaintLegend() {
  const {classes} = homes.open, cell = homes.cell;
  $('#homes-legend').innerHTML = `<b>${esc(t('homes.legend'))}</b>` + classes.map((c, i) => `<div><i style="--c:${c.color}"></i>${classes[i + 1] ? `${c.from}–${classes[i + 1].from}` : `${c.from}+`}</div>`).join('')
    + `<small>${esc(cell ? t('homes.legend_cell', {m: cell >= 1000 ? homesNumber(cell / 1000) + ' km' : cell + ' m'}) : t('homes.legend_block'))}</small>`;
}

// ------------------------------------------------------------------ drawing an area
function homesDraw() {
  if (homes.drawing) return homesStopDrawing(true);
  homesView.measure(false);
  homes.drawing = {points: []}; homesLayers.area.clearLayers();
  homesView.map.doubleClickZoom.disable(); homesView.el.classList.add('picking'); homesView.setHint(t('homes.draw_hint'));
  $('#homes-draw').classList.add('on'); $('#homes-draw').setAttribute('aria-pressed', 'true');
}
function homesCorner(at) {
  const {points} = homes.drawing, m = homesView.map, near = p => m.latLngToContainerPoint(p).distanceTo(m.latLngToContainerPoint(at));
  if (points.length > 2 && near(points[0]) < 12) return homesFinish();
  // The second click of a double click is not another corner.
  if (points.length && near(points[points.length - 1]) < 4) return;
  points.push(at); homesPaintArea(points);
  if (points.length > 2) homesPick({kind: 'area', ring: points.map(p => [p.lng, p.lat])}, '');
}
function homesPaintArea(points) {
  const layer = homesLayers.area, look = {pane: 'tools', color: '#22d3ee', weight: 3, interactive: false};
  layer.clearLayers();
  layer.addLayer(L.polygon(points, {...look, fillOpacity: .12}));
  if (homes.drawing) points.forEach(p => layer.addLayer(L.circleMarker(p, {...look, radius: 5, fillColor: '#fff', fillOpacity: 1})));
}
function homesFinish() {
  const {points} = homes.drawing;
  if (points.length < 3) return homesStopDrawing(true);
  homesStopDrawing(); homesPaintArea(points);
}
function homesStopDrawing(back) {
  if (!homes.drawing) return;
  const began = homes.pick.kind === 'area';
  homes.drawing = null;
  homesView.map.doubleClickZoom.enable(); homesView.el.classList.remove('picking'); homesView.setHint('');
  $('#homes-draw').classList.remove('on'); $('#homes-draw').setAttribute('aria-pressed', 'false');
  if (back) { homesLayers.area.clearLayers(); if (began) homesPick({kind: 'all'}, ''); }
}
$('#homes-draw').onclick = homesDraw;
$('#homes-clear').onclick = () => { homesStopDrawing(); homesPick({kind: 'all'}, '', true); };
document.addEventListener('keydown', e => {
  if (current() !== 'homes' || !homes.drawing || settingsOpen()) return;
  if (e.key === 'Escape') { e.preventDefault(); homesStopDrawing(true); }
  if (e.key === 'Enter' && !e.target.closest('button, input, select')) { e.preventDefault(); homesFinish(); }
});

// ------------------------------------------------------------------ files
const homesSave = format => click => homes.open && busy(click.currentTarget, async () => {
  const name = homes.pick.kind === 'all' ? t('homes.all') : homes.name || t('homes.no_name'), town = homesTitle();
  const j = await api('homes/export', {pick: homes.pick, format, doors: $('#homes-doors').checked, lang: LANG, title: `${t('nav.homes_s')} - ${town}${homes.pick.kind === 'all' ? '' : ' - ' + name}`, what: `${town} · ${name}`});
  offerDownload('#homes-res', j.file);
});
$('#homes-xlsx').onclick = homesSave('xlsx');
$('#homes-kmz').onclick = homesSave('kmz');
onShow.homes = () => { if (homes.open) homesLook(); else { homesRecent(); homesView.ensure(); } };
rerenders.push(() => { homesRecent(); if (homes.open) { homesPaintAll(); homesPaintRows(); homesList(); } });
