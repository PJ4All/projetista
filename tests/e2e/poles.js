// SPDX-License-Identifier: GPL-3.0-or-later
// The Poles workspace, from the cables to the exported file.
//   PROJETISTA_OVERPASS=http://127.0.0.1:7899/ PROJETISTA_CACHE=<empty dir> projetista ui --no-browser &
//   node tests/e2e/poles.js http://127.0.0.1:7878 [screenshots-dir]
// ANEEL and IBGE are simulated, and this file serves the streets on port 7899, so it runs
// offline. Aligning, hanging, pulling and exporting are the real ones.
const { chromium } = require('playwright');
const http = require('http'), fs = require('fs'), zlib = require('zlib');
const [url, shots] = process.argv.slice(2);
let failed = 0;
const check = (ok, what) => { console.log((ok ? 'ok - ' : 'FAIL - ') + what); if (!ok) failed++; };

// A town of 100 m blocks, in metres from a corner. North of y = 250 is another city.
const LON = -44.985, LAT = -19.875, KX = 111320 * Math.cos(LAT * Math.PI / 180), KY = 110640;
const at = (x, y) => [LON + x / KX, LAT + y / KY], xy = ([lon, lat]) => [(lon - LON) * KX, (lat - LAT) * KY];
const N = 7, ways = [];
for (let i = 0; i < N; i++) {
  const row = [], column = [];
  for (let k = 0; k < N; k++) { row.push(at(k * 100, i * 100)); column.push(at(i * 100, k * 100)); }
  ways.push(row, column);
}
const overpass = JSON.stringify({elements: ways.map((g, id) => ({type: 'way', id, tags: {highway: 'residential'}, geometry: g.map(([lon, lat]) => ({lon, lat}))}))});
let streetsUp = false, asked = 0;
const streets = http.createServer((q, r) => { q.resume(); q.on('end', () => { asked++; if (!streetsUp) r.statusCode = 504; r.end(streetsUp ? overpass : 'busy'); }); }).listen(7899, '127.0.0.1');
// Poles every 33 m on every street along x, registered 12 m into the block.
const A = 3145208, B = 3122306, poles = [];
for (let i = 0; i < N; i++) for (let k = 0; k < 18; k++) {
  const [lon, lat] = at(15 + k * 33, i * 100 + 12);
  poles.push({id: `R${i}-${k}`, lon, lat, mun: i * 100 + 12 > 250 ? B : A, rural: false});
}
poles.push({id: 'WOODS', lon: at(350, -140)[0], lat: at(350, -140)[1], mun: A, rural: true});
const main = [at(5, 8), at(300, 5), at(595, 8)], branch = [at(300, 5), at(306, 590)];
const box = (y0, y1) => [[at(-500, y0), at(1100, y0), at(1100, y1), at(-500, y1), at(-500, y0)]];
const load = {lines: [main, branch], names: ['BACKBONE', ''], poles, cities: [
  {code: A, name: 'Nova Serrana', uf: 'MG', poles: 55, outline: box(-600, 250)},
  {code: B, name: 'Divinópolis', uf: 'MG', poles: 72, outline: box(250, 1200)}]};

// The KML inside a KMZ, without a zip library: its first entry.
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
  await page.route('**/api/poles/load', r => r.fulfill({json: load}));
  await page.route('**/api/poles/clip', r => r.fulfill({json: {pieces: [{source: 0, coords: main}, {source: 1, coords: [at(300, 5), at(302, 250)]}]}}));
  await page.goto(url);
  await page.evaluate(() => localStorage.setItem('projetista.settings', JSON.stringify({lang: 'pt'})));
  await page.reload();
  await page.keyboard.press('Control+4'); // the shortcut must leave the map as ready as a click does
  const idle = () => page.waitForFunction(() => pole.solved && !pole.working);
  const line = i => page.evaluate(i => pole.solved.cables[i].line, i).then(l => l.map(xy));
  const used = i => page.evaluate(i => pole.solved.cables[i].poles, i);
  const place = async id => xy(await page.evaluate(id => { const p = pole.places.get(id); return [p.lon, p.lat]; }, id));
  const screen = ([x, y]) => page.evaluate(([lon, lat]) => { const p = polView.map.latLngToContainerPoint([lat, lon]), r = polView.el.getBoundingClientRect(); return [p.x + r.left, p.y + r.top]; }, at(x, y));
  const look = ([x, y], zoom = 18) => page.evaluate(([lon, lat, zoom]) => { polView.map.setView([lat, lon], zoom, {animate: false}); }, [...at(x, y), zoom]);

  // Choosing the file is all there is to do. The streets are down at first.
  await page.setInputFiles('input[accept=".kmz,.kml,.projetista"]', {name: 'Projeto Centro.kmz', mimeType: 'application/zip', buffer: Buffer.from('x')});
  await idle();
  check(await page.isVisible('#poles-trouble') && /buscar as ruas/.test(await page.textContent('#poles-trouble')), 'without streets it says so, and still hangs the cables');
  streetsUp = true;
  await page.click('#poles-retry'); await page.waitForFunction(() => !pole.solved.trouble);
  check(!(await page.isVisible('#poles-trouble')), 'trying again fetches them');

  let l = await line(0);
  check(l.every(p => Math.abs(p[1]) < .3), 'the cable is on the centre of the street');
  l = await line(1);
  check(l.every(p => Math.abs(p[0] - 300) < .3) && Math.abs(l[0][1]) < .3, 'the branch too, still joined to it');
  let p = await place('R0-5');
  check(Math.abs(p[1] - 6.5) < .2, `a pole inside the block goes to the kerb (${p[1].toFixed(1)} m)`);
  p = await place('WOODS');
  check(Math.abs(p[1] + 140) < .1, 'a pole in the woods stays there');
  check((await used(0)).length === 18 && (await used(0)).every(id => id.startsWith('R0-')), 'the cable hangs from the poles of its street');
  check(await page.inputValue('#poles-title') === 'Projeto Centro' && /Cabo 2/.test(await page.textContent('#poles-list')), 'the project takes the name of the file, and cables without one get one');
  if (shots) await page.screenshot({path: shots + '/poles-open.png'});

  // Pull with a click: the pole is on the next street.
  await look([350, 50]);
  await page.keyboard.press('p');
  check(await page.textContent('.map-hint.show') === 'Clique no poste por onde o cabo deve passar', 'the pull tool says what to do');
  const click = async xyz => { const [x, y] = await screen(xyz); await page.mouse.click(x, y); };
  await page.evaluate(() => { pole.cable = '0'; });
  await click(await place('R1-13')); await page.waitForFunction(() => (pole.edit.cables['0'] || {}).pulls); await idle();
  l = await line(0);
  const end = l[l.length - 1];
  check((await used(0)).includes('R1-13') && Math.abs(end[0] - 595) < .5 && Math.abs(end[1]) < .5, 'the cable passes by the pole and still reaches its end');
  check(l.every(q => Math.min(...[q[0], q[1]].map(v => Math.abs(v - Math.round(v / 100) * 100))) < .5), 'going along the streets');
  check(/agora passa pelo R1-13/.test(await page.textContent('#toast')), 'and it says so: ' + (await page.textContent('#toast')));
  if (shots) await page.screenshot({path: shots + '/poles-pull.png'});

  // Undo and redo, by keyboard.
  await page.keyboard.press('Control+z'); await page.waitForFunction(() => !(pole.edit.cables['0'] || {}).pulls && !pole.working);
  check((await line(0)).every(q => Math.abs(q[1]) < .3), 'undo puts it back');
  await page.keyboard.press('Control+y'); await page.waitForFunction(() => (pole.edit.cables['0'] || {}).pulls && !pole.working);
  check((await used(0)).includes('R1-13'), 'redo pulls it again');
  await page.keyboard.press('Control+z'); await page.waitForFunction(() => !(pole.edit.cables['0'] || {}).pulls && !pole.working);

  // Pull by dragging the cable onto the pole.
  await page.keyboard.press('Escape');
  const centre = await page.evaluate(() => polView.map.getCenter());
  const [x0, y0] = await screen([430, 0]), [x1, y1] = await screen(await place('R1-12'));
  await page.mouse.move(x0, y0); await page.mouse.down(); await page.mouse.move((x0 + x1) / 2, (y0 + y1) / 2, {steps: 5}); await page.mouse.move(x1, y1, {steps: 5});
  check(/Solte para passar pelo R1-12/.test(await page.textContent('.map-hint.show')), 'dragging the cable shows the pole it will take');
  await page.mouse.up(); await page.waitForFunction(() => (pole.edit.cables['0'] || {}).pulls); await idle();
  check((await used(0)).includes('R1-12'), 'dropping it pulls the cable');
  check(await page.evaluate(c => polView.map.getCenter().distanceTo(c) < 1, centre), 'and the map did not move');

  // The card of a pole.
  await page.waitForTimeout(100);
  await click(await place('R1-12')); await page.waitForSelector('.pole-card');
  if (shots) await page.screenshot({path: shots + '/poles-card.png'});
  await page.fill('.pole-card [data-in=note]', 'trafo'); await page.press('.pole-card [data-in=note]', 'Enter');
  await page.waitForFunction(() => (pole.edit.poles['R1-12'] || {}).note === 'trafo'); await idle();
  await click(await place('R1-12')); await page.click('.pole-card [data-do=release]');
  await page.waitForFunction(() => !pole.edit.cables['0'].pulls.length); await idle();
  check(!(await used(0)).includes('R1-12'), 'the cable is released');
  await look([350, 0]);
  await click(await place('R0-10')); await page.click('.pole-card [data-do=ban]'); await page.waitForFunction(() => pole.edit.poles['R0-10']); await idle();
  check(!(await used(0)).includes('R0-10') && (await used(0)).includes('R0-11'), 'a pole not to be used is skipped');
  await page.click('#poles-tabs [data-tab=issues]');
  check(/7\d m sem posteBACKBONE/.test(await page.textContent('#poles-issues')), 'and the long span is listed: ' + (await page.textContent('#poles-issues')).trim().replace(/\s+/g, ' '));
  await page.click('#poles-issues button');

  // Move one pole and add another.
  await page.waitForTimeout(200); await look([350, 0], 19);
  await page.keyboard.press('g');
  const [mx, my] = await screen(await place('R0-9')), [tx, ty] = await screen([320, -9]);
  await page.mouse.move(mx, my); await page.mouse.down(); await page.mouse.move(tx, ty, {steps: 6}); await page.mouse.up();
  await page.waitForFunction(() => (pole.edit.poles['R0-9'] || {}).at); await idle();
  p = await place('R0-9');
  check(Math.hypot(p[0] - 320, p[1] + 9) < 1, 'a dragged pole stays where it was put');
  await page.waitForTimeout(100);
  await page.keyboard.press('a'); await click([348, 6]); await page.waitForFunction(() => pole.edit.added.length); await idle();
  check((await used(0)).includes('N1'), 'a new pole is used at once');
  await page.keyboard.press('Escape');

  // Cables: keep as drawn, rename, leave out by name.
  await page.click('#poles-tabs [data-tab=cables]');
  await page.click('.cable[data-key="0"] .cable-main'); await page.click('.cable[data-key="0"] [data-drawn="1"]');
  await page.waitForFunction(() => pole.edit.cables['0'].drawn); await idle();
  check(JSON.stringify(await page.evaluate(() => pole.solved.cables[0].line)) === JSON.stringify(main), 'as drawn is exactly the drawing');
  await page.click('.cable[data-key="0"] [data-drawn=""]'); await page.waitForFunction(() => !pole.edit.cables['0'].drawn); await idle();
  await page.fill('.cable[data-key="0"] [data-in=name]', 'Tronco'); await page.press('.cable[data-key="0"] [data-in=name]', 'Enter');
  await page.waitForFunction(() => pole.edit.cables['0'].name === 'Tronco'); await idle();
  await page.fill('#poles-filter', 'cabo'); await page.click('#poles-bulk-out'); await page.waitForFunction(() => pole.shown.length === 1); await idle();
  await page.fill('#poles-filter', '');
  check(/fora do projeto/.test(await page.textContent('.cable.gone')), 'a cable is left out, and can come back');
  await page.click('.cable.gone [data-do=gone]'); await page.waitForFunction(() => pole.shown.length === 2); await idle();

  // Only one city.
  check((await page.$$('#poles-cities-list button')).length === 2, 'the cities are listed');
  await page.click(`#poles-cities-list [data-city="${B}"]`); await page.waitForFunction(() => pole.edit.cities); await idle();
  check(await page.evaluate(B => [...pole.places.values()].every(p => p.mun !== B), B) && Math.max(...(await line(1)).map(q => q[1])) < 251, 'the other city is left out and the cable cut');
  check(await page.evaluate(() => pole.edit.cables['0'].name) === 'Tronco', 'and the cables keep their edits');
  await page.click(`#poles-cities-list [data-city="${A}"]`); await page.waitForTimeout(100);
  check(/pelo menos uma cidade/.test(await page.textContent('#toast')), 'the last city cannot be turned off');
  await page.click(`#poles-cities-list [data-city="${B}"]`); await page.waitForFunction(() => !pole.edit.cities); await idle();

  // Options.
  await page.click('#poles-tabs [data-tab=options]');
  await page.click('.opt:has([data-opt=kerb]) .switch input'); await page.waitForFunction(() => !pole.edit.options.kerb); await idle();
  check(Math.abs((await place('R0-5'))[1] - 12) < .1, 'the kerb can be turned off');
  await page.click('.opt:has([data-opt=kerb]) .switch input'); await page.waitForFunction(() => pole.edit.options.kerb); await idle();
  await page.click('#poles-path [data-path=poles]'); await page.waitForFunction(() => pole.edit.options.path === 'poles'); await idle();
  if (shots) await page.screenshot({path: shots + '/poles-options.png'});

  // The file.
  let sent; page.on('response', async r => { if (/poles\/export/.test(r.url())) sent = await r.json(); });
  await page.click('#poles-export'); await page.waitForSelector('#poles-res.show');
  const text = kml(sent.file.b64), cable = text.match(/<name>Tronco<\/name>[\s\S]*?<coordinates>([^<]+)/)[1].trim().split(/\s+/).map(c => xy(c.split(',').map(Number)));
  check(sent.file.name === 'Projeto Centro.kmz' && /<name>Cabos<\/name>/.test(text) && /<name>Postes usados<\/name>/.test(text), 'the KMZ has the cables and the poles');
  p = await place('R0-5');
  check(cable.some(q => Math.hypot(q[0] - p[0], q[1] - p[1]) < .1), 'pole to pole, the cable goes through the poles');
  await page.click('.work-foot summary'); await page.check('[data-out=csv]'); sent = null;
  check(await page.textContent('#poles-export span') === 'Exportar tabela', 'the button says what comes out');
  await page.click('#poles-export'); for (let i = 0; i < 50 && !sent; i++) await page.waitForTimeout(50);
  const table = Buffer.from(sent.file.b64, 'base64').toString();
  check(/^\ufeffCódigo;/.test(table) && /R1-12;;Não;[^\n]*trafo/.test(table), 'the table has the notes');

  // Saved, closed and opened again. The order of the keys is not kept, and does not matter.
  await page.evaluate(() => { window.whole = () => JSON.stringify([pole.edit, pole.solved], (k, v) => v && typeof v === 'object' && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort()) : v); });
  const [saved] = await Promise.all([page.waitForEvent('download'), page.click('#poles-save')]);
  const file = fs.readFileSync(await saved.path());
  const before = await page.evaluate(() => whole());
  await page.waitForTimeout(1500);
  await page.click('#poles-new'); await page.waitForSelector('#poles-last:not([hidden])');
  check(/Projeto Centro/.test(await page.textContent('#poles-last')), 'the last project is offered');
  await page.click('#poles-continue'); await idle();
  check(await page.evaluate(() => whole()) === before, 'and continues as it was');
  await page.click('#poles-new');
  await page.setInputFiles('input[accept=".kmz,.kml,.projetista"]', {name: 'x.projetista', mimeType: 'application/json', buffer: file}); await idle();
  check(await page.evaluate(() => whole()) === before, 'a saved project opens the same');
  await page.click('#poles-new');
  await page.setInputFiles('input[accept=".kmz,.kml,.projetista"]', {name: 'y.projetista', mimeType: 'application/json', buffer: Buffer.from('{}')});
  await page.waitForSelector('#poles-status .warn');
  check(/não é um projeto/.test(await page.textContent('#poles-status')), 'another file is refused in plain words');

  await page.evaluate(() => openSettings(true)); await page.waitForFunction(() => /projeto de Postes/.test(document.querySelector('#set-saved-n').textContent));
  await page.click('#set-clear'); await page.waitForFunction(() => document.querySelector('#set-clear').disabled);
  check(await page.evaluate(async () => (await api('poles/last')).project === null), 'clearing the history removes the kept project');
  await page.evaluate(() => openSettings(false));

  const missing = await page.evaluate(() => { const keys = o => Object.keys(o).filter(k => /^(poles|err)\./.test(k)); return keys(I18N.en).filter(k => !(k in I18N.pt)).concat(keys(I18N.pt).filter(k => !(k in I18N.en))); });
  check(!missing.length, 'every text is in both languages ' + missing.join());
  check(asked <= 3, `the streets are asked once and kept (${asked})`);
  check(!errors.length, 'no console errors' + (errors.length ? ': ' + errors.join(' | ') : ''));
  await b.close(); streets.close();
  process.exit(failed ? 1 : 0);
})().catch(e => { console.error('FAIL -', e); process.exit(1); });
