// SPDX-License-Identifier: GPL-3.0-or-later
// Project mode: one KMZ in, the original project and three others by different streets out, side
// by side. The one that is chosen goes to a file, or to Poles to be worked on.
'use strict';

const routeView = new Viewer('project-map');
routeView.blocked = () => true; // a click chooses a project
const ROUTE_LOOK = {original: '#94a3b8', shortest: '#ff6a2b', second: '#ff6a2b', poles: '#22c55e', elsewhere: '#a78bfa', cheapest: '#facc15'};
const routes = {source: null, title: '', answer: null, chosen: 'shortest', cable: null, stops: false, listed: false, billed: false, working: false, ask: 0,
  fibres: {}, tab: 'list', priced: -1};
const routeName = kind => t('project.' + kind);
const routeOf = kind => routes.answer.projects.find(p => p.kind === kind);
// Two decimals everywhere, so that the numbers can be compared at a glance.
const routeMetres = m => m >= 1000 ? (m / 1000).toLocaleString(LANG === 'pt' ? 'pt-BR' : 'en', {minimumFractionDigits: 2, maximumFractionDigits: 2}) + ' km' : poleMetres(Math.round(m));
const cableTitle = at => routes.answer.names[at] || t('poles.unnamed', {n: at + 1});

async function routeOpen(file) {
  if (/\.projetista$/i.test(file.name)) return openSaved(file, 'project');
  const stop = showPoleProgress('project');
  status($('#project-status'), '', '');
  try {
    const j = await api('poles/load', {cables: file, room: true});
    Object.assign(routes, {source: {file: file.name, lines: j.lines, names: j.names || [], poles: j.poles, cities: j.cities || [], stops: j.stops || []},
      title: file.name.replace(/\.[^.]+$/, ''), stops: false, answer: null, fibres: {}, tab: 'list'});
    await routeSolve(true);
  } catch (e) { routeFailed(e); } finally { stop(); }
}
function routeFailed(e) {
  routes.source = routes.answer = null;
  routePaint();
  status($('#project-status'), 'warn', esc(e.code === 'OSM_UNAVAILABLE' ? t('project.no_streets') : e.message));
}
// A project that was saved: the file it came from and what was decided, worked out again.
async function routeStart(project) {
  const edit = project.edit || {};
  priceOpen(project.prices);
  Object.assign(routes, {source: {cities: [], stops: [], ...project.source}, title: project.title, stops: !!edit.stops, fibres: {...edit.fibres}, chosen: edit.chosen || 'original', cable: null, answer: null, tab: 'list'});
  try {
    await routeSolve(true, edit.chosen);
  } catch (e) { routeFailed(e); }
}

// ------------------------------------------------------------------ saving
const routeSaved = () => ({projetista: 'project', version: 1, title: routes.title, saved: new Date().toISOString(), source: routes.source,
  edit: {stops: routes.stops, fibres: routes.fibres, chosen: routes.chosen}, prices: priceFile()});
let routeTimer;
function routeKeep() {
  clearTimeout(routeTimer);
  if (!settings.recent) return;
  routeTimer = setTimeout(() => routes.source && api('poles/keep', {screen: 'project', project: routeSaved()}).catch(() => {}), 1200);
}
async function routeForget() {
  clearTimeout(routeTimer);
  await api('poles/keep', {screen: 'project', project: null}).catch(() => {});
  $('#project-last').hidden = true;
}
const routeLast = () => paintLast('project');
async function routeSolve(fit, keep = null) {
  const {source} = routes, ask = ++routes.ask, before = routes.answer, own = [];
  Object.entries(routes.fibres).forEach(([at, n]) => { own[at] = n; });
  routes.working = true; routes.priced = priceTurn;
  $('#project-busy').hidden = !before;
  $('#project-list').classList.add('working');
  try {
    const answer = await api('project/solve', {lines: source.lines, names: source.names, poles: source.poles, stops: routes.stops ? source.stops.map(s => s.at) : [], price: priceSent(source, {own: Array.from(own, n => n || 0)})});
    if (routes.source !== source || routes.ask !== ask) return; // something newer was asked for
    routes.answer = answer;
    // The first one that really is another way.
    const cheapest = answer.projects.find(p => p.cheapest), had = before && before.projects.some(p => p.cheapest);
    const other = cheapest || answer.projects.find(p => p.kind !== 'original' && !p.alike);
    if (fit || (cheapest && !had) || !routeOf(routes.chosen)) Object.assign(routes, {chosen: other ? other.kind : 'original', cable: null});
    if (keep && routeOf(keep)) routes.chosen = keep;
    routeDraw(fit); routePaint(); routeKeep();
  } finally { if (routes.ask === ask) { routes.working = false; $('#project-list').classList.remove('working'); $('#project-busy').hidden = true; } }
}
function routeClose() {
  routes.ask++;
  Object.assign(routes, {source: null, answer: null, cable: null, working: false});
  if (routeView.map) { routeMarks.clearLayers(); routeView.show({type: 'FeatureCollection', features: []}, [], {fit: false}); routeCosts.draw(null); }
  routePaint(); routeLast();
}

// ------------------------------------------------------------------ the map
const routeCosts = new CostMarks(routeView);
const routeMarks = typeof L === 'undefined' ? {clearLayers() {}} : L.layerGroup();
function routeDraw(fit) {
  const features = [], groups = [];
  routes.answer.projects.forEach(p => {
    const name = routeName(p.kind), color = ROUTE_LOOK[p.kind];
    p.cables.forEach((cable, at) => features.push(lineFeature(cable.line, cableTitle(at), name, color, 2.5)));
    groups.push({name, count: p.cables.length, kinds: {}, color});
  });
  routeView.icons = Object.fromEntries(groups.map(g => [g.name, 'route']));
  routeView.show({type: 'FeatureCollection', features}, groups, {fit: !!fit});
  routeMark();
}
// The chosen project over the others, with its poles.
function routeMark() {
  if (!routeView.map || !routes.answer) return;
  routeMarks.addTo(routeView.map).clearLayers();
  const p = routeOf(routes.chosen), color = ROUTE_LOOK[p.kind];
  const lines = p.cables.map(cable => cable.line.map(latLng));
  lines.forEach(line => routeMarks.addLayer(L.polyline(line, {...MARK, color: '#0b0d12', weight: 8, opacity: .55})));
  lines.forEach((line, at) => routeMarks.addLayer(L.polyline(line, {...MARK, color, weight: routes.cable === at ? 7 : 4.5})));
  // From far away the poles would only hide the colour of the way.
  const places = routePlaces(), used = new Set(routeView.map.getZoom() >= 16 ? p.cables.flatMap(cable => cable.poles) : []);
  used.forEach(id => { const [lon, lat] = places.get(id).at; routeMarks.addLayer(L.circleMarker([lat, lon], {...MARK, radius: 3, color: '#0b0d12', weight: 1, fillColor: '#fff', fillOpacity: 1})); });
  // What every project links: the ends of the cables, and the stops when they count.
  const ends = lines.flatMap(line => [line[0], line[line.length - 1]]);
  if (routes.stops) ends.push(...routes.source.stops.map(s => latLng(s.at)));
  ends.forEach(end => routeMarks.addLayer(L.circleMarker(end, {...MARK, radius: 5.5, color: '#0b0d12', weight: 2, fillColor: '#fff', fillOpacity: 1})));
  routeCosts.draw(p.cost); // over the line
}
function routePlaces() {
  const moved = new Map(routes.answer.moved.map(p => [p.id, [p.lon, p.lat]]));
  return new Map(routes.source.poles.map(p => [p.id, {...p, at: moved.get(p.id) || [p.lon, p.lat], moved: moved.has(p.id)}]));
}
function routeChoose(kind, cable = null) {
  Object.assign(routes, {chosen: kind, cable, listed: routes.listed || cable !== null});
  $('#project-res').classList.remove('show');
  routeMark(); routePaint(); routeKeep();
  const card = $(`#project-list [data-kind=${kind}]`);
  if (card) card.scrollIntoView({block: 'nearest'});
}

// ------------------------------------------------------------------ the panel
const signed = (value, text) => (value < 0 ? '−' : '+') + text;
function routeSays(p) {
  if (p.kind === 'original') return t('project.original_s');
  if (p.alike) return t('project.alike');
  return t(`project.${p.kind}_s`);
}
function routePaint() {
  const on = !!routes.answer;
  $('#project-start').hidden = on; $('#project-work').hidden = !on;
  if (!on) return;
  $$('#project-tabs button').forEach(b => { b.classList.toggle('on', b.dataset.tab === routes.tab); b.setAttribute('aria-selected', String(b.dataset.tab === routes.tab)); });
  $('#project-foot').hidden = routes.tab === 'values';
  $('#project-tab-list').hidden = routes.tab !== 'list'; $('#project-tab-values').hidden = routes.tab !== 'values';
  priceHost($('#project-values'));
  if (document.activeElement !== $('#project-title')) $('#project-title').value = routes.title;
  const {projects} = routes.answer, first = projects[0];
  const least = key => Math.min(...projects.map(p => p[key]));
  const cell = (label, value, best) => `<div class="${best ? 'best' : ''}"><span>${esc(t('project.' + label))}</span><b>${esc(value)}</b></div>`;
  // The cheapest is what was asked for, so it comes first.
  const shown = [...projects].sort((a, b) => b.cheapest - a.cheapest);
  const saved = p => { const n = first.cost && first.cost.total ? Math.round((p.cost.total / first.cost.total - 1) * 100) : 0; return p === first || !n ? '' : `<em>${esc(t('project.cost_change', {n: signed(n, Math.abs(n) + '%')}))}</em>`; };
  $('#project-list').innerHTML = shown.map(p => {
    const open = p.kind === routes.chosen, change = first.length_m ? Math.round((p.length_m / first.length_m - 1) * 100) : 0;
    return `<div class="route ${open ? 'open' : ''}" data-kind="${p.kind}" style="--c:${ROUTE_LOOK[p.kind]}">
      <button type="button" class="route-main" aria-expanded="${open}">
        <span class="route-top"><i class="stroke"></i><b>${esc(routeName(p.kind))}</b>${p.cheapest && p.kind !== 'cheapest' ? `<span class="tag">${esc(t('project.cheapest_tag'))}</span>` : ''}${p.kind === 'original' ? '' : `<em>${esc(change ? signed(change, Math.abs(change) + '%') : t('project.same_length'))}</em>`}</span>
        <small>${esc(routeSays(p))}</small>
        <span class="route-cells">${cell('length', routeMetres(p.length_m), p.length_m === least('length_m'))}${cell('poles_n', poleNumber(p.poles), p.poles === least('poles'))}${cell('bare', routeMetres(p.bare_m), p.bare_m === least('bare_m'))}</span>
        ${p.cost ? `<span class="route-cost ${p.cheapest ? 'best' : ''}"><b>${money(p.cost.total)}</b>${saved(p)}<small>${esc(t('project.cost_s', {build: money(p.cost.build), rent: money(p.cost.rent_month)}))}</small></span>` : ''}
      </button>
      ${open ? `<div class="route-more">
        ${p.kind === 'original' ? '' : `<p>${esc(t('project.shared', {n: Math.round(p.shared * 100)}))}</p>`}
        ${p.cost ? `<details data-bill ${routes.billed ? 'open' : ''}><summary>${esc(t('project.bill'))}</summary>${costBill(p.cost, p.length_m)}<button type="button" class="btn sm sec block" data-do="budget">${icon('file-spreadsheet')}${esc(t('budget.export'))}</button></details>` : ''}
        <details data-list ${routes.listed ? 'open' : ''}><summary>${esc(t('project.by_cable', {n: p.cables.length}))}</summary><ul>${p.cables.map((cable, at) => { const d = Math.round(cable.length_m - first.cables[at].length_m); return `<li><button type="button" data-cable="${at}" class="${routes.cable === at ? 'on' : ''}"><span class="nm">${esc(cableTitle(at))}</span><span class="meta">${routeMetres(cable.length_m)}${p.kind === 'original' || !d ? '' : ` <i>${signed(d, routeMetres(Math.abs(d)))}</i>`}</span></button>${p.cost ? fibreSelect(p.cost.fibres[at], cableTitle(at)) : ''}</li>`; }).join('')}</ul></details>
        <div class="route-do"><button type="button" class="btn sm" data-do="export">${icon('download')}${esc(t('project.export'))}</button><button type="button" class="btn sm sec" data-do="edit">${icon('map-pin')}${esc(t('project.edit'))}</button></div></div>` : ''}</div>`;
  }).join('');
  $$('#project-list .route').forEach(card => {
    const kind = card.dataset.kind;
    card.querySelector('.route-main').onclick = () => routeChoose(kind);
    const bill = card.querySelector('[data-bill]');
    if (bill) bill.ontoggle = () => { routes.billed = bill.open; };
    const list = card.querySelector('[data-list]');
    if (list) list.ontoggle = () => { routes.listed = list.open; };
    card.querySelectorAll('[data-cable]').forEach(b => b.onclick = () => {
      const at = Number(b.dataset.cable), off = routes.cable === at;
      routeChoose(kind, off ? null : at);
      if (!off) routeView.fitTo(L.latLngBounds(routeOf(kind).cables[at].line.map(latLng)));
    });
    card.querySelectorAll('[data-fibres]').forEach((select, at) => select.onchange = () => {
      routes.fibres[at] = Number(select.value);
      routeSolve(false).catch(e => toast(e.message, true));
    });
    card.querySelectorAll('[data-do]').forEach(b => b.onclick = () => ({budget: () => routeBudget(b, kind), export: () => routeExport(b, kind), edit: () => routeEdit(kind)})[b.dataset.do]());
  });
  const {stops} = routes.source;
  $('#project-stops-row').hidden = !stops.length;
  $('#project-stops').checked = routes.stops;
  $('#project-stops-text').textContent = t(stops.length === 1 ? 'project.stop' : 'project.stops', {n: poleNumber(stops.length)});
}

// ------------------------------------------------------------------ what comes out
const routeCables = (p, folder) => p.cables.map((cable, at) => ({name: cableTitle(at), coords: cable.line, note: '', poles: cable.poles.length,
  longest_m: cable.longest_m, color: p.kind === 'original' && folder ? '#64748b' : ROUTE_LOOK[p.kind === 'original' ? 'shortest' : p.kind], folder}));
const routeTitle = kind => `${routes.title || t('project.title')} - ${routeName(kind)}`;
function routeUsed(p) {
  const cities = new Map(routes.source.cities.map(city => [city.code, city.name])), users = new Map();
  p.cables.forEach((cable, at) => new Set(cable.poles).forEach(id => users.set(id, [...(users.get(id) || []), cableTitle(at)])));
  const places = routePlaces();
  return [...users].map(([id, cables]) => {
    const item = places.get(id);
    return {id, lon: item.at[0], lat: item.at[1], used: true, city: cities.get(item.mun) || '', cables, registered: item.moved ? [item.lon, item.lat] : null};
  });
}
const routeExport = (button, kind) => busy(button, async () => {
  const p = routeOf(kind);
  const j = await api('poles/export', {title: routeTitle(kind), lang: LANG, format: 'kmz', cables: routeCables(p), poles: routeUsed(p), points: outPoints(p.cost, boxesOf(routes.source), p.cables.map((_, at) => cableTitle(at)))});
  offerDownload('#project-res', j.file);
});
const routeBudget = (button, kind) => busy(button, () => {
  const p = routeOf(kind);
  return budgetExport('#project-res', {title: routes.title, name: routeName(kind), source: routes.source, cost: p.cost, files: boxesOf(routes.source), poles: routeUsed(p),
    cables: p.cables.map((cable, at) => ({name: cableTitle(at), way: cable.length_m, poles: cable.poles.length, longest: cable.longest_m})),
    compare: routes.answer.projects.map(q => ({...q, name: routeName(q.kind)}))});
});
$('#project-all').onclick = click => busy(click.currentTarget, async () => {
  const cables = routes.answer.projects.flatMap(p => routeCables(p, routeName(p.kind)));
  const j = await api('poles/export', {title: `${routes.title} - ${t('project.compare')}`, lang: LANG, format: 'kmz', cables, poles: []});
  offerDownload('#project-res', j.file);
});
// The project goes on in Poles, where each cable and pole can be changed.
async function routeEdit(kind) {
  if (pole.source && pole.undo.length && !confirm(t('project.replace'))) return;
  const {source, answer} = routes, p = routeOf(kind);
  show('poles');
  const stop = showPoleProgress();
  try {
    const cables = {};
    Object.entries(routes.fibres).forEach(([at, fibres]) => { cables[at] = {fibres}; });
    await poleStart({file: source.file, lines: p.kind === 'original' ? answer.drawn : p.cables.map(cable => cable.line),
      names: answer.names.map((_, at) => cableTitle(at)), poles: source.poles, cities: source.cities, stops: source.stops}, routeTitle(kind), {...newEdit(), cables});
  } catch (e) { pole.source = null; polePaint(); toast(e.message, true); } finally { stop(); }
}

// ------------------------------------------------------------------ wiring
dropzone('project-drop', file => routeOpen(file));
$('#project-new').onclick = routeClose;
$('#project-save').onclick = () => save({name: (routes.title || 'projeto') + '.projetista', b64: base64(JSON.stringify(routeSaved()))});
$('#project-continue').onclick = () => openLast('project');
$$('#project-tabs button').forEach(b => b.onclick = () => { routes.tab = b.dataset.tab; routePaint(); });
$('#price-brief').onclick = () => { routes.tab = 'values'; routePaint(); };
$('#project-title').onchange = e => { routes.title = e.target.value.trim() || routes.source.file.replace(/\.[^.]+$/, ''); e.target.value = routes.title; routeKeep(); };
$('#project-stops').onchange = e => {
  routes.stops = e.target.checked;
  routeSolve(false).catch(error => { routes.stops = !routes.stops; routePaint(); toast(error.message, true); });
};
let routeWired = false;
onShow.project = () => { routeWire(); if (routes.answer) { priceHost($('#project-values')); priceApply(); } else if (!routes.source) routeLast(); };
function routeWire() {
  if (routeWired || !routeView.ensure()) return;
  routeWired = true;
  routeView.map.on('zoomend', routeMark);
  const near = latlng => {
    if (!routes.answer) return null;
    const m = routeView.map, p = m.latLngToContainerPoint(latlng);
    let best = null, gap = 12;
    // The chosen one is on top, so it wins where they go together.
    [...routes.answer.projects].sort((a, b) => (b.kind === routes.chosen) - (a.kind === routes.chosen)).forEach(project => {
      if (project.kind !== routes.chosen && routeView.isHidden(routeName(project.kind))) return;
      project.cables.forEach((cable, at) => {
        let before = null;
        cable.line.forEach(c => {
          const q = m.latLngToContainerPoint([c[1], c[0]]);
          if (before) { const d = L.LineUtil.pointToSegmentDistance(p, before, q); if (d < gap - .5) { gap = d; best = {kind: project.kind, at}; } }
          before = q;
        });
      });
    });
    return best;
  };
  routeView.map.on('click', e => { if (routeView.measuring) return; const found = near(e.latlng); if (found) routeChoose(found.kind, found.at); });
  routeView.onMove(e => { routeView.el.classList.toggle('over', !!near(e.latlng)); });
}
rerenders.push(() => { if (routes.answer) { routeDraw(false); routePaint(); } });
