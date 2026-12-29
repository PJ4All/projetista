// SPDX-License-Identifier: GPL-3.0-or-later
// Takes the pictures of the program for the site and the README. It runs on GitHub
// (.github/workflows/images.yml) whenever something in this folder changes.
//
//   node tools/site-images/capture.js http://127.0.0.1:7878 <dir with the shots of tests/e2e/ui.js>
//
// The cables and the company are made up. The public data around them is kept here, so the pictures
// come out the same every time: `poles.json` is what the program answers for `network.kml`, with poles
// from ANEEL's BDGD (whose whole file has 180 MB), and `map-data.tar.xz` has the streets,
// © OpenStreetMap contributors, the addresses and blocks of the 2022 Census, from IBGE,
// and the count of homes on the power network, from ANEEL.
'use strict';
const fs = require('fs'), os = require('os'), path = require('path');
const {chromium} = require('playwright'), sharp = require('sharp');
const [url, shots] = process.argv.slice(2), root = path.join(__dirname, '..', '..'), tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'images-'));
const WORDS = {
  pt: {locale: 'pt-BR', file: 'Rede Centro.kml', title: 'Rede Centro – Itaúna/MG', client: 'Projeto de demonstração', edit: /Editar em Postes/},
  en: {locale: 'en-US', file: 'Town centre.kml', title: 'Town centre network – Itaúna, Brazil', client: 'Demonstration project', edit: /Edit in Poles/},
};

async function capture(browser, lang) {
  const words = WORDS[lang];
  const page = await browser.newPage({viewport: {width: 1440, height: 900}, deviceScaleFactor: 1.5, locale: words.locale, timezoneId: 'America/Sao_Paulo', acceptDownloads: true});
  page.setDefaultTimeout(90000);
  const settle = async () => { await page.waitForLoadState('networkidle').catch(() => {}); await page.waitForTimeout(1500); };
  const shot = async name => {
    await settle(); await page.evaluate(() => document.querySelector('#toast').classList.remove('show')); await page.waitForTimeout(400);
    const png = await page.screenshot();
    if (['project', 'homes', 'company'].includes(name)) for (const width of [1000, 2000]) await sharp(png).resize(width).webp({quality: 84}).toFile(path.join(root, 'site', 'img', `${name}-${lang}-${width}.webp`));
    if (lang === 'en' && name !== 'project') await sharp(png).resize(1440).jpeg({quality: 84}).toFile(path.join(root, 'docs', 'screenshots', name + '.jpg'));
    console.log(lang, name);
  };
  const open = async (drop, files) => { const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.click(drop)]); await chooser.setFiles(files); };
  page.on('filechooser', () => {});
  await page.route('**/api/poles/load', r => r.fulfill({json: JSON.parse(fs.readFileSync(path.join(__dirname, 'poles.json')))}));
  await page.goto(url);
  await page.evaluate(company => store.set('company', company), JSON.parse(fs.readFileSync(path.join(__dirname, `company-${lang}.json`))));
  await page.reload();

  await page.click('nav [data-t=company]');
  await page.waitForFunction(() => !document.querySelector('#company-canvas').hidden);
  await shot('company');

  const source = path.join(tmp, words.file); fs.copyFileSync(path.join(__dirname, 'network.kml'), source);
  await page.click('nav [data-t=project]'); await open('#project-drop', source);
  await page.waitForSelector('#project-work:not([hidden]), #project-status .warn, #project-status .err');
  if (await page.isHidden('#project-work')) throw new Error('project: ' + await page.textContent('#project-status'));
  await page.evaluate(() => { const on = document.querySelector('#project-price'); if (!on.checked) on.click(); });
  await page.waitForFunction(() => /R\$/.test(document.querySelector('#project-list').textContent) && document.querySelectorAll('.route').length >= 4);
  await page.waitForTimeout(6000); // the cheapest one is worked out last
  await shot('project');

  // The network as the Poles section exports it, for the sheet and the batch.
  const edit = page.locator('#project-list button', {hasText: words.edit}).first();
  if (!await edit.isVisible()) await page.locator('.route-main').nth(1).click();
  await edit.click(); await page.waitForFunction(() => pole.solved && !pole.working);
  const [download] = await Promise.all([page.waitForEvent('download'), page.click('#poles-export')]);
  const kmz = path.join(tmp, words.file.replace('.kml', '.kmz')); fs.copyFileSync(await download.path(), kmz);
  await page.click('nav [data-t=edit]'); await open('#edit-drop', kmz); await page.waitForSelector('#edit-groups .group');
  await page.uncheck('#edit-groups [data-k=visible][data-i="3"]'); // poles near the cables, not used by them
  await page.click('nav [data-t=sheet]');
  for (const [field, text] of [['title', words.title], ['client', words.client], ['number', '01/01'], ['revision', 'R00'], ['date', '']]) await page.fill('#sheet-' + field, text);
  await page.uncheck('#sheet-labels');
  await page.waitForFunction(() => !document.querySelector('#sheet-canvas').hidden);
  await shot('sheet');
  await page.click('nav [data-t=dxf]'); await page.waitForFunction(() => !!dxfView.data); await shot('dxf');
  await page.click('nav [data-t=batch]');
  await open('#batch-drop', [kmz, ...['network_utm.dxf', 'network.kmz'].map(f => path.join(root, 'examples', f))]);
  await page.waitForFunction(() => !!batchView.data); await shot('batch');

  await page.click('nav [data-t=homes]'); await page.fill('#homes-town', 'itauna');
  await page.waitForSelector('#homes-towns.show'); await page.keyboard.press('Enter');
  await page.waitForFunction(() => homes.tally && document.querySelectorAll('.homes-row').length > 9);
  await page.click('.homes-row button >> nth=0'); await page.waitForFunction(() => homes.pick.kind === 'some' && homes.tally.homes < 9999);
  await shot('homes');
  await page.close();
}

(async () => {
  const browser = await chromium.launch();
  for (const lang of ['pt', 'en']) await capture(browser, lang);
  await browser.close();
  for (const name of ['cad-adjust', 'cad-located', 'dark', 'editor', 'mapper', 'settings'])
    await sharp(path.join(shots, name + '.png')).resize(1440).jpeg({quality: 84}).toFile(path.join(root, 'docs', 'screenshots', name + '.jpg'));
})().catch(e => {
  // An annotation, which GitHub shows on the run's page.
  console.log('::error::' + String(e && e.message || e).replace(/\n/g, '%0A')); process.exit(1);
});
