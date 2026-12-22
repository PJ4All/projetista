// SPDX-License-Identifier: GPL-3.0-or-later
// Project mode: one KMZ in, the original project and three others by different streets out, side
// by side. The one that is chosen goes to a file, or to Poles to be worked on.
'use strict';

const routeView = new Viewer('project-map');
routeView.blocked = () => true; // a click chooses a project
const ROUTE_LOOK = {original: '#94a3b8', shortest: '#ff6a2b', second: '#ff6a2b', poles: '#22c55e', elsewhere: '#a78bfa', cheapest: '#facc15'};
const routes = {source: null, title: '', answer: null, chosen: 'shortest', cable: null, stops: false, listed: false, billed: false, working: false, ask: 0};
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
  const {source} = routes, ask = ++routes.ask, before = routes.answer;
  routes.working = true;
  $('#project-list').classList.add('working');
  try {
    const answer = await api('project/solve', {lines: source.lines, names: source.names, poles: source.poles, stops: routes.stops ? source.stops.map(s => s.at) : [], price: priceSent()});
    if (routes.source !== source || routes.ask !== ask) return; // something newer was asked for
    routes.answer = answer;
    // The first one that really is another way.
    const cheapest = answer.projects.find(p => p.cheapest), had = before && before.projects.some(p => p.cheapest);
    const other = cheapest || answer.projects.find(p => p.kind !== 'original' && !p.alike);
    if (fit || (cheapest && !had) || !routeOf(routes.chosen)) Object.assign(routes, {chosen: other ? other.kind : 'original', cable: null});
    routeDraw(fit); routePaint();
  } finally { if (routes.ask === ask) { routes.working = false; $('#project-list').classList.remove('working'); } }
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
  return t(`project.${p.kind}_s`);
}
function routePaint() {
  const on = !!routes.answer;
  $('#project-start').hidden = on; $('#project-work').hidden = !on;
  if (!on) return;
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
        ${p.cost ? `<details data-bill ${routes.billed ? 'open' : ''}><summary>${esc(t('project.bill'))}</summary>${routeBill(p)}</details>` : ''}
        <details data-list ${routes.listed ? 'open' : ''}><summary>${esc(t('project.by_cable', {n: p.cables.length}))}</summary><ul>${p.cables.map((cable, at) => { const d = Math.round(cable.length_m - first.cables[at].length_m); return `<li><button type="button" data-cable="${at}" class="${routes.cable === at ? 'on' : ''}"><span class="nm">${esc(cableTitle(at))}</span><span class="meta">${routeMetres(cable.length_m)}${p.kind === 'original' || !d ? '' : ` <i>${signed(d, routeMetres(Math.abs(d)))}</i>`}</span></button></li>`; }).join('')}</ul></details>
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
    card.querySelectorAll('[data-do]').forEach(b => b.onclick = () => ({export: () => routeExport(b, kind), edit: () => routeEdit(kind)})[b.dataset.do]());
  });
  pricePaint();
  const {stops} = routes.source;
  $('#project-stops-row').hidden = !stops.length;
  $('#project-stops').checked = routes.stops;
  $('#project-stops-text').textContent = t('project.stops', {n: poleNumber(stops.length)});
}

// ------------------------------------------------------------------ the money
// What a company pays each month for one place on a pole. The distributors do not publish one table,
// so each price says where it comes from. Checked in December 2026.
const RENTS = {
  mean: {rent: 8.61, url: 'https://transmitter.com.br/coleta-de-postes-da-anatel-r-840-o-ponto-de-fixacao-e-o-que-acontece-com-quem-ficou-fora-do-cadastro-positivo/'},
  cemig: {rent: 10.89, url: 'https://www5.tjmg.jus.br/jurisprudencia/relatorioEspelhoAcordao.do?inteiroTeor=true&ano=24&ttriCodigo=1&codigoOrigem=0000&numero=468090&sequencial=001&sequencialAcordao=0'},
  elektro: {rent: 9.49, url: 'https://www.neoenergia.com/documents/d/sp/nekt-plano-de-ocupacao-para-o-compartilhame'},
  // R$ 3.19 of December 2014 by the IPCA to December 2025.
  law: {rent: 5.84, rural: 2.92, url: 'https://ipnews.com.br/sancao-lei-estabelece-preco-maximo-para-uso-de-postes-por-provedores/'},
  own: {}
};
const REFERENCE = {launch: 2.7, fittings: 65.9, new_pole: 1850, months: 60};
const PRICE_UNIT = {launch: 'per_m', fittings: 'per_pole', new_pole: 'per_pole', months: 'months_u', rent: 'per_month', rent_rural: 'per_month'};
const prices = {on: false, cable: 0, of: null, rent: RENTS.mean.rent, rent_rural: RENTS.mean.rent, ...REFERENCE, ...(store.get('prices', null) || {})};
const localeNow = () => LANG === 'pt' ? 'pt-BR' : 'en';
const money = value => 'R$ ' + value.toLocaleString(localeNow(), value < 100 ? {minimumFractionDigits: 2, maximumFractionDigits: 2} : {maximumFractionDigits: 0});
// "1.234,50", "1234.50" and "R$ 5" are all prices.
function readPrice(text) {
  let s = String(text).replace(/[^\d.,]/g, '');
  const comma = s.lastIndexOf(','), dot = s.lastIndexOf('.');
  if (comma >= 0 && dot >= 0) s = comma > dot ? s.replace(/\./g, '').replace(',', '.') : s.replace(/,/g, '');
  else if (comma >= 0) s = s.replace(',', '.');
  else if (LANG === 'pt' && /^\d{1,3}(\.\d{3})+$/.test(s)) s = s.replace(/\./g, '');
  const value = parseFloat(s);
  return Number.isFinite(value) ? value : 0;
}
// Until one is chosen: Cemig serves nearly all of Minas Gerais; elsewhere, the average.
const priceOf = () => prices.of || (routes.source && routes.source.cities.length && routes.source.cities.every(city => city.uf === 'MG') ? 'cemig' : 'mean');
function priceSent() {
  if (!prices.on || !(prices.cable > 0)) return null;
  const of = priceOf(), rent = of === 'own' ? prices.rent : RENTS[of].rent, rural = of === 'own' ? prices.rent_rural : RENTS[of].rural ?? rent;
  return {cable: prices.cable, launch: prices.launch, fittings: prices.fittings, new_pole: prices.new_pole, months: prices.months, rent, rent_rural: rural};
}
const priceText = (key, value) => value.toLocaleString(localeNow(), key === 'months' ? {maximumFractionDigits: 0} : {minimumFractionDigits: 2, maximumFractionDigits: 2});
function pricePaint() {
  const of = priceOf(), rent = RENTS[of];
  $('#project-price').checked = prices.on;
  $('#project-price-form').hidden = !prices.on;
  const cable = $('#price-cable');
  if (document.activeElement !== cable) cable.value = prices.cable ? priceText('cable', prices.cable) : '';
  $('#price-rent-of').innerHTML = Object.entries(RENTS).map(([key, {rent: value}]) => `<option value="${key}" ${key === of ? 'selected' : ''}>${esc(t('price.' + key) + (value ? ' · R$ ' + priceText('rent', value) : ''))}</option>`).join('');
  $('#price-from').innerHTML = esc(t(`price.${of}_s`)) + (rent.url ? ` <a href="${esc(rent.url)}" target="_blank" rel="noopener">${esc(t('price.source'))} ↗</a>` : '');
  const rows = [...(of === 'own' ? ['rent', 'rent_rural'] : []), 'months', 'launch', 'fittings', 'new_pole'];
  if (of === 'own') $('#price-more').open = true;
  const others = $('#price-others');
  if (!others.contains(document.activeElement)) {
    others.innerHTML = rows.map(key => `<div class="price-row"><label for="price-${key}">${esc(t('price.' + key))}</label><span class="money">${key === 'months' ? '' : '<i>R$</i>'}<input type="text" inputmode="decimal" id="price-${key}" data-price="${key}" value="${esc(priceText(key, prices[key]))}"><i>${esc(t('price.' + PRICE_UNIT[key]))}</i></span></div>`).join('') + `<p class="price-from">${esc(t('price.reference'))}</p>`;
  }
  status($('#price-status'), prices.on && !(prices.cable > 0) ? 'info' : '', prices.on && !(prices.cable > 0) ? esc(t('price.ask')) : '');
}
function priceChanged() {
  store.set('prices', prices);
  pricePaint();
  if (routes.source) routeSolve(false).catch(error => toast(error.message, true));
}
function routeBill(p) {
  const c = p.cost, months = priceText('months', prices.months), rows = [
    [t('price.i_cable', {n: routeMetres(p.length_m)}), c.cable], [t('price.i_launch'), c.launch], [t('price.i_fittings', {n: poleNumber(p.poles + c.new_poles)}), c.fittings],
    [t('price.i_new', {n: poleNumber(c.new_poles)}), c.new_poles_cost], [t('price.i_rent', {n: poleNumber(p.poles), m: months}), c.rent]];
  return `<table class="route-bill">${rows.filter(row => row[1] > 0).map(([label, value]) => `<tr><td>${esc(label)}</td><td>${money(value)}</td></tr>`).join('')}<tr class="sum"><td>${esc(t('price.i_total', {m: months}))}</td><td>${money(c.total)}</td></tr></table>`;
}
$('#project-price').onchange = e => { prices.on = e.target.checked; priceChanged(); if (prices.on && !prices.cable) $('#price-cable').focus(); };
$('#project-price-form').addEventListener('change', e => {
  if (e.target.id === 'price-rent-of') prices.of = e.target.value;
  else if (e.target.dataset.price) {
    const key = e.target.dataset.price;
    prices[key] = readPrice(e.target.value);
    e.target.value = priceText(key, prices[key]);
  } else return;
  priceChanged();
});
$('#project-price-form').addEventListener('keydown', e => { if (e.key === 'Enter' && e.target.dataset.price) e.target.blur(); });
$('#price-reset').onclick = () => { Object.assign(prices, REFERENCE, {of: null, rent: RENTS.mean.rent, rent_rural: RENTS.mean.rent}); priceChanged(); };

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
