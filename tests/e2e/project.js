// SPDX-License-Identifier: GPL-3.0-or-later
// Project mode, from one KMZ to four projects and their files.
//   PROJETISTA_OVERPASS=http://127.0.0.1:7899/ PROJETISTA_CACHE=<empty dir> projetista ui --no-browser &
//   node tests/e2e/project.js http://127.0.0.1:7878 [screenshots-dir]
// ANEEL is simulated and the streets are served here (port 7899, or STREETS_PORT). The routes are
// the real ones.
const {chromium} = require('playwright');
const http = require('http'), zlib = require('zlib');
const [url, shots] = process.argv.slice(2);
let failed = 0;
const check = (ok, what) => { console.log((ok ? 'ok - ' : 'FAIL - ') + what); if (!ok) failed++; };

// A town of 100 m blocks near Belo Horizonte, away from the one of poles.js.
const LON = -43.985, LAT = -19.875, KX = 111320 * Math.cos(LAT * Math.PI / 180), KY = 110640, N = 8;
const at = (x, y) => [LON + x / KX, LAT + y / KY], xy = ([lon, lat]) => [(lon - LON) * KX, (lat - LAT) * KY];
const ways = [];
for (let i = 0; i < N; i++) {
  ways.push(Array.from({length: N}, (_, k) => at(k * 100, i * 100)), Array.from({length: N}, (_, k) => at(i * 100, k * 100)));
}
const overpass = JSON.stringify({elements: ways.map((g, id) => ({type: 'way', id, tags: {highway: 'residential'}, geometry: g.map(([lon, lat]) => ({lon, lat}))}))});
let up = false;
const streets = http.createServer((q, r) => { q.resume(); q.on('end', () => { if (!up) r.statusCode = 504; r.end(up ? overpass : 'busy'); }); }).listen(Number(process.env.STREETS_PORT) || 7899, '127.0.0.1');
// Poles on the street y = 200 and on the sides x = 0 and x = 700; the original has none.
const poles = [];
const put = (x, y) => { const [lon, lat] = at(x, y); poles.push({id: 'P' + poles.length, lon, lat, mun: 1, rural: false}); };
for (let k = 0; k < 24; k++) put(8 + k * 30, 206);
for (let k = 0; k < 7; k++) { put(6, 5 + k * 30); put(694, 5 + k * 30); }
// The backbone comes in two pieces with the same name; the branch leaves it at x = 400.
const load = {lines: [[at(0, 4), at(250, 3)], [at(250, 3), at(700, 5)], [at(400, 4), at(396, 700)]], names: ['BACKBONE', 'BACKBONE', 'RAMAL'], poles,
  cities: [{code: 1, name: 'Belo Horizonte', uf: 'MG', poles: poles.length, outline: []}], stops: [{name: 'CEO-01', at: at(200, 6)}]};

function kml(b64) {
  const zip = Buffer.from(b64, 'base64'), end = zip.lastIndexOf(Buffer.from('PK\x05\x06')), dir = zip.readUInt32LE(end + 16);
  const size = zip.readUInt32LE(dir + 20), start = zip.readUInt32LE(dir + 42), from = start + 30 + zip.readUInt16LE(start + 26) + zip.readUInt16LE(start + 28);
  return zlib.inflateRawSync(zip.subarray(from, from + size)).toString();
}

(async () => {
  const b = await chromium.launch();
  const page = await b.newPage({viewport: {width: 1440, height: 860}, acceptDownloads: true});
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  page.on('console', m => m.type() === 'error' && !/ERR_|Failed to load/.test(m.text()) && errors.push(m.text()));
  await page.route(/arcgisonline/, r => r.abort());
  let asked; await page.route('**/api/poles/load', r => { asked = r.request().postDataJSON(); r.fulfill({json: load}); });
  let sent; page.on('response', async r => { if (/poles\/export/.test(r.url())) sent = await r.json(); });
  const exported = async click => { sent = null; await click(); for (let i = 0; i < 60 && !sent; i++) await page.waitForTimeout(50); return sent.file; };
  await page.goto(url);
  await page.evaluate(() => localStorage.setItem('projetista.settings', JSON.stringify({lang: 'pt'})));
  await page.reload();
  await page.keyboard.press('Control+5');
  check(await page.isVisible('#project-drop'), 'Ctrl+5 opens project mode');
  const open = async () => { const [c] = await Promise.all([page.waitForEvent('filechooser'), page.click('#project-drop')]); await c.setFiles({name: 'Bairro.kmz', mimeType: 'application/zip', buffer: Buffer.from('x')}); };

  await open(); await page.waitForSelector('#project-status .warn');
  check(/ruas/.test(await page.textContent('#project-status')) && await page.isVisible('#project-drop'), 'without the streets it says so: ' + (await page.textContent('#project-status')).trim());
  up = true;
  await open(); await page.waitForSelector('#project-list .route');
  check(asked.room === true, 'poles are asked for around the cables too');
  const kinds = await page.$$eval('.route', all => all.map(e => e.dataset.kind));
  check(kinds.join() === 'original,second,poles,elsewhere', 'the original and three others');
  const lines = kind => page.evaluate(k => routeOf(k).cables.map(c => c.line), kind).then(all => all.map(l => l.map(xy)));
  const all = {}; for (const kind of kinds) all[kind] = await lines(kind);
  const near = (l, [x, y]) => l.some((p, i) => { if (!i) return false; const a = l[i - 1], d = [p[0] - a[0], p[1] - a[1]], q = d[0] ** 2 + d[1] ** 2, t = q ? Math.max(0, Math.min(1, ((x - a[0]) * d[0] + (y - a[1]) * d[1]) / q)) : 0; return Math.hypot(a[0] + d[0] * t - x, a[1] + d[1] * t - y) < 1; });
  check((await page.evaluate(() => routes.answer.names)).join() === 'BACKBONE,RAMAL', 'the two pieces of the backbone are one cable');
  check(kinds.every(k => { const [m, r] = all[k]; return Math.hypot(m[0][0], m[0][1]) < 1 && Math.hypot(m[m.length - 1][0] - 700, m[m.length - 1][1]) < 1 && near(m, [400, 0]) && Math.hypot(r[0][0] - 400, r[0][1]) < 1 && Math.hypot(r[r.length - 1][0] - 400, r[r.length - 1][1] - 700) < 1; }), 'every project has the same ends and the branch still on the backbone');
  check(kinds.every(k => all[k].flat().every(p => p.some(v => Math.abs(v - Math.round(v / 100) * 100) < .5))), 'every project goes along the streets');
  check(new Set(kinds.map(k => JSON.stringify(all[k].map(l => l.map(p => p.map(Math.round)))))).size === 4, 'no two are the same');
  const info = await page.evaluate(() => Object.fromEntries(routes.answer.projects.map(p => [p.kind, {bare: p.bare_m, shared: p.shared}])));
  check(kinds.every(k => info[k].bare >= info.poles.bare), `"more poles" leaves the least cable without support (${Math.round(info.poles.bare)} m; original ${Math.round(info.original.bare)} m)`);
  check(info.elsewhere.shared < .5, `"other streets" leaves the original's (${Math.round(info.elsewhere.shared * 100)}% shared)`);
  check(/não achou caminho mais curto/.test(await page.textContent('[data-kind=second] small')), 'when nothing is shorter than the original, no project says it is');
  if (shots) await page.screenshot({path: shots + '/project.png'});

  // Choosing, on the list and on the map.
  await page.click('[data-kind=poles] .route-main');
  check(await page.getAttribute('.route.open', 'data-kind') === 'poles', 'a card chooses its project');
  await page.waitForTimeout(400);
  const spot = await page.evaluate(() => { // a place where only the "elsewhere" project goes
    const m = routeView.map, r = routeView.el.getBoundingClientRect(), px = c => m.latLngToContainerPoint([c[1], c[0]]);
    const other = routes.answer.projects.filter(p => p.kind !== 'elsewhere').flatMap(p => p.cables.map(c => c.line));
    for (const cable of routeOf('elsewhere').cables) for (let i = 1; i < cable.line.length; i++) {
      const a = px(cable.line[i - 1]), b = px(cable.line[i]), q = a.add(b).divideBy(2);
      if (q.x > 560 && q.x < r.width - 300 && q.y > 60 && other.every(l => l.every((c, k) => !k || L.LineUtil.pointToSegmentDistance(q, px(l[k - 1]), px(c)) > 14))) return [q.x + r.left, q.y + r.top];
    }
    return null;
  });
  check(!!spot, 'the third project has a stretch of its own on the map');
  if (spot) { await page.mouse.click(...spot); check(await page.getAttribute('.route.open', 'data-kind') === 'elsewhere' && await page.isVisible('.route.open [data-cable].on'), 'a click on a line of the map chooses it'); }

  // The points of the file.
  const passes = async () => { const now = await Promise.all(kinds.map(lines)); return now.every(l => near(l[0], [200, 0])); };
  const before = await passes();
  await page.click('#project-stops-row .switch input'); await page.waitForFunction(() => routes.stops && !routes.working);
  check(!before && await passes(), 'with the switch on, every project goes through the points of the file');
  await page.click('#project-stops-row .switch input'); await page.waitForFunction(() => !routes.stops && !routes.working);

  // The files.
  await page.click('[data-kind=poles] .route-main');
  let file = await exported(() => page.click('.route.open [data-do=export]')), text = kml(file.b64);
  check(file.name === 'Bairro - Mais postes.kmz' && /<name>Cabos<\/name>/.test(text) && /<name>Postes usados<\/name>/.test(text) && /<name>RAMAL<\/name>/.test(text), 'one project to a KMZ, with cables and poles');
  file = await exported(() => page.click('#project-all')); text = kml(file.b64);
  check(['Original', 'Segunda mais curta', 'Mais postes', 'Por outras ruas'].every(n => text.includes(`<name>${n}</name>`)), 'all of them to one KMZ, each in its folder');

  // An original with cable to spare: the shortest is really shorter.
  const spare = await page.evaluate(async l => (await api('project/solve', l)).projects.map(p => [p.kind, Math.round(p.length_m)]), {names: ['BACKBONE', 'RAMAL'], poles: [], stops: [], lines: [[at(0, 0), at(500, 0)], [at(100, 0), at(100, 100), at(300, 100), at(300, 400)]]});
  check(spare[1][0] === 'shortest' && Math.abs(spare[0][1] - 1100) < 3 && Math.abs(spare[1][1] - 900) < 3, 'the shortest has less cable than the original: ' + spare.map(p => p.join(' ')).join(', '));

  // The cheapest: only when it is asked for, and never dearer than any other.
  check(!await page.$('.route-cost') && !await page.isVisible('#price-brief'), 'no costs until they are asked for');
  const priced = async act => { const n = await page.evaluate(() => routes.ask); await act(); await page.waitForFunction(n => routes.ask > n && !routes.working, n); return page.evaluate(() => routes.answer.projects); };
  const type = (id, text) => priced(async () => { await page.fill(id, text); await page.press(id, 'Enter'); });
  let found = await priced(() => page.click('.route-price .switch'));
  const total = p => p.cost.total, close = (a, b) => Math.abs(a - b) < .01;
  check(found.every(p => total(p) > 0) && /5,05.*5%.*10,89/.test(await page.textContent('#price-brief')), 'with one click there is a sum, from the reference prices: ' + (await page.textContent('#price-brief span')));
  await page.click('#price-brief');
  check(await page.isVisible('#price-cable-12') && !await page.isVisible('#project-list'), 'the prices have a tab of their own');
  check(await page.inputValue('#price-rent-of') === 'cemig', 'in Minas Gerais the rent starts with the one of Cemig');
  if (shots) await page.screenshot({path: shots + '/prices.png'});
  found = await type('#price-cable-12', '5,50');
  check(found.filter(p => p.cheapest).length === 1 && found.every(p => total(p) >= total(found.find(q => q.cheapest)) - .01), 'one is the cheapest: ' + found.map(p => `${p.kind} ${Math.round(total(p))}`).join(', '));
  check(found.every(p => close(p.cost.cable_m, p.length_m * 1.05 + 10 * p.cost.boxes.reduce((n, box) => n + box.cables.length, 0))), 'the cable to buy has the slack and what is left at each box');
  check(found.every(({cost: c, poles}) => close(c.cable, c.cable_m * 5.5) && close(c.launch, c.cable_m * 2.7) && close(c.rent_month, poles * 10.89) && close(c.rent, c.rent_month * 60) && close(c.boxes_cost, c.boxes.length * 476.7) && close(c.fusions_cost, c.fusions * 35)
    && close(c.fittings, (poles + c.new_poles) * 65.9) && close(c.new_poles_cost, c.new_poles * 1850) && close(c.total, c.cable + c.launch + c.boxes_cost + c.fusions_cost + c.fittings + c.new_poles_cost + c.rent)), 'each sum is right, item by item');
  check(found[0].cost.boxes.map(box => box.kind + box.fusions).join() === 'file0,branch12', 'the box of the file and one for the branch: ' + found[0].cost.boxes.map(box => box.kind + box.fusions).join());
  check(found[0].cost.new_poles > 0 && found[0].cost.new_poles_at.length === found[0].cost.new_poles, 'cable without poles pays for new ones: ' + found[0].cost.new_poles);
  found = await priced(() => page.selectOption('#price-rent-of', 'law'));
  check(close(found[0].cost.rent_month, found[0].poles * 5.84), 'the rent can be changed');
  found = await type('#price-new_pole', '1.000,00');
  check(close(found[0].cost.new_poles_cost, found[0].cost.new_poles * 1000), 'and the other prices too');
  check(await page.evaluate(() => [readPrice('1.234,50'), readPrice('1234.5'), readPrice('R$ 5'), readPrice('1.850'), readPrice('x')].join()) === '1234.5,1234.5,5,1850,0', 'prices are read the way they are written');
  check(await page.evaluate(() => { const old = priceFrom({on: true, cable: 7, launch: 3}); return old.cables[12] === 7 && old.cables[24] === 6.88 && old.launch === 3 && old.slack === 5; }), 'the prices of an earlier version still count');
  check(await page.evaluate(() => ['CEO-01', 'CX 12', 'P_CTO3', 'Caixa de emenda', 'Cliente', 'Napoleão', 'Escritório'].map(name => +BOX_NAME.test(name)).join('')) === '1111000', 'boxes are told by their names');
  found = await priced(() => page.click('#price-reset'));
  check(close(found[0].cost.rent_month, found[0].poles * 10.89) && close(found[0].cost.cable, found[0].cost.cable_m * 5.05), 'and go back to the reference');

  await page.click('#project-tabs [data-tab=list]');
  const winner = found.find(p => p.cheapest).kind;
  check(await page.getAttribute('.route', 'data-kind') === winner && await page.isVisible(`[data-kind=${winner}] .route-cost.best`), 'the cheapest comes first');
  await page.click(`[data-kind=${winner}] .route-main`);
  await page.click('.route.open [data-bill] summary');
  check(/Total em 60 meses/.test(await page.textContent('.route-bill')) && /Caixas de emenda/.test(await page.textContent('.route-bill')), 'the sum can be seen');
  check(await page.$$eval('.box-pin', all => all.length) === found.find(p => p.cheapest).cost.boxes.length, 'the boxes are on the map');
  if (!await page.isVisible('.route.open [data-fibres]')) await page.click('.route.open [data-list] summary');
  found = await priced(() => page.selectOption('.route.open [data-fibres]', '72'));
  check(found[0].cost.fibres.join() === '72,12' && found[0].cost.prices.join() === '14.19,5.05', 'each cable has its fibres and its price');
  if (shots) await page.screenshot({path: shots + '/cheapest.png'});

  // The spreadsheet and the KMZ have the boxes and the new poles.
  let sheet; const onSheet = async r => { if (/sheet\/xlsx/.test(r.url())) sheet = {sent: r.request().postDataJSON(), got: await r.json()}; };
  page.on('response', onSheet);
  await page.click('.route.open [data-do=budget]'); for (let i = 0; i < 60 && !sheet; i++) await page.waitForTimeout(50);
  const [money, compared] = sheet.sent.sheets, open_ = await page.evaluate(() => routeOf(routes.chosen).cost);
  check(/^Bairro - .* - Orçamento\.xlsx$/.test(sheet.got.file.name) && sheet.sent.sheets.map(x => x.name).join() === 'Orçamento,Comparação,Cabos,Postes,Caixas de emenda,Premissas', 'the budget goes to a spreadsheet: ' + sheet.got.file.name);
  check(close(money.rows[money.rows.length - 1][4].v, open_.total) && compared.rows.length === found.length + 1, 'with the same total');
  if (process.env.SHEET) require('fs').writeFileSync(process.env.SHEET, Buffer.from(sheet.got.file.b64, 'base64'));
  file = await exported(() => page.click('.route.open [data-do=export]')); text = kml(file.b64);
  check(/<name>Caixas de emenda<\/name>/.test(text) && /<name>CEO-01<\/name>/.test(text) && /<name>CX-01<\/name>/.test(text) && (/<name>Postes novos<\/name>/.test(text) === open_.new_poles > 0), 'the KMZ has the boxes and the new poles');

  // Saved, closed and opened again: the same project.
  const facts = () => page.evaluate(() => JSON.stringify([routes.title, routes.chosen, routes.fibres, prices, routes.answer.projects.map(p => [p.kind, p.cost.total])]));
  const kept = await facts();
  const [download] = await Promise.all([page.waitForEvent('download'), page.keyboard.press('Control+s')]);
  const saved = require('fs').readFileSync(await download.path());
  check(download.suggestedFilename() === 'Bairro.projetista' && JSON.parse(saved).projetista === 'project', 'Ctrl+S saves the project');
  await page.waitForTimeout(1500); // kept by itself
  await page.reload(); await page.keyboard.press('Control+5'); await page.waitForSelector('#project-continue');
  await page.click('#project-continue'); await page.waitForSelector('#project-list .route');
  check(await facts() === kept, 'after closing, it goes on where it stopped');
  await page.click('#project-new'); await page.waitForSelector('#project-drop');
  await page.evaluate(() => { Object.assign(prices, priceDefaults(), {on: false, launch: 9}); });
  await page.keyboard.press('Control+4'); // the file knows the screen it belongs to
  const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.click('#poles-cables')]);
  await chooser.setFiles({name: 'Bairro.projetista', mimeType: 'application/json', buffer: saved});
  await page.waitForFunction(() => routes.answer && !routes.working);
  check(await page.isVisible('#project-list .route') && await facts() === kept, 'the saved file opens on its screen, with its prices');

  // In Poles the sum follows every change.
  await page.click('[data-kind=original] .route-main'); await page.click('.route.open [data-do=edit]'); await page.waitForFunction(() => pole.solved && !pole.working);
  await page.click('#poles-tabs [data-tab=cost]');
  const same = await page.evaluate(() => [pole.solved.cost.total, routes.answer.projects[0].cost.total, pole.solved.cost.fibres.join()]);
  check(Math.abs(same[0] - same[1]) < 1 && same[2] === '72,12' && await page.isVisible('#poles-bill .route-bill') && await page.isVisible('#price-cable-12'), 'Poles gives the same sum: ' + same.slice(0, 2).map(Math.round).join(' and '));
  if (shots) await page.screenshot({path: shots + '/poles-cost.png'});
  await page.click('#poles-tabs [data-tab=cables]'); await page.click('#poles-list .cable:nth-child(2) [data-do=gone]'); await page.waitForFunction(() => pole.shown.length === 1 && !pole.working);
  check(await page.evaluate(() => pole.solved.cost.boxes.length) === 1, 'without the branch, its box goes too');
  sheet = null; await page.click('#poles-tabs [data-tab=cost]'); await page.click('#poles-budget'); for (let i = 0; i < 60 && !sheet; i++) await page.waitForTimeout(50);
  check(sheet && sheet.got.file.name === 'Bairro - Original - Orçamento.xlsx', 'and has its spreadsheet');
  await page.evaluate(() => { pole.undo = []; });
  await page.click('button[data-t=project]');

  found = await priced(() => page.click('.route-price .switch'));
  check(!await page.$('#project .route-cost') && !await page.$('#project-map .box-pin') && !found.some(p => p.cost), 'turned off, the costs go away');
  await page.click('[data-kind=poles] .route-main');

  // On to Poles.
  const wanted = await lines('poles');
  await page.click('.route.open [data-do=edit]'); await page.waitForFunction(() => pole.solved && !pole.working);
  const got = (await page.evaluate(() => pole.solved.cables.map(c => c.line))).map(l => l.map(xy));
  check(await page.inputValue('#poles-title') === 'Bairro - Mais postes' && got.every((l, i) => l.every(p => near(wanted[i], p)) && wanted[i].every(p => near(l, p))), 'the project goes on in Poles, by the same way');
  await page.click('button[data-t=project]');
  await page.click('#project-new');
  check(await page.isVisible('#project-drop') && !await page.isVisible('#project-work'), 'another file can be opened');
  await page.waitForSelector('#project-continue');
  await page.evaluate(() => { openSettings(true); }); await page.waitForFunction(() => /projeto com rotas/.test($('#set-saved-n').textContent));
  await page.click('#set-clear'); await page.waitForFunction(() => $('#project-last').hidden);
  check((await page.evaluate(() => api('poles/last', {screen: 'project'}))).project === null, 'clearing the history takes the kept project too');
  const missing = await page.evaluate(() => { const keys = o => Object.keys(o).filter(k => /^(project|price|budget|poles|nav|kind|set)\./.test(k)); return keys(I18N.en).filter(k => !(k in I18N.pt)).concat(keys(I18N.pt).filter(k => !(k in I18N.en))); });
  check(!missing.length, 'every text is in both languages ' + missing.join());
  check(!errors.length, 'no console errors ' + errors.join(' | '));
  await b.close(); streets.close();
  process.exit(failed ? 1 : 0);
})().catch(e => { console.error('FAIL -', e); process.exit(1); });
