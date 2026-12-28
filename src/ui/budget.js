// SPDX-License-Identifier: GPL-3.0-or-later
// Money: the prices, the sum of a project, its marks on the map and its spreadsheet. The Project
// and Poles screens share all of it, and one form for the prices that goes where it is needed.
'use strict';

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
const SOURCES = {
  faurgs: 'https://www.faurgs.com.br/wp-content/uploads/2026/04/TR-020-2026.pdf',
  reel: 'https://backend.intelbras.com/sites/default/files/2026-06/Datasheet%20ASU%20-%20Intelbras%20Fiberhome%20v3_0.pdf',
  reserve: 'https://www.cetsp.com.br/media/375458/rededefibraopticarev1_2.pdf'
};
const FIBRES = [12, 24, 36, 48, 72, 96, 144];
// The public tender has no price for 36, 96 and 144 fibres, so those start empty.
const REFERENCE = {cables: {12: 5.05, 24: 6.88, 36: 0, 48: 10.87, 72: 14.19, 96: 0, 144: 0}, fibres: 12, launch: 2.7, slack: 5, reel: 3000,
  splice_box: 476.7, fusion: 35, reserve: 20, fittings: 65.9, new_pole: 1850, months: 60};
const PRICE_UNIT = {launch: 'per_m', slack: 'percent', reel: 'metres', splice_box: 'per_box', fusion: 'per_fibre', reserve: 'metres', fittings: 'per_pole', new_pole: 'per_pole', months: 'months_u', rent: 'per_month', rent_rural: 'per_month'};
const PLAIN = ['slack', 'reel', 'reserve', 'months']; // quantities, not money
const priceDefaults = () => ({of: null, rent: RENTS.mean.rent, rent_rural: RENTS.mean.rent, ...REFERENCE, cables: {...REFERENCE.cables}});
// Prices of an earlier version, of a saved project or of this computer, over the reference ones.
function priceFrom(saved) {
  const known = saved || {}, all = {on: !!known.on, ...priceDefaults()};
  Object.keys(all).forEach(key => {
    if (key === 'cables') FIBRES.forEach(n => { const v = Number((known.cables || {})[n] ?? all.cables[n]); all.cables[n] = v > 0 ? v : 0; });
    else if (key === 'of') all.of = RENTS[known.of] ? known.of : null;
    else if (key !== 'on' && typeof known[key] === 'number' && known[key] >= 0) all[key] = known[key];
  });
  if (known.cable > 0) all.cables[12] = known.cable; // up to 0.8 there was one cable
  return all;
}
const prices = priceFrom(store.get('prices', null));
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
const priceText = (key, value) => value.toLocaleString(localeNow(), PLAIN.includes(key) ? {maximumFractionDigits: 1} : {minimumFractionDigits: 2, maximumFractionDigits: 2});

const costSource = () => current() === 'poles' ? pole.source : routes.source;
// Until one is chosen: Cemig serves nearly all of Minas Gerais; elsewhere, the average.
const priceOf = (source = costSource()) => prices.of || (source && source.cities.length && source.cities.every(city => city.uf === 'MG') ? 'cemig' : 'mean');
function priceRent(source) {
  const of = priceOf(source), rent = of === 'own' ? prices.rent : RENTS[of].rent;
  return {of, rent, rural: of === 'own' ? prices.rent_rural : RENTS[of].rural ?? rent};
}
const priceKinds = () => FIBRES.filter(n => prices.cables[n] > 0).map(n => ({fibres: n, price: prices.cables[n]}));
// The points of the file that are splice or terminal boxes, by their names.
const BOX_NAME = /(^|[^a-z])(ceo|cto|cdo|nap|cx|cxe|caixa|emenda|splice|closure|box|fosc)(?![a-z])/i;
const boxesOf = source => (source.stops || []).filter(stop => BOX_NAME.test(stop.name || ''));
// What goes with a request, or null when no cost is asked for.
function priceSent(source, {own = [], names = [], boxes = boxesOf(source)} = {}) {
  const kinds = priceKinds();
  if (!prices.on || !kinds.length) return null;
  const {rent, rural} = priceRent(source);
  return {kinds, own, names, boxes: boxes.map(box => box.at), fibres: prices.fibres, launch: prices.launch, slack: prices.slack, reel_m: prices.reel, reserve_m: prices.reserve,
    splice_box: prices.splice_box, fusion: prices.fusion, fittings: prices.fittings, new_pole: prices.new_pole, months: prices.months, rent, rent_rural: rural};
}

// ------------------------------------------------------------------ the form
const priceForm = document.createElement('div');
priceForm.className = 'values';
const link = (url, text = t('price.source')) => `<a href="${esc(url)}" target="_blank" rel="noopener">${esc(text)} ↗</a>`;
function pricePaint() {
  const source = costSource(), of = priceOf(source), kinds = priceKinds();
  $$('[data-price-on]').forEach(input => { input.checked = prices.on; });
  const brief = $('#price-brief');
  brief.hidden = !prices.on;
  brief.querySelector('span').textContent = kinds.length ? t('price.brief', {cable: `${prices.fibres}F R$ ${priceText('launch', (kinds.find(k => k.fibres >= prices.fibres) || kinds[kinds.length - 1]).price)}`, slack: priceText('slack', prices.slack), rent: priceText('rent', priceRent(source).rent)}) : t('price.ask');
  const row = key => `<div class="price-row"><label for="price-${key}">${esc(t('price.' + key))}</label><span class="money">${PLAIN.includes(key) ? '' : '<i>R$</i>'}<input type="text" inputmode="decimal" id="price-${key}" data-price="${key}"><i>${esc(t('price.' + PRICE_UNIT[key]))}</i></span></div>`;
  const shape = LANG + of;
  if (priceForm.dataset.shape !== shape) {
    const focused = priceForm.contains(document.activeElement) ? document.activeElement.id : null;
    priceForm.dataset.shape = shape;
    priceForm.innerHTML = `<h3>${esc(t('price.s_cable'))}</h3>
      <div class="price-row"><label for="price-fibres">${esc(t('price.fibres'))}</label><select id="price-fibres">${FIBRES.map(n => `<option value="${n}">${n}F</option>`).join('')}</select></div>
      <p class="price-lead">${esc(t('price.cables'))}</p>
      <div class="price-grid">${FIBRES.map(n => `<label><span>${n}F</span><input type="text" inputmode="decimal" data-cable-price="${n}" id="price-cable-${n}" placeholder="—"></label>`).join('')}</div>
      ${row('launch')}${row('slack')}${row('reel')}
      <p class="price-from">${esc(t('price.cable_from'))} ${link(SOURCES.faurgs, 'FAURGS')} · ${link(SOURCES.reel, 'Intelbras')}</p>
      <h3>${esc(t('price.s_boxes'))}</h3>${row('splice_box')}${row('fusion')}${row('reserve')}
      <p class="price-from">${esc(t('price.boxes_from'))} ${link(SOURCES.faurgs, 'FAURGS')} · ${link(SOURCES.reserve, 'CET-SP')}</p>
      <h3>${esc(t('price.s_poles'))}</h3>
      <div class="price-row"><label for="price-rent-of">${esc(t('price.rent_of'))}</label><select id="price-rent-of" class="wide">${Object.entries(RENTS).map(([key, {rent}]) => `<option value="${key}">${esc(t('price.' + key))}${rent ? ' · R$ ' + priceText('rent', rent) : ''}</option>`).join('')}</select></div>
      <p class="price-from">${esc(t(`price.${of}_s`))} ${RENTS[of].url ? link(RENTS[of].url) : ''}</p>
      ${of === 'own' ? row('rent') + row('rent_rural') : ''}${row('months')}${row('fittings')}${row('new_pole')}
      <p class="price-from">${esc(t('price.reference'))} ${link(SOURCES.faurgs, 'FAURGS')}</p>
      <button type="button" class="linkbtn" id="price-reset">${esc(t('price.reset'))}</button>`;
    priceForm.querySelector('#price-reset').onclick = () => { Object.assign(prices, priceDefaults()); priceChanged(); };
    if (focused && priceForm.querySelector('#' + focused)) setTimeout(() => priceForm.querySelector('#' + focused)?.focus());
  }
  const put = (input, value) => { if (input && input !== document.activeElement) input.value = value; };
  priceForm.querySelectorAll('[data-price]').forEach(input => put(input, priceText(input.dataset.price, prices[input.dataset.price])));
  priceForm.querySelectorAll('[data-cable-price]').forEach(input => { const v = prices.cables[input.dataset.cablePrice]; put(input, v ? priceText('cable', v) : ''); });
  priceForm.querySelector('#price-fibres').value = prices.fibres;
  priceForm.querySelector('#price-rent-of').value = of;
}
function priceHost(host) {
  if (priceForm.parentElement !== host) host.appendChild(priceForm);
  pricePaint();
}
// Both screens hold sums, so the one that is not showing is worked out again when it shows.
let priceTurn = 0;
function priceChanged() {
  priceTurn++;
  store.set('prices', prices);
  pricePaint();
  priceApply();
}
function priceApply() {
  const screen = current();
  if (screen === 'project' && routes.answer && routes.priced !== priceTurn) routeSolve(false).catch(e => toast(e.message, true));
  if (screen === 'poles' && pole.solved && pole.priced !== priceTurn) poleSolve(false).catch(e => toast(e.message, true));
}
priceForm.addEventListener('change', e => {
  const input = e.target;
  if (input.id === 'price-rent-of') prices.of = input.value;
  else if (input.id === 'price-fibres') prices.fibres = Number(input.value);
  else if (input.dataset.cablePrice) {
    const value = prices.cables[input.dataset.cablePrice] = readPrice(input.value);
    input.value = value ? priceText('cable', value) : '';
  } else if (input.dataset.price) {
    const key = input.dataset.price, value = readPrice(input.value);
    prices[key] = key === 'slack' ? Math.min(100, value) : key === 'reel' && value ? Math.max(100, value) : value;
    input.value = priceText(key, prices[key]);
  } else return;
  priceChanged();
});
priceForm.addEventListener('keydown', e => { if (e.key === 'Enter' && e.target.matches('input')) e.target.blur(); });
$$('[data-price-on]').forEach(input => { input.onchange = () => { prices.on = input.checked; priceChanged(); }; });
// A saved project brings its prices along, so its sums are the same on another computer.
const priceFile = () => JSON.parse(JSON.stringify(prices));
function priceOpen(saved) {
  if (!saved || JSON.stringify(priceFrom(saved)) === JSON.stringify(prices)) return;
  Object.assign(prices, priceFrom(saved));
  priceTurn++;
  store.set('prices', prices);
}

// ------------------------------------------------------------------ the sum
const fibreSelect = (fibres, name) => `<select class="fibres" data-fibres aria-label="${esc(t('price.fibres_of', {name}))}" title="${esc(t('price.fibres_of', {name}))}">${[...new Set([...FIBRES, fibres])].sort((a, b) => a - b).map(n => `<option value="${n}" ${n === fibres ? 'selected' : ''}>${n}F</option>`).join('')}</select>`;
function costRows(cost) {
  const n = poleNumber, held = cost.poles + cost.new_poles;
  return [
    [t('price.i_cable', {n: routeMetres(cost.cable_m)}), cost.cable],
    [t('price.i_launch'), cost.launch],
    [t('price.i_boxes', {n: n(cost.boxes.length)}), cost.boxes_cost, 'box'],
    [t('price.i_fusions', {n: n(cost.fusions)}), cost.fusions_cost],
    [t('price.i_fittings', {n: n(held)}), cost.fittings],
    [t('price.i_new', {n: n(cost.new_poles)}), cost.new_poles_cost, 'new'],
    [t('price.i_build'), cost.build, 'sum'],
    [t('price.i_rent', {n: n(cost.poles), m: priceText('months', prices.months)}), cost.rent]];
}
function costBill(cost, way) {
  const most = Math.max(...priceKinds().map(kind => kind.fibres)), over = Math.max(0, ...cost.fibres.filter(n => n > most));
  return `<table class="route-bill">${costRows(cost).filter(row => row[1] > 0).map(([label, value, look]) => `<tr class="${look === 'sum' ? 'sum' : ''}"><td>${look === 'box' || look === 'new' ? `<i class="pin ${look}"></i>` : ''}${esc(label)}</td><td>${money(value)}</td></tr>`).join('')}
    <tr class="sum"><td>${esc(t('price.i_total', {m: priceText('months', prices.months)}))}</td><td>${money(cost.total)}</td></tr></table>
    <p class="price-from">${esc(t('price.i_slack', {n: routeMetres(Math.max(0, cost.cable_m - way))}))}</p>
    ${over ? `<div class="status warn">${icon('triangle-alert')}<div>${esc(t('price.no_kind', {n: over, m: most}))}</div></div>` : ''}`;
}

// ------------------------------------------------------------------ on the map
class CostMarks {
  constructor(view) { this.view = view; this.boxes = this.poles = null; }
  draw(cost) {
    const {map} = this.view;
    if (!map) return;
    if (!this.boxes) {
      this.boxes = L.layerGroup(); this.poles = L.layerGroup();
      map.on('zoomend', () => this.zoom());
    }
    this.boxes.clearLayers(); this.poles.clearLayers();
    if (cost) {
      cost.new_poles_at.forEach(([lon, lat]) => this.poles.addLayer(L.circleMarker([lat, lon], {...MARK, radius: 4, color: '#f43f5e', weight: 2, fillColor: '#fff', fillOpacity: 1})));
      cost.boxes.forEach(box => this.boxes.addLayer(L.marker(latLng(box.at), {pane: 'tools', interactive: false, keyboard: false, icon: L.divIcon({className: 'box-pin', iconSize: [13, 13]})})));
    }
    this.zoom();
  }
  // From far away there are too many to tell apart.
  zoom() {
    const {map} = this.view, at = map.getZoom();
    [[this.boxes, 13], [this.poles, 15]].forEach(([layer, from]) => { if (at >= from) layer.addTo(map); else layer.remove(); });
  }
}
// The names the boxes and the new poles have in the files.
function costPoints(cost, files, cableNames) {
  const two = n => String(n).padStart(2, '0');
  let made = 0;
  return {
    boxes: cost.boxes.map((box, at) => ({...box, name: box.kind === 'file' && files[at] ? files[at].name : `CX-${two(++made)}`, users: box.cables.map(c => cableNames[c])})),
    poles: cost.new_poles_at.map((place, at) => ({at: place, name: `PN-${two(at + 1)}`}))
  };
}
const outPoints = (cost, files, cableNames) => {
  if (!cost) return [];
  const {boxes, poles} = costPoints(cost, files, cableNames);
  return [...boxes.map(box => ({name: box.name, at: box.at, folder: t('budget.boxes'), color: '#38bdf8', fields: [[t('budget.kind'), t('budget.box_' + box.kind)], [t('budget.fusions'), String(box.fusions)], [t('budget.cables'), box.users.join(', ')]]})),
    ...poles.map(item => ({name: item.name, at: item.at, folder: t('budget.new_poles'), color: '#f43f5e', fields: []}))];
};

// ------------------------------------------------------------------ the spreadsheet
// `cables`: {name, way, poles, longest}; `poles`: {id, name, lon, lat, city, cables}; `compare`: the
// projects side by side, when there are several.
function budgetSheets({title, name, source, cost, cables, poles, files, compare}) {
  const look = (v, s, f) => ({v, s, ...(f ? {f} : {})}), text = ['item', 'unit', 'project', 'cable', 'cables', 'pole', 'pole_name', 'city', 'state', 'box', 'kind', 'basis_of', 'from', 'link'],
    head = keys => keys.map(key => look(t('budget.' + key), text.includes(key) ? 'head' : 'headr'));
  const today = new Date().toLocaleDateString(localeNow()), {of, rent, rural} = priceRent(source);
  const names = cables.map(cable => cable.name), points = costPoints(cost, files, names), sheets = [];

  // The budget: each total is a formula, so changing a price in Excel changes the sum.
  const rows = [[look(title, 'title')], [look([company.name, name, today].filter(Boolean).join(' · '), 'note')], [], head(['item', 'unit', 'quantity', 'price', 'total'])];
  const item = (label, unit, quantity, price, whole) => {
    if (!quantity) return;
    const n = rows.length + 1;
    rows.push([label, t('budget.' + unit), look(quantity, whole ? 'int' : 'metre'), look(price, 'input'), look(quantity * price, 'money', `C${n}*D${n}`)]);
  };
  const kinds = new Map();
  cost.metres.forEach((metres, at) => { const key = cost.fibres[at]; const kind = kinds.get(key) || {metres: 0, price: cost.prices[at]}; kind.metres += metres; kinds.set(key, kind); });
  [...kinds].sort((a, b) => a[0] - b[0]).forEach(([fibres, kind]) => item(t('budget.cable_of', {n: fibres}), 'u_m', kind.metres, kind.price));
  item(t('price.launch'), 'u_m', cost.cable_m, prices.launch);
  item(t('price.splice_box'), 'u_each', cost.boxes.length, prices.splice_box, true);
  item(t('price.fusion'), 'u_each', cost.fusions, prices.fusion, true);
  item(t('price.fittings'), 'u_each', cost.poles + cost.new_poles, prices.fittings, true);
  item(t('price.new_pole'), 'u_each', cost.new_poles, prices.new_pole, true);
  const build = rows.length + 1;
  rows.push([look(t('budget.build'), 'sum'), look('', 'sum'), look('', 'sum'), look('', 'sum'), look(cost.build, 'summoney', `SUM(E5:E${build - 1})`)], []);
  const first = rows.length + 1;
  item(t('budget.rent_urban'), 'u_pole_month', cost.poles - cost.rural, rent, true);
  item(t('budget.rent_rural'), 'u_pole_month', cost.rural, rural, true);
  const month = rows.length + 1, some = month > first;
  rows.push([look(t('budget.rent_month'), 'bold'), '', '', '', look(cost.rent_month, 'money', some ? `SUM(E${first}:E${month - 1})` : null)]);
  rows.push([look(t('budget.rent_all'), 'bold'), t('price.months_u'), look(prices.months, 'int'), '', look(cost.rent, 'money', `C${month + 1}*E${month}`)]);
  rows.push([look(t('budget.all'), 'sum'), look('', 'sum'), look('', 'sum'), look('', 'sum'), look(cost.total, 'summoney', `E${build}+E${month + 1}`)]);
  sheets.push({name: t('budget.title'), widths: [48, 14, 14, 16, 18], freeze: 4, rows});

  if (compare && compare.length > 1) sheets.push({name: t('project.compare'), widths: [24, 14, 12, 14, 12, 10, 16, 16, 18, 14], freeze: 1, rows: [
    head(['project', 'way_m', 'poles', 'bare_m', 'new_poles', 'boxes', 'build', 'rent_month', 'all', 'change']),
    ...compare.map((p, at) => [p.name, look(p.length_m, 'metre'), look(p.poles, 'int'), look(p.bare_m, 'metre'), look(p.cost.new_poles, 'int'), look(p.cost.boxes.length, 'int'), look(p.cost.build, 'money'), look(p.cost.rent_month, 'money'),
      look(p.cost.total, 'money'), look(compare[0].cost.total ? p.cost.total / compare[0].cost.total - 1 : 0, 'percent', compare[0].cost.total ? `I${at + 2}/I$2-1` : null)])]});
  sheets.push({name: t('budget.cables'), widths: [34, 10, 14, 16, 16, 12, 16], freeze: 1, rows: [head(['cable', 'fibres', 'price_m', 'way_m', 'buy_m', 'poles', 'longest_m']),
    ...cables.map((cable, at) => [cable.name, look(cost.fibres[at], 'int'), look(cost.prices[at], 'money'), look(cable.way, 'metre'), look(cost.metres[at], 'metre'), look(cable.poles, 'int'), look(cable.longest, 'metre')])]});
  sheets.push({name: t('budget.poles'), widths: [20, 24, 22, 14, 44, 14, 14], freeze: 1, rows: [head(['pole', 'pole_name', 'city', 'state', 'cables', 'lat', 'lon']),
    ...poles.map(p => [p.id, p.name || '', p.city, t('budget.existing'), p.cables.join(', '), look(p.lat, 'coord'), look(p.lon, 'coord')]),
    ...points.poles.map(p => [p.name, '', '', t('budget.to_build'), '', look(p.at[1], 'coord'), look(p.at[0], 'coord')])]});
  if (points.boxes.length) sheets.push({name: t('budget.boxes'), widths: [20, 26, 44, 12, 14, 14], freeze: 1, rows: [head(['box', 'kind', 'cables', 'fusions', 'lat', 'lon']),
    ...points.boxes.map(box => [box.name, t('budget.box_' + box.kind), box.users.join(', '), look(box.fusions, 'int'), look(box.at[1], 'coord'), look(box.at[0], 'coord')])]});
  const note = (key, value, unit, from, url = '') => [t(key), value, unit, look(from, 'note'), look(url, 'note')];
  sheets.push({name: t('budget.basis'), widths: [40, 14, 12, 70, 60], freeze: 1, rows: [head(['basis_of', 'value', 'unit', 'from', 'link']),
    note('price.slack', prices.slack, '%', t('budget.f_slack')), note('price.reserve', prices.reserve, 'm', t('budget.f_reserve'), SOURCES.reserve), note('price.reel', prices.reel, 'm', t('budget.f_reel'), SOURCES.reel),
    note('price.fibres', prices.fibres, 'F', t('budget.f_fibres')), note('price.s_cable', '', '', t('budget.f_faurgs'), SOURCES.faurgs), note('price.s_boxes', '', '', t('budget.f_faurgs'), SOURCES.faurgs),
    note('price.rent_of', look(rent, 'money'), t('price.per_month'), t(`price.${of}_s`), RENTS[of].url || ''), note('price.new_pole', look(prices.new_pole, 'money'), '', t('budget.f_new_pole')),
    [], [look(t('budget.warning'), 'note')]]});
  return sheets;
}
async function budgetExport(result, budget) {
  const title = [budget.title, budget.name].filter(Boolean).join(' - ');
  const j = await api('sheet/xlsx', {title: `${title} - ${t('budget.title')}`, sheets: budgetSheets(budget)});
  offerDownload(result, j.file);
}
rerenders.push(pricePaint);
