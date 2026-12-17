// SPDX-License-Identifier: GPL-3.0-or-later
// The poles flow: choosing the cities and keeping cables as drawn.
//   node tests/e2e/poles.js http://127.0.0.1:7878 [screenshots-dir]
// The ANEEL load, the IBGE limits and the street alignment are simulated, so it runs offline;
// the clipping itself is tested in src/cities.rs.
const { chromium } = require('playwright');
const [url, shots] = process.argv.slice(2);
const square = (x0, y0, x1, y1) => [[[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]];
const inside = (rs, [x, y]) => {
  let hit = false;
  for (const r of rs) for (let i = 0, j = r.length - 1; i < r.length; j = i++) {
    const [ax, ay] = r[i], [bx, by] = r[j];
    if ((ay > y) !== (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax) hit = !hit;
  }
  return hit;
};
// Two towns side by side (south of -19.95 is the second), a backbone crossing both and a
// short cable in the first.
const NS = 3145208, DIV = 3122306, ns = square(-45.1, -19.95, -44.8, -19.7), div = square(-45.1, -20.3, -44.8, -19.95);
const backbone = [];
for (let i = 0; i <= 60; i++) backbone.push([-44.985 + i * 0.0018, -19.875 - i * 0.0045]);
const local = [[-44.99, -19.87], [-44.98, -19.865], [-44.97, -19.862]];
const poles = [];
[...backbone, ...local].forEach(([x, y], i) => {
  const p = [x + 0.00004, y + 0.00003];
  poles.push({id: 'P' + i, lon: p[0], lat: p[1], mun: inside(ns, p) ? NS : DIV});
});
const count = code => poles.filter(p => p.mun === code).length;
const load = {lines: [backbone, local], names: ['BACKBONE', 'NS-01'], poles,
  cities: [{code: NS, name: 'Nova Serrana', uf: 'MG', poles: count(NS), outline: ns},
           {code: DIV, name: 'Divinópolis', uf: 'MG', poles: count(DIV), outline: div}]};
// What the server answers for Nova Serrana alone: the backbone up to the limit, the short cable whole.
const cut = backbone.filter(p => p[1] > -19.95);
cut.push([cut[cut.length - 1][0] + 0.0001, -19.95]);
let failed = 0;
const check = (ok, what) => { console.log((ok ? 'ok - ' : 'FAIL - ') + what); if (!ok) failed++; };

(async () => {
  const b = await chromium.launch();
  const page = await b.newPage({viewport: {width: 1360, height: 820}});
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  page.on('console', m => m.type() === 'error' && errors.push(m.text()));
  await page.route('**/api/poles/load', r => r.fulfill({json: load}));
  await page.route('**/api/poles/clip', r => r.fulfill({json: {pieces: [{source: 0, coords: cut}, {source: 1, coords: local}]}}));
  let snaps = 0;
  await page.route('**/api/poles/snap', async r => {
    snaps++;
    const body = JSON.parse(r.request().postData());
    // "Aligned": moved 5 m north, so it differs from the drawing.
    r.fulfill({json: {lines: body.lines.map(l => l.map(([x, y]) => [x, y + 0.00005])), streets: 7}});
  });
  await page.goto(url);
  await page.evaluate(() => localStorage.setItem('projetista.settings', JSON.stringify({lang: 'pt'})));
  await page.reload();
  await page.click('button[data-t=poles]');
  await page.evaluate(() => { files['poles-cables'] = {name: 'cabos.kmz', b64: ''}; });
  await page.click('#poles-load');
  await page.waitForSelector('#poles-cities:not([hidden])');
  const labels = await page.$$eval('#poles-cities-list label', ls => ls.map(l => l.textContent.trim()));
  check(labels.length === 2 && /Nova Serrana - MG/.test(labels[0]) && /Divinópolis - MG/.test(labels[1]), 'cities listed: ' + labels.join(' | '));
  check(await page.$$eval('#poles-map path', ps => ps.length) >= 4, 'city limits and cables drawn on the map');
  if (shots) await page.screenshot({path: shots + '/poles-cities.png'});

  // Keep only Nova Serrana.
  await page.uncheck(`#poles-cities-list input[data-city="${DIV}"]`);
  await page.waitForFunction(() => pole.chosen.size === 1);
  const st = await page.evaluate(() => ({lines: pole.lines, names: pole.names, poles: pole.poles.map(p => p.mun)}));
  check(st.poles.length === count(NS) && st.poles.every(m => m === NS), `only Nova Serrana poles kept (${st.poles.length} of ${poles.length})`);
  const bb = st.lines[st.names.indexOf('BACKBONE')];
  check(bb && bb.length < backbone.length, 'backbone cut: ' + (bb ? bb.length : 0) + ' of ' + backbone.length + ' vertices');
  check(bb.every(p => !inside(div, [p[0], p[1] + 1e-9])), 'the kept backbone stays out of Divinópolis');
  check(st.names.includes('NS-01'), 'the cable inside Nova Serrana is kept whole');
  if (shots) await page.screenshot({path: shots + '/poles-cities-one.png'});
  await page.click(`#poles-cities-list input[data-city="${NS}"]`);
  await page.waitForTimeout(300);
  check(await page.evaluate(() => pole.chosen.size) === 1, 'the last city cannot be unchecked');
  check(/pelo menos uma cidade/.test(await page.textContent('#toast')), 'and says why');

  // Align, then keep one cable as drawn.
  await page.click('#poles-align');
  await page.waitForFunction(() => pole.stage === 3);
  await page.evaluate(() => poleClick({properties: {kind: 'adjusted', index: 0}}));
  let info = await page.textContent('#poles-info');
  check(/1 como desenhado/.test(info), 'a cable kept as drawn: ' + info);
  const fin = await page.evaluate(() => ({fin: poleFinalLines(), lines: pole.lines, kept: pole.kept, snapped: pole.snapped}));
  check(JSON.stringify(fin.fin[0]) === JSON.stringify(fin.lines[fin.kept[0]]) && JSON.stringify(fin.fin[1]) === JSON.stringify(fin.snapped[1]),
    'the final lines use the drawing for that cable and the aligned line for the others');
  // A real click on the map: the blue (as drawn) line switches back.
  const blue = await page.evaluate(() => {
    const g = polView.layers.get(t('poles.as_drawn')); const out = [];
    if (g) g.eachLayer(l => out.push(l.options.color));
    return out;
  });
  check(blue.length === 1 && blue[0] === '#2563eb', 'the cable kept as drawn is blue on the map: ' + JSON.stringify(blue));
  const centred = snaps;
  await page.click('#poles-center');
  for (let i = 0; i < 50 && snaps === centred; i++) await page.waitForTimeout(100);
  await page.waitForTimeout(400);
  info = await page.textContent('#poles-info');
  check(/1 como desenhado/.test(info), 'centring again keeps it as drawn');
  await page.click('#poles-revert-all');
  info = await page.textContent('#poles-info');
  check(/2 como desenhado/.test(info) && (await page.textContent('#poles-revert-all')).includes('Alinhar todos'), 'all as drawn, and the button offers to align all');
  await page.click('#poles-revert-all');
  check(/0 como desenhado/.test(await page.textContent('#poles-info')), 'align all again');
  await page.evaluate(() => poleClick({properties: {kind: 'original', index: 1}}));
  check(/1 como desenhado/.test(await page.textContent('#poles-info')), 'a click on the grey original also keeps it as drawn');
  if (shots) await page.screenshot({path: shots + '/poles-asdrawn.png'});

  // Link uses the chosen lines (real linking).
  await page.click('#poles-ok');
  await page.click('#poles-link');
  await page.waitForFunction(() => pole.verdicts.length > 0);
  check(await page.evaluate(() => pole.verdicts.length === pole.poles.length), 'poles linked (only the kept city)');
  // Back goes to stage 3 when aligned.
  await page.click('#poles-s4-back');
  check(await page.evaluate(() => pole.stage) === 3, 'back from linking returns to the alignment');

  // Skipping the alignment altogether.
  await page.click('#poles-s3-back');
  const before = snaps;
  await page.click('#poles-asis');
  check(await page.evaluate(() => pole.stage) === 4 && snaps === before, 'keep as drawn goes to linking without aligning');
  const same = await page.evaluate(() => JSON.stringify(poleFinalLines()) === JSON.stringify(pole.kept.map(i => pole.lines[i])));
  check(same, 'every cable is linked as drawn');
  await page.click('#poles-s4-back');
  check(await page.evaluate(() => pole.stage) === 2, 'back from linking returns to the cables when nothing was aligned');

  // All cities again.
  await page.click('#poles-cities-all');
  await page.waitForFunction(() => pole.chosen.size === 2);
  check(await page.evaluate(() => pole.poles.length) === poles.length && await page.evaluate(() => pole.lines.length) === 2, 'All brings back every pole and the whole cables');
  check(!errors.length, 'no console errors' + (errors.length ? ': ' + errors.join(' | ') : ''));
  await b.close();
  process.exit(failed ? 1 : 0);
})();
