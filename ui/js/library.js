'use strict';

const lib = { q: '', kind: '', source: '', sort: 'recent', col: null };
const selected = new Set();
const itemById = id => S.items.find(i => i.id === id);
const kindIcon = k => ({ video: 'film', image: 'image', audio: 'music' }[k] || 'file');
const clamp = (v, a, b) => Math.max(a, Math.min(b, v));

function stars(n) { return n ? `<span class="mini-stars">${'★'.repeat(n)}</span>` : ''; }

function cardHTML(it, i) {
  const thumb = it.thumb
    ? `<img src="${RES}t/${it.id}" alt="" loading="lazy" draggable="false">`
    : `<div class="ph" style="--h:${hue(it.id)}">${ic(kindIcon(it.kind))}</div>`;
  const resume = it.duration && it.position > 10 && it.position < it.duration * 0.95
    ? `<div class="resume"><i style="width:${(it.position / it.duration) * 100}%"></i></div>` : '';
  return `<article class="card ${selected.has(it.id) ? 'selected' : ''}" data-id="${it.id}" style="--i:${i}">
    <span class="sel">${ic('check')}</span>
    <div class="thumb">${thumb}${it.sb ? '<div class="scrub"></div><i class="scrub-bar"></i>' : ''}
      ${it.kind === 'video' || it.kind === 'audio' ? `<div class="play">${ic('play')}</div>` : ''}
      ${it.duration ? `<span class="dur">${fmtDur(it.duration)}</span>` : ''}
      <span class="kind">${esc(it.source && it.source !== 'local' ? it.source : it.kind)}</span>
      ${it.favorite ? `<span class="favmark">${ic('star')}</span>` : ''}${resume}
    </div>
    <div class="meta"><div class="name" title="${esc(it.name)}">${esc(it.name)}</div>
      <div class="sub"><span>${fmtSize(it.size)}</span><span>${fmtDate(it.added)}</span>${it.watch_count ? `<span>${it.watch_count}× played</span>` : ''}${stars(it.rating)}</div></div>
    <div class="actions">
      <button data-a="fav" title="Favorite" class="${it.favorite ? 'on' : ''}">${ic('star')}</button>
      <button data-a="col" title="Add to collection">${ic('folder')}</button>
      <button data-a="ren" title="Rename">${ic('pen')}</button>
      <button data-a="exp" title="Export decrypted copy">${ic('export')}</button>
      <button data-a="del" title="Delete">${ic('trash')}</button>
    </div>
  </article>`;
}

function patchCards(it) {
  $$(`.card[data-id="${it.id}"]`).forEach(old => {
    const tpl = document.createElement('template');
    tpl.innerHTML = cardHTML(it, 0).trim();
    const el = tpl.content.firstElementChild;
    el.classList.add('no-anim');
    old.replaceWith(el);
  });
}

RENDER.home = function renderHome() {
  const its = S.items;
  const decoy = S.kind === 'decoy';
  $('#homeTitle').textContent = 'Welcome back';
  $('#homeSub').textContent = its.length ? `${its.length} items, encrypted at rest and decrypted only in memory.` : 'Nothing here yet.';
  const hours = its.reduce((s, i) => s + (i.duration || 0), 0) / 3600;
  const tiles = [
    [its.length, 'items'], [fmtSize(its.reduce((s, i) => s + i.size, 0)), 'encrypted'],
    [hours >= 1 ? `${hours.toFixed(1)} h` : hours * 60 >= 1 ? `${Math.round(hours * 60)} min` : `${Math.round(hours * 3600)} s`, 'of media'],
    [its.reduce((s, i) => s + (i.watch_count || 0), 0), 'plays'], [its.filter(i => i.favorite).length, 'favorites'],
  ];
  $('#homeStats').innerHTML = its.length ? tiles.map(([b, s], i) => `<div class="stat" style="--i:${i}"><b>${esc(b)}</b><small>${s}</small></div>`).join('') : '';
  const shelf = (id, list) => {
    const el = $(id);
    el.hidden = !list.length;
    $('.row', el).innerHTML = list.map(cardHTML).join('');
  };
  shelf('#shelfContinue', its.filter(i => i.duration && i.position > 10 && i.position < i.duration * 0.95).sort((a, b) => (b.last_watched || 0) - (a.last_watched || 0)).slice(0, 14));
  shelf('#shelfRecent', [...its].sort((a, b) => b.added - a.added).slice(0, 14));
  shelf('#shelfFav', its.filter(i => i.favorite).slice(0, 14));
  $('#homeEmpty').hidden = its.length > 0;
  void decoy;
};

function filteredItems() {
  let list = S.items.slice();
  if (lib.col) {
    const c = S.collections.find(c => c.id === lib.col);
    const set = new Set(c ? c.items : []);
    list = list.filter(i => set.has(i.id));
  }
  if (lib.kind === 'fav') list = list.filter(i => i.favorite);
  else if (lib.kind) list = list.filter(i => i.kind === lib.kind);
  if (lib.source) list = list.filter(i => (i.source || 'local') === lib.source);
  if (lib.q) {
    const words = lib.q.toLowerCase().split(/\s+/).filter(Boolean);
    list = list.filter(i => {
      const hay = `${i.name} ${(i.tags || []).join(' ')} ${i.description || ''} ${i.uploader || ''}`.toLowerCase();
      return words.every(w => hay.includes(w));
    });
  }
  const by = {
    name: (a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }),
    size: (a, b) => b.size - a.size,
    duration: (a, b) => (b.duration || 0) - (a.duration || 0),
    rating: (a, b) => (b.rating || 0) - (a.rating || 0) || b.added - a.added,
    plays: (a, b) => (b.watch_count || 0) - (a.watch_count || 0),
    watched: (a, b) => (b.last_watched || 0) - (a.last_watched || 0),
    recent: (a, b) => b.added - a.added,
  };
  return list.sort(by[lib.sort] || by.recent);
}

RENDER.library = function renderLibrary() {
  const sources = [...new Set(S.items.map(i => i.source || 'local'))].sort();
  const fs = $('#fSource');
  const cur = lib.source;
  fs.innerHTML = '<option value="">All sources</option>' + sources.map(s => `<option value="${esc(s)}">${esc(s)}</option>`).join('');
  fs.value = sources.includes(cur) ? cur : '';
  const list = filteredItems();
  const g = $('#grid');
  g.classList.toggle('list', S.settings?.view_mode === 'list');
  g.innerHTML = list.map(cardHTML).join('');
  const total = list.reduce((s, i) => s + i.size, 0);
  const col = lib.col && S.collections.find(c => c.id === lib.col);
  $('#libTitle').textContent = col ? col.name : 'Library';
  $('#libSub').textContent = `${list.length} item${list.length === 1 ? '' : 's'} · ${fmtSize(total)} · decrypted on the fly, never written to disk`;
  $('#libEmpty').hidden = list.length > 0;
  const chip = $('#colChip');
  chip.hidden = !col;
  if (col) { chip.innerHTML = `${ic('folder')} ${esc(col.name)} <button title="Leave collection">${ic('x')}</button>`; }
  $$('#viewSeg button').forEach(b => b.classList.toggle('on', b.dataset.mode === (S.settings?.view_mode || 'grid')));
  renderBulk();
};

$('#search').addEventListener('input', e => { lib.q = e.target.value.trim(); RENDER.library(); });
$('#fSource').addEventListener('change', e => { lib.source = e.target.value; RENDER.library(); });
$('#fSort').addEventListener('change', e => { lib.sort = e.target.value; RENDER.library(); });
$('#kindChips').addEventListener('click', e => {
  if (e.target.closest('#colChip button')) { lib.col = null; return RENDER.library(); }
  const c = e.target.closest('.chip[data-kind]');
  if (!c) return;
  lib.kind = c.dataset.kind;
  $$('#kindChips .chip[data-kind]').forEach(x => x.classList.toggle('on', x === c));
  RENDER.library();
});
$('#viewSeg').addEventListener('click', e => { const b = e.target.closest('button'); if (b) setViewMode(b.dataset.mode); });
async function setViewMode(m) {
  if (!S.settings) return;
  S.settings.view_mode = m;
  invoke('set_settings', { settings: S.settings }).catch(fail);
  if (S.view !== 'library') setView('library'); else RENDER.library();
}

function bindCards(container) {
  container.addEventListener('pointermove', e => {
    const card = e.target.closest('.card');
    if (!card) return;
    const r = card.getBoundingClientRect();
    const px = (e.clientX - r.left) / r.width, py = (e.clientY - r.top) / r.height;
    card.style.setProperty('--mx', `${px * 100}%`);
    card.style.setProperty('--my', `${py * 100}%`);
    if (!container.classList.contains('list')) {
      card.style.setProperty('--rx', `${(0.5 - py) * 9}deg`);
      card.style.setProperty('--ry', `${(px - 0.5) * 12}deg`);
    }
    scrub(card, e);
  });
  container.addEventListener('pointerout', e => {
    const card = e.target.closest('.card');
    if (card && !card.contains(e.relatedTarget)) {
      card.style.setProperty('--rx', '0deg');
      card.style.setProperty('--ry', '0deg');
      card.classList.remove('scrubbing');
    }
  });
  container.addEventListener('click', async e => {
    const card = e.target.closest('.card');
    if (!card || card.classList.contains('hit')) return;
    const it = itemById(card.dataset.id);
    if (!it) return;
    const a = e.target.closest('[data-a]')?.dataset.a;
    if (!a && (e.ctrlKey || e.metaKey || e.shiftKey)) return toggleSelect(it.id);
    if (!a) {
      if (selected.size) return toggleSelect(it.id);
      return openItem(it.id, card);
    }
    if (a === 'fav') return updateItem(it.id, { favorite: !it.favorite });
    if (a === 'col') return addToCollection([it.id]);
    if (a === 'ren') return renameItem(it);
    if (a === 'exp') return exportItem(it);
    if (a === 'del') return deleteItems([it.id]);
  });
}
bindCards($('#grid'));
$$('.shelf .row').forEach(bindCards);

function scrub(card, e) {
  const it = itemById(card.dataset.id);
  if (!it?.sb) return;
  const th = $('.thumb', card), r = th.getBoundingClientRect();
  if (e.clientY > r.bottom || e.clientY < r.top) { card.classList.remove('scrubbing'); return; }
  const p = clamp((e.clientX - r.left) / r.width, 0, 0.999);
  const sb = it.sb, idx = Math.floor(p * sb.count), col = idx % sb.cols, row = Math.floor(idx / sb.cols);
  const el = $('.scrub', th);
  if (!el.dataset.on) {
    el.dataset.on = 1;
    el.style.backgroundImage = `url("${RES}s/${it.id}")`;
    el.style.backgroundSize = `${sb.cols * 100}% ${sb.rows * 100}%`;
  }
  el.style.backgroundPosition = `${sb.cols > 1 ? (col / (sb.cols - 1)) * 100 : 0}% ${sb.rows > 1 ? (row / (sb.rows - 1)) * 100 : 0}%`;
  $('.scrub-bar', th).style.width = `${p * 100}%`;
  card.classList.add('scrubbing');
}

function toggleSelect(id) {
  selected.has(id) ? selected.delete(id) : selected.add(id);
  $$(`.card[data-id="${id}"]`).forEach(c => c.classList.toggle('selected', selected.has(id)));
  renderBulk();
}
function renderBulk() {
  const b = $('#bulk');
  b.hidden = !selected.size || S.view !== 'library';
  $('#bulkCount').textContent = `${selected.size} selected`;
}
$('#bulk').addEventListener('click', async e => {
  const a = e.target.closest('[data-bulk]')?.dataset.bulk;
  const ids = [...selected];
  if (a === 'clear') { selected.clear(); return RENDER.library(); }
  if (a === 'fav') { for (const id of ids) await updateItem(id, { favorite: true }, true); selected.clear(); RENDER.library(); }
  if (a === 'col') { if (await addToCollection(ids)) { selected.clear(); RENDER.library(); } }
  if (a === 'del') { if (await deleteItems(ids)) selected.clear(); renderBulk(); }
});

async function updateItem(id, patch, quiet = false) {
  try {
    const up = await invoke('update_item', { id, patch });
    const i = S.items.findIndex(x => x.id === id);
    if (i >= 0) S.items[i] = up;
    if (!quiet) {
      if (S.view === 'library' && lib.kind === 'fav' && patch.favorite === false) RENDER.library(); else patchCards(up);
      if (typeof onItemUpdated === 'function') onItemUpdated(up);
    }
    return up;
  } catch (e) { fail(e); }
}
async function renameItem(it) {
  const name = await ask({ title: 'Rename', input: it.name, ok: 'Rename' });
  if (name && name !== it.name) updateItem(it.id, { name });
}
async function exportItem(it) {
  const ok = await ask({ title: 'Export a decrypted copy?', text: 'The copy is saved in the clear wherever you choose, outside the vault. Delete it when you are done.', ok: 'Choose location' });
  if (!ok) return;
  const dest = await T.dialog.save({ defaultPath: it.name, title: 'Export decrypted copy' });
  if (!dest) return;
  const t = toast('Decrypting…', 'info', 0, true);
  try { await invoke('export_item', { id: it.id, dest }); t.done(`Exported “${it.name}”`, 'ok'); }
  catch (e) { t.done(String(e), 'err'); }
}
async function deleteItems(ids) {
  const one = ids.length === 1 ? itemById(ids[0]) : null;
  const ok = await ask({ title: 'Delete forever?', text: one ? `“${one.name}” will be destroyed. There's no undo.` : `${ids.length} items will be destroyed. There's no undo.`, ok: 'Delete', danger: true });
  if (!ok) return false;
  try {
    await invoke('delete_items', { ids });
    $$('.card').filter(c => ids.includes(c.dataset.id)).forEach(c => c.classList.add('removing'));
    await sleep(420);
    S.items = S.items.filter(i => !ids.includes(i.id));
    S.collections.forEach(c => (c.items = c.items.filter(x => !ids.includes(x))));
    ids.forEach(id => selected.delete(id));
    renderCurrent(); renderMeter();
    return true;
  } catch (e) { fail(e); return false; }
}

async function addToCollection(ids) {
  const d = $('#dialog');
  return new Promise(res => {
    d.innerHTML = `<div class="backdrop"></div><div class="box"><h3>Add ${ids.length > 1 ? `${ids.length} items` : 'to collection'}</h3>
      <div class="tags">${S.collections.map(c => `<button class="chip" data-c="${c.id}">${esc(c.name)} · ${c.items.length}</button>`).join('') || '<p>No collections yet.</p>'}</div>
      <label class="field"><input id="newColIn" placeholder="…or create a new one" spellcheck="false"></label>
      <div class="row"><button class="btn" data-r="0">Cancel</button><button class="btn primary" data-r="1">Create &amp; add</button></div></div>`;
    d.hidden = false;
    const done = v => { dialogClose = null; d.hidden = true; d.innerHTML = ''; res(v); };
    dialogClose = () => done(false);
    const add = async cid => {
      try {
        const c = await invoke('update_collection', { id: cid, name: null, add: ids, remove: [] });
        const i = S.collections.findIndex(x => x.id === cid);
        if (i >= 0) S.collections[i] = c;
        toast(`Added to “${c.name}”`, 'ok');
        done(true);
      } catch (e) { fail(e); }
    };
    d.onclick = async e => {
      const c = e.target.closest('[data-c]');
      if (c) return add(c.dataset.c);
      const r = e.target.closest('[data-r]');
      if (r?.dataset.r === '0' || e.target.classList.contains('backdrop')) return done(false);
      if (r?.dataset.r === '1') {
        const name = $('#newColIn').value.trim();
        if (!name) return toast('Type a name', 'err');
        try { const col = await invoke('create_collection', { name }); S.collections.push(col); add(col.id); } catch (er) { fail(er); }
      }
    };
  });
}

RENDER.collections = function renderCollections() {
  const g = $('#colGrid');
  if (!S.collections.length) { g.innerHTML = '<div class="empty small"><p>No collections yet.</p></div>'; return; }
  g.innerHTML = S.collections.map((c, i) => {
    const covers = c.items.map(itemById).filter(x => x?.thumb).slice(0, 4);
    const tiles = Array.from({ length: 4 }, (_, k) => covers[k] ? `<div style="background-image:url('${RES}t/${covers[k].id}')"></div>` : '<div></div>').join('');
    return `<div class="col-card" data-col="${c.id}" style="--i:${i}"><div class="col-mosaic">${tiles}</div>
      <div class="meta"><div class="name">${esc(c.name)}</div><small>${c.items.length}</small>
      <button class="col-x" data-x="ren" title="Rename">${ic('pen')}</button><button class="col-x" data-x="del" title="Delete collection">${ic('trash')}</button></div></div>`;
  }).join('');
};
$('#colGrid').addEventListener('click', async e => {
  const card = e.target.closest('.col-card');
  if (!card) return;
  const c = S.collections.find(x => x.id === card.dataset.col);
  const x = e.target.closest('[data-x]')?.dataset.x;
  if (x === 'del') {
    if (!(await ask({ title: `Delete “${c.name}”?`, text: 'Only the collection is removed. Its items stay in the vault.', ok: 'Delete', danger: true }))) return;
    await invoke('delete_collection', { id: c.id }).catch(fail);
    S.collections = S.collections.filter(y => y.id !== c.id);
    return RENDER.collections();
  }
  if (x === 'ren') {
    const name = await ask({ title: 'Rename collection', input: c.name, ok: 'Rename' });
    if (!name) return;
    Object.assign(c, await invoke('update_collection', { id: c.id, name, add: [], remove: [] }).catch(fail));
    return RENDER.collections();
  }
  lib.col = c.id;
  setView('library');
});
$('#newCol').addEventListener('click', async () => {
  const name = await ask({ title: 'New collection', input: '', ok: 'Create' });
  if (!name) return;
  try { S.collections.push(await invoke('create_collection', { name })); RENDER.collections(); } catch (e) { fail(e); }
});

let importToast = null;
async function importPaths(paths) {
  if (!paths?.length || mode !== 'vault') return;
  importToast = toast('Encrypting…', 'info', 0, true);
  try {
    const r = await invoke('import_files', { paths });
    const n = r.items.length;
    importToast.done(n ? `Locked ${n} file${n === 1 ? '' : 's'} into the vault` : 'Nothing imported', n ? 'ok' : 'err');
    r.errors.slice(0, 3).forEach(m => toast(m, 'err', 6000));
    await refreshItems();
  } catch (e) { importToast.done(String(e), 'err'); }
  importToast = null;
}
listen('ingest', ({ payload: p }) => {
  if (!importToast) return;
  importToast.set(`Encrypting ${p.i + 1} of ${p.count}`, p.name, p.total ? (p.done / p.total) * 100 : 100);
});
async function pickImport() {
  const sel = await T.dialog.open({ multiple: true, title: 'Add to vault' });
  if (sel) importPaths(Array.isArray(sel) ? sel : [sel]);
}
$('#importBtn').addEventListener('click', pickImport);
T.webviewWindow.getCurrentWebviewWindow().onDragDropEvent(e => {
  const dz = $('#dropzone'), t = e.payload.type;
  if (mode !== 'vault' || busy) return;
  if (t === 'enter' || t === 'over') dz.classList.add('on');
  else if (t === 'leave') dz.classList.remove('on');
  else if (t === 'drop') { dz.classList.remove('on'); importPaths(e.payload.paths); }
});
listen('library', () => refreshItems());
