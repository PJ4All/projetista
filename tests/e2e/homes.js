// SPDX-License-Identifier: GPL-3.0-or-later
// Counting homes: a city, its neighbourhoods, streets and blocks, an area drawn and a network.
//   PROJETISTA_CACHE=<dir> projetista ui --no-browser &
//   PROJETISTA_CACHE=<the same dir> node tests/e2e/homes.js http://127.0.0.1:7878 [screenshots-dir]
// The city is made up and put in the cache as IBGE's own files, so nothing is fetched and the
// counting is the real one.
'use strict';
const {chromium} = require('playwright');
const fs = require('fs'), path = require('path'), zlib = require('zlib');
const [url = 'http://127.0.0.1:7878', shots] = process.argv.slice(2), cache = process.env.PROJETISTA_CACHE;
if (!cache) throw new Error('set PROJETISTA_CACHE to the folder the program uses');
const AXE = fs.readFileSync(require.resolve('axe-core/axe.min.js'), 'utf8');
let failed = 0;
const check = (ok, what) => { console.log((ok ? 'ok - ' : 'FAIL - ') + what); if (!ok) failed++; };

// A zip with one file, not compressed.
function zip(name, data) {
  let crc = ~0;
  for (const b of data) { crc ^= b; for (let k = 0; k < 8; k++) crc = crc >>> 1 ^ (crc & 1 ? 0xedb88320 : 0); }
  crc = ~crc >>> 0;
  const head = (sign, extra) => { const h = Buffer.alloc(extra ? 46 : 30); let at = h.writeUInt32LE(sign); if (extra) at = h.writeUInt16LE(20, at); at = h.writeUInt16LE(20, at) + 8; at = h.writeUInt32LE(crc, at); at = h.writeUInt32LE(data.length, at); at = h.writeUInt32LE(data.length, at); h.writeUInt16LE(name.length, at); return h; };
  const local = Buffer.concat([head(0x04034b50), Buffer.from(name), data]), central = Buffer.concat([head(0x02014b50, true), Buffer.from(name)]), end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50); end.writeUInt16LE(1, 8); end.writeUInt16LE(1, 10); end.writeUInt32LE(central.length, 12); end.writeUInt32LE(local.length, 16);
  return Buffer.concat([local, central, end]);
}
// Blocks of 80 m, 100 m apart: four by three, 40 houses each, the first with a building of 60 flats.
const CODE = 9999998 - 6800000, LON = -44.576, LAT = -20.07, KX = 111320 * Math.cos(LAT * Math.PI / 180), KY = 110640; // 3199998: no such city
const at = (x, y) => [LON + x / KX, LAT + y / KY], rows = ['COD_SETOR;NUM_QUADRA;DSC_LOCALIDADE;NOM_TIPO_SEGLOGR;NOM_TITULO_SEGLOGR;NOM_SEGLOGR;NUM_ENDERECO;LATITUDE;LONGITUDE;COD_ESPECIE;COD_TIPO_ESPECI;NUM_FACE'], sides = [];
const put = (block, hood, street, n, x, y, what, face = 1) => { const [lon, lat] = at(x, y); rows.push(`${CODE}05000001P;${block};${hood};RUA;;${street};${n};${lat.toFixed(6)};${lon.toFixed(6)};${what};${face}`); };
const side = (block, face, a, b) => sides.push({type: 'Feature', geometry: {type: 'LineString', coordinates: [at(...a), at(...b)]}, properties: {CD_SETOR: `${CODE}05000001P`, CD_QUADRA: String(block).padStart(3, '0'), CD_FACE: '00' + face}});
for (let i = 0; i < 4; i++) for (let j = 0; j < 3; j++) {
  const block = 1 + i + j * 4, hood = i < 2 ? 'CENTRO' : 'SAO JOSE';
  const [x, y] = [i * 100 + 5, j * 100 + 5];
  side(block, 1, [x, y], [x + 90, y]); side(block, 2, [x + 90, y + 90], [x, y + 90]); side(block, 3, [x, y], [x, y + 90]); side(block, 4, [x + 90, y], [x + 90, y + 90]);
  for (let k = 0; k < 20; k++) { put(block, hood, 'PAR ' + j, 100 * i + k, i * 100 + 10 + k * 4, j * 100 + 10, '1;101'); put(block, hood, 'IMPAR ' + j, 100 * i + k, i * 100 + 10 + k * 4, j * 100 + 90, '1;101', 2); }
  put(block, hood, 'PAR ' + j, 900, i * 100 + 50, j * 100 + 10, '6;');
}
for (let k = 0; k < 60; k++) put(1, 'CENTRO', 'PAR 0', 77, 50, 10, '1;103');
const write = (name, data) => { const f = path.join(cache, name); fs.mkdirSync(path.dirname(f), {recursive: true}); fs.writeFileSync(f, data); };
const town = {name: 'Vila Exemplo', uf: 'MG'}, [w, s] = at(-500, -500), [e, n] = at(900, 900);
write(`homes/${CODE}.zip`, zip(`${CODE}_VILA_EXEMPLO.csv`, Buffer.from(rows.join('\r\n') + '\r\n')));
write(`homes/${CODE}-faces.zip`, zip(`${CODE}_faces.json`, Buffer.from(JSON.stringify({type: 'FeatureCollection', features: sides}))));
fs.rmSync(path.join(cache, `homes/${CODE}-power.json`), {force: true});
write(`homes/${CODE}-sectors.json`, JSON.stringify({[CODE + '05000001']: {people: 1620, homes: 540, income: 2500}}));
write('homes/towns.json', JSON.stringify([[CODE, town.name, town.uf], [3133808, 'Itaúna', 'MG']]));
write(`cities/${CODE}.json`, JSON.stringify({...town, outline: [[[w, s], [e, s], [e, n], [w, n], [w, s]]]}));

(async () => {
  const browser = await chromium.launch(), page = await browser.newPage({viewport: {width: 1440, height: 900}, acceptDownloads: true, locale: 'pt-BR'}), errors = [];
  page.on('pageerror', x => errors.push(x.message));
  page.on('console', m => m.type() === 'error' && !/ERR_|Failed to load/.test(m.text()) && errors.push(m.text()));
  await page.route(/arcgisonline/, r => r.abort());
  page.setDefaultTimeout(20000);
  const big = () => page.textContent('#homes-now .big b'), now = () => page.textContent('#homes-now');
  const until = async (what, test) => { for (let i = 0; i < 100; i++) { if (await test()) return check(true, what); await page.waitForTimeout(100); } check(false, what + ' — ' + await now()); };
  const audit = async what => {
    if (!await page.evaluate(() => 'axe' in window)) await page.evaluate(AXE);
    // Half-way through a fade the colours are not the real ones.
    await page.waitForFunction(() => document.getAnimations().every(a => a.playState !== 'running' || a.effect.getTiming().iterations === Infinity));
    const found = await page.evaluate(() => window.axe.run({exclude: [['.leaflet-control-attribution']]}, {runOnly: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa']}).then(r => r.violations.map(v => `${v.id}: ${v.nodes.slice(0, 3).map(x => x.target.join(' ') + ' ' + (x.any[0]?.message || '')).join(' | ')}`)));
    check(!found.length, `accessibility of ${what} ${found.join('\n  ')}`);
  };
  const shot = async name => { if (shots) { fs.mkdirSync(shots, {recursive: true}); await page.waitForTimeout(500); await page.screenshot({path: path.join(shots, `homes-${name}.png`)}); } };
  // What ANEEL has, and its download: a pole with more homes than in 2022, and a new neighbourhood.
  await page.route('**/api/homes/offer', r => r.fulfill({json: {date: '2025-12-31', bytes: 1.7e9}}));
  await page.route('**/api/homes/fetch', r => {
    const spot = (x, y, on, off, hood) => ({lon: at(x, y)[0], lat: at(x, y)[1], on, off, shops: 1, hood});
    write(`homes/${CODE}-power.json`, JSON.stringify({date: '2025-12-31', items: ['x'], spots: [spot(50, 5, 130, 4, 'CENTRO'), spot(350, 295, 50, 0, 'SAO JOSE'), spot(800, 800, 25, 0, 'NOVO HORIZONTE')]}));
    r.fulfill({json: {}});
  });
  await page.goto(url);
  await page.click('nav [data-t=homes]');
  await audit('the start');

  // ---- the city, by keyboard
  await page.fill('#homes-town', 'exemplo vila'); await page.waitForSelector('#homes-towns.show');
  await page.keyboard.press('Enter');
  await until('the whole city is counted', async () => await page.isVisible('#homes-work') && await big() === '540');
  check(/Casas480/.test(await now()) && /Apartamentos60/.test(await now()) && /1\.620/.test(await now()) && /2\.500/.test(await now()) && /Concentração/.test(await now()), 'houses, flats, people and income: ' + (await now()).replace(/\s+/g, ' '));
  await until('the neighbourhoods are on the map, with their names', () => page.evaluate(() => homes.view === 'hood' && homes.shown.length === 2 && document.querySelectorAll('.homes-tag').length === 2));
  check(await page.evaluate(() => homes.shown.every(({s}) => s.rings.length === 1 && s.rings[0].length < 9)), 'each neighbourhood has one outline');
  check(await page.evaluate(() => homesLayers.doors.getLayers().length) === 0, 'no address is on the map until asked for');
  check(await page.$$eval('.homes-row', r => r.length) === 2, 'two neighbourhoods are listed');
  await audit('the count'); await shot('city');

  // ---- a neighbourhood, two, a street, a block
  await page.click('.homes-row button >> nth=0');
  await until('a neighbourhood', async () => await big() === '300' && /Centro/.test(await now()));
  await until('and only it is seen', () => page.evaluate(() => document.querySelectorAll('.homes-tag').length === 1 && homes.shown.filter(({shape}) => shape.options.fillOpacity > .3).length === 1));
  await page.check('.homes-row input >> nth=1');
  await until('two neighbourhoods add up', async () => await big() === '540' && /2 lugares/.test(await now()));
  await page.click('#homes-tabs [data-tab=street]'); await page.fill('#homes-find', 'par 0 são josé');
  await until('a street is found without minding accents', () => page.$$eval('.homes-row', r => r.length === 2));
  await page.fill('#homes-find', 'rua par 0'); await page.waitForTimeout(700); await page.click('#homes-sum');
  await until('the parts of a street in two neighbourhoods add up', async () => await big() === '220');
  await page.click('#homes-clear'); await until('back to the whole city', async () => await big() === '540');
  await page.waitForTimeout(700);
  const spot = async (x, y) => { const p = await page.evaluate(([lon, lat]) => { const q = homesView.map.latLngToContainerPoint([lat, lon]), r = homesView.el.getBoundingClientRect(); return [q.x + r.x, q.y + r.y]; }, at(x, y)); return p; };
  await page.click('#homes-tabs [data-tab=block]');
  await until('the blocks as IBGE drew them, with their homes', () => page.evaluate(() => homes.view === 'block' && homes.shown.length === 12 && homes.shown.every(({s}) => s.rings[0].length === 4) && document.querySelectorAll('.homes-tag.n').length > 5));
  await until('the building is drawn where it stands', () => page.evaluate(() => homesLayers.buildings.getLayers().length === 1 && document.querySelectorAll('.leaflet-marker-pane .homes-pin.building').length === 1));
  await page.mouse.click(...await spot(250, 150));
  await until('a click on the map counts the block', async () => await big() === '40');
  await page.click('#homes-each');
  await until('its addresses, and no others, when asked for', () => page.evaluate(() => homesLayers.doors.getLayers().length === 41 && homesLayers.buildings.getLayers().length === 0 && document.querySelectorAll('.leaflet-marker-pane .homes-pin.house').length === 40 && document.querySelectorAll('.leaflet-marker-pane .homes-pin.store').length === 1));
  await shot('block');
  await page.click('#homes-each');
  await page.click('#homes-tabs [data-tab=street]'); await page.waitForTimeout(700);
  await page.mouse.click(...await spot(150, 12));
  await until('a click on the map counts the street', async () => /Rua Par 0/.test(await now()) && await page.evaluate(() => homes.marks.lines.length === 2));

  // ---- an area
  await page.click('#homes-draw');
  for (const [x, y] of [[-5, -5], [195, -5], [195, 98]]) { await page.mouse.click(...await spot(x, y)); await page.waitForTimeout(350); }
  await until('the area counts while it is drawn', async () => /Área desenhada/.test(await now()));
  await page.mouse.click(...await spot(-5, 98)); await page.keyboard.press('Enter');
  await until('an area drawn on the map', async () => await big() === '140' && /2,1 ha/.test(await now()));
  await shot('area');
  await page.click('#homes-draw'); await page.keyboard.press('Escape');
  check(!await page.evaluate(() => homes.drawing), 'Esc gives up drawing');

  // ---- the files
  const saved = async click => { const [d] = await Promise.all([page.waitForEvent('download'), click()]); return {name: d.suggestedFilename(), data: fs.readFileSync(await d.path())}; };
  await until('and goes back to the whole city', async () => await big() === '540');
  const xlsx = await saved(() => page.click('#homes-xlsx'));
  check(/^Casas - Vila Exemplo.*\.xlsx$/.test(xlsx.name) && xlsx.data.includes('xl/worksheets/sheet4.xml'), 'the workbook: ' + xlsx.name);
  await page.check('#homes-doors');
  const kmz = await saved(() => page.click('#homes-kmz'));
  const size = kmz.data.readUInt16LE(26) + kmz.data.readUInt16LE(28) + 30, kml = zlib.inflateRawSync(kmz.data.subarray(size)).toString();
  check((kml.match(/<Polygon>/g) || []).length === 12 && kml.includes('Rua Par 0, 77'), 'the KMZ has the blocks and the addresses');

  // ---- newer than the Census
  check(/dezembro de 2025/.test(await page.textContent('#homes-newer')) && /1,7 GB/.test(await page.textContent('#homes-newer')), 'the newer count is offered, with its size');
  await audit('the offer');
  await page.click('#homes-fetch');
  await until('the count is brought to 2025', async () => await big() === '205' && /dezembro de 2025/.test(await now()) && /Censo 2022: 540/.test(await now()));
  check(await page.isHidden('#homes-newer'), 'and is not offered again');
  await page.click('#homes-tabs [data-tab=hood]'); await page.fill('#homes-find', 'novo');
  await until('a neighbourhood that is not in the Census', () => page.$$eval('.homes-row', r => r.length === 1 && /Novo Horizonte/.test(r[0].textContent) && /25/.test(r[0].textContent)));
  await audit('the newer count'); await shot('newer');

  // ---- along a network (ANEEL's map of municipalities is the only thing asked for: simulated)
  await page.route('**/api/homes/open', async r => {
    const body = r.request().postDataJSON();
    if (!body.file) return r.continue();
    const answer = await (await r.fetch({postData: JSON.stringify({codes: [CODE]})})).json();
    r.fulfill({json: {...answer, network: {lines: [[at(0, 0), at(400, 0)]], areas: [], metres: 400}}});
  });
  let asked = null;
  await page.route('**/api/homes/count', r => {
    const body = r.request().postDataJSON();
    if (body.pick.kind !== 'near') return r.continue();
    asked = body.pick.reach;
    r.fulfill({json: {marks: {rings: [], lines: [], spots: []}, tally: {addresses: 144, homes: 140, total: 140, off: 0, trade: 0, houses: 80, condos: 0, flats: 60, shops: 4, sites: 0, people: 420, income: 2500, density: 40, length_m: null, area_ha: 3, box: [...at(0, 0), ...at(400, 10)]}}});
  });
  await page.click('#homes-tabs [data-tab=near]');
  const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.click('#homes-net')]);
  await chooser.setFiles({name: 'rede.kml', mimeType: 'text/xml', buffer: Buffer.from('<kml/>')});
  await until('the homes along the cable, by km', async () => /350/.test(await page.textContent('#homes-near-stats')));
  await page.fill('#homes-reach', '80');
  await until('another reach counts again', () => asked === 80);
  await audit('the network');

  // ---- another city
  await page.click('#homes-new');
  check(await page.isVisible('#homes-start') && /Vila Exemplo/.test(await page.textContent('#homes-recent')), 'another city, with the last ones at hand');
  check(!errors.length, 'no errors ' + errors.join(' | '));
  await browser.close();
  if (failed) process.exit(1);
})().catch(x => { console.log('FAIL - ' + x.message); process.exit(1); });
