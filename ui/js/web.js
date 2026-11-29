'use strict';

let sources = null;
async function loadSources() {
  if (sources) return;
  try { sources = await invoke('search_sources'); } catch (e) { sources = []; fail(e); }
  fillSources();
}
function fillSources() {
  const sel = $('#sSource');
  const cur = sel.value;
  const adultOk = S.settings?.show_adult !== false;
  const gen = sources.filter(s => !s.adult), adult = sources.filter(s => s.adult);
  sel.innerHTML = `<optgroup label="General">${gen.map(s => `<option value="${s.key}">${esc(s.name)}</option>`).join('')}</optgroup>` +
    (adultOk && adult.length ? `<optgroup label="Adult">${adult.map(s => `<option value="${s.key}">${esc(s.name)}</option>`).join('')}</optgroup>` : '');
  if (cur && [...sel.options].some(o => o.value === cur)) sel.value = cur;
  fillOrders();
}
function fillOrders() {
  const src = sources?.find(s => s.key === $('#sSource').value);
  const o = $('#sOrder');
  o.hidden = !src?.orders?.length || src.orders.length < 2;
  o.innerHTML = (src?.orders || []).map(x => `<option value="${x}">${x[0].toUpperCase() + x.slice(1)}</option>`).join('');
}
$('#sSource').addEventListener('change', fillOrders);
RENDER.search = () => { loadSources(); };

let searchSeq = 0;
async function runSearch() {
  const q = $('#sQuery').value.trim();
  if (!q) return;
  await loadSources();
  const key = $('#sSource').value || 'ytsearch';
  const my = ++searchSeq;
  const grid = $('#sResults');
  $('#sEmpty').hidden = true;
  grid.innerHTML = Array.from({ length: 8 }, (_, i) => `<article class="card hit" style="--i:${i}"><div class="thumb"><div class="ph" style="--h:${260 + i * 12}"></div></div><div class="meta"><div class="name">Searching…</div><div class="sub"><span>&nbsp;</span></div></div></article>`).join('');
  try {
    const hits = await invoke('run_search', { key, q, limit: 24, order: $('#sOrder').hidden ? '' : $('#sOrder').value });
    if (my !== searchSeq) return;
    S.hits = hits;
    grid.innerHTML = hits.map(hitHTML).join('');
    $('#sEmpty').hidden = hits.length > 0;
    $('#sEmpty').innerHTML = '<p>No results.</p>';
  } catch (e) {
    if (my !== searchSeq) return;
    grid.innerHTML = '';
    $('#sEmpty').hidden = false;
    $('#sEmpty').innerHTML = `<p>${esc(e)}</p>`;
  }
}
function hitHTML(h, i) {
  return `<article class="card hit" data-i="${i}" style="--i:${i}">
    <div class="thumb">${h.thumbnail ? `<img src="${NET}${h.thumbnail}" alt="" loading="lazy" draggable="false">` : `<div class="ph" style="--h:${(i * 37) % 360}">${ic('globe')}</div>`}
      <div class="play">${ic('play')}</div>${h.duration ? `<span class="dur">${fmtDur(h.duration)}</span>` : ''}</div>
    <div class="meta"><div class="name" title="${esc(h.title)}">${esc(h.title)}</div>
      <div class="sub"><span>${esc(h.uploader || '')}</span><span>${h.views ? fmtNum(h.views) + ' views' : ''}</span></div></div>
    <div class="actions"><button data-h="preview" title="Preview">${ic('eye')}</button><button data-h="pull" title="Pull into vault">${ic('download')}</button></div>
  </article>`;
}
$('#searchForm').addEventListener('submit', e => { e.preventDefault(); runSearch(); });
$('#sResults').addEventListener('click', e => {
  const card = e.target.closest('.card.hit[data-i]');
  if (!card) return;
  const h = S.hits[+card.dataset.i];
  const a = e.target.closest('[data-h]')?.dataset.h;
  if (a === 'pull') return pullUrl(h.url, null, h.title);
  previewUrl(h.url, card, h.title);
});

async function previewUrl(url, fromEl, title) {
  const t = toast('Resolving stream…', 'info', 0, true);
  try {
    const info = await invoke('link_info', { url });
    t.close();
    openStream({ title: info.title || title, url: info.webpage_url || url, formats: info.formats || [], info }, fromEl);
  } catch (e) { t.done(String(e), 'err'); }
}

async function pullUrl(url, fmt = null, title = null) {
  url = String(url || '').trim();
  if (!/^https?:\/\//i.test(url)) return toast("That doesn't look like a link", 'err');
  try {
    const r = await invoke('enqueue', { urls: [url], formatId: fmt?.format_id ?? null, hasAudio: fmt ? !!fmt.has_audio : null, title });
    const n = r.queued.length;
    toast(n > 1 ? `Queued ${n} videos from the playlist` : n ? 'Queued: streaming into the vault' : 'Already in the queue', n ? 'ok' : 'info');
    updateBadge();
  } catch (e) { fail(e); }
}
$('#pullForm').addEventListener('submit', e => {
  e.preventDefault();
  pullUrl($('#pullUrl').value);
  $('#pullUrl').value = '';
});
$('#infoBtn').addEventListener('click', inspect);
async function inspect() {
  const url = $('#pullUrl').value.trim();
  if (!url) return;
  const card = $('#infoCard');
  card.hidden = false;
  card.innerHTML = '<div class="ith"></div><div><h3>Reading metadata…</h3></div>';
  try {
    const d = await invoke('link_info', { url });
    S.info = d;
    const fs = d.formats || [];
    card.innerHTML = `
      <div class="ith" id="ithPlay" style="${d.thumbnail ? `background-image:url('${NET}${d.thumbnail}')` : ''}"><div class="play">${ic('play')}</div></div>
      <div>
        <h3>${esc(d.title || url)}</h3>
        <div class="im">${[d.uploader, d.duration && fmtDur(d.duration), d.views && fmtNum(d.views) + ' views', d.source].filter(Boolean).map(x => `<span>${esc(x)}</span>`).join('')}</div>
        ${d.description ? `<div class="desc">${esc(d.description)}</div>` : ''}
        ${(d.tags || []).length ? `<div class="tags">${d.tags.slice(0, 14).map(t => `<span class="tag">${esc(t)}</span>`).join('')}</div>` : ''}
        <div class="row" style="display:flex;gap:8px;margin-bottom:12px;flex-wrap:wrap">
          <button class="btn small primary" data-pull="best" data-ic="download">Pull (best per settings)</button>
          <button class="btn small" data-pull="audio" data-ic="music">Pull audio only</button>
          <button class="btn small" data-pull="preview" data-ic="eye">Preview</button>
        </div>
        ${fs.length ? `<div class="fmt-table"><table><tr><th>Format</th><th>Res</th><th>Codecs</th><th>Size</th><th></th></tr>
          ${fs.map((f, i) => `<tr><td>${esc(f.format_id)} <small>${esc(f.ext || '')}${f.hls ? ' · HLS' : ''}</small></td><td>${f.height ? f.height + 'p' : f.has_video ? '' : 'audio'}</td>
          <td><small>${esc([f.has_video ? (f.vcodec || '').split('.')[0] : '', f.has_audio ? (f.acodec || '').split('.')[0] : ''].filter(Boolean).join(' + '))}</small></td>
          <td>${f.filesize ? fmtSize(f.filesize) : ''}</td>
          <td>${f.has_video && f.has_audio && (f.hls || ['mp4', 'webm'].includes(f.ext)) ? `<button data-fp="${i}">Preview</button>` : ''}<button data-fd="${i}">Pull</button></td></tr>`).join('')}</table></div>` : ''}
      </div>`;
    hydrateIcons(card);
  } catch (e) { card.innerHTML = `<div class="ith"></div><div><h3>Couldn't read that link</h3><p class="muted">${esc(e)}</p></div>`; }
}
$('#infoCard').addEventListener('click', e => {
  const d = S.info;
  if (!d) return;
  const url = d.webpage_url || $('#pullUrl').value.trim();
  const p = e.target.closest('[data-pull]')?.dataset.pull;
  if (p === 'best') return pullUrl(url, null, d.title);
  if (p === 'audio') return pullUrl(url, { format_id: 'ba/b', has_audio: true }, d.title);
  if (p === 'preview' || e.target.closest('#ithPlay')) return openStream({ title: d.title, url, formats: d.formats, info: d }, $('#ithPlay'));
  const fp = e.target.closest('[data-fp]');
  if (fp) {
    const f = d.formats[+fp.dataset.fp];
    openStream({ title: d.title, url, formats: d.formats, info: d }, $('#ithPlay'));
    if ($('video', plMedia)) { if (PL.hls) { PL.hls.destroy(); PL.hls = null; } playStream(freshVideo(), f); }
    return;
  }
  const fd = e.target.closest('[data-fd]');
  if (fd) pullUrl(url, d.formats[+fd.dataset.fd], d.title);
});

addEventListener('paste', e => {
  if (mode !== 'vault' || e.target.closest('input, textarea')) return;
  const text = e.clipboardData?.getData('text')?.trim();
  if (/^https?:\/\/\S+$/i.test(text || '')) { pullUrl(text); setView('pull'); }
});

const ACTIVE = ['queued', 'running'];
const STATE_LABEL = { queued: 'Queued', running: 'Running', done: 'Done', error: 'Failed', cancelled: 'Cancelled', interrupted: 'Interrupted' };
const KIND_LABEL = { download: '', clip: 'Clip', convert: 'Convert', audio: 'MP3', previews: 'Previews', rekey: 'Security', 'ytdlp-update': 'Update' };
function updateBadge() {
  const n = [...S.jobs.values()].filter(j => ACTIVE.includes(j.status)).length;
  const b = $('#dlBadge');
  b.hidden = !n;
  b.textContent = n;
}
function jobInner(j) {
  const pct = Math.max(0, Math.min(100, j.progress || 0));
  const running = j.status === 'running';
  const label = j.status === 'done' && j.kind === 'download' ? 'Secured' : STATE_LABEL[j.status] || j.status;
  const actions = [
    j.status === 'done' && j.item_id ? `<button class="job-x" data-j="open" title="Play">${ic('play')}</button>` : '',
    ['error', 'cancelled', 'interrupted'].includes(j.status) && j.kind !== 'rekey' ? `<button class="job-x" data-j="retry" title="Retry">${ic('refresh')}</button>` : '',
    ACTIVE.includes(j.status) ? `<button class="job-x" data-j="cancel" title="Cancel">${ic('x')}</button>` : `<button class="job-x" data-j="remove" title="Remove">${ic('trash')}</button>`,
  ].join('');
  return `<div class="job-top"><div class="job-title">${KIND_LABEL[j.kind] ? `<small class="pill off">${KIND_LABEL[j.kind]}</small> ` : ''}${esc(j.title || j.url || 'Working…')}</div>
      <span class="job-state">${label}</span><div class="job-actions">${actions}</div></div>
    ${j.url ? `<div class="job-url">${esc(j.url)}</div>` : '<div style="height:10px"></div>'}
    <div class="bar"><i style="--p:${j.status === 'queued' ? 0 : running && !pct ? 3 : pct}%"></i></div>
    <div class="job-foot"><span>${j.status === 'done' ? '' : pct.toFixed(1) + '%'}</span><span>${esc([j.speed, j.eta && `ETA ${j.eta}`].filter(Boolean).join(' · '))}</span></div>
    ${j.note ? `<div class="job-note">${esc(j.note)}</div>` : ''}
    ${j.error ? `<div class="job-err">${esc(j.error)}</div>` : ''}`;
}
function renderJob(j) {
  const list = $('#jobs');
  if (!list) return;
  let el = $(`.job[data-id="${j.id}"]`, list);
  if (!el) {
    el = document.createElement('div');
    el.className = 'job';
    el.dataset.id = j.id;
    list.prepend(el);
  }
  el.dataset.s = j.status;
  el.innerHTML = jobInner(j);
  $('#jobsEmpty').hidden = S.jobs.size > 0;
}
RENDER.pull = function renderPull() {
  const list = $('#jobs');
  list.innerHTML = '';
  [...S.jobs.values()].sort((a, b) => a.created - b.created).forEach(renderJob);
  $('#jobsEmpty').hidden = S.jobs.size > 0;
  updateBadge();
};
$('#jobs').addEventListener('click', async e => {
  const b = e.target.closest('[data-j]');
  if (!b) return;
  const id = b.closest('.job').dataset.id, j = S.jobs.get(id);
  try {
    if (b.dataset.j === 'cancel') await invoke('cancel_job', { id });
    if (b.dataset.j === 'retry') await invoke('retry_job', { id });
    if (b.dataset.j === 'remove') { await invoke('remove_job', { id }); S.jobs.delete(id); b.closest('.job').remove(); updateBadge(); }
    if (b.dataset.j === 'open' && j?.item_id) { if (!itemById(j.item_id)) await refreshItems(); openItem(j.item_id); }
  } catch (er) { fail(er); }
});
$('#clearDone').addEventListener('click', async () => {
  try {
    await invoke('clear_finished');
    for (const [id, j] of S.jobs) if (!ACTIVE.includes(j.status)) S.jobs.delete(id);
    RENDER.pull();
  } catch (e) { fail(e); }
});
listen('job', ({ payload: j }) => {
  if (mode !== 'vault') return;
  const prev = S.jobs.get(j.id);
  S.jobs.set(j.id, j);
  if (S.view === 'pull') renderJob(j);
  if (prev?.status !== j.status) {
    if (j.status === 'done' && j.kind === 'download') toast(`Pulled “${j.title || 'media'}” into the vault`, 'ok');
    else if (j.status === 'done' && ['clip', 'convert', 'audio'].includes(j.kind)) { toast(`${KIND_LABEL[j.kind]} finished`, 'ok'); refreshItems(); }
    else if (j.status === 'done' && j.note) toast(j.note, 'ok', 6000);
    else if (j.status === 'error') toast(j.error || 'Job failed', 'err', 7000);
  }
  updateBadge();
});
listen('jobs-changed', async () => {
  if (mode !== 'vault') return;
  (await invoke('list_jobs').catch(() => [])).forEach(j => S.jobs.set(j.id, j));
  if (S.view === 'pull') RENDER.pull();
  updateBadge();
});

RENDER.subs = async function renderSubs() {
  const subs = await invoke('list_subs').catch(e => { fail(e); return []; });
  $('#subEmpty').hidden = subs.length > 0;
  $('#subList').innerHTML = subs.map((s, i) => `<div class="sub-row" data-id="${s.id}" style="animation-delay:${i * 50}ms">
    <div class="s-main"><b>${esc(s.name)}</b><small>${esc(s.url)}</small>
      <small>${s.last_checked ? `checked ${fmtAgo(s.last_checked)} · ${s.last_found} new last time` : 'not checked yet'}</small></div>
    <label class="switch" title="Enabled"><input type="checkbox" data-s="toggle" ${s.enabled ? 'checked' : ''}><i></i></label>
    <button class="btn small" data-s="check" data-ic="refresh">Check now</button>
    <button class="job-x" data-s="ren" title="Rename">${ic('pen')}</button>
    <button class="job-x" data-s="del" title="Delete">${ic('trash')}</button></div>`).join('');
  hydrateIcons($('#subList'));
};
$('#subForm').addEventListener('submit', async e => {
  e.preventDefault();
  const url = $('#subUrl').value.trim();
  if (!url) return;
  const t = toast('Subscribing (reading the channel)…', 'info', 0, true);
  try {
    await invoke('add_sub', { url, name: $('#subName').value.trim() || null });
    $('#subUrl').value = $('#subName').value = '';
    t.done('Subscribed. Only future uploads will be pulled.', 'ok');
    RENDER.subs();
  } catch (er) { t.done(String(er), 'err'); }
});
$('#subList').addEventListener('click', async e => {
  const b = e.target.closest('[data-s]');
  if (!b || b.dataset.s === 'toggle') return;
  const id = b.closest('.sub-row').dataset.id;
  try {
    if (b.dataset.s === 'check') {
      b.disabled = true;
      const n = await invoke('check_sub_now', { id });
      toast(n ? `Queued ${n} new upload${n === 1 ? '' : 's'}` : 'Nothing new', n ? 'ok' : 'info');
    }
    if (b.dataset.s === 'ren') {
      const name = await ask({ title: 'Rename subscription', input: b.closest('.sub-row').querySelector('b').textContent, ok: 'Rename' });
      if (name) await invoke('update_sub', { id, enabled: null, name });
    }
    if (b.dataset.s === 'del') {
      if (!(await ask({ title: 'Unsubscribe?', ok: 'Unsubscribe', danger: true }))) return;
      await invoke('delete_sub', { id });
    }
    RENDER.subs();
  } catch (er) { fail(er); }
});
$('#subList').addEventListener('change', e => {
  const t = e.target.closest('[data-s="toggle"]');
  if (t) invoke('update_sub', { id: t.closest('.sub-row').dataset.id, enabled: t.checked, name: null }).catch(fail);
});
listen('subs', () => { if (S.view === 'subs') RENDER.subs(); });
