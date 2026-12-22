'use strict';
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
const el = (tag, cls, text) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text; // 파일 이름은 항상 글자로만 넣는다
  return e;
};
const LABEL = { 'utf-8': '유니코드(UTF-8)', 'euc-kr': '한글(CP949)', shift_jis: '일본어(Shift_JIS)', gbk: '중국어 간체(GBK)', big5: '중국어 번체(Big5)' };

let zip = null; // { path, forced, encoding, items, previews, password }
let folder = ''; // 지금 보는 압축 안 폴더 ("" 또는 "a/b/")
let rows = [];
const selected = new Set(); // rows의 key
let anchor = null;
let busy = false;

const fileName = (p) => p.split(/[\\/]/).pop();
const shown = (p) => fileName(p).normalize('NFC'); // 화면 표시용(경로에는 원래 이름을 쓴다)
const size = (n) => {
  if (n < 1024) return `${n} B`;
  const u = ['KB', 'MB', 'GB', 'TB'];
  let i = -1;
  do { n /= 1024; i++; } while (n >= 1024 && i < 3);
  return `${n.toLocaleString('ko-KR', { maximumFractionDigits: n < 10 ? 1 : 0 })} ${u[i]}`;
};

// 지금 폴더의 바로 아래 항목을 모은다. 폴더 항목이 ZIP에 없어도 이름에서 만든다.
function buildRows() {
  const map = new Map();
  zip.items.forEach((it, index) => {
    const full = it.name.replace(/\\/g, '/');
    if (!full.startsWith(folder) || full === folder) return;
    const rest = full.slice(folder.length);
    const cut = rest.indexOf('/');
    const name = cut < 0 ? rest : rest.slice(0, cut);
    const dir = cut >= 0;
    const key = (dir ? 'd:' : 'f:') + name;
    let r = map.get(key);
    if (!r) map.set(key, (r = { key, name, dir, size: 0, packed: 0, modified: '', indices: [] }));
    r.indices.push(index);
    r.size += it.size;
    r.packed += it.packed;
    if (!dir || it.modified > r.modified) r.modified = it.modified;
  });
  rows = [...map.values()].sort((a, b) => b.dir - a.dir || a.name.localeCompare(b.name, 'ko', { numeric: true }));
}

function render() {
  const has = !!zip;
  $('empty').hidden = has;
  $('table').hidden = $('path').hidden = $('enc').hidden = $('all').hidden = $('none').hidden = !has;
  $('smart').disabled = $('into').disabled = !has;
  if (!has) return;
  document.title = `${shown(zip.path)} - 모두의 ZIP`;
  $('enc').textContent = `파일명: ${LABEL[zip.encoding] || zip.encoding} · ${zip.forced ? '직접' : '자동'} ▾`;

  const path = $('path');
  path.replaceChildren();
  const parts = folder.split('/').filter(Boolean);
  [shown(zip.path), ...parts].forEach((p, i) => {
    if (i) path.append(' › ');
    const b = el('button', 'link', p);
    b.onclick = () => go(parts.slice(0, i).map((x) => x + '/').join(''));
    path.append(b);
  });

  $('rows').replaceChildren(...rows.map((r, i) => {
    const tr = el('tr', selected.has(r.key) ? 'on' : '');
    const box = el('input');
    box.type = 'checkbox';
    box.checked = selected.has(r.key);
    box.onclick = (e) => { e.stopPropagation(); toggle(r.key); anchor = i; render(); };
    const c = el('td', 'c');
    c.append(box);
    const name = el('td', 'name');
    name.append(el('i', r.dir ? 'ic' : 'ic f'), r.name);
    tr.append(c, name, el('td', '', r.modified), el('td', 'n', size(r.size)), el('td', 'n', size(r.packed)));
    tr.onclick = (e) => {
      if (e.shiftKey && anchor !== null) {
        selected.clear();
        for (let k = Math.min(anchor, i); k <= Math.max(anchor, i); k++) selected.add(rows[k].key);
      } else if (e.ctrlKey || e.metaKey) {
        toggle(r.key); anchor = i;
      } else {
        selected.clear(); selected.add(r.key); anchor = i;
      }
      render();
    };
    // 첫 클릭에 화면을 다시 그리므로 dblclick 대신 클릭 횟수를 본다
    tr.onmousedown = (e) => { if (r.dir && e.detail === 2 && e.target !== box) { e.preventDefault(); go(folder + r.name + '/'); } };
    return tr;
  }));
  $('selinfo').textContent = selected.size ? `${selected.size.toLocaleString('ko-KR')}개 선택` : '';
  $('info').textContent = `ZIP · 항목 ${zip.items.length.toLocaleString('ko-KR')}개${zip.hidden ? ` · 맥 부가 파일 ${zip.hidden.toLocaleString('ko-KR')}개 숨김` : ''}`;
  $('version').textContent = `· 모두의 ZIP ${$('version').dataset.v || ''}`;
  $('into').textContent = selected.size ? '선택한 것 풀기' : '폴더 골라 풀기';
}

const toggle = (key) => (selected.has(key) ? selected.delete(key) : selected.add(key));
function go(to) { folder = to; selected.clear(); anchor = null; buildRows(); render(); }

async function load(path, forced = null) {
  try {
    const r = await invoke('open_zip', { path, encoding: forced });
    zip = { path, forced, ...r };
    go('');
  } catch (e) { fail('열 수 없습니다', e); }
}

// ── 진행·결과 창 ──
function status(title, text, cls = '', dir = null, running = false) {
  $('stitle').textContent = title;
  $('stitle').className = cls;
  $('stext').textContent = text;
  $('track').hidden = !running;
  $('sbtns').hidden = running;
  $('sfolder').hidden = !dir;
  $('sfolder').onclick = () => invoke('open_folder', { path: dir }).catch((e) => fail('폴더를 열 수 없습니다', e));
  if (!$('status').open) $('status').showModal();
}
const fail = (title, e) => status(title, String(e), 'bad');
$('sclose').onclick = () => $('status').close();
$('status').oncancel = (e) => { if (busy) e.preventDefault(); };
listen('progress', ({ payload: p }) => {
  $('fill').style.width = `${(p.done / p.total) * 100}%`;
  $('stext').textContent = `${Math.round((p.done / p.total) * 100)}% · ${p.name}`;
});

function askPassword() {
  return new Promise((resolve) => {
    const d = $('ask');
    $('askpw').value = '';
    d.returnValue = '';
    d.onclose = () => resolve(d.returnValue === 'ok' ? $('askpw').value : null);
    d.showModal();
  });
}

async function doExtract(dest) {
  if (busy || !zip) return;
  const indices = dest && selected.size ? rows.filter((r) => selected.has(r.key)).flatMap((r) => r.indices) : null;
  const locked = (indices || zip.items.map((_, i) => i)).some((i) => zip.items[i].locked);
  let password = null;
  if (locked) {
    password = await askPassword();
    if (password === null) return;
  }
  busy = true;
  $('fill').style.width = '0';
  status(`${shown(zip.path)} 푸는 중`, '', '', null, true);
  try {
    const r = await invoke('extract', { path: zip.path, encoding: zip.forced, password, indices, dest });
    status(`✓ ${r.count.toLocaleString('ko-KR')}개 파일을 풀었습니다`, r.dir, 'ok', r.dir);
  } catch (e) { fail('풀지 못했습니다', e); }
  busy = false;
}

$('smart').onclick = () => doExtract(null);
$('into').onclick = async () => { const d = await invoke('pick_folder'); if (d) doExtract(d); };
$('open').onclick = async () => { const p = await invoke('pick_zip'); if (p) load(p); };
$('all').onclick = () => { rows.forEach((r) => selected.add(r.key)); render(); };
$('none').onclick = () => { selected.clear(); render(); };

// ── 인코딩 선택 ──
$('enc').onclick = (e) => {
  e.stopPropagation();
  const pop = $('encpop');
  if (!pop.hidden) { pop.hidden = true; return; }
  pop.replaceChildren(...zip.previews.map((p) => {
    const b = el('button', p.encoding === zip.encoding ? 'on' : '');
    b.append(el('span', '', LABEL[p.encoding]), el('span', '', p.sample));
    b.onclick = () => load(zip.path, p.encoding);
    return b;
  }));
  pop.hidden = false;
};
document.addEventListener('click', () => { $('encpop').hidden = true; });

// ── 새로 압축 ──
let sources = [];
let where = '';
const sep = (p) => (p.includes('\\') ? '\\' : '/');
async function setSources(list) {
  if (!list.length) return;
  sources = list;
  $('sources').textContent = list.length === 1 ? shown(list[0]) : `${shown(list[0])} 외 ${list.length - 1}개`;
  try {
    const out = await invoke('default_output', { sources });
    $('name').value = fileName(out);
    where = out.slice(0, -fileName(out).length - 1);
    $('where').value = where;
  } catch (e) { fail('압축할 수 없습니다', e); }
}
function openPack() {
  sources = []; where = '';
  $('sources').textContent = '아직 없음';
  $('name').value = $('where').value = $('pw').value = '';
  $('pack').showModal();
}
$('new').onclick = openPack;
$('addfiles').onclick = async () => setSources(await invoke('pick_sources', { folder: false }));
$('adddir').onclick = async () => setSources(await invoke('pick_sources', { folder: true }));
$('wherebtn').onclick = async () => { const d = await invoke('pick_folder'); if (d) $('where').value = where = d; };
$('packcancel').onclick = () => $('pack').close();
$('level').onclick = (e) => {
  if (e.target.dataset.v) [...$('level').children].forEach((b) => b.classList.toggle('on', b === e.target));
};
$('packgo').onclick = async () => {
  let name = $('name').value.trim();
  if (busy || !sources.length || !where || !name) return;
  if (/[\\/:*?"<>|]/.test(name)) { $('name').focus(); return; }
  if (!name.toLowerCase().endsWith('.zip')) name += '.zip';
  const level = Number($('level').querySelector('.on').dataset.v);
  const password = $('pw').value || null;
  $('pack').close();
  busy = true;
  $('fill').style.width = '0';
  status(`${name} 압축 중`, '', '', null, true);
  try {
    const out = await invoke('compress', { sources, out: where.replace(/[\\/]$/, '') + sep(where) + name, level, password });
    status('✓ 압축했습니다', out, 'ok', where);
  } catch (e) { fail('압축하지 못했습니다', e); }
  busy = false;
};

// ── 업데이트: 버튼을 눌렀을 때만 확인하고 설치한다 ──
function updateDialog(title, text, canInstall = false) {
  $('utitle').textContent = title;
  $('utext').textContent = text;
  $('ugo').hidden = !canInstall;
  if (!$('upd').open) $('upd').showModal();
}
$('update').onclick = async () => {
  if (busy) return;
  updateDialog('새 버전 확인 중', '');
  try {
    const u = await invoke('update_check');
    if (u.version) updateDialog(`새 버전 ${u.version} (현재 ${u.current})`, u.notes, true);
    else updateDialog('최신 버전입니다', `현재 ${u.current}`);
  } catch (e) { updateDialog('확인하지 못했습니다', String(e)); }
};
$('uclose').onclick = () => $('upd').close();
$('ulist').onclick = () => invoke('open_releases').catch((e) => updateDialog('열지 못했습니다', String(e)));
$('ugo').onclick = async () => {
  $('upd').close();
  busy = true;
  $('fill').style.width = '0';
  status('업데이트', '', '', null, true);
  try { await invoke('update_install'); }
  catch (e) { fail('업데이트하지 못했습니다', e); }
  busy = false;
};

// ── 끌어 놓기, 테마, 시작 ──
listen('tauri://drag-drop', ({ payload }) => {
  const paths = payload.paths || [];
  if (busy || !paths.length) return;
  if ($('pack').open) setSources(paths);
  else if (paths.length === 1 && /\.zip$/i.test(paths[0])) { if ($('status').open) $('status').close(); load(paths[0]); }
  else { openPack(); setSources(paths); }
});
const root = document.documentElement;
root.dataset.theme = localStorage.theme || (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light');
$('theme').onclick = () => { root.dataset.theme = localStorage.theme = root.dataset.theme === 'dark' ? 'light' : 'dark'; };
invoke('app_version').then((v) => { $('version').textContent = `${zip ? '· ' : ''}모두의 ZIP ${v}`; $('version').dataset.v = v; });
invoke('launch_path').then((p) => p && load(p));
