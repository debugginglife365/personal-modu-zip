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
const ARCHIVE = /\.(zip|7z|rar|alz|egg|tar|gz|tgz|xz|bz2|001|z01|cab|iso)$/i;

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
  $('table').hidden = $('path').hidden = $('all').hidden = $('none').hidden = !has;
  $('smart').disabled = $('into').disabled = !has;
  $('enc').hidden = !has || zip.kind !== 'ZIP';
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
  $('info').textContent = `${zip.kind} · 항목 ${zip.items.length.toLocaleString('ko-KR')}개${zip.hidden ? ` · 맥 부가 파일 ${zip.hidden.toLocaleString('ko-KR')}개 숨김` : ''}`;
  $('version').textContent = `· 모두의 ZIP ${$('version').dataset.v || ''}`;
  $('into').textContent = selected.size ? '선택한 것 풀기' : '폴더 골라 풀기';
}

const toggle = (key) => (selected.has(key) ? selected.delete(key) : selected.add(key));
function go(to) { folder = to; selected.clear(); anchor = null; buildRows(); render(); }

async function load(path, forced = null) {
  let password = null;
  for (;;) {
    try {
      const r = await invoke('open_zip', { path, encoding: forced, password });
      zip = { path, forced, password, ...r };
      go('');
      return true;
    } catch (e) {
      // 파일 이름까지 암호화한 7z·RAR는 목록을 보는 데도 암호가 필요하다
      if (String(e).includes('암호')) {
        password = await askPassword();
        if (password !== null) continue;
        return false;
      }
      fail('열 수 없습니다', e);
      return false;
    }
  }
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
    // Enter가 첫 번째 버튼(취소)을 누르지 않게 한다
    $('askpw').onkeydown = (e) => { if (e.key === 'Enter' && !e.isComposing) { e.preventDefault(); d.close('ok'); } };
    d.showModal();
  });
}

async function doExtract(dest, onlySelected = false) {
  if (busy || !zip) return false;
  const indices = onlySelected && selected.size ? rows.filter((r) => selected.has(r.key)).flatMap((r) => r.indices) : null;
  const locked = (indices || zip.items.map((_, i) => i)).some((i) => zip.items[i].locked);
  let password = zip.password;
  if (locked && password === null) {
    password = await askPassword();
    if (password === null) return false;
  }
  busy = true;
  $('fill').style.width = '0';
  status(`${shown(zip.path)} 푸는 중`, '', '', null, true);
  let done = false;
  try {
    const r = await invoke('extract', { path: zip.path, encoding: zip.forced, password, indices, dest });
    status(`✓ ${r.count.toLocaleString('ko-KR')}개 파일을 풀었습니다`, r.dir, 'ok', r.dir);
    done = true;
  } catch (e) { fail('풀지 못했습니다', e); }
  busy = false;
  return done;
}

$('smart').onclick = () => doExtract(null);
$('into').onclick = async () => { const d = await invoke('pick_folder'); if (d) doExtract(d, true); };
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
const chosen = (id) => $(id).querySelector('.on').dataset.v;
const EXT = /\.(zip|7z|tar\.gz|tgz)$/i;
function choose(id, value) {
  [...$(id).children].forEach((b) => b.classList.toggle('on', b.dataset.v === value));
  const format = chosen('format');
  const plain = format === 'tar.gz';
  $('pw').disabled = plain;
  [...$('split').children].forEach((b) => { b.disabled = plain; });
  if (plain) [...$('split').children].forEach((b) => b.classList.toggle('on', b.dataset.v === ''));
  $('splitmb').hidden = chosen('split') !== 'custom';
  $('pwnote').textContent = plain ? 'TAR.GZ는 암호와 분할을 지원하지 않습니다.'
    : format === '7z' ? '암호를 걸면 파일 이름도 함께 숨깁니다(AES-256).'
    : '암호를 걸면 Windows 기본 압축 풀기로는 열 수 없습니다(AES-256).';
  if ($('name').value) $('name').value = $('name').value.replace(EXT, '') + '.' + format;
}
for (const id of ['format', 'split', 'level']) {
  $(id).onclick = (e) => { if (e.target.dataset.v !== undefined) choose(id, e.target.dataset.v); };
}
async function setSources(list) {
  if (!list.length) return;
  sources = list;
  $('sources').textContent = list.length === 1 ? shown(list[0]) : `${shown(list[0])} 외 ${list.length - 1}개`;
  try {
    const out = await invoke('default_output', { sources, format: chosen('format') });
    $('name').value = fileName(out);
    where = out.slice(0, -fileName(out).length - 1);
    $('where').value = where;
  } catch (e) { fail('압축할 수 없습니다', e); }
}
function openPack() {
  sources = []; where = '';
  $('sources').textContent = '아직 없음';
  $('name').value = $('where').value = $('pw').value = $('splitmb').value = '';
  choose('format', 'zip');
  choose('split', '');
  if (!$('pack').open) $('pack').showModal();
}
async function runCompress(args, title, dir) {
  busy = true;
  $('fill').style.width = '0';
  status(`${title} 압축 중`, '', '', null, true);
  try {
    const out = await invoke('compress', args);
    status('✓ 압축했습니다', out, 'ok', dir);
  } catch (e) { fail('압축하지 못했습니다', e); }
  busy = false;
}
$('new').onclick = openPack;
$('addfiles').onclick = async () => setSources(await invoke('pick_sources', { folder: false }));
$('adddir').onclick = async () => setSources(await invoke('pick_sources', { folder: true }));
$('wherebtn').onclick = async () => { const d = await invoke('pick_folder'); if (d) $('where').value = where = d; };
$('packcancel').onclick = () => $('pack').close();
$('packgo').onclick = async () => {
  let name = $('name').value.trim();
  if (busy || !sources.length || !where || !name) return;
  if (/[\\/:*?"<>|]/.test(name)) { $('name').focus(); return; }
  const format = chosen('format');
  if (!name.toLowerCase().endsWith('.' + format)) name += '.' + format;
  let split = chosen('split');
  if (split === 'custom') split = $('splitmb').value || '0';
  const splitMb = split ? Math.floor(Number(split)) : null;
  if (splitMb !== null && !(splitMb >= 1)) { $('splitmb').focus(); return; }
  const args = {
    sources, format, splitMb,
    out: where.replace(/[\\/]$/, '') + sep(where) + name,
    level: Number(chosen('level')),
    password: (format !== 'tar.gz' && $('pw').value) || null,
  };
  $('pack').close();
  await runCompress(args, name, where);
};

// ── 탐색기 우클릭·파일 열기 ──
let launchTimer = null;
async function runLaunches() {
  if (busy) { launchTimer = setTimeout(runLaunches, 500); return; }
  const list = await invoke('take_launches');
  if (!list.length) return;
  const action = list[0][0];
  const paths = list.map((x) => x[1]);
  if (action === 'pack') { openPack(); await setSources(paths); }
  else if (action === 'compress') {
    try {
      const out = await invoke('default_output', { sources: paths, format: 'zip' });
      const dir = out.slice(0, -fileName(out).length - 1);
      await runCompress({ sources: paths, out, format: 'zip', level: 6, password: null, splitMb: null }, fileName(out), dir);
    } catch (e) { fail('압축하지 못했습니다', e); }
  } else {
    for (const path of paths) {
      if (!(await load(path)) || action === 'open') break;
      const dest = action === 'smart' ? null : await invoke('target_dir', { path, newFolder: action === 'folder' });
      if (!(await doExtract(dest))) break;
    }
  }
}
// 여러 파일을 고르면 실행이 이어서 들어오므로 잠깐 모은다
const queueLaunches = () => { clearTimeout(launchTimer); launchTimer = setTimeout(runLaunches, 700); };
listen('launch', queueLaunches);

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
  else if (paths.length === 1 && ARCHIVE.test(paths[0])) { if ($('status').open) $('status').close(); load(paths[0]); }
  else { openPack(); setSources(paths); }
});
const root = document.documentElement;
root.dataset.theme = localStorage.theme || (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light');
$('theme').onclick = () => { root.dataset.theme = localStorage.theme = root.dataset.theme === 'dark' ? 'light' : 'dark'; };
invoke('app_version').then((v) => { $('version').textContent = `${zip ? '· ' : ''}모두의 ZIP ${v}`; $('version').dataset.v = v; });
queueLaunches();
