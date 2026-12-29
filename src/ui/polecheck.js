// SPDX-License-Identifier: GPL-3.0-or-later
// Checking the count of poles: one by one beside Street View, or against a count made by hand.
//
// What was seen is kept in the project: `edit.poles[id].ok` for a pole that is there (`missed` if the program had not counted it),
// `edit.poles[id].wrong` for one that is not (`gone`) or that holds no cable of ours (`banned`), `edit.sample` for the poles drawn by lot
// and `edit.mine` for the count made by hand.
'use strict';

const CHECK_SAMPLE = 30;
const CHECK_SAME_M = 15; // a mark by hand and a pole this close are the same one
const CHECK_NEAR_M = 40; // marks farther than this from every cable belong to something else
const checkWalk = {on: false, id: null, turn: 0};
const metresApart = (a, b) => {
  const k = 111195, y = (b[1] - a[1]) * k, x = (b[0] - a[0]) * k * Math.cos(a[1] * Math.PI / 180);
  return Math.hypot(x, y);
};
// The nearest place of the cables to a point: {at, metres, along: [x, y] of the way there}.
function checkFoot([lon, lat], only = null) {
  const k = 111195, w = k * Math.cos(lat * Math.PI / 180);
  let best = null;
  pole.solved.cables.forEach((cable, n) => {
    if (only && !only.includes(n)) return;
    cable.line.forEach((c, i, all) => {
      if (!i) return;
      const a = [(all[i - 1][0] - lon) * w, (all[i - 1][1] - lat) * k], b = [(c[0] - lon) * w, (c[1] - lat) * k], d = [b[0] - a[0], b[1] - a[1]];
      const long = Math.hypot(...d);
      if (!long) return;
      const share = Math.max(0, Math.min(1, -(a[0] * d[0] + a[1] * d[1]) / (long * long))), foot = [a[0] + share * d[0], a[1] + share * d[1]], metres = Math.hypot(...foot);
      if (!best || metres < best.metres) best = {metres, foot, way: [d[0] / long, d[1] / long], at: [lon + foot[0] / w, lat + foot[1] / k], w, k};
    });
  });
  return best;
}

// ------------------------------------------------------------------ the poles in the order of the cables
function checkOrder() {
  const seen = new Set(), all = [];
  pole.solved.cables.forEach(cable => cable.poles.forEach(id => { if (!seen.has(id) && pole.places.has(id)) { seen.add(id); all.push(id); } }));
  pole.places.forEach(item => { if (item.used && !seen.has(item.id)) all.push(item.id); });
  return all;
}
const checkState = id => { const e = pole.edit.poles[id] || {}; return e.wrong ? 'wrong' : e.ok ? 'ok' : ''; };
function checkList() {
  const order = checkOrder();
  if (!pole.edit.sample) return order;
  // The ones that are not there are no longer among the poles, but stay in the sample.
  const place = new Map(order.map((id, i) => [id, i]));
  return pole.edit.sample.filter(id => pole.places.has(id)).sort((a, b) => (place.get(a) ?? Infinity) - (place.get(b) ?? Infinity));
}
function checkTotals() {
  const order = checkOrder(), {sample, poles, added} = pole.edit, wrong = Object.keys(poles).filter(id => poles[id].wrong), ok = order.filter(id => checkState(id) === 'ok');
  // Poles the person put in the count are theirs, not a guess of the program that was right.
  const mine = new Set([...added.map(item => item.id), ...Object.keys(poles).filter(id => poles[id].missed)]);
  const of = ids => { const o = ids.filter(id => checkState(id) === 'ok' && !mine.has(id)).length, w = ids.filter(id => checkState(id) === 'wrong').length; return {ok: o, wrong: w, seen: o + w, all: ids.length}; };
  return {order, whole: of([...new Set([...order, ...wrong])]), sample: sample && of(sample), seen: ok.length, missing: order.filter(id => mine.has(id)).length};
}
// How right the whole count may be when `ok` of `n` drawn by lot were (Wilson, 95%).
function checkRange(ok, n) {
  const z = 1.96, p = ok / n, mid = p + z * z / (2 * n), side = z * Math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)), all = 1 + z * z / n;
  return [Math.max(0, (mid - side) / all), Math.min(1, (mid + side) / all)];
}

// Changes what was seen without working the project out again.
function checkNote(change) {
  const before = pole.edit, next = poleClone(before);
  change(next);
  Object.assign(pole, {edit: next, undo: [...pole.undo.slice(-99), before], redo: []});
  poleMark(); polePaint(); poleKeep();
}

// ------------------------------------------------------------------ walking from pole to pole
function checkStart(sample) {
  if (sample !== undefined) {
    const ids = checkOrder().filter(id => !pole.edit.added.some(item => item.id === id));
    if (sample) for (let i = ids.length - 1; i > 0; i--) { const j = Math.floor(Math.random() * (i + 1)); [ids[i], ids[j]] = [ids[j], ids[i]]; }
    checkNote(edit => { edit.sample = sample ? ids.slice(0, CHECK_SAMPLE) : null; });
  }
  const list = checkList(), next = list.find(id => !checkState(id)) ?? list[0];
  if (next === undefined) return;
  polView.map.closePopup(); poleTool('select');
  checkWalk.on = true; pole.tab = 'check';
  checkGo(next);
}
function checkStop() {
  if (!checkWalk.on) return;
  Object.assign(checkWalk, {on: false, id: null});
  pole.pole = null;
  if (pole.tool !== 'select') poleTool('select');
  poleMark(); polePaint();
}
function checkGo(id) {
  const item = pole.places.get(id);
  if (!item) return checkStop();
  if (checkWalk.id !== id) checkWalk.turn = 0;
  checkWalk.id = pole.pole = id;
  const m = polView.map, zoom = Math.max(19, m.getZoom()), panel = $('#poles .panel').getBoundingClientRect(), box = polView.el.getBoundingClientRect();
  const covered = $('#poles').classList.contains('collapsed') || panel.bottom < box.bottom - 200 && panel.width > box.width * .8 ? 0 : Math.max(0, panel.right - box.left);
  m.setView(m.unproject(m.project([item.lat, item.lon], zoom).subtract([covered / 2, -30]), zoom), zoom, {animate: false});
  poleMark(); polePaint();
}
function checkStep(by) {
  const list = checkList(), at = list.indexOf(checkWalk.id), to = list[at + by];
  if (to !== undefined) checkGo(to);
}
// After an answer: the next one nobody looked at, from here on and then from the start.
function checkNext(from) {
  const list = checkList(), next = [...list.slice(from), ...list.slice(0, from)].find(id => !checkState(id));
  if (next !== undefined) return checkGo(next);
  checkStop(); toast(t('check.done'));
}
function checkRight() {
  if (pole.working) return;
  const id = checkWalk.id, at = checkList().indexOf(id);
  checkNote(edit => setPole(edit, id, {ok: true}));
  checkNext(at + 1);
}
// `there`: the pole exists, but the cable does not hang from it.
async function checkWrong(there) {
  if (pole.working) return;
  const id = checkWalk.id, at = checkList().indexOf(id);
  await poleEdit(edit => {
    edit.added = edit.added.filter(item => item.id !== id);
    setPole(edit, id, {...(there === true ? {banned: true} : {gone: true}), wrong: true, ok: false});
    Object.values(edit.cables).forEach(cable => { if (cable.pulls) cable.pulls = cable.pulls.filter(other => other !== id); });
  });
  if (checkWalk.on && checkState(id) === 'wrong') checkNext(at);
}

// A pole the person says is missing: what was seen counts, and takes no other pole away.
async function checkCount(latlng) {
  await poleAdd(latlng, true);
  toast(t('check.added'), false, {label: t('poles.undo'), run: poleUndo});
}

// Street View from the street, a few metres before the pole and turned to it. It opens on the photo
// closest to that place, so the pole may be a little to one side, and now and then the closest one
// was taken inside a shop: `turn` counts the tries, each from another place of the street.
const STREET_FROM = [-7, 7, -16, 16];
function streetViewUrl(item, turn = 0) {
  const foot = checkFoot([item.lon, item.lat], item.cables && item.cables.length ? item.cables : null);
  const url = (lon, lat, more = '') => `https://www.google.com/maps/@?api=1&map_action=pano&viewpoint=${lat.toFixed(7)},${lon.toFixed(7)}${more}`;
  if (!foot || foot.metres > 25) return url(item.lon, item.lat);
  const away = STREET_FROM[turn % STREET_FROM.length], eye = [foot.foot[0] + foot.way[0] * away, foot.foot[1] + foot.way[1] * away];
  const heading = Math.round(Math.atan2(-eye[0], -eye[1]) * 180 / Math.PI);
  return url(item.lon + eye[0] / foot.w, item.lat + eye[1] / foot.k, `&heading=${heading}&pitch=10&fov=90`);
}
const mapsPinUrl = item => `https://www.google.com/maps/search/?api=1&query=${item.lat.toFixed(7)},${item.lon.toFixed(7)}`;
// One window for all the poles, so that it can stay beside the program.
const openPlace = url => { if (TAURI) invoke('open_url', {url}); else window.open(url, 'projetista-maps'); };

function checkPaintBar() {
  const bar = $('#poles-check-bar'), item = checkWalk.on && pole.solved && pole.places.get(checkWalk.id);
  bar.hidden = !item;
  $('#poles').classList.toggle('checking', !!item);
  if (!item) return;
  const list = checkList(), at = list.indexOf(item.id), state = checkState(item.id), names = item.cables.map(n => cableName(pole.shown[n])).join(', ');
  const chain = item.cables.length ? pole.solved.cables[item.cables[0]].poles : [], before = pole.places.get(chain[chain.indexOf(item.id) - 1]);
  $('#check-what').innerHTML = `<b>${esc(t('check.of', {i: poleNumber(at + 1), n: poleNumber(list.length)}))}</b><span>${esc([poleLabel(item), names, before && t('check.span', {m: poleMetres(Math.round(metresApart([before.lon, before.lat], [item.lon, item.lat])))})].filter(Boolean).join(' · '))}</span>${state === 'ok' ? `<em>${icon('check')}${esc(t('check.seen'))}</em>` : ''}`;
  $('#check-street span').textContent = t(checkWalk.turn ? 'check.street_more' : 'check.street'); $('#check-street').title = t('check.street_t');
  $('#check-back').disabled = at <= 0; $('#check-next').disabled = at >= list.length - 1;
  $('#check-add').classList.toggle('on', pole.tool === 'add'); $('#check-move').classList.toggle('on', pole.tool === 'move');
}

// ------------------------------------------------------------------ a count made by hand
async function mineOpen(file) {
  const {marks} = await api('poles/marks', {file});
  const near = marks.filter(mark => { const foot = checkFoot(mark.at); return foot && foot.metres <= CHECK_NEAR_M; });
  if (!near.length) throw new Error(t('check.none_near'));
  const folders = [...new Set(near.map(mark => mark.folder))], named = folders.filter(name => /post|pole/.test(plain(name)));
  checkNote(edit => { edit.mine = {file: file.name, marks: near, far: marks.length - near.length, folders: named.length ? named : folders}; });
}
// Pairs each mark with one pole, the closest pairs first.
let minePairs = {key: null};
function mineCompare() {
  const {mine} = pole.edit;
  if (!mine) return null;
  if (minePairs.solved === pole.solved && minePairs.mine === mine && minePairs.places === pole.places) return minePairs.answer;
  const marks = mine.marks.filter(mark => mine.folders.includes(mark.folder)), items = [...pole.places.values()];
  const size = CHECK_SAME_M / 111195 * 1.5, cells = new Map(), cell = (lon, lat) => `${Math.floor(lon / size)},${Math.floor(lat / size)}`;
  items.forEach(item => { const key = cell(item.lon, item.lat); cells.has(key) ? cells.get(key).push(item) : cells.set(key, [item]); });
  const around = ([lon, lat]) => { const out = []; for (let i = -1; i < 2; i++) for (let j = -1; j < 2; j++) out.push(...cells.get(cell(lon + i * size, lat + j * size)) || []); return out; };
  const pairs = [];
  marks.forEach((mark, n) => around(mark.at).forEach(item => {
    const metres = metresApart(mark.at, [item.lon, item.lat]);
    if (metres <= CHECK_SAME_M) pairs.push({n, item, metres});
  }));
  const taken = new Map(), used = new Set();
  // The poles that were counted come first; the others only tell why one was not.
  [true, false].forEach(counted => pairs.filter(p => p.item.used === counted).sort((a, b) => a.metres - b.metres).forEach(p => {
    if (!taken.has(p.n) && !used.has(p.item.id)) { taken.set(p.n, p); used.add(p.item.id); }
  }));
  const same = [...taken.values()].filter(p => p.item.used);
  const answer = {marks, same, only: marks.map((mark, n) => ({...mark, near: taken.has(n) ? taken.get(n).item : null})).filter(mark => !mark.near || !mark.near.used),
    extra: checkOrder().filter(id => !used.has(id)).map(id => pole.places.get(id))};
  minePairs = {solved: pole.solved, mine, places: pole.places, answer};
  return answer;
}

// ------------------------------------------------------------------ on the map
function checkMarks() {
  if (!pole.solved || !polView.map) return;
  const close = polView.map.getZoom() >= POLE_CLOSE;
  pole.places.forEach(item => {
    if (!item.used || checkState(item.id) !== 'ok') return;
    poleMarks.addLayer(close ? L.marker([item.lat, item.lon], {...MARK, keyboard: false, icon: L.divIcon({className: '', iconSize: [16, 16], html: `<div class="check-pin">${icon('check')}</div>`})})
      : L.circleMarker([item.lat, item.lon], {...MARK, radius: 4, color: '#fff', weight: 1, fillColor: '#1d4ed8', fillOpacity: 1}));
  });
  const compared = pole.tab === 'check' && !checkWalk.on && mineCompare();
  if (compared) {
    compared.only.forEach(mark => poleMarks.addLayer(L.marker(latLng(mark.at), {...MARK, keyboard: false, icon: L.divIcon({className: '', iconSize: [18, 18], html: '<div class="check-pin mine"></div>'})})));
    compared.extra.forEach(item => poleMarks.addLayer(L.circleMarker([item.lat, item.lon], {...MARK, radius: 10, color: '#facc15', weight: 3, fill: false})));
  }
  const item = checkWalk.on && pole.places.get(checkWalk.id);
  if (item) poleMarks.addLayer(L.circleMarker([item.lat, item.lon], {...MARK, radius: 20, color: '#facc15', weight: 4, fill: false}));
}

// ------------------------------------------------------------------ the tab
function polePaintCheck() {
  const {whole, sample, seen, missing, order} = checkTotals(), share = order.length ? seen / order.length * 100 : 0, now = sample || whole;
  const said = [];
  if (now.seen) said.push(t(sample ? 'check.said_sample' : 'check.said', {n: poleNumber(now.seen), ok: poleNumber(now.ok), wrong: poleNumber(now.wrong)}));
  if (missing) said.push(t('check.said_missing', {n: poleNumber(missing)}));
  let range = '';
  if (sample && sample.seen >= sample.all && sample.all >= 10) {
    const [low, high] = checkRange(sample.ok, sample.seen), pct = x => poleNumber(x * 100) + '%';
    range = sample.all < whole.all ? t('check.range', {p: pct(sample.ok / sample.seen), low: pct(low), high: pct(high)}) : '';
  }
  const mine = pole.edit.mine, compared = mineCompare();
  const row = (kind, at, title, sub, act) => `<div class="check-row"><button type="button" class="issue" data-see="${kind}:${at}"><i class="check-key ${kind}"></i><span><b>${esc(title)}</b><small>${esc(sub)}</small></span></button>${act}</div>`;
  const some = (rows, all) => rows.slice(0, 100).join('') + (all.length > 100 ? `<p class="muted">${esc(t('poles.first', {n: 100}))}</p>` : '');
  $('#poles-check').innerHTML = `<div class="check-box"><h3>${esc(t('check.walk'))}</h3><p>${esc(t('check.walk_s'))}</p>
      <div class="pbar-label"><span>${esc(t('check.progress', {n: poleNumber(seen), all: poleNumber(order.length)}))}</span><b>${poleNumber(Math.floor(share))}%</b></div><div class="pbar-track"><div class="pbar-fill" style="width:${share.toFixed(1)}%"></div></div>
      ${said.length ? `<p class="check-said">${said.map(esc).join(' ')}${range ? `<br><b>${esc(range)}</b>` : ''}</p>` : ''}
      <div class="check-go"><button type="button" class="btn" id="check-all">${icon('eye')}<span>${esc(t(!pole.edit.sample && now.seen ? 'check.go_on' : 'check.all'))}</span></button>
      ${order.length > CHECK_SAMPLE ? `<button type="button" class="btn sec" id="check-some" title="${esc(t('check.some_t'))}"><span>${esc(t(sample && sample.seen < sample.all && sample.seen ? 'check.some_on' : 'check.some', {n: CHECK_SAMPLE}))}</span></button>` : ''}</div></div>
    <div class="check-box"><h3>${esc(t('check.mine'))}</h3><p>${esc(t('check.mine_s'))}</p>
      ${compared ? `<div class="cb"><div><span>${esc(t('check.yours'))}</span><b>${poleNumber(compared.marks.length)}</b></div><div><span>${esc(t('check.ours'))}</span><b>${poleNumber(compared.same.length + compared.extra.length)}</b></div><div><span>${esc(t('check.same'))}</span><b>${poleNumber(compared.same.length)}</b></div></div>
        ${new Set(mine.marks.map(mark => mark.folder)).size > 1 ? `<div class="chips">${[...new Set(mine.marks.map(mark => mark.folder))].map(name => `<button type="button" class="chip ${mine.folders.includes(name) ? 'on' : ''}" aria-pressed="${mine.folders.includes(name)}" data-folder="${esc(name)}">${esc(name || t('check.no_folder'))} <span class="muted">${poleNumber(mine.marks.filter(mark => mark.folder === name).length)}</span></button>`).join('')}</div>` : ''}
        ${mine.far ? `<p class="muted">${esc(t('check.far', {n: poleNumber(mine.far), m: CHECK_NEAR_M}))}</p>` : ''}
        ${compared.only.length ? `<h4>${esc(t('check.only', {n: poleNumber(compared.only.length)}))}</h4>${some(compared.only.map((mark, at) => row('only', at, mark.name || t('check.mark', {n: at + 1}), t(mark.near ? 'check.only_near' : 'check.only_none'), `<button type="button" class="btn sm sec" data-take="${at}">${esc(t(mark.near ? 'check.pull' : 'check.add'))}</button>`)), compared.only)}` : ''}
        ${compared.extra.length ? `<h4>${esc(t('check.extra', {n: poleNumber(compared.extra.length)}))}</h4>${some(compared.extra.map((item, at) => row('extra', at, poleLabel(item), t(checkState(item.id) === 'ok' ? 'check.extra_ok' : 'check.extra_s'), `<button type="button" class="btn sm sec" data-look="${at}">${esc(t('check.look'))}</button>`)), compared.extra)}` : ''}
        ${!compared.only.length && !compared.extra.length ? `<p class="check-said"><b>${esc(t('check.equal'))}</b></p>` : ''}` : ''}
      <div class="check-go"><button type="button" class="btn ${mine ? 'sec' : ''}" id="check-mine">${icon('folder-open')}<span>${esc(t(mine ? 'check.mine_other' : 'check.mine_open'))}</span></button>${mine ? `<button type="button" class="btn sec" id="check-mine-off"><span>${esc(t('check.mine_off'))}</span></button>` : ''}</div></div>
    <p class="muted">${esc(t('check.source'))}</p>`;
  const see = at => { polView.map.setView(latLng(at), Math.max(19, polView.map.getZoom()), {animate: false}); };
  $('#check-all').onclick = () => checkStart(pole.edit.sample ? false : undefined);
  if ($('#check-some')) $('#check-some').onclick = () => checkStart(sample && sample.seen < sample.all && sample.seen ? undefined : true);
  $('#check-mine').onclick = () => $('#poles-mine').click();
  if ($('#check-mine-off')) $('#check-mine-off').onclick = () => checkNote(edit => { delete edit.mine; });
  $$('#poles-check [data-folder]').forEach(b => b.onclick = () => {
    const name = b.dataset.folder, on = mine.folders.includes(name), folders = on ? mine.folders.filter(other => other !== name) : [...mine.folders, name];
    if (folders.length) checkNote(edit => { edit.mine.folders = folders; });
  });
  $$('#poles-check [data-see]').forEach(b => b.onclick = () => { const [kind, at] = b.dataset.see.split(':'), one = compared[kind][at]; see(one.at || [one.lon, one.lat]); });
  $$('#poles-check [data-look]').forEach(b => b.onclick = () => { polView.map.closePopup(); poleTool('select'); checkWalk.on = true; checkGo(compared.extra[b.dataset.look].id); });
  $$('#poles-check [data-take]').forEach(b => b.onclick = () => {
    const mark = compared.only[b.dataset.take];
    see(mark.at);
    return mark.near ? poleEdit(edit => setPole(edit, mark.near.id, {ok: true, missed: true, banned: false, wrong: false}), {say: t('check.added')}) : checkCount({lng: mark.at[0], lat: mark.at[1]});
  });
}

// ------------------------------------------------------------------ wiring
dropzone('poles-mine', file => mineOpen(file));
$('#poles-check-go').onclick = () => { pole.tab = 'check'; polePaint(); };
$('#check-right').onclick = checkRight;
$('#check-wrong').onclick = () => checkWrong();
$('#check-other').onclick = () => checkWrong(true);
$('#check-back').onclick = () => checkStep(-1);
$('#check-next').onclick = () => checkStep(1);
$('#check-close').onclick = checkStop;
$('#check-street').onclick = () => { openPlace(streetViewUrl(pole.places.get(checkWalk.id), checkWalk.turn++)); checkPaintBar(); };
$('#check-maps').onclick = () => openPlace(mapsPinUrl(pole.places.get(checkWalk.id)));
// After a click with the mouse, Enter goes back to saying that the pole is there.
$('#poles-check-bar').addEventListener('click', e => { if (e.detail && document.activeElement.closest('#poles-check-bar')) document.activeElement.blur(); });
const checkTool = tool => () => { poleTool(pole.tool === tool ? 'select' : tool); if (pole.tool === tool) polView.setHint(t('check.hint_' + tool)); checkPaintBar(); };
$('#check-add').onclick = checkTool('add');
$('#check-move').onclick = checkTool('move');
const CHECK_KEYS = {enter: checkRight, x: () => checkWrong(), n: () => checkWrong(true), s: () => $('#check-street').click(), arrowleft: () => checkStep(-1), arrowright: () => checkStep(1), a: checkTool('add'), g: checkTool('move')};
