'use strict';

const PL = { open: false, list: [], idx: 0, item: null, stream: null, media: null, hls: null, a: null, b: null, played: false, saveT: 0, fs: false };
const plStage = $('#plStage'), plMedia = $('#plMedia');
const SPEEDS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 3];

function isPlaying() { return PL.open && PL.media && !PL.media.paused; }

function openItem(id, fromEl) {
  const container = fromEl?.closest('.grid, .row');
  const ids = container ? $$('.card', container).map(c => c.dataset.id) : [id];
  PL.list = ids.map(itemById).filter(Boolean);
  if (!PL.list.length) PL.list = [itemById(id)].filter(Boolean);
  PL.idx = Math.max(0, PL.list.findIndex(i => i.id === id));
  PL.stream = null;
  showPlayer(fromEl);
}

function openStream(st, fromEl) {
  PL.stream = st;
  PL.list = [];
  PL.idx = 0;
  showPlayer(fromEl);
}

function showPlayer(fromEl) {
  const p = $('#player');
  p.hidden = false;
  PL.open = true;
  $('.backdrop', p).animate([{ opacity: 0 }, { opacity: 1 }], { duration: 350 });
  $('.pl-top', p).animate([{ opacity: 0, transform: 'translateY(-20px)' }, { opacity: 1, transform: 'none' }], { duration: 600, delay: 120, easing: OUT, fill: 'backwards' });
  load();
  const to = plStage.getBoundingClientRect();
  if (fromEl) {
    const fr = fromEl.getBoundingClientRect();
    plStage.animate([
      { transform: `translate(${fr.left - to.left}px, ${fr.top - to.top}px) scale(${fr.width / to.width}, ${fr.height / to.height})`, borderRadius: '60px', opacity: 0.4 },
      { transform: 'none', borderRadius: '18px', opacity: 1 },
    ], { duration: 700, easing: SPRING });
  } else {
    plStage.animate([{ opacity: 0, transform: 'scale(.95)' }, { opacity: 1, transform: 'none' }], { duration: 420, easing: OUT });
  }
}

function teardownMedia() {
  savePosition();
  if (PL.hls) { PL.hls.destroy(); PL.hls = null; }
  $$('video,audio', plMedia).forEach(m => { m.pause(); m.removeAttribute('src'); m.load(); });
  plMedia.innerHTML = '';
  PL.media = null;
}

function load() {
  teardownMedia();
  PL.a = PL.b = null;
  PL.played = false;
  updateAB();
  const it = PL.stream ? null : PL.list[PL.idx];
  PL.item = it;
  $('#plPull').hidden = !PL.stream;
  $('#plExport').hidden = $('#plFav').hidden = $('#plCol').hidden = $('#plStars').hidden = !it;
  $('#cShot').hidden = $('#cTools').hidden = !it || it.kind !== 'video';
  $('#plPrev').hidden = $('#plNext').hidden = PL.list.length < 2;
  $('#plTools').hidden = true;
  $('#qWrap').hidden = !PL.stream;

  let kind, src;
  if (PL.stream) {
    kind = 'video';
    $('#plTitle').textContent = PL.stream.title || PL.stream.url;
    $('#plMeta').textContent = [PL.stream.info?.uploader, PL.stream.info?.duration && fmtDur(PL.stream.info.duration), 'web preview through the proxy'].filter(Boolean).join(' · ');
  } else {
    kind = it.kind;
    src = `${RES}f/${it.id}`;
    $('#plTitle').textContent = it.name;
    $('#plMeta').textContent = [it.kind, fmtSize(it.size), it.duration && fmtDur(it.duration), it.width && `${it.width}×${it.height}`, PL.list.length > 1 && `${PL.idx + 1} / ${PL.list.length}`].filter(Boolean).join(' · ');
    $('#plFav').classList.toggle('on', it.favorite);
    renderStars(it.rating);
  }
  plStage.classList.toggle('still', kind === 'image' || kind === 'file');

  if (kind === 'image') {
    plMedia.innerHTML = `<img src="${src}" alt="">`;
  } else if (kind === 'file') {
    plMedia.innerHTML = `<div class="nopreview">${ic('file')}<div>No preview for this file type.</div><button class="btn" id="npExport" data-ic="export">Export decrypted copy</button></div>`;
    hydrateIcons(plMedia);
    $('#npExport').onclick = () => exportItem(it);
  } else if (kind === 'audio') {
    plMedia.innerHTML = `<div class="audio">${it.thumb ? `<img class="art" src="${RES}t/${it.id}" alt="">` : `<div class="art ph" style="--h:${hue(it.id)}">${ic('music')}</div>`}<audio preload="metadata"></audio></div>`;
    const a = $('audio', plMedia);
    bindMedia(a, null);
    attachVault(a, it);
  } else {
    plMedia.innerHTML = '<video playsinline preload="metadata" crossorigin="anonymous"></video>';
    const v = $('video', plMedia);
    if (PL.stream) playStream(v, pickFormat(PL.stream.formats));
    else { bindMedia(v, null); attachVault(v, it); }
  }
  renderInfo();
  showControls();
}

async function attachVault(m, it) {
  const direct = () => { m.src = `${RES}f/${it.id}`; m.play().catch(() => {}); };
  if (!(window.Hls && Hls.isSupported()) || !/^(video|audio)\/mp4$/.test(it.mime)) return direct();
  try {
    const r = await fetch(`${RES}m/${it.id}`);
    if (!r.ok) return PL.media === m && direct();
    if (PL.media !== m) return;
    const h = new Hls({ enableWorker: true, maxBufferLength: 30, maxMaxBufferLength: 120, startPosition: it.position > 10 && it.duration && it.position < it.duration * 0.95 ? it.position : -1 });
    PL.hls = h;
    h.on(Hls.Events.ERROR, (_, d) => {
      if (!d.fatal || PL.hls !== h) return;
      console.warn('vault hls fallback', d.details);
      h.destroy();
      PL.hls = null;
      direct();
    });
    h.loadSource(`${RES}m/${it.id}`);
    h.attachMedia(m);
    m.play().catch(() => {});
  } catch { if (PL.media === m) direct(); }
}

function playableFormats(formats) {
  const ok = (formats || []).filter(f => f.has_video && (f.hls || (f.has_audio && ['mp4', 'webm', 'm4v'].includes(f.ext))));
  const score = f => ((f.height || 0) <= 1080 ? 100000 : 0) + (f.has_audio ? 10000 : 0) + (f.height || 0);
  return ok.sort((a, b) => score(b) - score(a));
}
function pickFormat(formats) {
  return playableFormats(formats)[0] || (formats || []).find(f => f.hls) || null;
}

function playStream(v, f) {
  if (!f) return streamDead('No previewable format: this site only serves separate audio and video tracks.');
  PL.stream.cur = f.format_id;
  PL.stream.tried ??= new Set();
  const url = NET + f.stream;
  const at = PL.media?.currentTime || 0;
  bindMedia(v, null);
  if (f.hls && window.Hls && Hls.isSupported()) {
    PL.hls = new Hls({ enableWorker: true, maxBufferLength: 30, manifestLoadingMaxRetry: 1, levelLoadingMaxRetry: 2 });
    PL.hls.loadSource(url);
    PL.hls.attachMedia(v);
    PL.hls.on(Hls.Events.ERROR, (_, d) => {
      if (!d.fatal) return;
      const code = d.response?.code;
      streamFailed(f, `${d.details}${code ? ` · HTTP ${code}` : ''}`, typeof d.response?.text === 'string' ? d.response.text : '');
    });
  } else {
    v.addEventListener('error', () => streamFailed(f, `media error ${v.error?.code || ''}`, ''), { once: true });
    v.src = url;
  }
  if (at) v.addEventListener('loadedmetadata', () => (v.currentTime = at), { once: true });
  v.play().catch(() => {});
  renderQualityMenu();
}

async function streamFailed(f, why, detail) {
  const st = PL.stream;
  if (!st || !PL.open) return;
  st.tried.add(f.format_id);
  if (PL.hls) { PL.hls.destroy(); PL.hls = null; }
  const next = playableFormats(st.formats).find(x => !st.tried.has(x.format_id));
  if (next) {
    toast(`Format ${f.format_id} failed (${why}). Trying ${next.height ? next.height + 'p' : next.format_id}…`, 'info', 2500);
    return playStream(freshVideo(), next);
  }
  if (!st.refreshed) {
    st.refreshed = true;
    toast('Refreshing the link (stream URLs expire)…', 'info', 2500);
    try {
      const info = await invoke('link_info', { url: st.url });
      if (!PL.open || PL.stream !== st) return;
      st.formats = info.formats || [];
      st.tried = new Set();
      return playStream(freshVideo(), pickFormat(st.formats));
    } catch (e) { detail = String(e); }
  }
  const tor = S.settings?.use_tor || S.settings?.use_proxy;
  streamDead(`Couldn't preview this (${why}).`, detail, tor ? 'Tor/proxy is on, and many video CDNs block Tor exits. Try Settings → Test route, or turn Tor off for previews.' : '');
}
function freshVideo() {
  plMedia.innerHTML = '<video playsinline preload="metadata" crossorigin="anonymous"></video>';
  return $('video', plMedia);
}
function streamDead(msg, detail = '', hint = '') {
  plMedia.innerHTML = `<div class="nopreview">${ic('film')}<div><b>${esc(msg)}</b>${detail ? `<br><small>${esc(detail.slice(0, 200))}</small>` : ''}${hint ? `<br><br>${esc(hint)}` : ''}</div>
    ${PL.stream ? '<button class="btn primary" id="npPull" data-ic="download">Pull it into the vault instead</button>' : ''}</div>`;
  hydrateIcons(plMedia);
  $('#npPull')?.addEventListener('click', () => $('#plPull').click());
}

function bindMedia(m, src) {
  PL.media = m;
  m.volume = S.settings?.volume ?? 1;
  m.playbackRate = S.settings?.speed ?? 1;
  $('#cSpeed').textContent = `${m.playbackRate}×`;
  $('#cVol').value = m.volume;
  m.addEventListener('loadedmetadata', () => {
    const it = PL.item;
    if (it && it.position > 10 && m.duration && it.position < m.duration * 0.95) m.currentTime = it.position;
    tick();
  });
  m.addEventListener('timeupdate', tick);
  m.addEventListener('progress', tick);
  m.addEventListener('play', () => {
    setPlayIcon();
    if (PL.item && !PL.played) {
      PL.played = true;
      invoke('mark_played', { id: PL.item.id }).then(up => { const i = S.items.findIndex(x => x.id === up.id); if (i >= 0) S.items[i] = up; }).catch(() => {});
    }
  });
  m.addEventListener('pause', () => { setPlayIcon(); savePosition(); showControls(); });
  m.addEventListener('ended', () => {
    if (PL.item) { PL.item.position = 0; invoke('save_position', { id: PL.item.id, position: 0 }).catch(() => {}); }
    if (S.settings?.autoplay_next && PL.list.length > 1 && PL.idx < PL.list.length - 1) step(1);
  });
  m.addEventListener('error', () => {
    if (PL.stream) return;
    plMedia.insertAdjacentHTML('beforeend', `<div class="nopreview">${ic('film')}<div>The built-in player can't decode this format.<br>Use the tools panel → Convert to MP4, or export it.</div></div>`);
  }, { once: true });
  if (src) { m.src = src; m.play().catch(() => {}); }
}

function savePosition() {
  const m = PL.media, it = PL.item;
  if (!m || !it || !isFinite(m.currentTime) || m.currentTime < 1) return;
  it.position = m.currentTime;
  const s = S.items.find(x => x.id === it.id);
  if (s) s.position = m.currentTime;
  invoke('save_position', { id: it.id, position: m.currentTime }).catch(() => {});
}
setInterval(() => { if (isPlaying()) savePosition(); }, 5000);

async function closePlayer(instant = false) {
  if (!PL.open) return;
  PL.open = false;
  if (PL.fs) toggleFs(false);
  const p = $('#player');
  if (!instant) {
    plStage.animate([{ opacity: 1, transform: 'none' }, { opacity: 0, transform: 'scale(.92)' }], { duration: 220, easing: 'ease-in', fill: 'forwards' });
    await $('.backdrop', p).animate([{ opacity: 1 }, { opacity: 0 }], { duration: 260, fill: 'forwards' }).finished;
  }
  teardownMedia();
  p.hidden = true;
  $('#plInfo').hidden = true;
  p.getAnimations({ subtree: true }).forEach(a => a.cancel());
  if (mode === 'vault' && ['home', 'library'].includes(S.view)) renderCurrent();
}

function step(d) {
  if (PL.list.length < 2) return;
  savePosition();
  PL.idx = (PL.idx + d + PL.list.length) % PL.list.length;
  load();
  plStage.animate([{ opacity: 0, transform: `translateX(${d * 40}px)` }, { opacity: 1, transform: 'none' }], { duration: 380, easing: OUT });
}

function setPlayIcon() {
  const b = $('#cPlay');
  b.innerHTML = ic(PL.media && !PL.media.paused ? 'pause' : 'play');
}
function togglePlay() {
  const m = PL.media;
  if (!m) return;
  m.paused ? m.play().catch(() => {}) : m.pause();
  pulse(m.paused ? 'pause' : 'play');
}
function pulse(icon, text) {
  const f = $('#plFlash');
  f.innerHTML = text ? `<span>${esc(text)}</span>` : ic(icon);
  f.animate([{ opacity: 0.9, transform: 'scale(.7)' }, { opacity: 0, transform: 'scale(1.4)' }], { duration: 550, easing: OUT });
}
function seekBy(s) {
  const m = PL.media;
  if (!m) return;
  m.currentTime = clamp(m.currentTime + s, 0, m.duration || 0);
  pulse(null, `${s > 0 ? '+' : ''}${s}s`);
}
function tick() {
  const m = PL.media;
  if (!m) return;
  const d = m.duration;
  const has = isFinite(d) && d > 0;
  $('#plProg').style.width = has ? `${(m.currentTime / d) * 100}%` : '0';
  $('#plKnob').style.left = has ? `${(m.currentTime / d) * 100}%` : '0';
  if (has && m.buffered.length) $('#plBuf').style.width = `${(m.buffered.end(m.buffered.length - 1) / d) * 100}%`;
  $('#cTime').textContent = `${fmtDur(m.currentTime)} / ${has ? fmtDur(d) : '–:––'}`;
  if (PL.a != null && PL.b != null && m.currentTime >= PL.b) m.currentTime = PL.a;
}

const seekEl = $('#plSeek');
function seekFrac(e) { const r = seekEl.getBoundingClientRect(); return clamp((e.clientX - r.left) / r.width, 0, 1); }
seekEl.addEventListener('pointerdown', e => {
  if (!PL.media?.duration) return;
  seekEl.setPointerCapture(e.pointerId);
  seekEl.classList.add('drag');
  PL.media.currentTime = seekFrac(e) * PL.media.duration;
});
seekEl.addEventListener('pointermove', e => {
  const m = PL.media;
  if (!m?.duration) return;
  const f = seekFrac(e), t = f * m.duration;
  if (seekEl.classList.contains('drag')) m.currentTime = t;
  const tip = $('#plTip');
  tip.style.left = `${f * 100}%`;
  $('#plTipT').textContent = fmtDur(t);
  const sb = PL.item?.sb, sbEl = $('#plTipSb');
  if (sb) {
    const w = 168, h = Math.round(w * sb.tile_h / sb.tile_w);
    const idx = Math.min(sb.count - 1, Math.floor(t / sb.interval)), col = idx % sb.cols, row = Math.floor(idx / sb.cols);
    sbEl.style.display = 'block';
    sbEl.style.width = `${w}px`; sbEl.style.height = `${h}px`;
    sbEl.style.backgroundImage = `url("${RES}s/${PL.item.id}")`;
    sbEl.style.backgroundSize = `${sb.cols * w}px ${sb.rows * h}px`;
    sbEl.style.backgroundPosition = `-${col * w}px -${row * h}px`;
  } else sbEl.style.display = 'none';
});
seekEl.addEventListener('pointerup', e => { seekEl.classList.remove('drag'); seekEl.releasePointerCapture(e.pointerId); });

$('#cPlay').addEventListener('click', togglePlay);
$('#cBack').addEventListener('click', () => seekBy(-10));
$('#cFwd').addEventListener('click', () => seekBy(10));
$('#cMute').addEventListener('click', () => { if (PL.media) { PL.media.muted = !PL.media.muted; $('#cMute').innerHTML = ic(PL.media.muted ? 'mute' : 'volume'); } });
$('#cVol').addEventListener('input', e => {
  if (!PL.media) return;
  PL.media.volume = +e.target.value;
  PL.media.muted = false;
  $('#cMute').innerHTML = ic(PL.media.volume ? 'volume' : 'mute');
});
$('#cVol').addEventListener('change', e => { if (S.settings) { S.settings.volume = +e.target.value; invoke('set_settings', { settings: S.settings }).catch(() => {}); } });

function menu(btn, box, items, onPick) {
  box.innerHTML = items.map(([v, label, on]) => `<button data-v="${esc(v)}" class="${on ? 'on' : ''}">${esc(label)}</button>`).join('');
  box.hidden = !box.hidden;
  box.onclick = e => { const b = e.target.closest('button'); if (b) { onPick(b.dataset.v); box.hidden = true; } };
}
$('#cSpeed').addEventListener('click', () => {
  const m = PL.media;
  if (!m) return;
  menu($('#cSpeed'), $('#mSpeed'), SPEEDS.map(s => [s, `${s}× speed`, s === m.playbackRate]).reverse(), v => {
    m.playbackRate = +v;
    $('#cSpeed').textContent = `${v}×`;
    if (S.settings) { S.settings.speed = +v; invoke('set_settings', { settings: S.settings }).catch(() => {}); }
  });
});
function renderQualityMenu() {
  const cur = PL.stream?.formats.find(f => f.format_id === PL.stream.cur);
  $('#cQual').textContent = cur ? (cur.height ? `${cur.height}p` : cur.format_id) : 'Auto';
}
$('#cQual').addEventListener('click', () => {
  if (!PL.stream) return;
  const playable = playableFormats(PL.stream.formats);
  menu($('#cQual'), $('#mQual'), playable.map(f => [f.format_id, `${f.height ? f.height + 'p' : f.format_id} · ${f.ext}${f.hls ? ' · HLS' : ''}`, f.format_id === PL.stream.cur]), id => {
    const f = playable.find(x => x.format_id === id);
    const at = PL.media?.currentTime || 0;
    if (PL.hls) { PL.hls.destroy(); PL.hls = null; }
    const v = freshVideo();
    playStream(v, f);
    if (at) v.addEventListener('loadedmetadata', () => (v.currentTime = at), { once: true });
  });
});
document.addEventListener('click', e => { if (!e.target.closest('.menu-wrap')) $$('.menu').forEach(m => (m.hidden = true)); });

$('#cPip').addEventListener('click', async () => {
  const v = $('video', plMedia);
  if (!v) return;
  try { document.pictureInPictureElement ? await document.exitPictureInPicture() : await v.requestPictureInPicture(); }
  catch { toast('Picture-in-picture is not available here', 'err'); }
});
function toggleFs(on = !PL.fs) {
  PL.fs = on;
  $('#player').classList.toggle('fs', on);
  appWin.setFullscreen(on).catch(() => {});
}
$('#cFs').addEventListener('click', () => toggleFs());
plStage.addEventListener('dblclick', e => { if (!e.target.closest('.pl-controls, .pl-tap, .v-nav')) toggleFs(); });

$('#cShot').addEventListener('click', async () => {
  const v = $('video', plMedia);
  if (!v || !PL.item || !v.videoWidth) return;
  const c = document.createElement('canvas');
  c.width = v.videoWidth; c.height = v.videoHeight;
  try {
    c.getContext('2d').drawImage(v, 0, 0);
    const data = c.toDataURL('image/png');
    const item = await invoke('save_screenshot', { id: PL.item.id, data, at: v.currentTime });
    S.items.unshift(item);
    pulse('camera');
    toast('Screenshot encrypted into the vault', 'ok');
  } catch (e) { fail(e); }
});

let tapT = 0;
$$('.pl-tap').forEach(z => z.addEventListener('click', () => {
  if (tapT) { clearTimeout(tapT); tapT = 0; seekBy(+z.dataset.tap); return; }
  tapT = setTimeout(() => { tapT = 0; togglePlay(); }, 240);
}));
plMedia.addEventListener('click', () => { if (PL.media) togglePlay(); });

let idleT = 0;
function showControls() {
  plStage.classList.remove('idle');
  clearTimeout(idleT);
  idleT = setTimeout(() => { if (isPlaying() && !seekEl.classList.contains('drag')) plStage.classList.add('idle'); }, 2600);
}
plStage.addEventListener('pointermove', showControls);

$('#plPrev').addEventListener('click', () => step(-1));
$('#plNext').addEventListener('click', () => step(1));
$('#plClose').addEventListener('click', () => closePlayer());
$('#player .backdrop').addEventListener('click', () => closePlayer());
$('#plFav').addEventListener('click', () => PL.item && updateItem(PL.item.id, { favorite: !PL.item.favorite }));
$('#plCol').addEventListener('click', () => PL.item && addToCollection([PL.item.id]));
$('#plExport').addEventListener('click', () => PL.item && exportItem(PL.item));
$('#plPull').addEventListener('click', () => {
  if (!PL.stream) return;
  pullUrl(PL.stream.url, PL.stream.cur ? PL.stream.formats.find(f => f.format_id === PL.stream.cur) : null, PL.stream.title);
});
$('#plInfoBtn').addEventListener('click', () => { const el = $('#plInfo'); el.hidden = !el.hidden; renderInfo(); });
$('#cTools').addEventListener('click', () => { $('#plTools').hidden = !$('#plTools').hidden; });

function renderStars(n) {
  $('#plStars').innerHTML = [1, 2, 3, 4, 5].map(i => `<button data-s="${i}" class="${i <= n ? 'on' : ''}" title="${i} star${i > 1 ? 's' : ''}">${ic('star')}</button>`).join('');
}
$('#plStars').addEventListener('click', e => {
  const b = e.target.closest('[data-s]');
  if (!b || !PL.item) return;
  const n = +b.dataset.s;
  updateItem(PL.item.id, { rating: PL.item.rating === n ? 0 : n });
});
function onItemUpdated(up) {
  if (!PL.open || PL.item?.id !== up.id) return;
  PL.item = up;
  PL.list[PL.idx] = up;
  $('#plFav').classList.toggle('on', up.favorite);
  renderStars(up.rating);
  $('#plTitle').textContent = up.name;
  renderInfo();
}

function renderInfo() {
  const el = $('#plInfo');
  if (el.hidden) return;
  const it = PL.item, inf = PL.stream?.info;
  const src = it || inf || {};
  const tags = it ? it.tags || [] : inf?.tags || [];
  el.innerHTML = `
    ${src.uploader ? `<h4>Uploader</h4><div>${esc(src.uploader)}</div>` : ''}
    ${(it?.source_url || PL.stream?.url) ? `<h4>Source</h4><code>${esc(it?.source_url || PL.stream.url)}</code>` : ''}
    <h4>Details</h4><div class="kv">
      ${it ? `<span>Added</span><b>${fmtDate(it.added)}</b>` : ''}
      ${src.upload_date ? `<span>Uploaded</span><b>${esc(src.upload_date)}</b>` : ''}
      ${src.views ? `<span>Views</span><b>${fmtNum(src.views)}</b>` : ''}
      ${it ? `<span>Played</span><b>${it.watch_count || 0}×</b>` : ''}
      ${it?.last_watched ? `<span>Last</span><b>${fmtAgo(it.last_watched)}</b>` : ''}
    </div>
    <h4>Tags</h4><div class="tags" id="tagList">${tags.map(t => `<span class="tag">${esc(t)}${it ? `<button data-rm="${esc(t)}">${ic('x')}</button>` : ''}</span>`).join('') || '<small class="muted">none</small>'}</div>
    ${it ? '<label class="field"><input id="tagIn" placeholder="Add tag + Enter" spellcheck="false"></label>' : ''}
    ${src.description ? `<h4>Description</h4><div class="desc">${esc(src.description)}</div>` : ''}`;
  $('#tagIn')?.addEventListener('keydown', e => {
    if (e.key !== 'Enter' || !e.target.value.trim()) return;
    updateItem(it.id, { tags: [...(it.tags || []), ...e.target.value.split(',').map(s => s.trim())] });
  });
  $('#tagList').onclick = e => {
    const b = e.target.closest('[data-rm]');
    if (b && it) updateItem(it.id, { tags: (it.tags || []).filter(t => t !== b.dataset.rm) });
  };
}

function updateAB() {
  const m = PL.media, el = $('#plAB');
  $('#tABl').textContent = PL.a == null && PL.b == null ? 'no loop' : `${PL.a != null ? fmtDur(PL.a) : '…'} → ${PL.b != null ? fmtDur(PL.b) : '…'}`;
  if (m?.duration && PL.a != null && PL.b != null) {
    el.hidden = false;
    el.style.left = `${(PL.a / m.duration) * 100}%`;
    el.style.width = `${((PL.b - PL.a) / m.duration) * 100}%`;
  } else el.hidden = true;
}
$('#tA').addEventListener('click', () => { if (PL.media) { PL.a = PL.media.currentTime; if (PL.b != null && PL.b <= PL.a) PL.b = null; updateAB(); } });
$('#tB').addEventListener('click', () => { if (PL.media && PL.media.currentTime > (PL.a ?? 0)) { PL.b = PL.media.currentTime; if (PL.a == null) PL.a = 0; updateAB(); } });
$('#tAB0').addEventListener('click', () => { PL.a = PL.b = null; updateAB(); });
async function toolJob(kind, extra = {}) {
  if (!PL.item) return;
  try { await invoke('tool_job', { kind, id: PL.item.id, start: extra.start ?? null, end: extra.end ?? null }); toast('Queued. Watch it under Pull.', 'ok'); }
  catch (e) { fail(e); }
}
$('#tClip').addEventListener('click', () => {
  if (PL.a == null || PL.b == null) return toast('Set A and B first', 'err');
  toolJob('clip', { start: PL.a, end: PL.b });
});
$('#tConv').addEventListener('click', () => toolJob('convert'));
$('#tMp3').addEventListener('click', () => toolJob('audio'));
$('#tRefetch').addEventListener('click', async () => {
  if (!PL.item) return;
  const t = toast('Refetching metadata…', 'info', 0, true);
  try {
    const up = await invoke('refetch_item', { id: PL.item.id });
    const i = S.items.findIndex(x => x.id === up.id);
    if (i >= 0) S.items[i] = up;
    onItemUpdated(up);
    t.done('Metadata updated', 'ok');
  } catch (e) { t.done(String(e), 'err'); }
});

function playerKey(e) {
  if (e.target.closest('input, textarea, select')) return false;
  const m = PL.media;
  const k = e.key;
  if (k === 'Escape') { PL.fs ? toggleFs(false) : closePlayer(); return true; }
  if (k === 'N' || (k === 'PageDown')) { step(1); return true; }
  if (k === 'P' || (k === 'PageUp')) { step(-1); return true; }
  if (k === 'i') { $('#plInfoBtn').click(); return true; }
  if (!m) {
    if (k === 'ArrowRight') step(1);
    else if (k === 'ArrowLeft') step(-1);
    else return false;
    return true;
  }
  switch (k) {
    case ' ': case 'k': case 'K': togglePlay(); break;
    case 'ArrowLeft': seekBy(-5); break;
    case 'ArrowRight': seekBy(5); break;
    case 'j': case 'J': seekBy(-10); break;
    case 'l': case 'L': seekBy(10); break;
    case 'ArrowUp': m.volume = Math.min(1, m.volume + 0.05); $('#cVol').value = m.volume; pulse(null, `${Math.round(m.volume * 100)}%`); break;
    case 'ArrowDown': m.volume = Math.max(0, m.volume - 0.05); $('#cVol').value = m.volume; pulse(null, `${Math.round(m.volume * 100)}%`); break;
    case 'm': case 'M': $('#cMute').click(); break;
    case 'f': case 'F': toggleFs(); break;
    case 'p': $('#cPip').click(); break;
    case 't': case 'T': if (PL.item) $('#cTools').click(); break;
    case '[': m.playbackRate = SPEEDS[Math.max(0, SPEEDS.indexOf(m.playbackRate) - 1)] || 1; $('#cSpeed').textContent = `${m.playbackRate}×`; pulse(null, `${m.playbackRate}×`); break;
    case ']': m.playbackRate = SPEEDS[Math.min(SPEEDS.length - 1, SPEEDS.indexOf(m.playbackRate) + 1)] || 1; $('#cSpeed').textContent = `${m.playbackRate}×`; pulse(null, `${m.playbackRate}×`); break;
    default:
      if (/^[0-9]$/.test(k) && m.duration) { m.currentTime = (m.duration * +k) / 10; break; }
      return false;
  }
  showControls();
  return true;
}
