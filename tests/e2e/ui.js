// SPDX-License-Identifier: GPL-3.0-or-later
// End-to-end check of the user interface.
//
//   cargo run -- ui --no-browser &
//   node tests/e2e/ui.js [http://127.0.0.1:7878] [screenshot-dir]
//
// Needs Playwright (`npm i -g playwright` or any global install with Chromium).
'use strict';
const path = require('path');
const fs = require('fs');
const {chromium} = require('playwright');

const URL = process.argv[2] || 'http://127.0.0.1:7878';
const SHOTS = process.argv[3];
const EX = path.join(__dirname, '..', '..', 'examples');
const scale = SHOTS ? 2 : 1;

function check(cond, msg) {
  if (!cond) throw new Error('FAILED: ' + msg);
  console.log('ok -', msg);
}

(async () => {
  const browser = await chromium.launch();
  const ctx = await browser.newContext({viewport: {width: 1440, height: 900}, deviceScaleFactor: scale, acceptDownloads: true, locale: 'en-US', timezoneId: 'America/Sao_Paulo'});
  const page = await ctx.newPage();
  const errors = [];
  const tileHosts = new Set();
  page.on('request', r => { const h = new globalThis.URL(r.url()).host; if (/arcgisonline/.test(h)) tileHosts.add(r.url().split('/services/')[1].split('/MapServer')[0]); });
  page.on('pageerror', e => errors.push(e.message));
  page.on('console', m => { if (m.type() === 'error' && !/tile|Failed to load resource/i.test(m.text())) errors.push(m.text()); });
  const shot = async name => { if (SHOTS) { fs.mkdirSync(SHOTS, {recursive: true}); await page.evaluate(() => document.querySelector('#toast').classList.remove('show')); await page.waitForTimeout(300); await page.screenshot({path: path.join(SHOTS, name + '.png')}); } };
  const upload = async (zone, file) => {
    const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.click('#' + zone)]);
    await chooser.setFiles(path.resolve(EX, file));
  };
  const navText = t => page.textContent(`nav [data-t=${t}] span`).then(x => x.trim());
  const html = () => page.evaluate(() => ({theme: document.documentElement.dataset.theme, cls: document.documentElement.className}));
  const drawerOpen = () => page.evaluate(() => document.documentElement.classList.contains('settings-open'));
  // Change one setting through the gear, then close the drawer.
  const setting = async fn => { await page.click('#settings-btn'); await page.waitForTimeout(250); await fn(); await page.keyboard.press('Escape'); await page.waitForTimeout(250); };
  const setLang = l => setting(() => page.selectOption('#set-lang', l));

  await page.goto(URL, {waitUntil: 'domcontentloaded'});
  await page.evaluate(() => localStorage.clear());
  await page.reload({waitUntil: 'domcontentloaded'});
  check(await navText('cad') === 'CAD' && /CAD → KMZ/.test(await page.textContent('section#cad .panel-head')), 'English UI loads');
  check((await html()).theme === 'light', 'theme follows the system (light) by default');
  check(await page.$$eval('[data-icon]:not(:has(svg))', e => e.length) === 0, 'every icon painted');
  await page.waitForTimeout(1200);
  check(tileHosts.has('World_Imagery') && tileHosts.has('Reference/World_Transportation'), 'satellite with road labels is the default base map');
  await page.click('#cad-map .basemaps [data-b=map]');
  await page.waitForTimeout(800);
  check(tileHosts.has('World_Street_Map'), 'street map basemap loads');
  await page.reload({waitUntil: 'domcontentloaded'});
  check(await page.getAttribute('#cad-map .basemaps button.on', 'data-b') === 'map', 'basemap choice remembered');
  await page.click('#cad-map .basemaps [data-b=satellite]');
  const box = await page.locator('#cad-map').boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  const readout = await page.textContent('#cad-map .coords');
  check(/E [\d ]+\.\d\s+N [\d ]+\.\d/.test(readout) && /^\d+[SN]$/.test(await page.textContent('#cad-map .coords .z')), 'cursor coordinates shown: ' + readout);

  // ---- settings drawer
  check(await page.$('.lang') === null, 'no language toggle in the top bar');
  await page.click('#settings-btn');
  await page.waitForTimeout(300);
  check(await drawerOpen() && await page.isVisible('#set-lang'), 'gear opens the settings drawer');
  check(/^\d+\.\d+\.\d+$/.test(await page.textContent('#set-version')), 'version shown in settings');
  check(await page.inputValue('#set-basemap') === 'satellite', 'base map setting follows the on-map switch');
  await page.keyboard.press('Escape');
  await page.waitForTimeout(300);
  check(!await drawerOpen(), 'Esc closes the settings drawer');
  await setting(() => page.click('#set-coordfmt [data-v=dms]'));
  await page.mouse.move(box.x + box.width / 2 + 5, box.y + box.height / 2);
  const dmsText = await page.textContent('#cad-map .coords');
  check(/\d+°\d\d′[\d.]+″[NS]/.test(dmsText), 'coordinates in degrees-minutes-seconds: ' + dmsText);
  await setting(() => page.click('#set-coordfmt [data-v=dd]'));
  await setting(() => page.click('#set-coords'));
  check(!await page.isVisible('#cad-map .coords'), 'cursor coordinates can be hidden');
  await setting(() => page.click('#set-coords'));
  await setting(() => page.selectOption('#set-datum', 'sad69'));
  check(await page.inputValue('#cad-datum') === 'sad69', 'default datum preselected for new drawings');
  await setting(() => page.selectOption('#set-datum', ''));
  await setting(() => page.click('#set-density [data-v=compact]'));
  check((await html()).cls.includes('compact'), 'compact density applied');
  await setting(() => page.click('#set-density [data-v=comfortable]'));

  // ---- CAD: local-coordinate drawing is placed with zero input
  await upload('cad-drop', 'network_local.dxf');
  await page.waitForSelector('#cad-status .status.ok', {timeout: 20000});
  check(/Located automatically/.test(await page.textContent('#cad-status')), 'local drawing located automatically');
  check(await page.isVisible('#cad-actions'), 'adjust actions visible');
  const cb = await page.textContent('#cad-cb');
  check(/UTM zone\s*23S/.test(cb) && /SIRGAS 2000/.test(cb), 'title-block summary shows datum and zone: ' + cb.replace(/\s+/g, ' '));
  await page.waitForTimeout(800);
  await shot('cad-located');
  await page.click('#settings-btn');
  await page.waitForTimeout(400);
  await shot('settings');
  await page.keyboard.press('Escape');

  // ---- the floating panel can be hidden to see the whole map
  await page.click('section#cad .panel-toggle');
  await page.waitForTimeout(400);
  check(await page.evaluate(() => document.querySelector('section#cad').classList.contains('collapsed')), 'panel hides');
  await page.click('section#cad .panel-toggle');
  await page.waitForTimeout(400);
  await setting(() => page.click('#set-glass'));
  check((await html()).cls.includes('no-glass'), 'transparency can be turned off');
  await setting(() => page.click('#set-glass'));

  // ---- layers panel: only one, none, all
  const shown = () => page.$$eval('#cad-map .lb-body input', e => e.filter(x => x.checked).length);
  const total = await shown();
  await page.hover('#cad-map .lb-body label');
  await page.click('#cad-map .lb-body label .only');
  check(await shown() === 1 && await page.evaluate(() => [...cadView.layers.values()].filter(l => cadView.map.hasLayer(l)).length) === 1, 'one layer shown alone');
  await page.click('#cad-map .lb-none');
  check(await shown() === 0, 'all layers hidden');
  await page.click('#cad-map .lb-all');
  check(await shown() === total && total > 1, 'all layers shown again');

  // ---- search, measure, copy coordinates
  await page.keyboard.press('Control+f');
  const name = await page.evaluate(() => cadView.data.features.find(f => /\d/.test(f.properties._name)).properties._name);
  await page.keyboard.type(name);
  await page.waitForSelector('#cad-map .map-search [data-i]');
  await page.keyboard.press('Enter');
  check((await page.textContent('#cad-map .leaflet-popup .attr-h b')) === name, 'object found by name: ' + name);
  await page.fill('#cad-map .map-search input', '-23.55, -46.63');
  await page.waitForFunction(() => /-23\.55/.test(document.querySelector('#cad-map .map-search .ac-list').textContent));
  await page.keyboard.press('Enter');
  check(await page.evaluate(() => cadView.map.getCenter().distanceTo([-23.55, -46.63])) < 5, 'search goes to a coordinate');
  await page.keyboard.press('Escape');
  await page.keyboard.press('m');
  const mid = [box.x + box.width * .6, box.y + box.height * .5];
  await page.mouse.click(...mid);
  await page.mouse.click(mid[0] + 100, mid[1]);
  await page.mouse.dblclick(mid[0] + 100, mid[1] + 100);
  const measured = await page.textContent('#cad-map .map-hint');
  const expected = await page.evaluate(() => { const m = cadView.map, c = m.getSize().divideBy(2); return 200 * m.distance(m.containerPointToLatLng(c), m.containerPointToLatLng(c.add([100, 0]))) / 100; });
  const got = parseFloat(measured.replace(/^\D+/, ''));
  check(Math.abs(got / expected - 1) < .01 && /Area/.test(measured), `measured ${measured} (expected about ${expected.toFixed(1)} m)`);
  await page.keyboard.press('Escape');
  check(!await page.evaluate(() => !!cadView.measuring), 'Esc leaves the measuring tool');
  await page.mouse.click(mid[0], mid[1], {button: 'right'});
  check(/UTM[\s\S]*23S/.test(await page.textContent('#cad-map .spot')), 'right click offers the coordinates');
  await page.click('#cad-map .spot button');
  await page.waitForFunction(() => /Copied: -23\./.test(document.querySelector('#toast').textContent), null, {timeout: 5000});
  check(true, 'coordinates copied');

  // ---- zoomed in where the satellite has no photo: the farther one, enlarged
  const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');
  await page.route(/World_Imagery/, r => +r.request().url().split('/tile/')[1].split('/')[0] > 17 ? r.fulfill({status: 404}) : r.fulfill({contentType: 'image/png', body: png}));
  await page.evaluate(() => cadView.map.setView([-12.5, -55.7], 19, {animate: false}));
  await page.waitForFunction(() => { const i = [...document.querySelectorAll('#cad-map .leaflet-tile-pane .leaflet-layer:first-child .tile img')]; return i.length > 5 && i.every(x => x.style.width === '400%'); });
  check(await page.$$eval('#cad-map .leaflet-layer:first-child .tile:empty', e => e.length) === 0, 'missing tiles replaced by the farther zoom');
  await page.unroute(/World_Imagery/);
  // ---- a big zoom in while the new names never arrive: the old ones are not left as giant letters
  await page.evaluate(() => cadView.map.setView([-16.7127, -49.27], 13, {animate: false}));
  await page.route(/World_Transportation/, r => r.fulfill({contentType: 'image/png', body: png}));
  await page.evaluate(() => { cadView.map.setView([-16.7127, -49.27], 14, {animate: false}); });
  await page.waitForFunction(() => Object.values(cadView.base[1]._tiles).some(x => x.active && x.coords.z === 14));
  await page.unroute(/World_Transportation/);
  await page.route(/World_Transportation/, () => {});
  // The zoom starts on the next frame, which a busy machine may take long to draw.
  await page.evaluate(() => new Promise(ok => { cadView.map.once('zoomanim zoomend', () => requestAnimationFrame(() => ok())); cadView.map.setZoom(17); }));
  const giant = () => page.evaluate(() => Object.values(cadView.base[1]._levels).filter(l => l.zoom < 16 && l.el.children.length && l.el.style.display !== 'none').length);
  check(await giant() === 0, 'old names hidden as soon as a big zoom starts');
  await page.waitForTimeout(700);
  check(await page.evaluate(() => cadView.map.getZoom()) === 17 && await giant() === 0, 'old names stay away while the new ones load');
  await page.unroute(/World_Transportation/);
  // ---- back to a zoom whose sharper photos were cancelled: they load after all
  await page.evaluate(async () => { const w = ms => new Promise(r => setTimeout(r, ms)); for (const z of [18, 17, 18]) { cadView.map.setZoom(z); await w(320); } });
  await page.waitForFunction(() => { const i = Object.values(cadView.base[0]._tiles).filter(x => x.current).map(x => x.el.firstChild); return i.length > 5 && i.every(x => x && x.style.width === '100%'); }, null, {timeout: 20000});
  check(true, 'sharper photos load after going back to a zoom');
  await page.evaluate(() => cadView.fit());
  await page.waitForTimeout(300);

  // ---- adjust: nudge east 10 m twice, rotate 5°, then apply
  await page.click('#cad-adjust-btn');
  check(await page.isVisible('#cad-adjust'), 'adjust panel opens');
  await page.selectOption('#adj-step', '10');
  await page.click('[data-nudge="1,0"]');
  await page.click('[data-nudge="1,0"]');
  await page.fill('#adj-rot-n', '5');
  await page.dispatchEvent('#adj-rot-n', 'input');
  check(/20\.00 m east/.test(await page.textContent('#adj-shift')), 'nudges accumulate (20 m east)');
  await page.waitForTimeout(300);
  await page.click('[data-nudge="0,1"]');
  await page.waitForTimeout(300);
  await page.keyboard.press('Control+z');
  check(/20\.00 m east, 0\.00 m north/.test(await page.textContent('#adj-shift')), 'Ctrl+Z undoes the last move');
  // dragging moves the picture first and redraws when it stops: both must agree
  const first = () => page.evaluate(() => { const c = cadView.data.features[0].geometry.coordinates.flat(3); return [c[0], c[1]]; });
  const before = await first();
  await page.mouse.move(...mid); await page.mouse.down(); await page.mouse.move(mid[0] + 40, mid[1], {steps: 4});
  // Either still the moved picture, or already redrawn 40 px to the right.
  await page.waitForFunction(lon => {
    const m = cadView.map, px = new DOMMatrix(getComputedStyle(cadView.pane).transform).e;
    const now = cadView.data.features[0].geometry.coordinates.flat(3)[0];
    return Math.abs(px + m.project([0, now]).x - m.project([0, lon]).x - 40) < 1.5;
  }, before[0], {timeout: 3000});
  check(true, 'dragging moves the drawing with the pointer');
  await page.mouse.up(); await page.waitForTimeout(400);
  check((await first())[0] > before[0] && await page.evaluate(() => cadView.pane.style.transform) === '', 'and it is drawn there when the hand stops');
  await page.keyboard.press('Control+z');
  await page.waitForTimeout(500);
  await shot('cad-adjust');
  const [dl] = await Promise.all([page.waitForEvent('download'), page.click('#adj-apply')]);
  check(dl.suggestedFilename().endsWith('.kmz'), 'adjusted KMZ downloaded: ' + dl.suggestedFilename());
  const recent = await page.evaluate(() => JSON.parse(localStorage.getItem('projetista.recent') || '[]'));
  check(recent.length > 0, 'location remembered for next time');

  // ---- CAD: UTM drawing without zone is placed using the recent project
  await page.evaluate(() => { document.querySelector('#cad-status').innerHTML = ''; });
  await upload('cad-drop', 'network_utm.dxf');
  await page.waitForFunction(() => /Located|Best guess|Everything/.test(document.querySelector('#cad-status').textContent), null, {timeout: 20000});
  const st = await page.textContent('#cad-status');
  check(/zone 23S/i.test(st) && /Located|Best guess/.test(st), 'UTM drawing without zone placed from priors: ' + st.replace(/\s+/g, ' ').slice(0, 300));

  // ---- privacy: recent locations off, then cleared
  const saved = () => page.evaluate(() => JSON.parse(localStorage.getItem('projetista.recent') || '[]').length);
  await setting(async () => { await page.click('#set-recent'); await page.click('#set-clear'); });
  check(await saved() === 0, 'saved locations cleared');
  await page.evaluate(() => { document.querySelector('#cad-status').innerHTML = ''; });
  await upload('cad-drop', 'network_local.dxf');
  await page.waitForSelector('#cad-status .status.ok', {timeout: 20000});
  check(await saved() === 0, 'nothing remembered while recent locations are off');
  await setting(() => page.click('#set-recent'));

  // ---- DWG, with no converter installed
  await upload('cad-drop', '../tests/dwg/r2010.dwg');
  await page.waitForFunction(() => /Symbol_Work/.test(document.querySelector('#cad-map .legend-box').textContent), null, {timeout: 20000});
  check(await page.$$eval('#cad-layers .chip', e => e.length) === 5, 'DWG opened natively');

  // ---- KMZ editor
  await page.click('nav [data-t=edit]');
  await upload('edit-drop', 'network.kmz');
  await page.waitForSelector('#edit-groups .group');
  check(await page.$$eval('#edit-groups .group .mini select', els => els.length && els.every(e => e.offsetWidth > 90)), 'the options of each folder have room');
  const groups = await page.$$eval('#edit-groups .group-top input[type=text]', els => els.map(e => e.value));
  check(groups.includes('POLES') && groups.includes('LV_NETWORK'), 'editor lists folders: ' + groups.join(', '));
  const idx = groups.indexOf('POLES');
  await page.fill(`#edit-groups input[data-i="${idx}"][data-k=rename]`, 'Poles');
  await page.$eval(`#edit-groups input[data-i="${idx}"][data-k=color]`, el => { el.value = '#ff0000'; el.dispatchEvent(new Event('input')); });
  const gi = groups.indexOf('GRID');
  await page.uncheck(`#edit-groups input[data-i="${gi}"][data-k=visible]`);
  await page.check('#lg-on');
  await page.fill('#lg-title', 'Network extension');
  await page.dispatchEvent('#lg-title', 'input');
  await page.evaluate(() => { document.querySelector('#simp').closest('details').open = true; });
  await page.fill('#simp', '1');
  await page.dispatchEvent('#simp', 'input');
  check(await page.isVisible('#legend-canvas'), 'legend preview drawn');
  const [dl2] = await Promise.all([page.waitForEvent('download'), page.click('#edit-go')]);
  check(dl2.suggestedFilename().endsWith('.kmz'), 'edited KMZ downloaded');
  const stats = await page.textContent('#edit-stats');
  check(/15 → 13/.test(stats), 'hidden folder removed (stats: ' + stats.replace(/\s+/g, ' ').trim() + ')');
  const kmzPath = path.join(require('os').tmpdir(), 'projetista-e2e.kmz');
  await dl2.saveAs(kmzPath);
  const zip = fs.readFileSync(kmzPath);
  check(zip.includes(Buffer.from('files/legend.png')), 'legend image packed in the KMZ');
  check(zip.length > 0, 'KMZ written');
  await page.waitForTimeout(600);
  await shot('editor');

  // ---- Rules mapper with the English rules file
  await page.click('nav [data-t=map]');
  await upload('map-drop', 'network.kmz');
  await page.waitForSelector('#rules .rule');
  const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.click('#map-open')]);
  await chooser.setFiles(path.join(EX, 'rules.json'));
  await page.waitForFunction(() => document.querySelectorAll('#rules .rule').length === 3);
  const [dl3] = await Promise.all([page.waitForEvent('download'), page.click('#map-go')]);
  check(dl3.suggestedFilename().endsWith('.kmz'), 'mapped KMZ downloaded');
  const table = await page.textContent('#map-table');
  check(/Critical poles\s*3/.test(table), 'rules counted: ' + table.replace(/\s+/g, ' '));
  await page.waitForTimeout(600);
  await shot('mapper');

  // ---- Presentations
  await page.click('nav [data-t=ppt]');
  await upload('ppt-template', 'template.pptx');
  await upload('ppt-data', 'poles.csv');
  await page.waitForSelector('#ppt-ph .chip');
  check(await page.$$eval('#ppt-ph .chip.bad', e => e.length) === 0, 'all template fields have a column');
  await page.check('[name=ppt-mode][value=rep]');
  const [dl4] = await Promise.all([page.waitForEvent('download'), page.click('#ppt-go')]);
  check(dl4.suggestedFilename().endsWith('.pptx'), 'presentation built');
  await shot('presentations');

  // ---- Tools
  await page.click('nav [data-t=tools]');
  await page.fill('#co-text', '333400 7394600 23S');
  await page.selectOption('#co-datum', 'sad69');
  await page.click('#co-go');
  await page.waitForSelector('#co-res table');
  check(/29183/.test(await page.textContent('#co-res')), 'SAD69 coordinate converted');
  await page.fill('#co-text', '333400 7394600');
  await page.click('#co-go');
  await page.waitForFunction(() => /23S/.test(document.querySelector('#co-res').textContent));
  check(true, 'UTM coordinate without a zone converted (zone worked out)');
  await upload('pt-drop', 'poles.csv');
  await page.waitForSelector('#pt-op', {state: 'visible'});
  check(await page.inputValue('#pt-type') === 'utm', 'UTM columns detected in spreadsheet');
  check(await page.inputValue('#pt-zone') === '', 'UTM zone left to the program');
  const [dl5] = await Promise.all([page.waitForEvent('download'), page.click('#pt-go')]);
  check(dl5.suggestedFilename().endsWith('.kmz'), 'points KMZ downloaded');
  check(/23S/.test(await page.textContent('#pt-log')), 'UTM zone worked out on its own: ' + (await page.textContent('#pt-log')).replace(/\s+/g, ' '));
  await page.waitForTimeout(600);
  await shot('tools');

  // ---- Portuguese
  await setLang('pt');
  check(await navText('tools') === 'Ferramentas', 'PT-BR setting translates the menu');
  await page.click('nav [data-t=cad]');
  await page.waitForTimeout(800);
  check(/Camadas/.test(await page.textContent('#cad-map .legend-box')), 'map layers panel translated');
  check(/Como foi localizado/.test(await page.textContent('#cad-status')), 'location steps translated');
  check(/Fuso UTM/.test(await page.textContent('#cad-cb')), 'title-block summary translated');
  await page.click('#settings-btn');
  check(/Configurações/.test(await page.textContent('#settings')), 'settings drawer translated');
  await page.keyboard.press('Escape');
  await shot('cad-pt');

  // ---- dark theme survives a reload
  await setLang('en');
  await setting(() => page.click('#set-theme [data-v=dark]'));
  check((await html()).theme === 'dark', 'dark theme applied');
  await page.reload({waitUntil: 'domcontentloaded'});
  check((await html()).theme === 'dark' && await navText('tools') === 'Tools', 'theme and language remembered after reload');
  await upload('cad-drop', 'network_local.dxf');
  await page.waitForSelector('#cad-status .status.ok', {timeout: 20000});
  await page.waitForTimeout(1200);
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await shot('dark');
  await page.setViewportSize({width: 1000, height: 700});
  await page.waitForTimeout(500);
  await shot('narrow');
  await page.setViewportSize({width: 1440, height: 900});

  const emoji = (await page.evaluate(() => document.body.innerText)).match(/(?![©®™])\p{Extended_Pictographic}/gu);
  check(!emoji, 'no emoji in the interface' + (emoji ? ': ' + emoji.join(' ') : ''));
  check(errors.length === 0, 'no console errors' + (errors.length ? ': ' + errors.join(' | ') : ''));
  await browser.close();
})().catch(e => { console.error(e); process.exit(1); });
