// SPDX-License-Identifier: GPL-3.0-or-later
// What a company needs around the tools: its own profile (name, logo, colour, layer standard),
// the drawing as DXF or as a PDF sheet, and many files converted at once.
'use strict';

// ------------------------------------------------------------------ the company
const COMPANY = {name: '', responsible: '', contact: '', color: '', logo: '', logo_jpeg: '', layers: []};
const companyFrom = c => {
  const out = {...COMPANY, layers: []};
  if (!c || typeof c !== 'object') return out;
  ['name', 'responsible', 'contact'].forEach(k => { out[k] = String(c[k] ?? '').slice(0, 200); });
  if (/^#[0-9a-f]{6}$/i.test(c.color)) out.color = c.color;
  if (/^data:image\/png;base64,/.test(c.logo)) out.logo = c.logo;
  if (/^data:image\/jpeg;base64,/.test(c.logo_jpeg)) out.logo_jpeg = c.logo_jpeg;
  if (Array.isArray(c.layers)) out.layers = c.layers.filter(l => l && l.pattern).slice(0, 200).map(l => ({
    pattern: String(l.pattern), name: String(l.name ?? ''), color: /^#[0-9a-f]{6}$/i.test(l.color) ? l.color : '',
    icon: String(l.icon ?? ''), width: Number(l.width) > 0 ? Number(l.width) : null}));
  return out;
};
let company = companyFrom(store.get('company', null));
const sendCompany = () => api('company/set', {company}).catch(e => toast(e.message, true));

// Contrast between two colours, as WCAG measures it.
const rgb = hex => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16));
const luminance = c => c.map(v => (v /= 255) <= .03928 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4).reduce((sum, v, i) => sum + v * [.2126, .7152, .0722][i], 0);
const contrast = (a, b) => { const [x, y] = [luminance(a), luminance(b)].sort((p, q) => q - p); return (x + .05) / (y + .05); };
// The colour, moved towards black or white only as far as it takes to be read over `under`.
function readable(color, under, towards, least = 4.6) {
  for (let i = 0; i <= 40; i++) {
    const c = color.map(v => Math.round(v + (towards - v) * i / 40));
    if (contrast(c, under) >= least) return c;
  }
  return [towards, towards, towards];
}
// The colours of the program made from the company's, each readable where it is used.
function brandColors(hex) {
  const c = rgb(hex), dark = document.documentElement.dataset.theme === 'dark', css = v => `rgb(${v.join(',')})`;
  const line = dark ? readable(c, [21, 24, 31], 255, 3) : readable(c, [255, 255, 255], 0, 3);
  return {'--acc': css(line), '--acc-2': css(line), '--fillc': css(readable(c, [255, 255, 255], 0)),
    '--acc-ink': css(dark ? readable(c, [44, 40, 42], 255) : readable(c, [236, 236, 238], 0)), '--acc-soft': `rgba(${line.join(',')},.12)`, '--acc-line': `rgba(${line.join(',')},.4)`};
}
function applyBrand() {
  const h = document.documentElement;
  ['--acc', '--acc-2', '--fillc', '--acc-ink', '--acc-soft', '--acc-line'].forEach(n => h.style.removeProperty(n));
  if (company.color) Object.entries(brandColors(company.color)).forEach(([n, v]) => h.style.setProperty(n, v));
  const at = $('#rail-company');
  at.hidden = !company.logo;
  if (company.logo) { at.src = company.logo; at.alt = company.name; }
}
function companyChanged() {
  company = companyFrom(company);
  store.set('company', company);
  sendCompany(); applyBrand(); paintStandardButton();
}

// What is on the company's screen; it becomes `company` when saved.
let draft = companyFrom(company);
function paintCompany() {
  ['name', 'responsible', 'contact'].forEach(k => { $('#company-' + k).value = draft[k]; });
  $('#company-color').value = draft.color || '#cb420d';
  $('#company-color-off').disabled = !draft.color;
  $('#company-logo').innerHTML = draft.logo ? `<img src="${draft.logo}" alt="">` : `<span class="muted">${esc(t('company.no_logo'))}</span>`;
  $('#company-logo-off').hidden = !draft.logo;
  const icons = ['', 'circle', 'square', 'dot', 'triangle', 'star', 'target', 'flag', 'pushpin', 'electric', 'cross'];
  $('#company-layers').innerHTML = draft.layers.map((l, i) => `<div class="std" data-i="${i}">
    <input type="text" data-k="pattern" value="${esc(l.pattern)}" placeholder="POSTE*, *POLE*" aria-label="${esc(t('company.pattern'))}">
    <input type="text" data-k="name" value="${esc(l.name)}" placeholder="${esc(t('company.same_name'))}" aria-label="${esc(t('company.new_name'))}">
    <input type="color" data-k="color" value="${l.color || '#f2591d'}" aria-label="${esc(t('edit.color'))}">
    <select data-k="icon" aria-label="${esc(t('edit.icon'))}">${icons.map(n => `<option value="${n}" ${n === l.icon ? 'selected' : ''}>${esc(n ? t('icon.' + n) : t('edit.keep'))}</option>`).join('')}</select>
    <input type="number" data-k="width" min="0.5" max="20" step="0.5" value="${l.width ?? ''}" placeholder="—" aria-label="${esc(t('edit.width'))}">
    <button type="button" class="iconbtn" data-del title="${esc(t('company.remove'))}">${icon('trash-2')}</button></div>`).join('');
  $('#company-layers-head').hidden = !draft.layers.length;
  if (current() === 'company') lookAt.company();
}
$('#company-layers').addEventListener('input', e => {
  const l = draft.layers[e.target.closest('.std').dataset.i], k = e.target.dataset.k;
  l[k] = k === 'width' ? Number(e.target.value) || null : e.target.value;
});
$('#company-layers').addEventListener('click', e => {
  const del = e.target.closest('[data-del]');
  if (!del) return;
  draft.layers.splice(del.closest('.std').dataset.i, 1); paintCompany(); $('#company-layer-new').focus();
});
$('#company-layer-new').onclick = () => {
  draft.layers.push({pattern: '', name: '', color: '#f2591d', icon: '', width: null}); paintCompany();
  $('#company-layers .std:last-child input').focus();
};
['name', 'responsible', 'contact', 'color'].forEach(k => { $('#company-' + k).oninput = e => { draft[k] = e.target.value; if (k === 'color') $('#company-color-off').disabled = false; }; });
$('#company-color-off').onclick = () => { draft.color = ''; paintCompany(); };
$('#company-logo-off').onclick = () => { draft.logo = draft.logo_jpeg = ''; paintCompany(); $('#company-logo-pick').focus(); };

const pickFile = (accept, run) => {
  const input = document.createElement('input'); input.type = 'file'; input.accept = accept;
  input.onchange = () => input.files[0] && run(input.files[0]);
  input.click();
};
// The logo is kept small, as PNG for the KMZ and as JPEG, over white, for the PDF.
async function readLogo(file) {
  const url = URL.createObjectURL(file);
  try {
    const img = new Image(); img.src = url; await img.decode();
    const w = img.naturalWidth || 600, h = img.naturalHeight || 240, k = Math.min(600 / w, 240 / h, 1);
    const draw = (type, under) => {
      const cv = document.createElement('canvas'); cv.width = Math.max(1, Math.round(w * k)); cv.height = Math.max(1, Math.round(h * k));
      const c = cv.getContext('2d');
      if (under) { c.fillStyle = under; c.fillRect(0, 0, cv.width, cv.height); }
      c.drawImage(img, 0, 0, cv.width, cv.height);
      return cv.toDataURL(type, .92);
    };
    draft.logo = draw('image/png'); draft.logo_jpeg = draw('image/jpeg', '#fff');
    paintCompany();
  } catch (e) { toast(t('company.bad_logo'), true); } finally { URL.revokeObjectURL(url); }
}
$('#company-logo-pick').onclick = () => pickFile('image/png,image/jpeg,image/webp,image/svg+xml', readLogo);
$('#company-form').onsubmit = e => { e.preventDefault(); company = companyFrom(draft); companyChanged(); toast(t('company.saved')); };
// One file with everything, prices included: the office makes it once and hands it to everyone.
$('#company-export').onclick = () => {
  const all = {app: 'projetista', kind: 'company', ...companyFrom(draft), prices: priceFile()};
  const name = plain(draft.name).replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'company';
  save({name: name + '.json', b64: btoa(unescape(encodeURIComponent(JSON.stringify(all, null, 2))))});
};
$('#company-import').onclick = () => pickFile('.json,application/json', async file => {
  try {
    const all = JSON.parse(await file.text());
    if (all.kind !== 'company') throw new Error();
    company = companyFrom(all); draft = companyFrom(all);
    companyChanged(); paintCompany();
    if (all.prices) { priceOpen(all.prices); priceChanged(); }
    toast(t('company.loaded'));
  } catch (e) { toast(t('err.BAD_COMPANY'), true); }
});

// The layer standard over a KMZ open in the editor.
function paintStandardButton() { $('#edit-standard').hidden = !company.layers.length; }
$('#edit-standard').onclick = e => busy(e.currentTarget, async () => {
  const {edits} = await api('company/match', {groups: ed.info.groups.map(g => g.name)}), names = Object.keys(edits);
  names.forEach(g => {
    ed.edits[g] = ed.edits[g] || {};
    Object.entries(edits[g]).forEach(([k, v]) => { if (v !== null) ed.edits[g][k] = v; });
  });
  if (names.length) { paintGroups(); names.forEach(g => edLive(g)); }
  toast(t(names.length ? 'company.applied' : 'company.none_fits', {n: names.length}), !names.length);
});

// ------------------------------------------------------------------ the drawing in other formats
const onScreen = screen => {
  if (screen === 'cad') { if (!cad.res) throw new Error(t('err.NO_FILE')); return {...cadBody(), transform: cad.res.transform}; }
  if (!ed.file) throw new Error(t('err.NO_FILE'));
  return {file: ed.file, edits: {...editsBody(), legend: null}};
};
// ------------------------------------------------------------------ previews
// Runs `make` a moment after the last change, and never twice at once.
function latest(make) {
  let timer = 0, running = false, again = false;
  const run = async () => {
    if (running) { again = true; return; }
    running = true;
    try { await make(); } finally { running = false; if (again) { again = false; run(); } }
  };
  return () => { clearTimeout(timer); timer = setTimeout(run, 250); };
}
// Paints a page of a PDF made by sheet.rs: only the commands it writes.
function paintPage(canvas, page, logo, wide) {
  const c = canvas.getContext('2d'), k = Math.min(wide * (devicePixelRatio || 1), 6000) / page.width, font = {};
  canvas.width = Math.round(page.width * k); canvas.height = Math.round(page.height * k);
  canvas.style.width = Math.round(wide) + 'px'; canvas.style.height = Math.round(wide * page.height / page.width) + 'px';
  c.fillStyle = '#fff'; c.fillRect(0, 0, canvas.width, canvas.height);
  // A PDF measures from the bottom left corner, upwards.
  c.setTransform(k, 0, 0, -k, 0, page.height * k);
  c.lineCap = c.lineJoin = 'round'; c.beginPath();
  let see = 1, clip = false, v = [];
  const color = () => `rgb(${v.slice(-3).map(x => Math.round(x * 255)).join(',')})`;
  const fill = rule => { c.globalAlpha = see; c.fill(rule); c.globalAlpha = 1; }, ansi = new TextDecoder('windows-1252');
  const run = {
    rg() { c.fillStyle = color(); }, RG() { c.strokeStyle = color(); }, w() { c.lineWidth = v[0]; },
    m() { c.moveTo(v[0], v[1]); }, l() { c.lineTo(v[0], v[1]); }, c() { c.bezierCurveTo(...v); }, h() { c.closePath(); }, re() { c.rect(...v); },
    S() { c.stroke(); c.beginPath(); }, f() { fill('nonzero'); c.beginPath(); },
    B() { fill('nonzero'); c.stroke(); c.beginPath(); }, 'B*'() { fill('evenodd'); c.stroke(); c.beginPath(); },
    W() { clip = true; }, n() { if (clip) c.clip(); clip = false; c.beginPath(); },
    q() { c.save(); }, Q() { c.restore(); }, cm() { c.transform(...v); }, gs() { see = v[0] === '/T' ? .25 : 1; },
    Do() { if (logo) { c.save(); c.transform(1, 0, 0, -1, 0, 1); c.drawImage(logo, 0, 0, 1, 1); c.restore(); } },
    Tf() { font.css = `${v[0] === '/FB' ? 'bold ' : ''}${v[1]}px Helvetica, Arial, "Liberation Sans", sans-serif`; }, Tm() { font.at = v; },
    Tj() {
      const text = ansi.decode(Uint8Array.from(v[0].slice(1, -1).match(/../g) || [], x => parseInt(x, 16)));
      c.save(); c.transform(...font.at); c.scale(1, -1); c.font = font.css; c.fillText(text, 0, 0); c.restore();
    },
  };
  for (const [word] of page.ops.matchAll(/\S+/g)) {
    if (/^[-.\d]/.test(word)) v.push(Number(word));
    else if (word[0] === '/' || word[0] === '<') v.push(word);
    else { if (run[word]) run[word](); v = []; }
  }
}
const picture = src => new Promise(ok => { if (!src) return ok(null); const img = new Image(); img.onload = () => ok(img); img.onerror = () => ok(null); img.src = src; });
const papers = {sheet: {zoom: 1}, company: {zoom: 1}};
function paintPaper(kind) {
  const {page, logo, zoom} = papers[kind], canvas = $(`#${kind}-canvas`), room = canvas.parentElement;
  if (!page || !room.clientWidth) return;
  $(`#${kind}-empty`).hidden = true; canvas.hidden = false;
  const fit = Math.min(room.clientWidth - 30, (room.clientHeight - 30) * page.width / page.height);
  paintPage(canvas, page, logo, fit * zoom);
}
$$('[data-zoom]').forEach(b => b.onclick = () => {
  const p = papers[b.dataset.look];
  p.zoom = Math.min(5, Math.max(1, p.zoom * (b.dataset.zoom > 0 ? 1.5 : 1 / 1.5))); paintPaper(b.dataset.look);
});
window.addEventListener('resize', () => papers[current()] && paintPaper(current()));
const dxfView = new Viewer('dxf-map'), batchView = new Viewer('batch-map');
const whole = value => Math.round(value).toLocaleString(LANG === 'pt' ? 'pt-BR' : 'en');
// Where the drawing falls, in the numbers the DXF will have.
function paintFacts(at, j) {
  const w = j.written, off = j.at[0] < 100000 || j.at[0] > 900000;
  status(at, off ? 'warn' : 'ok', esc(t('look.where', {n: whole(w.objects), datum: DATUM_NAMES[w.datum] || w.datum, zone: w.zone + (w.south ? 'S' : 'N'), e: whole(j.at[0]), north: whole(j.at[1])}))
    + (off ? '<br>' + esc(t('look.off_zone')) : ''));
}
function showOn(view, j, lines, fit) {
  j.geojson.features.forEach(f => { f.properties._point = /Point/.test(f.geometry.type); });
  view.labels = p => p._point || lines ? p._name : null;
  view.show(j.geojson, j.groups, {fit});
}
// A drawing nobody can place is offered to the CAD screen, where it can be.
function offerPlace(at, err, file) {
  status(at, 'warn', esc(err.message) + (err.code === 'NOT_LOCATED' && file ? ` <button type="button" class="link">${esc(t('batch.open_cad'))}</button>` : ''));
  const b = at.querySelector('button');
  if (b) b.onclick = () => { show('cad'); zones['cad-drop'].use(file.path || file instanceof File ? file : new File([Uint8Array.from(atob(file.b64), c => c.charCodeAt(0))], file.name)); };
}
const dxfOptions = () => ({datum: $('#dxf-datum').value, zone: Number($('#dxf-zone').value) || null, text_m: Number($('#dxf-text').value) || 1.5, labels: $('#dxf-labels').checked});
const sheetOptions = () => {
  const v = id => $('#sheet-' + id).value.trim();
  return {paper: v('paper'), portrait: !!v('portrait'), scale: Number(v('scale')) || null, client: v('client'), grid: $('#sheet-grid').checked, labels: $('#sheet-labels').checked,
    datum: settings.datum || 'sirgas2000', title: v('title'), number: v('number'), revision: v('revision'), date: v('date'), pt: LANG === 'pt'};
};
const scaleText = made => '1:' + whole(made.scale);
// A small network with the names of the layer standard, for when no KMZ is open.
function sampleFile(layers) {
  const list = layers.length ? layers.slice(0, 8).map((l, i) => ({name: l.pattern.split(',')[0].replace(/\*/g, ' ').trim() || 'A', line: !!l.width || !l.icon && i % 2 === 1}))
    : [{name: t('poles.title')}, {name: t('budget.cables'), line: true}];
  const at = (i, n) => `${(-44.576 + n * .0006 + i * .0001).toFixed(6)},${(-20.07 - i * .0005 + n % 2 * .0002).toFixed(6)}`, steps = [0, 1, 2, 3, 4];
  const mark = (name, inside) => `<Placemark><name>${name}</name>${inside}</Placemark>`;
  const kml = `<kml><Document><name>${esc(t('look.sample'))}</name>` + list.map((l, i) => `<Folder><name>${esc(l.name)}</name>` + (l.line
    ? mark('C' + (i + 1), `<LineString><coordinates>${steps.map(n => at(i, n)).join(' ')}</coordinates></LineString>`)
    : steps.map(n => mark('P' + (n + 1), `<Point><coordinates>${at(i, n)}</coordinates></Point>`)).join('')) + '</Folder>').join('') + '</Document></kml>';
  return {name: 'sample.kml', b64: btoa(unescape(encodeURIComponent(kml)))};
}
const batchBody = async x => ({file: x.file.path ? {name: x.file.name, path: x.file.path} : await readFile(x.file),
  zone: $('#batch-zone').value || null, datum: $('#batch-datum').value || null, ...guess(),
  options: {datum: $('#batch-datum').value || 'sirgas2000', zone: Number($('#batch-zone').value) || null}});
const seen = {};
const lookAt = {
  dxf: latest(async () => {
    const from = source.dxf, at = $('#dxf-facts');
    if (!from) return;
    try {
      const j = await api('preview', {...sourceBody('dxf'), options: dxfOptions()});
      showOn(dxfView, j, $('#dxf-labels').checked, seen.dxf !== from); seen.dxf = from;
      paintFacts(at, j);
    } catch (e) { offerPlace(at, e, from.file); }
  }),
  sheet: latest(async () => {
    const from = source.sheet, at = $('#sheet-facts');
    if (!from) return;
    try {
      const page = await api('sheet/preview', {...sourceBody('sheet'), options: sheetOptions()});
      Object.assign(papers.sheet, {page, logo: await picture(company.logo_jpeg)}); paintPaper('sheet');
      status(at, page.made.fits ? 'ok' : 'warn', esc(page.made.fits ? t('look.scale', {scale: scaleText(page.made)}) : t('sheet.cut', {scale: scaleText(page.made)})));
    } catch (e) { offerPlace(at, e, from.file); }
  }),
  batch: latest(async () => {
    const x = batch.files[batch.at], at = $('#batch-facts');
    if (!x) return;
    try {
      const j = await api('preview', await batchBody(x));
      showOn(batchView, j, true, seen.batch !== x); seen.batch = x;
      paintFacts(at, j);
    } catch (e) { offerPlace(at, e, x.file); }
  }),
  company: latest(async () => {
    const trying = companyFrom(draft), colors = draft.color ? brandColors(draft.color) : {}, [button, pick] = $('#brand-look').children;
    button.style.background = colors['--fillc'] || ''; pick.style.background = colors['--acc-soft'] || ''; pick.style.color = colors['--acc-ink'] || '';
    try {
      const options = {paper: 'A4', grid: true, labels: true, title: ed.file ? '' : t('look.sample'), datum: 'sirgas2000', date: $('#sheet-date').value, pt: LANG === 'pt'};
      const page = await api('sheet/preview', {file: ed.file || sampleFile(trying.layers), company: trying, options});
      Object.assign(papers.company, {page, logo: await picture(trying.logo_jpeg)}); paintPaper('company');
      status($('#company-facts'), '', esc(ed.file ? t('look.company_file', {name: ed.file.name}) : t('look.company_sample')));
    } catch (e) { status($('#company-facts'), 'warn', esc(e.message)); }
  }),
};

// The DXF and the PDF sheet have their own screens. Each takes a file, or what is open in the
// editor or in CAD, with the changes made there.
const OUTPUTS = ['dxf', 'sheet'], source = {dxf: null, sheet: null};
const openIn = screen => screen === 'cad' ? cad.res && cad.file : ed.file;
const guess = () => ({online: settings.online, skip_texts: !settings.texts, skip_far: true, recent: recent(), timezone: Intl.DateTimeFormat().resolvedOptions().timeZone});
function paintSource(kind) {
  const from = source[kind], el = $(`#${kind}-from`);
  el.innerHTML = from && from.screen ? icon(from.screen === 'cad' ? 'drafting-compass' : 'map') + ' ' + esc(t('output.from_' + from.screen, {name: openIn(from.screen).name})) : '';
}
function setSource(kind, from) {
  source[kind] = from.screen ? {...from, was: openIn(from.screen)} : from;
  if (from.screen) zones[kind + '-file'].clear();
  $(`#${kind}-res`).classList.remove('show'); status($(`#${kind}-status`), '', '');
  if (kind === 'sheet') $('#sheet-title').value = from.screen === 'edit' && $('#edit-name').value || (from.file || openIn(from.screen)).name.replace(/\.[^.]+$/, '');
  paintSource(kind); lookAt[kind]();
}
const sourceBody = kind => {
  const from = source[kind];
  if (!from) throw new Error(t('err.NO_FILE'));
  return from.screen ? onScreen(from.screen) : {file: from.file, ...guess()};
};
OUTPUTS.forEach(kind => {
  dropzone(kind + '-file', file => setSource(kind, {file}));
  $$(`[data-${kind}]`).forEach(b => b.onclick = () => { setSource(kind, {screen: b.dataset[kind]}); show(kind); });
  onShow[kind] = () => {
    const from = source[kind], open = ['edit', 'cad'].find(openIn);
    // Another file may have been opened there since.
    if (from && from.screen && openIn(from.screen) !== from.was) source[kind] = null;
    if (!source[kind] && open) setSource(kind, {screen: open});
    paintSource(kind); lookAt[kind]();
    if (kind === 'sheet') $('#sheet-note').hidden = !!company.name;
  };
});
const makeOutput = (kind, run) => e => busy(e.currentTarget, async () => {
  const at = $(`#${kind}-status`);
  try { status(at, '', ''); await run(at); } catch (err) {
    if (err.code !== 'NOT_LOCATED' || !source[kind].file) throw err;
    offerPlace(at, err, source[kind].file);
  }
});
$('#dxf-datum').value = settings.datum || 'sirgas2000';
$('#dxf-go').onclick = makeOutput('dxf', async at => {
  const j = await api('dxf', {...sourceBody('dxf'), options: dxfOptions()}), w = j.written;
  status(at, 'ok', esc(t('dxf.done', {n: w.objects, zone: w.zone + (w.south ? 'S' : 'N'), datum: DATUM_NAMES[w.datum] || w.datum})));
  offerDownload('#dxf-res', j.file);
});

(() => {
  const last = store.get('sheet', {});
  ['paper', 'scale', 'client'].forEach(k => { if (last[k] !== undefined) $('#sheet-' + k).value = last[k]; });
  $('#sheet-portrait').value = last.portrait ? '1' : '';
  ['grid', 'labels'].forEach(k => { $('#sheet-' + k).checked = last[k] !== false; });
  $('#sheet-date').value = new Date().toLocaleDateString(LANG === 'pt' ? 'pt-BR' : 'en');
})();
$('#sheet-company').onclick = () => { show('company'); $('#company-name').focus(); };
$('#sheet-form').onsubmit = e => { e.preventDefault(); $('#sheet-go').click(); };
$('#sheet-go').onclick = makeOutput('sheet', async at => {
  const options = sheetOptions(), {paper, portrait, client, grid, labels} = options;
  store.set('sheet', {paper, portrait, client, grid, labels, scale: $('#sheet-scale').value});
  const j = await api('sheet/pdf', {...sourceBody('sheet'), options}), scale = scaleText(j.made);
  status(at, j.made.fits ? 'ok' : 'warn', esc(t(j.made.fits ? 'sheet.done' : 'sheet.cut', {scale})));
  offerDownload('#sheet-res', j.file);
});

// ------------------------------------------------------------------ many files at once
const batch = {files: [], at: 0, running: false, stop: false};
const BATCH_TYPES = ['dwg', 'dxf', 'kmz', 'kml'];
const batchType = f => f.name.split('.').pop().toLowerCase();
function batchAdd(list) {
  if (batch.running) return;
  const good = [...list].filter(f => f && BATCH_TYPES.includes(batchType(f)));
  if (good.length < list.length) toast(t('batch.skipped', {n: list.length - good.length}), true);
  if (batch.files.some(x => x.state)) batch.files = [];
  good.forEach(file => batch.files.push({file, state: ''}));
  $('#batch-res').classList.remove('show');
  if (!batch.files[batch.at]) batch.at = 0;
  paintBatch(); lookAt.batch();
}
function batchNote(x) {
  if (x.state === 'busy') return `<span class="spin"></span>`;
  if (x.state === 'err') return `<span class="bad">${esc(x.error)}</span>` + (x.code === 'NOT_LOCATED' ? ` <button type="button" class="link" data-cad>${esc(t('batch.open_cad'))}</button>` : '');
  if (x.state !== 'ok') return `<span class="muted">→ ${/^k/.test(batchType(x.file)) ? 'DXF' : 'KMZ'}</span>`;
  const r = x.res;
  const how = r.written ? t('batch.dxf_note', {zone: r.written.zone + (r.written.south ? 'S' : 'N'), n: r.written.objects})
    : t('batch.kmz_note', {conf: t('cb.conf_' + r.confidence), zone: r.zone});
  return `<span class="${r.confidence === 'low' ? 'maybe' : 'muted'}">${esc(how)}</span>`;
}
function paintBatch() {
  const n = batch.files.length, done = batch.files.filter(x => x.state === 'ok' || x.state === 'err').length;
  $('#batch-list').innerHTML = batch.files.map((x, i) => `<li data-i="${i}" class="${x.state}">${icon(x.state === 'ok' ? 'circle-check' : x.state === 'err' ? 'triangle-alert' : 'file')}
    <button type="button" class="nm" aria-pressed="${i === batch.at}" title="${esc(t('look.see', {name: x.file.name}))}">${esc(x.res ? x.res.name : x.file.name)}</button><span class="how">${batchNote(x)}</span></li>`).join('');
  $('#batch-ops').hidden = !n; $('#batch-go').hidden = batch.running; $('#batch-stop').hidden = !batch.running; $('#batch-clear').hidden = batch.running;
  $('#batch-bar').hidden = !batch.running;
  $('#batch-fill').style.width = n ? done / n * 100 + '%' : 0;
  $('#batch-bar').setAttribute('aria-valuemax', n); $('#batch-bar').setAttribute('aria-valuenow', done);
  $('#batch-count').textContent = batch.running ? t('batch.progress', {i: done, n}) : t('batch.count', {n});
}
$('#batch-list').addEventListener('click', e => {
  if (e.target.closest('.nm')) {
    batch.at = Number(e.target.closest('li').dataset.i);
    $$('#batch-list .nm').forEach((b, i) => b.setAttribute('aria-pressed', String(i === batch.at)));
    return lookAt.batch();
  }
  if (!e.target.closest('[data-cad]')) return;
  const f = batch.files[e.target.closest('li').dataset.i].file;
  show('cad'); zones['cad-drop'].use(f);
});
$('#batch-go').onclick = async () => {
  batch.running = true; batch.stop = false;
  batch.files.forEach(x => { x.state = ''; x.res = null; });
  paintBatch();
  let good = 0;
  try {
    await api('batch/start');
    for (const x of batch.files) {
      if (batch.stop) break;
      x.state = 'busy'; paintBatch();
      try {
        x.res = await api('batch/add', await batchBody(x));
        x.state = 'ok'; good++;
      } catch (e) { x.state = 'err'; x.error = e.message; x.code = e.code; }
      paintBatch();
    }
    if (good) offerDownload('#batch-res', (await api('batch/pack')).file, false);
  } catch (e) { toast(e.message, true); }
  batch.running = false; paintBatch();
  const bad = batch.files.filter(x => x.state === 'err').length;
  toast(t(bad ? 'batch.done_bad' : 'batch.done', {n: good, bad}), !good);
};
$('#batch-stop').onclick = () => { batch.stop = true; };
$('#batch-clear').onclick = () => { batch.files = []; $('#batch-res').classList.remove('show'); paintBatch(); $('#batch-drop').focus(); };
(() => {
  const el = $('#batch-drop'), input = document.createElement('input');
  input.type = 'file'; input.multiple = true; input.accept = el.dataset.accept; input.hidden = true; input.dataset.for = 'batch-drop'; document.body.appendChild(input);
  el._paint = () => { el.innerHTML = `<span class="dz">${icon('layers')}</span><div><b>${esc(t('batch.here'))}</b>${esc(t('drop.or_click'))} (${el.dataset.accept.replaceAll(',', ', ')})</div>`; };
  el.onclick = async () => {
    if (!TAURI) return input.click();
    try { batchAdd(await invoke('open_files', {accept: el.dataset.accept})); } catch (e) { toast(String(e.error || e), true); }
  };
  input.onchange = () => { batchAdd(input.files); input.value = ''; };
  el.ondragover = e => { e.preventDefault(); e.stopPropagation(); el.classList.add('over'); };
  el.ondragleave = () => el.classList.remove('over');
  el.ondrop = e => { e.preventDefault(); e.stopPropagation(); el.classList.remove('over'); dragDepth = 0; $('#overlay').classList.remove('show'); batchAdd(e.dataTransfer.files); };
})();

$('#dxf').addEventListener('input', () => lookAt.dxf());
$('#sheet-form').addEventListener('input', () => lookAt.sheet());
$('#batch-ops').addEventListener('input', () => lookAt.batch());
$('#company-form').addEventListener('input', () => lookAt.company());
onShow.batch = lookAt.batch; onShow.company = lookAt.company;
rerenders.push(() => lookAt[current()] && lookAt[current()]());
rerenders.push(paintBatch, paintStandardButton, paintCompany, () => OUTPUTS.forEach(paintSource));
paintCompany();
applyBrand();
sendCompany();
