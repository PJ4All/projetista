// SPDX-License-Identifier: GPL-3.0-or-later
// Poles without a file: a place is searched for and the cables are drawn on the map.
//   PROJETISTA_OVERPASS=http://127.0.0.1:7899/ PROJETISTA_CACHE=<empty dir> projetista ui --no-browser &
//   node tests/e2e/poledraw.js http://127.0.0.1:7878 [screenshots-dir]
// The address search and ANEEL are simulated and this file serves the streets on port 7899, so it
// runs offline. The ways along the streets and the hanging are the real ones.
const { chromium } = require('playwright');
const http = require('http');
const [url, shots] = process.argv.slice(2);
let failed = 0;
const check = (ok, what) => { console.log((ok ? 'ok - ' : 'FAIL - ') + what); if (!ok) failed++; };

// A town of 100 m blocks, in metres from a corner, with poles every 33 m on the streets along x.
const LON = -44.985, LAT = -19.875, KX = 111320 * Math.cos(LAT * Math.PI / 180), KY = 110640, N = 7;
const at = (x, y) => [LON + x / KX, LAT + y / KY], xy = ([lon, lat]) => [(lon - LON) * KX, (lat - LAT) * KY];
const ways = [], poles = [];
for (let i = 0; i < N; i++) {
  const row = [], column = [];
  for (let k = 0; k < N; k++) { row.push(at(k * 100, i * 100)); column.push(at(i * 100, k * 100)); }
  ways.push(row, column);
  for (let k = 0; k < 18; k++) { const [lon, lat] = at(15 + k * 33, i * 100 + 6); poles.push({id: `R${i}-${k}`, lon, lat, mun: 3145208, rural: false}); }
}
const overpass = JSON.stringify({elements: ways.map((g, id) => ({type: 'way', id, tags: {highway: 'residential'}, geometry: g.map(([lon, lat]) => ({lon, lat}))}))});
let streetsUp = true;
const streets = http.createServer((q, r) => { q.resume(); q.on('end', () => { if (!streetsUp) r.statusCode = 504; r.end(streetsUp ? overpass : 'busy'); }); }).listen(Number(process.env.E2E_STREETS || 7899), '127.0.0.1');

(async () => {
  const b = await chromium.launch(), page = await b.newPage({viewport: {width: 1440, height: 860}});
  page.setDefaultTimeout(8000);
  const errors = [], areas = [];
  page.on('pageerror', e => errors.push(e.message));
  page.on('console', m => m.type() === 'error' && !/ERR_|Failed to load/.test(m.text()) && errors.push(m.text()));
  await page.route(/arcgisonline/, r => r.abort());
  const place = {label: 'Rua das Flores, Centro, Nova Serrana, Minas Gerais, Brasil', lat: at(200, 100)[1], lon: at(200, 100)[0]};
  await page.route('**/api/geocode/suggest', r => r.fulfill({json: {places: [place]}}));
  await page.route('**/api/geocode', r => r.fulfill({json: {place}}));
  // Only the poles inside the box that was asked for.
  await page.route('**/api/poles/area', r => {
    const [w, s, e, n] = r.request().postDataJSON().area; areas.push([w, s, e, n]);
    const found = poles.filter(p => p.lon >= w && p.lon <= e && p.lat >= s && p.lat <= n);
    r.fulfill({json: {poles: found, cities: [{code: 3145208, name: 'Nova Serrana', uf: 'MG', poles: found.length, outline: []}]}});
  });
  await page.goto(url);
  await page.evaluate(() => localStorage.setItem('projetista.settings', JSON.stringify({lang: 'pt'})));
  await page.reload(); await page.click('nav [data-t=poles]');
  const idle = () => page.waitForFunction(() => pole.solved && !pole.working && !drawing.busy && !drawing.saving);
  const spot = (x, y) => page.evaluate(([lon, lat]) => { const p = polView.map.latLngToContainerPoint([lat, lon]), r = polView.el.getBoundingClientRect(); return [p.x + r.left, p.y + r.top]; }, at(x, y));
  const click = async (x, y) => page.mouse.click(...await spot(x, y));
  const legs = () => page.waitForFunction(() => !drawing.legs.some(leg => leg.wait));
  const used = i => page.evaluate(i => pole.solved.cables[i].poles, i);
  const line = i => page.evaluate(i => pole.solved.cables[i].line, i).then(l => l.map(xy));

  // ---- a street is typed and the poles are there
  if (shots) { await page.waitForTimeout(500); await page.screenshot({path: shots + '/draw-start.png'}); }
  await page.fill('#poles-place', 'rua das flores'); await page.click('#poles-places div'); await idle();
  check(await page.isVisible('#poles-draw-bar') && /onde o cabo come/.test(await page.textContent('#draw-what')), 'choosing a street opens the map ready to draw');
  check(await page.inputValue('#poles-title') === 'Rua das Flores', 'the project has the name of the place');
  check(await page.evaluate(() => pole.places.size > 0 && pole.solved.cables.length === 0), 'the poles of the place are on the map before any cable');
  check(/Ainda não há cabos/.test(await page.textContent('#poles-list')), 'the list says how to begin');

  // ---- clicks, along the streets
  await click(48, 106); await click(200, 104); await click(204, 200); await legs();
  let coords = (await page.evaluate(() => drawCoords())).map(xy);
  check(coords.slice(1).every(([x, y]) => Math.min(...[x, y].map(v => Math.abs(v - Math.round(v / 100) * 100))) < 1), 'between two clicks the cable follows the streets');
  check(coords.some(([x, y]) => Math.hypot(x - 200, y - 100) < 1), 'and turns at the corner');
  check(/3 pontos, 1 em postes/.test(await page.textContent('#draw-what')), 'a click on a pole takes the pole');
  if (shots) await page.screenshot({path: shots + '/draw-bar.png'});
  await page.keyboard.press('Backspace');
  check(await page.evaluate(() => drawing.points.length === 2 && drawing.legs.length === 1), 'Backspace takes the last point back');
  await page.keyboard.press('Control+z');
  check(await page.evaluate(() => drawing.points.length === 1 && pole.undo.length === 0), 'and so does Ctrl+Z, without touching the project');
  await click(395, 100); await legs(); await page.keyboard.press('Enter'); await page.waitForFunction(() => pole.solved.cables.length === 1); await idle();
  let hung = await used(0);
  check(hung[0] === 'R1-1' && hung.length >= 10 && hung.every(id => id.startsWith('R1-')), `the cable hangs from the poles of its street (${hung.length})`);
  check((await line(0)).every(p => Math.abs(p[1] - 100) < 1), 'on the centre of the street');
  check(await page.evaluate(() => new Set(pole.source.poles.map(p => p.id)).size === pole.source.poles.length), 'poles that came twice are there once');
  check(await page.evaluate(() => drawing.points.length === 0 && pole.tool === 'draw'), 'and it is ready for the next cable');

  // ---- another cable, straight, ended with a double click
  await page.click('#draw-way [data-straight="1"]');
  await click(100, 210); await page.mouse.dblclick(...await spot(300, 260)); await page.waitForFunction(() => pole.solved.cables.length === 2); await idle();
  const free = await line(1);
  check(free.length === 2 && Math.abs(free[1][1] - 260) < 2, 'a straight cable stays as it was drawn');
  check(await page.evaluate(() => pole.cables.map(c => c.name).join()) === 'Cabo 1,Cabo 2', 'each has its name');
  await page.keyboard.press('Control+z'); await page.waitForFunction(() => pole.solved.cables.length === 1); await idle();
  check((await page.$$('#poles-list .cable')).length === 1, 'undo takes the whole cable back');
  await page.keyboard.press('Control+Shift+z'); await page.waitForFunction(() => pole.solved.cables.length === 2); await idle();
  check(true, 'and redo brings it again');

  // ---- without the streets it is still possible to draw
  await page.click('#draw-way [data-straight=""]'); await page.evaluate(() => polView.map.setView([-19.70, -44.98], 18, {animate: false})); streetsUp = false;
  const c = await page.evaluate(() => { const r = polView.el.getBoundingClientRect(); return [r.left + 800, r.top + 300]; });
  await page.mouse.click(...c); await page.mouse.click(c[0] + 120, c[1]); await legs();
  check(await page.evaluate(() => drawing.legs.length === 1 && drawing.legs[0].straight), 'when the streets cannot be fetched the stretch is straight');
  await page.waitForFunction(() => drawing.covered.length > 1);
  check(areas.length === 2, 'the poles of the new place are asked for, and only once (' + areas.length + ')');
  await page.keyboard.press('Escape');
  check(await page.evaluate(() => drawing.points.length === 0 && pole.tool === 'draw'), 'Esc drops what was being drawn');
  await page.keyboard.press('Escape');
  check(!(await page.isVisible('#poles-draw-bar')), 'and once more leaves the tool');

  // ---- there and back: the cable goes where it was seen, not by a shorter way round
  streetsUp = true; await page.evaluate(([lon, lat]) => { polView.map.setView([lat, lon], 18, {animate: false}); }, at(250, 150)); await page.keyboard.press('d');
  await click(147, 106); await click(200, 160); await click(312, 106); await legs();
  const seen = (await page.evaluate(() => drawCoords())).map(xy); await page.keyboard.press('Enter'); await page.waitForFunction(() => pole.solved.cables.length === 3); await idle();
  const kept = await line(2);
  check(kept.length === seen.length && kept.every((p, i) => Math.hypot(p[0] - seen[i][0], p[1] - seen[i][1]) < .5), 'the finished cable is the one that was seen while drawing');
  hung = await used(2);
  check((await page.textContent('#poles-list .cable.open .meta')).includes(`${new Set(hung).size} postes`), 'a pole passed twice counts once');
  check(hung.includes('R1-4') && hung.includes('R1-9'), 'and hangs from the poles that were clicked');
  await page.keyboard.press('Control+z'); await page.waitForFunction(() => pole.solved.cables.length === 2); await idle(); await page.keyboard.press('Escape');

  // ---- saved and opened again
  streetsUp = true;
  const file = await page.evaluate(() => JSON.stringify(poleFile())), before = [await used(0), await used(1)];
  await page.click('#poles-new'); check(await page.isVisible('#poles-place'), 'another project starts from the place again');
  await page.setInputFiles('input[data-for=poles-cables]', {name: 'x.projetista', mimeType: 'application/json', buffer: Buffer.from(file)}); await page.waitForFunction(() => pole.solved && pole.solved.cables.length === 2); await idle();
  check(JSON.stringify([await used(0), await used(1)]) === JSON.stringify(before), 'a saved project brings its drawn cables back');
  const sent = page.waitForRequest('**/api/poles/export'); await page.click('#poles-export');
  check((await sent).postDataJSON().cables.length === 2, 'and they go in the exported file');
  await page.click('#poles-new'); await page.fill('#poles-place', 'rua das flores'); await page.press('#poles-place', 'Enter'); await page.waitForFunction(() => pole.tool === 'draw'); await idle();
  check(await page.evaluate(() => pole.places.size > 0 && pole.solved.cables.length === 0), 'Enter goes to the typed place, with nothing of the last project');
  await page.setViewportSize({width: 1000, height: 680}); if (await page.evaluate(() => pole.tool !== 'draw')) await page.keyboard.press('d');
  if (shots) await page.screenshot({path: shots + '/draw-small.png'});
  check(errors.length === 0, 'no console errors ' + errors.slice(0, 3).join(' | '));
  await b.close(); streets.close(); process.exit(failed ? 1 : 0);
})().catch(e => { console.log('FAIL - ' + e.message.slice(0, 600)); process.exit(1); });
