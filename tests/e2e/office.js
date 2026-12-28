// SPDX-License-Identifier: GPL-3.0-or-later
// End-to-end check of the company profile, the DXF and PDF exports, the converter of many files,
// and accessibility: the keyboard alone, names for screen readers and contrast (axe-core).
//
//   projetista ui --no-browser &
//   node tests/e2e/office.js [http://127.0.0.1:7878] [screenshot-dir]
//
// Needs Playwright and axe-core (`npm install --no-save playwright axe-core`).
'use strict';
const fs = require('fs');
const os = require('os');
const path = require('path');
const {chromium} = require('playwright');

const [url = 'http://127.0.0.1:7878', shots] = process.argv.slice(2);
const EX = path.join(__dirname, '..', '..', 'examples');
const AXE = fs.readFileSync(require.resolve('axe-core/axe.min.js'), 'utf8');
// One blue pixel, as a logo.
const LOGO = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNgYPj/HwADAgH/p8k6WQAAAABJRU5ErkJggg==', 'base64');

function check(cond, msg) {
  if (!cond) throw new Error('FAILED: ' + msg);
  console.log('ok -', msg);
}

(async () => {
  const browser = await chromium.launch();
  const ctx = await browser.newContext({viewport: {width: 1440, height: 900}, acceptDownloads: true, locale: 'pt-BR', timezoneId: 'America/Sao_Paulo'});
  const page = await ctx.newPage(), errors = [];
  let barriers = 0;
  page.on('pageerror', e => errors.push(e.message));
  page.on('console', m => { if (m.type() === 'error' && !/tile|Failed to load resource/i.test(m.text())) errors.push(m.text()); });
  // Playwright catches file dialogs only while someone listens, and turning that on takes a moment.
  page.on('filechooser', () => {});
  const shot = async name => { if (shots) { fs.mkdirSync(shots, {recursive: true}); await page.waitForTimeout(350); await page.screenshot({path: path.join(shots, `office-${name}.png`)}); } };
  const pick = async (action, files) => { const [chooser] = await Promise.all([page.waitForEvent('filechooser'), action()]); await chooser.setFiles(files); };
  const saved = async action => { const [d] = await Promise.all([page.waitForEvent('download'), action()]); return {name: d.suggestedFilename(), data: fs.readFileSync(await d.path())}; };
  const audit = async (what, scope) => {
    await page.waitForTimeout(400);
    if (!await page.evaluate(() => 'axe' in window)) await page.evaluate(AXE);
    // The base map's own credits are drawn by Leaflet over the photo.
    const found = await page.evaluate(scope => window.axe.run(scope ? {include: [scope]} : {exclude: [['.leaflet-control-attribution']]},
      {runOnly: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa']}).then(r => r.violations.map(v => `${v.id}: ${v.nodes.slice(0, 4).map(n => n.target.join(' ') + ' ' + (n.any[0]?.message || '')).join(' | ')}`)), scope);
    console.log(found.length ? 'FAILED -' : 'ok -', `accessibility of ${what}`, ...found.map(f => '\n  ' + f));
    barriers += found.length;
  };
  // Points of a canvas near a colour; any ink when none is given.
  const ink = (sel, rgb) => page.evaluate(([sel, rgb]) => {
    const c = document.querySelector(sel); if (c.hidden || !c.width) return 0;
    const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; let n = 0;
    for (let i = 0; i < d.length; i += 4) if (rgb ? rgb.every((v, k) => Math.abs(v - d[i + k]) < 24) : d[i] + d[i + 1] + d[i + 2] < 600) n++;
    return n;
  }, [sel, rgb]);
  const until = async (what, test) => { for (let i = 0; i < 100; i++) { if (await test()) return check(true, what); await page.waitForTimeout(100); } check(false, what); };
  await page.goto(url, {waitUntil: 'domcontentloaded'});
  await page.waitForTimeout(500);

  // ---- every tool has its own place in the menu
  const menu = await page.$$eval('nav [data-t]', b => b.map(x => x.dataset.t));
  check(['dxf', 'sheet', 'batch', 'company'].every(x => menu.includes(x)), 'DXF, sheet, batch and company are sections of the menu');
  for (const [w, h] of [[1440, 900], [1000, 680]]) {
    await page.setViewportSize({width: w, height: h});
    const fits = await page.evaluate(() => { const nav = document.querySelector('nav'), r = [...nav.children].at(-1).getBoundingClientRect(); return nav.scrollHeight <= nav.clientHeight + 1 && r.bottom <= document.querySelector('.rail-bottom').getBoundingClientRect().top; });
    check(fits, `the whole menu shows at ${w}×${h}`);
  }
  await page.setViewportSize({width: 1440, height: 900});
  await page.click('#settings-btn');
  await page.waitForTimeout(350);
  check(await page.evaluate(() => document.querySelector('main').inert), 'the keyboard stays in the settings while they are open');
  await audit('the settings', '#settings');
  await page.keyboard.press('Escape'); await page.waitForTimeout(300);

  // ---- the company
  await page.click('nav [data-t=company]');
  await page.fill('#company-name', 'Redes do Vale (exemplo)');
  await page.fill('#company-responsible', 'Responsável de exemplo');
  await pick(() => page.click('#company-logo-pick'), {name: 'logo.png', mimeType: 'image/png', buffer: LOGO});
  await page.waitForSelector('#company-logo img');
  await page.fill('#company-color', '#ffe100');
  await page.click('#company-layer-new');
  await page.fill('#company-layers [data-k=pattern]', 'POLES*, POSTE*');
  await page.fill('#company-layers [data-k=name]', 'Postes existentes');
  await page.fill('#company-layers [data-k=color]', '#e11d48');
  await until('the preview shows the layer standard before it is saved', async () => await ink('#company-canvas', [225, 29, 72]) > 20);
  await audit('the company form', '#company');
  await shot('company');
  const file = await saved(() => page.click('#company-export'));
  const profile = JSON.parse(file.data);
  check(file.name === 'redes-do-vale-exemplo.json' && profile.layers[0].name === 'Postes existentes' && profile.prices, 'the company goes to one file, prices included');
  await page.click('#company-save');
  const ratio = await page.evaluate(() => contrast(getComputedStyle(document.documentElement).getPropertyValue('--fillc').match(/\d+/g).map(Number), [255, 255, 255]));
  check(ratio >= 4.5, `a yellow company still has readable buttons (${ratio.toFixed(1)}:1)`);
  check(await page.isVisible('#rail-company'), 'the logo is in the side rail');

  // ---- the editor: layer standard, DXF, PDF
  await page.click('nav [data-t=edit]');
  await pick(() => page.click('#edit-drop'), path.join(EX, 'network.kmz'));
  await page.waitForSelector('#edit-groups .group');
  await page.click('#edit-standard');
  await page.waitForFunction(() => /Padrão de camadas aplicado/.test(document.querySelector('#toast').textContent));
  check((await page.$$eval('#edit-groups [data-k=rename]', e => e.map(x => x.value))).includes('Postes existentes'), 'the layer standard renames the folders in the editor');
  await audit('the editor');
  await shot('editor');
  await page.click('[data-dxf=edit]');
  check(/network\.kmz/.test(await page.textContent('#dxf-from')), 'the editor hands its file to the DXF section');
  await until('the DXF preview shows the file and its coordinates', () => page.evaluate(() => !!dxfView.data && dxfView.data.features.length > 0 && /fuso \d+S · E/.test(document.querySelector('#dxf-facts').textContent)));
  await audit('the DXF section'); await shot('dxf');
  await page.fill('#dxf-zone', '18');
  await until('a wrong zone is pointed out before the DXF is made', () => page.evaluate(() => /fora deste fuso/.test(document.querySelector('#dxf-facts').textContent)));
  await page.fill('#dxf-zone', '');
  const dxf = await saved(() => page.click('#dxf-go'));
  check(/_UTM\d+[NS]\.dxf$/.test(dxf.name) && /POSTES_EXISTENTES/.test(dxf.data) && /EOF\s*$/.test(dxf.data), 'KMZ to DXF, with the changes made: ' + dxf.name);
  await page.click('nav [data-t=sheet]');
  check(/network\.kmz/.test(await page.textContent('#sheet-from')), 'the sheet section starts with what is open');
  await until('the sheet is painted before the PDF is made', async () => await ink('#sheet-canvas') > 500);
  await page.selectOption('#sheet-portrait', '1');
  await until('the preview follows the paper', () => page.evaluate(() => { const c = document.querySelector('#sheet-canvas'); return c.height > c.width; }));
  await page.selectOption('#sheet-portrait', '');
  await page.fill('#sheet-client', 'Cliente de exemplo');
  await page.fill('#sheet-number', '01/01');
  await audit('the sheet section');
  const pdf = await saved(() => page.click('#sheet-go'));
  check(pdf.data.subarray(0, 5).toString() === '%PDF-' && pdf.data.includes('DCTDecode'), 'PDF sheet, with the logo: ' + pdf.name);
  check(/Prancha gerada em 1:/.test(await page.textContent('#sheet-status')), 'and it says the scale');
  await shot('sheet');
  await page.selectOption('#sheet-scale', '100');
  await saved(() => page.click('#sheet-go'));
  check(/fica de fora/.test(await page.textContent('#sheet-status')), 'a scale too large for the paper is pointed out');
  // A file of its own, with no other screen: a drawing in UTM is located by itself.
  await pick(() => page.click('#sheet-file'), path.join(EX, 'network_utm.dxf'));
  await page.selectOption('#sheet-scale', '');
  await page.waitForFunction(() => document.querySelector('#sheet-title').value === 'network_utm');
  const alone = await saved(() => page.click('#sheet-go'));
  check(alone.name === 'network_utm.pdf', 'a DXF becomes a sheet straight away: ' + alone.name);

  // ---- many files
  await page.click('nav [data-t=batch]');
  const broken = path.join(os.tmpdir(), `projetista-broken-${process.pid}.dwg`);
  fs.writeFileSync(broken, 'not a drawing');
  await pick(() => page.click('#batch-drop'), [path.join(EX, 'network_local.dxf'), path.join(EX, 'network.kmz'), broken]);
  check(await page.$$eval('#batch-list li', e => e.length) === 3, 'three files in the list');
  await until('the batch shows the first file before converting', () => page.evaluate(() => !!batchView.data && /fuso/.test(document.querySelector('#batch-facts').textContent)));
  await page.click('#batch-list li:nth-child(2) .nm');
  await until('and another one on a click', () => page.evaluate(() => seen.batch === batch.files[1]));
  await page.click('#batch-go');
  await page.waitForSelector('#batch-res.show', {timeout: 30000});
  fs.unlinkSync(broken);
  check((await page.$$eval('#batch-list li', e => e.map(x => x.className))).join() === 'ok,ok,err', 'the good ones are converted, the broken one says why');
  await audit('the batch section');
  await shot('batch');
  const zip = await saved(() => page.click('#batch-res button'));
  check(zip.data.includes('network_local.kmz') && zip.data.includes('network.dxf'), 'everything in one zip');

  // ---- slides
  await page.click('nav [data-t=ppt]');
  await audit('the slides');

  // ---- the keyboard alone
  await page.click('nav [data-t=cad]');
  await page.evaluate(() => document.activeElement.blur());
  await page.focus('#cad-drop');
  await pick(() => page.keyboard.press('Enter'), path.join(EX, 'network_local.dxf'));
  await page.waitForSelector('#cad-res.show', {timeout: 30000});
  check(true, 'Enter on the drop area opens a file');
  await page.evaluate(() => document.querySelectorAll('#cad details').forEach(d => { d.open = true; }));
  const chip = page.locator('#cad-layers .chip').first();
  await chip.focus(); await page.keyboard.press('Space');
  check(await chip.getAttribute('aria-pressed') === 'false', 'Space turns a layer off, and it is announced');
  await audit('the CAD screen');
  await page.click('[data-dxf=cad]');
  const cadDxf = await saved(() => page.click('#dxf-go'));
  await page.click('nav [data-t=cad]');
  check(/^network_local_UTM/.test(cadDxf.name), 'a drawing in local coordinates becomes a DXF in UTM: ' + cadDxf.name);
  await page.click('#settings-btn'); await page.waitForTimeout(300);
  await page.focus('#set-theme .on'); await page.keyboard.press('Home'); await page.keyboard.press('ArrowRight');
  check(await page.evaluate(() => document.documentElement.dataset.theme) === 'dark', 'the arrows change a choice');
  await page.locator('#set-large').check({force: true});
  await page.keyboard.press('Escape'); await page.waitForTimeout(300);
  check(await page.evaluate(() => document.activeElement.id === 'settings-btn' && !document.querySelector('main').inert), 'closing the settings gives the keyboard back');
  await audit('the CAD screen, dark and with larger text');
  await shot('dark-large');
  for (const screen of ['edit', 'map', 'poles', 'project', 'dxf', 'sheet', 'batch', 'ppt', 'tools', 'company']) { await page.click(`nav [data-t=${screen}]`); await audit(`"${screen}", dark`); }

  // ---- the same setup on another computer; first, the program's own colour
  await page.evaluate(() => localStorage.clear());
  await page.reload({waitUntil: 'domcontentloaded'});
  for (const screen of ['cad', 'edit', 'poles', 'dxf', 'sheet', 'batch', 'ppt', 'tools', 'company']) { await page.click(`nav [data-t=${screen}]`); await audit(`"${screen}", with the program's own colour`); }
  await page.click('nav [data-t=company]');
  await pick(() => page.click('#company-import'), {name: 'company.json', mimeType: 'application/json', buffer: file.data});
  await page.waitForFunction(() => document.querySelector('#company-name').value !== '');
  check(await page.inputValue('#company-layers [data-k=name]') === 'Postes existentes', 'the company file sets up another computer');
  await pick(() => page.click('#company-import'), {name: 'x.json', mimeType: 'application/json', buffer: Buffer.from('{"a":1}')});
  await page.waitForFunction(() => /não é um arquivo de empresa/.test(document.querySelector('#toast').textContent));
  check(await page.isVisible('#toast'), 'a wrong company file is refused, with a message');
  check(!errors.length, 'no errors on the page' + (errors.length ? ': ' + errors.join('; ') : ''));
  check(!barriers, 'no accessibility barrier on any screen');
  await browser.close();
})().catch(e => { console.error(e); process.exit(1); });
