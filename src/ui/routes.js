// SPDX-License-Identifier: GPL-3.0-or-later
// Project mode: one KMZ in, the original project and three others by different streets out, side
// by side. The one that is chosen goes to a file, or to Poles to be worked on.
'use strict';

const routeView = new Viewer('project-map');
routeView.blocked = () => true; // a click chooses a project
const ROUTE_LOOK = {original: '#94a3b8', shortest: '#ff6a2b', poles: '#22c55e', elsewhere: '#a78bfa'};
const routes = {source: null, title: '', answer: null, chosen: 'shortest', cable: null, stops: false, listed: false, working: false};
const routeName = kind => t('project.' + kind);
const routeOf = kind => routes.answer.projects.find(p => p.kind === kind);
// Two decimals everywhere, so that the numbers can be compared at a glance.
const routeMetres = m => m >= 1000 ? (m / 1000).toLocaleString(LANG === 'pt' ? 'pt-BR' : 'en', {minimumFractionDigits: 2, maximumFractionDigits: 2}) + ' km' : poleMetres(Math.round(m));
const cableTitle = at => routes.answer.names[at] || t('poles.unnamed', {n: at + 1});

async function routeOpen(file) {
  const stop = showPoleProgress('project');
  status($('#project-status'), '', '');
  try {
    const j = await api('poles/load', {cables: file, room: true});
    Object.assign(routes, {source: {file: file.name, lines: j.lines, names: j.names || [], poles: j.poles, cities: j.cities || [], stops: j.stops || []},
      title: file.name.replace(/\.[^.]+$/, ''), stops: false, answer: null});
    await routeSolve(true);
  } catch (e) {
    routes.source = routes.answer = null;
    routePaint();
    status($('#project-status'), 'warn', esc(e.code === 'OSM_UNAVAILABLE' ? t('project.no_streets') : e.message));
  } finally { stop(); }
}
async function routeSolve(fit) {
  const {source} = routes;
  routes.working = true;
  try {
    const answer = await api('project/solve', {lines: source.lines, names: source.names, poles: source.poles, stops: routes.stops ? source.stops.map(s => s.at) : []});
    if (routes.source !== source) return;
    routes.answer = answer;
    // The first one that really is another way.
    const other = answer.projects.find(p => p.kind !== 'original' && !p.alike);
    if (fit || !routeOf(routes.chosen)) Object.assign(routes, {chosen: other ? other.kind : 'original', cable: null});
    routeDraw(fit); routePaint();
  } finally { routes.working = false; }
}
function routeClose() {
  Object.assign(routes, {source: null, answer: null, cable: null});
  if (routeView.map) { routeMarks.clearLayers(); routeView.show({type: 'FeatureCollection', features: []}, [], {fit: false}); }
  routePaint();
}

// ------------------------------------------------------------------ the map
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
}
function routePlaces() {
  const moved = new Map(routes.answer.moved.map(p => [p.id, [p.lon, p.lat]]));
  return new Map(routes.source.poles.map(p => [p.id, {...p, at: moved.get(p.id) || [p.lon, p.lat], moved: moved.has(p.id)}]));
}
function routeChoose(kind, cable = null) {
  Object.assign(routes, {chosen: kind, cable, listed: routes.listed || cable !== null});
  $('#project-res').classList.remove('show');
  routeMark(); routePaint();
  const card = $(`#project-list [data-kind=${kind}]`);
  if (card) card.scrollIntoView({block: 'nearest'});
}

// ------------------------------------------------------------------ the panel
const signed = (value, text) => (value < 0 ? '−' : '+') + text;
function routeSays(p) {
  if (p.kind === 'original') return t('project.original_s');
  if (p.alike) return t('project.alike');
  return t(`project.${p.kind}_${p.next_best && p.kind === 'shortest' ? 'next' : 's'}`);
}
function routePaint() {
  const on = !!routes.answer;
  $('#project-start').hidden = on; $('#project-work').hidden = !on;
  if (!on) return;
  if (document.activeElement !== $('#project-title')) $('#project-title').value = routes.title;
  const {projects} = routes.answer, first = projects[0];
  const least = key => Math.min(...projects.map(p => p[key]));
  const cell = (label, value, best) => `<div class="${best ? 'best' : ''}"><span>${esc(t('project.' + label))}</span><b>${esc(value)}</b></div>`;
  $('#project-list').innerHTML = projects.map(p => {
    const open = p.kind === routes.chosen, change = first.length_m ? Math.round((p.length_m / first.length_m - 1) * 100) : 0;
    return `<div class="route ${open ? 'open' : ''}" data-kind="${p.kind}" style="--c:${ROUTE_LOOK[p.kind]}">
      <button type="button" class="route-main" aria-expanded="${open}">
        <span class="route-top"><i class="stroke"></i><b>${esc(routeName(p.kind))}</b>${p.kind === 'original' ? '' : `<em>${esc(change ? signed(change, Math.abs(change) + '%') : t('project.same_length'))}</em>`}</span>
        <small>${esc(routeSays(p))}</small>
        <span class="route-cells">${cell('length', routeMetres(p.length_m), p.length_m === least('length_m'))}${cell('poles_n', poleNumber(p.poles), p.poles === least('poles'))}${cell('bare', routeMetres(p.bare_m), p.bare_m === least('bare_m'))}</span>
      </button>
      ${open ? `<div class="route-more">
        ${p.kind === 'original' ? '' : `<p>${esc(t('project.shared', {n: Math.round(p.shared * 100)}))}</p>`}
        <details ${routes.listed ? 'open' : ''}><summary>${esc(t('project.by_cable', {n: p.cables.length}))}</summary><ul>${p.cables.map((cable, at) => { const d = Math.round(cable.length_m - first.cables[at].length_m); return `<li><button type="button" data-cable="${at}" class="${routes.cable === at ? 'on' : ''}"><span class="nm">${esc(cableTitle(at))}</span><span class="meta">${routeMetres(cable.length_m)}${p.kind === 'original' || !d ? '' : ` <i>${signed(d, routeMetres(Math.abs(d)))}</i>`}</span></button></li>`; }).join('')}</ul></details>
        <div class="route-do"><button type="button" class="btn sm" data-do="export">${icon('download')}${esc(t('project.export'))}</button><button type="button" class="btn sm sec" data-do="edit">${icon('map-pin')}${esc(t('project.edit'))}</button></div></div>` : ''}</div>`;
  }).join('');
  $$('#project-list .route').forEach(card => {
    const kind = card.dataset.kind;
    card.querySelector('.route-main').onclick = () => routeChoose(kind);
    const list = card.querySelector('details');
    if (list) list.ontoggle = () => { routes.listed = list.open; };
    card.querySelectorAll('[data-cable]').forEach(b => b.onclick = () => {
      const at = Number(b.dataset.cable), off = routes.cable === at;
      routeChoose(kind, off ? null : at);
      if (!off) routeView.fitTo(L.latLngBounds(routeOf(kind).cables[at].line.map(latLng)));
    });
    card.querySelectorAll('[data-do]').forEach(b => b.onclick = () => ({export: () => routeExport(b, kind), edit: () => routeEdit(kind)})[b.dataset.do]());
  });
  const {stops} = routes.source;
  $('#project-stops-row').hidden = !stops.length;
  $('#project-stops').checked = routes.stops;
  $('#project-stops-text').textContent = t('project.stops', {n: poleNumber(stops.length)});
}

// ------------------------------------------------------------------ what comes out
const routeCables = (p, folder) => p.cables.map((cable, at) => ({name: cableTitle(at), coords: cable.line, note: '', poles: cable.poles.length,
  longest_m: cable.longest_m, color: p.kind === 'original' && folder ? '#64748b' : ROUTE_LOOK[p.kind === 'original' ? 'shortest' : p.kind], folder}));
const routeTitle = kind => `${routes.title || t('project.title')} - ${routeName(kind)}`;
const routeExport = (button, kind) => busy(button, async () => {
  const p = routeOf(kind), cities = new Map(routes.source.cities.map(city => [city.code, city.name])), users = new Map();
  p.cables.forEach((cable, at) => new Set(cable.poles).forEach(id => users.set(id, [...(users.get(id) || []), cableTitle(at)])));
  const places = routePlaces();
  const poles = [...users].map(([id, cables]) => {
    const item = places.get(id);
    return {id, lon: item.at[0], lat: item.at[1], used: true, city: cities.get(item.mun) || '', cables, registered: item.moved ? [item.lon, item.lat] : null};
  });
  const j = await api('poles/export', {title: routeTitle(kind), lang: LANG, format: 'kmz', cables: routeCables(p), poles});
  offerDownload('#project-res', j.file);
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
    await poleStart({file: source.file, lines: p.kind === 'original' ? answer.drawn : p.cables.map(cable => cable.line),
      names: answer.names.map((_, at) => cableTitle(at)), poles: source.poles, cities: source.cities}, routeTitle(kind));
  } catch (e) { pole.source = null; polePaint(); toast(e.message, true); } finally { stop(); }
}

// ------------------------------------------------------------------ wiring
dropzone('project-drop', file => routeOpen(file));
$('#project-new').onclick = routeClose;
$('#project-title').onchange = e => { routes.title = e.target.value.trim() || routes.source.file.replace(/\.[^.]+$/, ''); e.target.value = routes.title; };
$('#project-stops').onchange = e => {
  routes.stops = e.target.checked;
  routeSolve(false).catch(error => { routes.stops = !routes.stops; routePaint(); toast(error.message, true); });
};
let routeWired = false;
onShow.project = routeWire;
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
