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
  each: false,         // whether every address is on the map
  marks: null, offer: null,
};
const homesNumber = (value, digits = 0) => Number(value).toLocaleString(LANG === 'pt' ? 'pt-BR' : 'en', {maximumFractionDigits: digits});
const homesTown = town => town.uf ? `${town.name} – ${town.uf}` : town.name;
const homesTitle = () => homes.open.towns.map(homesTown).join(', ');
const homesPoint = ([lon, lat]) => [lat, lon];
const homesDay = date => { const [y, m] = date.split('-').map(Number); return new Date(y, m - 1, 15).toLocaleDateString(LANG === 'pt' ? 'pt-BR' : 'en', {month: 'long', year: 'numeric'}); };
// What the map shows and a click counts: neighbourhoods, streets or blocks, as in the list.
const homesBy = () => homes.tab === 'near' ? 'block' : homes.tab;
const homesClass = density => homes.open.classes.reduce((at, c, i) => density >= c.from ? i : at, 0);
const homesWord = density => t('homes.class_' + homesClass(density));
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
    $('#homes-res').classList.remove('show'); $('#homes-find').value = ''; homes.shown = []; homes.view = null;
    const one = j.towns.length === 1 && j.towns[0];
    if (one && settings.recent) store.set('homes', [{code: one.code, name: one.name, uf: one.uf}, ...store.get('homes', []).filter(x => x.code !== one.code)].slice(0, 4));
    if (!homesView.ensure()) return;
    homesWire();
    homesView.el.querySelector('.map-empty')?.remove();
    homes.offer = null; homesOffer();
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
    homes.marks = j.marks; homesMark(); homesPaintNow(); homesPaintMap(); homesEach();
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
const homesCell = (label, value, title = '', pic = '') => `<div${title ? ` title="${esc(title)}"` : ''}><span>${pic && icon(pic)}${esc(label)}</span><b>${esc(value)}</b></div>`;
const homesPer100 = x => x.length_m >= 50 ? x.total / x.length_m * 100 : null;
function homesPaintNow() {
  const x = homes.tally, all = homes.pick.kind === 'all', {recent, census} = homes.open;
  if (!x) { $('#homes-now').innerHTML = ''; return; }
  const main = [], profile = [];
  if (x.length_m !== null) main.push(homesCell(t('homes.per100'), homesPer100(x) === null ? '—' : homesNumber(homesPer100(x)), t('homes.per100_t')));
  else main.push(homesCell(t('homes.density'), x.density === null ? '—' : homesWord(x.density), x.density === null ? '' : t('homes.density_t', {n: homesNumber(x.density)})));
  if (recent) main.push(homesCell(t('homes.off'), homesNumber(x.off), t('homes.off_t')), homesCell(t('homes.trade'), homesNumber(x.trade), t('homes.trade_t'), 'store'));
  profile.push(homesCell(t('homes.houses'), homesNumber(x.houses + x.condos), '', 'house'), homesCell(t('homes.flats'), homesNumber(x.flats), '', 'building'));
  if (census) profile.push(homesCell(t('homes.people'), homesNumber(x.people), t('homes.people_t')), homesCell(t('homes.income'), x.income === null ? '—' : 'R$ ' + homesNumber(x.income), t('homes.income_t')));
  profile.push(homesCell(t('homes.shops'), homesNumber(x.shops), '', 'store'), homesCell(t('homes.sites'), homesNumber(x.sites)));
  const open = homes.profile ?? (!recent && innerHeight > 800);
  $('#homes-now').innerHTML = `<div class="what" title="${esc(homes.name)}">${esc(all ? t('homes.all') : homes.name || t('homes.no_name'))}</div>
    <div class="big"><b>${homesNumber(x.total)}</b><span class="muted">${esc(t('homes.homes'))}</span></div>
    <div class="cap">${esc(recent ? t('homes.when', {d: homesDay(recent)}) : t('homes.when_census'))}</div>
    <div class="cb">${main.join('')}</div>
    <details ${open ? 'open' : ''}><summary>${esc(t(recent ? 'homes.profile_n' : 'homes.profile', {n: homesNumber(x.homes)}))}</summary><div class="cb">${profile.join('')}</div></details>`;
  $('#homes-now details').ontoggle = e => { homes.profile = e.target.open; };
  $('#homes-clear').disabled = all;
  const {metres, lines} = homes.open.network;
  if (homes.near) $('#homes-near-stats').innerHTML = [homesCell(t('homes.passed'), homesNumber(homes.near.total))].concat(lines.length
    ? [homesCell(t('homes.cable'), poleMetres(metres)), homesCell(t('homes.per_km'), metres ? homesNumber(homes.near.total / metres * 1000) : '—')] : []).join('');
}
// The homes on the power network are newer than the Census, but come in a big file: it is offered.
async function homesOffer() {
  const box = $('#homes-newer'), mine = homes.open;
  box.hidden = true;
  let offer;
  try { offer = await api('homes/offer', {codes: mine.towns.map(x => x.code)}); } catch (e) { return; } // no internet, or no distributor
  if (homes.open !== mine || !offer.date || (mine.recent && mine.recent >= offer.date)) return;
  homes.offer = offer; homesPaintOffer();
}
function homesPaintOffer() {
  const box = $('#homes-newer'), {offer} = homes;
  box.hidden = !offer;
  if (!offer || homes.fetching) return;
  const size = offer.bytes > 1e9 ? homesNumber(offer.bytes / 1e9, 1) + ' GB' : homesNumber(Math.max(1, offer.bytes / 1e6)) + ' MB';
  box.innerHTML = `<div>${esc(t('homes.newer', {d: homesDay(offer.date)}))}${offer.bytes ? ' ' + esc(t('homes.newer_size', {s: size})) : ''}</div><button type="button" class="btn block" id="homes-fetch">${icon('download')}<span>${esc(t('homes.newer_go'))}</span></button>`;
  $('#homes-fetch').onclick = homesFetch;
}
async function homesFetch() {
  const box = $('#homes-newer'), mine = homes.open;
  homes.fetching = true;
  box.innerHTML = `<div class="pbar"><div class="pbar-label"><span role="status"></span><b></b></div><div class="pbar-track"><div class="pbar-fill indet"></div></div></div><small class="muted">${esc(t('homes.newer_wait'))}</small>`;
  const tick = async () => {
    const p = await api('poles/progress', {}).catch(() => null);
    if (!p || !homes.fetching) return;
    const share = p.total > 0 ? Math.min(1, p.done / p.total) * 100 : 0, fill = box.querySelector('.pbar-fill');
    if (!fill) return;
    box.querySelector('span').textContent = t(p.stage === 'download' ? 'homes.fetching' : 'poles.progress.' + (p.stage || 'start'));
    box.querySelector('b').textContent = share ? Math.floor(share) + '%' : '';
    fill.classList.toggle('indet', !share); fill.style.width = share ? share.toFixed(1) + '%' : '';
  };
  const timer = setInterval(tick, 400); tick();
  try {
    await api('homes/fetch', {codes: mine.towns.map(x => x.code)});
    if (homes.open !== mine) return;
    // Numbers may change with neighbourhoods that are new; the choice is made again.
    homes.open = {...mine, ...await api('homes/open', {again: true})};
    homes.offer = null; homes.names.clear();
    await Promise.all([homesList(), homes.pick.kind === 'near' ? homesNear(false) : homes.pick.kind === 'area' ? homesPick(homes.pick, '') : homesPick({kind: 'all'}, '')]);
    homesLook(); toast(t('homes.newer_done', {d: homesDay(homes.open.recent)}));
  } catch (e) { if (homes.open === mine) toast(e.message, true); } finally { homes.fetching = false; clearInterval(timer); if (homes.open) homesPaintOffer(); }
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
  homesPaintTabs(); homesPaintNow(); homesPaintLegend(); homesPaintOffer();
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
      <span class="n">${homesNumber(r.total)}<small>${rate === null ? '—' : by === 'street' ? esc(t('homes.each100', {n: homesNumber(rate)})) : `<i style="--c:${homes.open.classes[homesClass(rate)].color}"></i>${esc(homesWord(rate))}`}</small></span></button></div>`;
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
  homes.tab = b.dataset.tab; homesPaintTabs(); homesList(); homesLook();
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
  m.createPane('band').style.zIndex = 390;
  ['shapes', 'band', 'marks', 'file', 'doors', 'buildings', 'tags', 'area'].forEach(name => { homesLayers[name] = L.layerGroup().addTo(m); });
  m.on('moveend', homesLook);
  m.on('zoomend', () => homes.open && homesBand());
  m.on('zoomstart', () => ['tags', 'buildings', 'doors'].forEach(k => homesLayers[k].clearLayers()));
  m.on('click', e => {
    if (homes.drawing) return homesCorner(e.latlng);
    if (homes.open && homes.tab === 'street' && !homesView.measuring) homesAt('street', e.latlng, e.originalEvent.ctrlKey || e.originalEvent.metaKey);
  });
  m.on('dblclick', () => homes.drawing && homesFinish());
  homesView.fit = () => { const b = homes.tally && homes.tally.box; if (b) homesView.fitTo(homesBox(b)); };
}
const homesTip = s => `<b>${esc(s.name || t('homes.no_name'))}</b><br>${esc(t('homes.tip', {h: homesNumber(s.homes), d: homesWord(s.density).toLowerCase()}))}`;
const homesLook = latest(async () => {
  if (!homes.open || current() !== 'homes') return;
  const m = homesView.map, b = m.getBounds().pad(.1), by = homesBy();
  let j;
  try { j = await api('homes/view', {by, box: [b.getWest(), b.getSouth(), b.getEast(), b.getNorth()], zoom: m.getZoom()}); } catch (e) { return toast(e.message, true); }
  if (!homes.open || by !== homesBy()) return;
  const layer = homesLayers.shapes, renderer = homesView.canvas;
  layer.clearLayers(); homes.shown = [];
  j.shapes.forEach(s => {
    const shape = L.polygon(s.rings.map(r => r.map(homesPoint)).map(r => [r]), {renderer, color: '#fff', fillColor: homes.open.classes[s.class].color});
    shape.bindTooltip(homesTip(s), {sticky: true});
    shape.on('mouseover', () => homes.drawing || shape.setStyle({weight: 4, opacity: 1}));
    shape.on('mouseout', () => homesPaintShape({s, shape}));
    shape.on('click', async e => {
      if (homes.drawing || homesView.measuring) return;
      L.DomEvent.stopPropagation(e);
      const add = e.originalEvent.ctrlKey || e.originalEvent.metaKey, by = homesBy(); // the tab may have changed since
      if (by === 'hood' && j.by !== 'hood') return homesAt('hood', e.latlng, add);
      // Too far to see the blocks: the click brings them closer.
      if (j.by !== by && by === 'block') return m.setView(e.latlng, 16);
      if (by === 'street') return homesAt('street', e.latlng, add);
      homesChoose(by, s.id, s.name || t('homes.no_name'), add);
    });
    homes.shown.push({s, shape}); layer.addLayer(shape);
  });
  homes.view = j.by;
  homesPaintMap(); homesPaintLegend(); homesEach();
});
async function homesAt(by, at, add) {
  const found = await api('homes/at', {by, at: [at.lng, at.lat]}).catch(() => null);
  if (found) homesChoose(by, found.id, found.name || t('homes.no_name'), add);
}
// With something chosen the rest fades, so that only the choice is seen.
const homesIsOn = s => homes.pick.kind === 'some' && homes.pick.by === homes.view && homes.pick.ids.includes(s.id);
function homesPaintShape({s, shape}) {
  const all = homes.pick.kind === 'all', on = homesIsOn(s);
  shape.setStyle({weight: all ? 1.5 : 1, opacity: all ? .9 : .35, fillOpacity: all ? .5 : on ? .4 : .08});
}
function homesPaintMap() {
  if (!homesWired) return;
  (homes.shown || []).forEach(homesPaintShape);
  homesFront(); homesTags(); homesBuildings();
}
const homesFront = () => ['file', 'marks'].forEach(k => homesLayers[k].eachLayer(x => x.bringToFront && x.bringToFront()));
// Names over the neighbourhoods and numbers over the blocks, the biggest first, none over another.
function homesTags() {
  const m = homesView.map, layer = homesLayers.tags, taken = [], all = homes.pick.kind === 'all', hoods = homes.view === 'hood';
  layer.clearLayers();
  if (!all && homes.pick.kind !== 'some') return;
  if (!hoods && m.getZoom() < 16) return;
  const seen = m.getBounds();
  [...homes.shown || []].filter(({s}) => all || homesIsOn(s)).sort((a, b) => b.s.homes - a.s.homes).forEach(({s, shape}) => {
    const at = homesPoint(s.at), p = m.latLngToContainerPoint(at), name = s.name || t('homes.no_name');
    if (!seen.contains(at) || !Math.round(s.homes)) return;
    const w = hoods ? Math.max(62, name.length * 7.2 + 16) : 40, h = hoods ? 38 : 18, box = [p.x - w / 2, p.y - h / 2, p.x + w / 2, p.y + h / 2];
    if (taken.some(q => box[0] < q[2] && box[2] > q[0] && box[1] < q[3] && box[3] > q[1])) return;
    // A name much wider than its place would seem to be of the neighbour.
    const b = shape.getBounds(), wide = m.latLngToContainerPoint(b.getNorthEast()).x - m.latLngToContainerPoint(b.getSouthWest()).x;
    if (all && w > wide * (hoods ? 1.5 : 1)) return;
    taken.push(box);
    const n = icon(s.tall ? 'building' : 'house') + homesNumber(s.homes);
    const html = hoods ? `<div class="homes-tag ${all ? '' : 'on'}">${esc(name)}<small>${n}</small></div>` : `<div class="homes-tag ${all ? 'n' : 'on'}">${n}</div>`;
    layer.addLayer(L.marker(at, {icon: L.divIcon({className: '', iconSize: [0, 0], html}), interactive: false, keyboard: false, zIndexOffset: 5000}));
  });
}
function homesMark() {
  const layer = homesLayers.marks, renderer = homesView.canvas, {rings, lines, spots} = homes.marks;
  layer.clearLayers();
  const both = (make, at) => [['#fff', 7], ['#1d4ed8', 3.5]].forEach(([color, weight]) => layer.addLayer(make(at, {renderer, color, weight, fill: false, interactive: false, lineCap: 'round', lineJoin: 'round'})));
  rings.forEach(ring => both(L.polygon, ring.map(homesPoint)));
  if (lines.length) both(L.polyline, lines.map(l => l.map(homesPoint)));
  if (!rings.length && !lines.length) spots.forEach(p => layer.addLayer(L.circleMarker(homesPoint(p), {renderer, radius: 4, color: '#fff', weight: 1.5, fillColor: '#1d4ed8', fillOpacity: 1, interactive: false})));
  if (homes.pick.kind !== 'area') homesLayers.area.clearLayers();
  homesBand();
}
// The ground within reach of the cables, as wide as it is on the map.
function homesBand() {
  const layer = homesLayers.band, m = homesView.map, {lines} = homes.open.network;
  layer.clearLayers();
  if (homes.pick.kind !== 'near' || !lines.length) return;
  const at = m.getCenter(), side = m.latLngToContainerPoint(at).distanceTo(m.latLngToContainerPoint([at.lat, at.lng + .01])), metres = m.distance(at, [at.lat, at.lng + .01]);
  layer.addLayer(L.polyline(lines.map(l => l.map(homesPoint)), {pane: 'band', color: '#1d4ed8', opacity: .3, weight: Math.max(2, 2 * homes.reach * side / metres), interactive: false, lineCap: 'round', lineJoin: 'round'}));
}
const homesPin = (at, kind, size) => L.marker(at, {icon: L.divIcon({className: '', iconSize: [size, size], html: `<div class="homes-pin ${kind}" style="--s:${size}px">${icon(kind)}</div>`}), keyboard: false, bubblingMouseEvents: true});
const homesSeen = async more => {
  const b = homesView.map.getBounds(), {open, turn} = homes;
  const j = await api('homes/doors', {pick: homes.pick, box: [b.getWest(), b.getSouth(), b.getEast(), b.getNorth()], ...more}).catch(() => null);
  return j && open === homes.open && turn === homes.turn ? j.doors : null;
};
// The apartment buildings where they stand, bigger the more flats they have.
const homesBuildings = latest(async () => {
  const layer = homesLayers.buildings, m = homesView.map;
  if (!homes.open || m.getZoom() < 16) return layer.clearLayers();
  const doors = await homesSeen({buildings: true}), taken = [];
  if (!doors) return;
  layer.clearLayers();
  // From far, over the whole city, only the bigger ones.
  const least = homes.pick.kind !== 'all' || m.getZoom() >= 18 ? 4 : m.getZoom() === 17 ? 8 : 20;
  doors.filter(d => d.flats >= least).forEach(d => {
    const size = d.flats >= 40 ? 30 : d.flats >= 12 ? 24 : 18, at = homesPoint(d.at), p = m.latLngToContainerPoint(at);
    if (taken.some(q => Math.max(Math.abs(q.x - p.x), Math.abs(q.y - p.y)) < (q.size + size) / 2)) return; // the bigger one stays
    taken.push({x: p.x, y: p.y, size});
    layer.addLayer(homesPin(at, 'building', size).bindTooltip(`<b>${esc(t('homes.building'))}</b><br>${esc(d.name)}<br>${esc(t('homes.building_tip', {n: homesNumber(d.flats)}))}`));
  });
});
// Every address of what is chosen, only when asked for: a house, a building or a shop.
const homesEach = latest(async () => {
  const layer = homesLayers.doors;
  if (!homesWired || !homes.open) return;
  const m = homesView.map, near = m.getZoom() >= 17;
  if (homesView.hint && !homes.drawing) homesView.setHint(homes.each && !near ? t('homes.each_zoom') : '');
  if (!homes.each || !near) return layer.clearLayers();
  const doors = await homesSeen(), size = m.getZoom() >= 18 ? 18 : 14;
  if (!doors || !homes.each) return;
  layer.clearLayers();
  doors.filter(d => d.flats < 4).forEach(d => layer.addLayer(homesPin(homesPoint(d.at), d.homes ? 'house' : 'store', size)
    .bindTooltip(`<b>${esc(d.name)}</b><br>${[d.homes && t('homes.door_tip', {h: d.homes}), d.others && t('homes.door_other', {n: d.others})].filter(Boolean).map(esc).join(' · ')}`)));
});
$('#homes-each').onclick = () => {
  homes.each = !homes.each;
  $('#homes-each').classList.toggle('on', homes.each); $('#homes-each').setAttribute('aria-pressed', String(homes.each));
  homesPaintLegend(); homesEach();
};
function homesDrawFile() {
  const layer = homesLayers.file, {lines, areas} = homes.open.network, look = {renderer: homesView.canvas, color: '#2563eb', weight: 4, interactive: false};
  layer.clearLayers();
  lines.forEach(l => layer.addLayer(L.polyline(l.map(homesPoint), look)));
  // Areas are only an outline when the cables are what counts.
  areas.forEach(a => layer.addLayer(L.polygon(a.map(homesPoint), {...look, weight: lines.length ? 1.5 : 3, fill: false})));
}
function homesPaintLegend() {
  const {classes} = homes.open, far = homesBy() === 'block' && homes.view === 'hood';
  $('#homes-legend').innerHTML = `<b>${esc(t('homes.legend'))}</b>` + classes.map((c, i) => `<div><i style="--c:${c.color}"></i><span>${esc(t('homes.class_' + i))}</span><span>${classes[i + 1] ? `${c.from}–${classes[i + 1].from}` : `${c.from}+`}</span></div>`).join('')
    + `<small>${esc(t('homes.legend_s'))}</small>`
    + `<hr>` + [['house', 'dot_home'], ['building', 'building'], ...(homes.each ? [['store', 'dot_other']] : [])].map(([k, text]) => `<div><span class="homes-pin ${k}" style="--s:20px">${icon(k)}</span><span>${esc(t('homes.' + text))}</span></div>`).join('')
    + `<small>${esc(t(far ? 'homes.legend_far' : 'homes.legend_' + homesBy()))}</small>`;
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
