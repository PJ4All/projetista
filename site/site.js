// SPDX-License-Identifier: GPL-3.0-or-later
// The page works without this file. With it: the picture's divider moves, and the buttons go
// straight to the files of the newest version, read from GitHub.
'use strict';
const T = document.documentElement.lang === 'en'
  ? {locale: 'en', get: 'Download for', none: 'Not in this version yet', offline: 'See on GitHub'}
  : {locale: 'pt-BR', get: 'Baixar para', none: 'Ainda não saiu nesta versão', offline: 'Ver no GitHub'};

const cmp = document.querySelector('.cmp'), range = cmp.querySelector('input');
// The centre of the handle stops half its width before each edge.
const put = v => cmp.style.setProperty('--x', `calc(23px + (100% - 46px) * ${v / 100})`);
let moved = false;
range.addEventListener('input', () => { moved = true; put(range.value); });
const line = cmp.querySelector('i');
line.addEventListener('pointerdown', e => { e.preventDefault(); moved = true; line.setPointerCapture(e.pointerId); });
line.addEventListener('pointermove', e => {
  if (!line.hasPointerCapture(e.pointerId)) return;
  const box = cmp.getBoundingClientRect();
  range.value = (e.clientX - box.left - 23) / (box.width - 46) * 100; put(range.value);
});
const small = matchMedia('(max-width:820px)').matches, rest = small ? 46 : 62;
range.value = rest; put(rest);
if (!matchMedia('(prefers-reduced-motion:reduce)').matches) {
  // Once, on arrival: the drawing gives way to the map.
  let from = 0;
  const step = now => {
    from = from || now;
    const k = Math.min(1, (now - from) / 1100), v = 97 - (97 - rest) * (1 - (1 - k) ** 3);
    if (moved) return;
    range.value = v; put(v);
    if (k < 1) requestAnimationFrame(step);
  };
  Promise.all([...cmp.querySelectorAll('img')].map(i => i.decode().catch(() => {}))).then(() => requestAnimationFrame(step));
}

// ---- downloads
const ua = navigator.userAgent, phone = /Android|iPhone|iPad|Mobile/.test(ua);
const os = phone ? '' : /Windows/.test(ua) ? 'windows' : /Mac OS/.test(ua) ? 'mac' : /Linux/.test(ua) ? 'linux' : '';
const main = document.querySelector('#get');
document.querySelectorAll(`.os[data-os="${os}"]`).forEach(row => row.classList.add('mine'));
if (os) main.querySelector('span').textContent = `${T.get} ${{windows: 'Windows', mac: 'macOS', linux: 'Linux'}[os]}`;

fetch('https://api.github.com/repos/PJ4All/projetista/releases/latest').then(r => r.ok ? r.json() : Promise.reject(r.status)).then(rel => {
  document.querySelector('#version').textContent = rel.tag_name.replace(/^v/, '');
  document.querySelector('#date').textContent = new Date(rel.published_at).toLocaleDateString(T.locale);
  document.querySelectorAll('.files a[data-file]').forEach(a => {
    const file = rel.assets.find(x => new RegExp(a.dataset.file).test(x.name));
    if (!file) {
      const gone = document.createElement('span'); gone.textContent = `${a.firstChild.textContent.trim()}: ${T.none.toLowerCase()}`;
      a.replaceWith(gone); return;
    }
    a.href = file.browser_download_url;
    a.querySelector('small').textContent = (file.size / 1048576).toLocaleString(T.locale, {maximumFractionDigits: file.size < 1e7 ? 1 : 0}) + ' MB';
  });
  // A Mac does not tell the browser which chip it has, so there the button shows the choices.
  const first = os && os !== 'mac' && document.querySelector(`.os[data-os="${os}"] .files a[data-file]`);
  if (first) main.href = first.href;
}).catch(() => { document.querySelector('#version').textContent = T.offline; });
