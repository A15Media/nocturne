'use strict';

RENDER.stats = async function renderStats() {
  const s = await invoke('stats').catch(e => { fail(e); return null; });
  if (!s) return;
  const hbars = (rows, val, label, fmt) => {
    const max = Math.max(1, ...rows.map(val));
    return rows.map(r => `<div class="hbar"><span title="${esc(label(r))}">${esc(label(r))}</span><div class="bar"><i style="--p:${(val(r) / max) * 100}%"></i></div><em>${fmt(r)}</em></div>`).join('') || '<small class="muted">Nothing yet</small>';
  };
  const disk = s.disk ? `<div class="hbar"><span>Used</span><div class="bar"><i style="--p:${((s.disk.total - s.disk.free) / s.disk.total) * 100}%"></i></div><em>${fmtSize(s.disk.free)} free</em></div>
    <small class="muted">${fmtSize(s.disk.total)} disk · the vault uses ${fmtSize(s.bytes)}</small>` : '';
  $('#statsBody').innerHTML = `
    <div class="home-stats">
      ${[[s.count, 'items'], [fmtSize(s.bytes), 'encrypted'], [`${(s.duration / 3600).toFixed(1)} h`, 'of media'], [s.plays, 'plays'], [s.sources.length, 'sources']]
        .map(([b, l], i) => `<div class="stat" style="--i:${i}"><b>${esc(b)}</b><small>${l}</small></div>`).join('')}
    </div>
    <div class="stats-grid">
      <div class="panel" style="--i:0"><h3>By source</h3>${hbars(s.sources, r => r.count, r => r.source, r => `${r.count} · ${fmtSize(r.bytes)}`)}</div>
      <div class="panel" style="--i:1"><h3>By type</h3>${hbars(s.kinds.filter(k => k.count), r => r.count, r => r.kind, r => r.count)}</div>
      <div class="panel" style="--i:2"><h3>Most watched</h3>${hbars(s.top, r => r.plays, r => r.name, r => `${r.plays}×`)}</div>
      <div class="panel" style="--i:3"><h3>History</h3><div class="hist">${s.history.map(h => `<div data-open="${h.id}"><span>${esc(h.name)}</span><small>${fmtAgo(h.at)}</small></div>`).join('') || '<small class="muted">Nothing watched yet</small>'}</div></div>
      <div class="panel" style="--i:4"><h3>Disk</h3>${disk}</div>
    </div>`;
  requestAnimationFrame(() => $$('#statsBody .bar i').forEach(i => { const p = i.style.getPropertyValue('--p'); i.style.setProperty('--p', '0%'); requestAnimationFrame(() => i.style.setProperty('--p', p)); }));
};
$('#statsBody').addEventListener('click', e => { const h = e.target.closest('[data-open]'); if (h && itemById(h.dataset.open)) openItem(h.dataset.open); });

let curTab = 'general';
function setTab(t) {
  curTab = t;
  $$('#setTabs button').forEach(b => b.classList.toggle('on', b.dataset.tab === t));
  $$('.tab-body').forEach(b => (b.hidden = b.id !== `tab-${t}`));
  TABS[t]();
}
$('#setTabs').addEventListener('click', e => { const b = e.target.closest('[data-tab]'); if (b) setTab(b.dataset.tab); });
RENDER.settings = () => setTab(curTab);

const sw = (key, title, sub) => `<div class="set-row"><div><b>${title}</b><small>${sub}</small></div><label class="switch"><input type="checkbox" data-set="${key}" ${S.settings[key] ? 'checked' : ''}><i></i></label></div>`;
const num = (key, title, sub, min, max, step = 1) => `<div class="set-row"><div><b>${title}</b><small>${sub}</small></div><input type="number" data-set="${key}" min="${min}" max="${max}" step="${step}" value="${S.settings[key]}"></div>`;
const sel = (key, title, sub, opts) => `<div class="set-row"><div><b>${title}</b><small>${sub}</small></div><select data-set="${key}">${opts.map(([v, l]) => `<option value="${v}" ${String(S.settings[key]) === String(v) ? 'selected' : ''}>${l}</option>`).join('')}</select></div>`;
const txt = (key, title, sub, ph = '') => `<div class="set-row col"><div><b>${title}</b><small>${sub}</small></div><label class="field"><input data-set="${key}" value="${esc(S.settings[key])}" placeholder="${esc(ph)}" spellcheck="false"></label></div>`;

document.addEventListener('change', async e => {
  const el = e.target.closest('[data-set]');
  if (!el || !S.settings) return;
  const k = el.dataset.set, cur = S.settings[k];
  S.settings[k] = el.type === 'checkbox' ? el.checked : typeof cur === 'number' ? +el.value : el.value.trim();
  try {
    await invoke('set_settings', { settings: S.settings });
    toast('Saved', 'ok', 1400);
    if (k === 'show_adult' && sources) fillSources();
  } catch (er) { fail(er); }
});

const TABS = {
  general() {
    const s = S.settings;
    if (!s) return;
    $('#tab-general').innerHTML = `<div class="set-grid">
      <section class="set-card"><h3>Locking</h3>
        ${sel('autolock_min', 'Auto-lock', 'After this long without activity. Never while something plays.', [[0, 'Never'], [1, '1 min'], [5, '5 min'], [10, '10 min'], [30, '30 min'], [60, '1 hour']])}
        ${sw('lock_on_minimize', 'Lock when minimized', 'Minimizing the window drops the key instantly.')}
        ${sw('lock_on_blur', 'Lock when I switch away', 'Lock as soon as another window gets focus. Paranoid mode.')}
        <div class="set-row"><div><b>Always on</b><small>Locks on Win+L, sleep and hibernate. <kbd>Esc</kbd> locks. <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Space</kbd> locks and hides from anywhere, even when this window isn't focused.</small></div></div>
      </section>
      <section class="set-card"><h3>Privacy</h3>
        ${sw('block_capture', 'Block screenshots & screen sharing', 'Print Screen, Snipping Tool, Discord/Zoom shares and the taskbar preview all show black.')}
        ${sw('delete_originals', 'Shred originals after import', 'Overwrite then delete the source file once it is encrypted. On SSDs only full-disk encryption truly erases data.')}
        ${sw('show_adult', 'Show adult search sources', 'PornHub, RedGifs, XVideos, XHamster, XNXX, Eporner, YouPorn.')}
      </section>
      <section class="set-card"><h3>Player &amp; library</h3>
        ${sw('autoplay_next', 'Autoplay next', 'Continue with the next item when one ends.')}
        ${sel('view_mode', 'Library layout', 'Grid of cards or a compact list.', [['grid', 'Grid'], ['list', 'List']])}
      </section></div>`;
  },

  network() {
    const s = S.settings;
    if (!s) return;
    $('#tab-network').innerHTML = `<div class="set-grid">
      <section class="set-card"><h3>Downloads</h3>
        ${num('concurrency', 'Parallel jobs', 'How many downloads/tools run at once.', 1, 8)}
        ${sel('quality', 'Quality', 'Default format when you pull a link.', [['best', 'Best available'], ['2160', 'Up to 4K'], ['1080', 'Up to 1080p'], ['720', 'Up to 720p'], ['480', 'Up to 480p'], ['audio', 'Audio only']])}
        ${num('disk_min_gb', 'Keep free (GB)', 'Refuse new downloads below this much free space.', 0, 500, 0.5)}
        ${num('sub_interval_min', 'Subscription check (min)', 'How often channels are checked while unlocked.', 5, 1440)}
      </section>
      <section class="set-card"><h3>Routing</h3>
        ${sw('use_tor', 'Route through Tor', 'Search, previews, thumbnails and yt-dlp go via SOCKS5 with remote DNS. Needs Tor running.')}
        <div class="set-row"><div><b>Tor address</b><small>Tor Browser uses 9150, the Tor service 9050.</small></div>
          <div class="row"><input type="text" class="mini" data-set="tor_host" value="${esc(s.tor_host)}"><input type="number" data-set="tor_port" value="${s.tor_port}" min="1" max="65535"></div></div>
        ${sw('use_proxy', 'Use a custom proxy', 'Ignored while Tor is on.')}
        ${txt('proxy_url', 'Proxy URL', 'http://host:port or socks5://host:port', 'socks5://127.0.0.1:1080')}
        <div class="row"><button class="btn small" id="netTest" data-ic="globe">Test route</button><span id="netRes" class="muted"></span></div>
      </section>
      <section class="set-card"><h3>Cookies</h3>
        <p class="muted">For logged-in or age-gated content. Paste a Netscape <code>cookies.txt</code>. Stored inside the encrypted index; handed to yt-dlp in a throwaway file that is wiped after each run.</p>
        <div><span class="pill ${S.cookieCount ? 'on' : 'off'}">${S.cookieCount ? `${S.cookieCount} cookies stored` : 'none stored'}</span></div>
        <textarea id="ckText" placeholder="# Netscape HTTP Cookie File"></textarea>
        <div class="row"><button class="btn small primary" id="ckSave">Save cookies</button><button class="btn small" id="ckClear">Clear</button></div>
      </section></div>`;
    hydrateIcons($('#tab-network'));
    $('#netTest').onclick = async () => {
      $('#netRes').textContent = 'Testing…';
      const r = await invoke('network_test').catch(e => ({ ok: false, error: String(e) }));
      $('#netRes').innerHTML = r.ok ? `Exit IP <b>${esc(r.ip)}</b> ${r.proxy ? `via <code>${esc(r.proxy)}</code>` : '(direct)'}` : `<span style="color:#fda4af">${esc(r.error)}</span>`;
    };
    $('#ckSave').onclick = async () => {
      const t = $('#ckText').value;
      if (!t.trim()) return toast('Paste cookies first', 'err');
      try { await invoke('set_cookies', { text: t }); S.cookieCount = t.split('\n').filter(l => l.trim() && !l.startsWith('#')).length; $('#ckText').value = ''; TABS.network(); toast('Cookies saved (encrypted)', 'ok'); } catch (e) { fail(e); }
    };
    $('#ckClear').onclick = async () => { await invoke('set_cookies', { text: null }).catch(fail); S.cookieCount = 0; TABS.network(); };
  },

  async tools() {
    const el = $('#tab-tools');
    el.innerHTML = '<p class="muted">Checking tools…</p>';
    const t = await invoke('tools_info').catch(e => ({ error: String(e) }));
    if (curTab !== 'tools') return;
    const row = (k, name, key) => `<div class="set-row col"><div><b>${name}</b><small>${t.paths?.[k] ? `<code>${esc(t.paths[k])}</code>` : '<span style="color:#fda4af">not found</span>'}</small></div>
      <label class="field"><input data-set="${key}" value="${esc(S.settings[key])}" placeholder="Override path (leave empty to auto-detect)" spellcheck="false"></label></div>`;
    el.innerHTML = `<div class="set-grid">
      <section class="set-card"><h3>Versions</h3><div class="kv">
        <span>App</span><b>${esc(t.app)}</b><span>yt-dlp</span><b>${esc(t.ytdlp || 'missing')}</b>
        <span>ffmpeg</span><b>${esc(t.ffmpeg || 'missing')}</b>
        <span>Chrome TLS impersonation</span><b><span class="pill ${t.impersonation ? 'on' : 'warn'}">${t.impersonation ? 'available (curl_cffi)' : 'unavailable'}</span></b></div>
        <div class="row"><button class="btn small primary" id="upYt" data-ic="refresh">Update yt-dlp</button><button class="btn small" id="genPrev" data-ic="zap">Generate thumbnails &amp; hover previews</button></div>
      </section>
      <section class="set-card"><h3>Paths</h3>
        <p class="muted">Tools are resolved to absolute paths once, so a changed PATH can't silently swap in a different program.</p>
        ${row('ytdlp', 'yt-dlp', 'tool_ytdlp')}${row('ffmpeg', 'ffmpeg', 'tool_ffmpeg')}${row('ffprobe', 'ffprobe', 'tool_ffprobe')}${row('python', 'Python (for curl_cffi search)', 'tool_python')}
      </section></div>`;
    hydrateIcons(el);
    $('#upYt').onclick = () => invoke('update_ytdlp').then(() => toast('Updating yt-dlp: see Pull', 'ok')).catch(fail);
    $('#genPrev').onclick = () => invoke('regen_previews').then(() => toast('Generating previews: see Pull', 'ok')).catch(fail);
  },

  async security() {
    const el = $('#tab-security');
    S.sec = await invoke('security_info').catch(() => S.sec);
    const x = S.sec;
    if (!x || curTab !== 'security') return;
    const pill = (on, a, b = 'off') => `<span class="pill ${on ? 'on' : 'off'}">${on ? a : b}</span>`;
    const status = `<section class="set-card"><h3>Status</h3><div class="kv">
        <span>Encryption</span><b>AES-256-GCM, per-file keys, padded sizes</b>
        <span>Key derivation</span><b>Argon2id · ${x.argon.memory_mib} MiB · ${x.argon.passes} passes</b>
        <span>Bound to this PC</span><b>${pill(x.bound, 'yes (DPAPI)', 'no')}</b>
        <span>USB keyfile</span><b>${pill(x.has_keyfile, 'required', 'not used')}</b>
        <span>Recovery key</span><b>${pill(x.has_recovery, 'set', 'none')}</b>
        ${x.kind === 'main' ? `<span>Decoy vault</span><b>${pill(x.has_decoy, 'configured', 'none')}</b><span>Duress code</span><b>${pill(x.has_duress, 'armed', 'none')}</b>` : ''}
        <span>Screen capture</span><b>${pill(S.settings?.block_capture, 'blocked', 'allowed')}</b>
      </div></section>`;
    if (x.kind !== 'main') {
      el.innerHTML = `<div class="sec-grid">${status}
        <section class="set-card danger"><h3>Destroy vault</h3><p class="muted">Permanently erases every file and the code. The app goes back to a fresh calculator.</p>
        <button class="btn danger" id="secDestroy" data-ic="trash">Destroy everything</button></section></div>`;
      hydrateIcons(el);
      $('#secDestroy').onclick = destroyFlow;
      return;
    }
    el.innerHTML = `${x.via_recovery ? `<div class="banner">${ic('key')}<div>You opened the vault with the recovery key. <b>Set a new code</b> so this PC can open it again.</div><button class="btn small" id="secReset">Set new code</button></div>` : ''}
      <div class="sec-grid">${status}
      <section class="set-card"><h3>Change code</h3>
        <p class="muted">The exact keys you press before <b>=</b>, like <code>4821*93+7705</code>. At least ${x.min_code} keys. Longer is stronger: every key adds ~4 bits.</p>
        <label class="field"><input id="ccOld" type="password" placeholder="Current code" spellcheck="false"></label>
        <label class="field"><input id="ccNew" type="password" placeholder="New code" spellcheck="false"></label>
        <div class="strength"><i id="ccBar"></i></div><span class="strength-l" id="ccL">Strength</span>
        <label class="field"><input id="ccNew2" type="password" placeholder="New code again" spellcheck="false"></label>
        <button class="btn primary" id="ccGo">Change code</button>
      </section>
      <section class="set-card"><h3>Second factors</h3>
        <div class="set-row"><div><b>Bind to this PC</b><small>The code only works under this Windows account. A copied vault can't be brute-forced without also breaking your Windows login. Use the recovery key on a new PC.</small></div>
          <label class="switch"><input type="checkbox" id="secBind" ${x.bound ? 'checked' : ''} ${x.can_bind ? '' : 'disabled'}><i></i></label></div>
        <div class="set-row col"><div><b>USB keyfile</b><small>Require a file (e.g. on a USB stick) as well as the code. Without the file, the code does nothing. Any file works; it must never change.</small></div>
          ${x.has_keyfile ? `<code>${esc(x.keyfile)}</code>` : ''}
          <div class="row"><button class="btn small" id="kfSet" data-ic="key">${x.has_keyfile ? 'Change keyfile' : 'Choose keyfile'}</button>${x.has_keyfile ? '<button class="btn small" id="kfDel">Stop requiring it</button>' : ''}</div></div>
      </section>
      <section class="set-card"><h3>Recovery key</h3>
        <p class="muted">40 digits that open the vault from anywhere, even if this PC is gone. Typed on the calculator like a code. Generating a new one invalidates the old one.</p>
        <button class="btn" id="rkNew" data-ic="key">Generate new recovery key</button>
      </section>
      <section class="set-card"><h3>Decoy vault</h3>
        <p class="muted">A second code that opens a separate, harmless vault. Fill it with boring stuff. If someone forces you to unlock, give them this one. Nothing on disk reveals that a decoy (or a duress code) exists.</p>
        <div class="row"><button class="btn" id="dcSet" data-ic="shield">${x.has_decoy ? 'Change decoy code' : 'Set up decoy'}</button>${x.has_decoy ? '<button class="btn" id="dcDel">Remove decoy</button>' : ''}</div>
      </section>
      <section class="set-card"><h3>Duress code</h3>
        <p class="muted">A code that <b>silently destroys this vault and its recovery key</b>, then opens the decoy (or a fresh empty vault). It looks exactly like a normal unlock. Changing the decoy disarms it.</p>
        <div class="row"><button class="btn" id="duSet" data-ic="zap">${x.has_duress ? 'Change duress code' : 'Arm duress code'}</button>${x.has_duress ? '<button class="btn" id="duDel">Disarm</button>' : ''}</div>
      </section>
      <section class="set-card"><h3>Rotate master key</h3>
        <p class="muted">Re-encrypts every file under a brand-new key and issues a new recovery key. Old copies of the vault files and old codes become useless. Takes as long as reading the whole library.</p>
        <button class="btn" id="rkRotate" data-ic="refresh">Rotate now</button>
      </section>
      <section class="set-card danger"><h3>Destroy vault</h3>
        <p class="muted">Permanently erases every file, the index, every code and the recovery key. The app goes back to a fresh calculator.</p>
        <button class="btn danger" id="secDestroy" data-ic="trash">Destroy everything</button>
      </section></div>`;
    hydrateIcons(el);
    const meter = () => {
      const c = normCode($('#ccNew').value), bits = codeBits(c);
      const pct = Math.min(100, (bits / 80) * 100);
      $('#ccBar').style.width = `${pct}%`;
      $('#ccBar').style.background = bits < 45 ? '#f43f5e' : bits < 60 ? '#fbbf24' : 'linear-gradient(90deg,#4ade80,#22d3ee)';
      $('#ccL').textContent = c ? `≈${bits} bits · ${bits < 45 ? 'weak' : bits < 60 ? 'okay' : bits < 75 ? 'strong' : 'excellent'}` : 'Strength';
    };
    $('#ccNew').oninput = meter;
    $('#ccGo').onclick = async () => {
      const o = normCode($('#ccOld').value), n = normCode($('#ccNew').value);
      const p = codeProblem(n) || (n !== normCode($('#ccNew2').value) ? "New codes don't match" : null);
      if (p) return toast(p, 'err');
      const t = toast('Re-wrapping key…', 'info', 0, true);
      try { await invoke('sec_change_code', { old: o, new: n, bind: x.bound }); ['#ccOld', '#ccNew', '#ccNew2'].forEach(s => ($(s).value = '')); t.done('Code changed', 'ok'); }
      catch (e) { t.done(String(e), 'err'); }
    };
    $('#secReset')?.addEventListener('click', promptResetCode);
    $('#secBind').onchange = async e => {
      const code = await askCode(e.target.checked ? 'Bind the code to this PC' : 'Unbind from this PC');
      if (!code) { e.target.checked = x.bound; return; }
      try { await invoke('sec_protection', { code, bind: e.target.checked, keyfile: x.keyfile || null }); toast('Updated', 'ok'); TABS.security(); }
      catch (er) { fail(er); e.target.checked = x.bound; }
    };
    $('#kfSet').onclick = async () => {
      const path = await T.dialog.open({ title: 'Choose a keyfile (it must never change)' });
      if (!path) return;
      const code = await askCode('Require this keyfile');
      if (!code) return;
      try { await invoke('sec_protection', { code, bind: x.bound, keyfile: path }); toast('Keyfile now required', 'ok'); TABS.security(); } catch (e) { fail(e); }
    };
    $('#kfDel')?.addEventListener('click', async () => {
      const code = await askCode('Stop requiring the keyfile');
      if (!code) return;
      try { await invoke('sec_protection', { code, bind: x.bound, keyfile: null }); toast('Keyfile removed', 'ok'); TABS.security(); } catch (e) { fail(e); }
    });
    $('#rkNew').onclick = async () => {
      const code = await askCode('Generate a new recovery key');
      if (!code) return;
      try { showRecovery(await invoke('sec_new_recovery', { code })); TABS.security(); } catch (e) { fail(e); }
    };
    $('#dcSet').onclick = () => secondCode('decoy', 'Decoy code', 'sec_set_decoy', 'decoy', 'Decoy vault ready. Unlock with the decoy code to fill it.');
    $('#dcDel')?.addEventListener('click', async () => {
      const code = await askCode('Remove the decoy (its contents are deleted)');
      if (!code) return;
      try { await invoke('sec_remove_decoy', { code }); toast('Decoy removed', 'ok'); TABS.security(); } catch (e) { fail(e); }
    });
    $('#duSet').onclick = () => secondCode('duress', 'Duress code', 'sec_set_duress', 'duress', 'Duress code armed');
    $('#duDel')?.addEventListener('click', async () => {
      const code = await askCode('Disarm the duress code');
      if (!code) return;
      try { await invoke('sec_remove_duress', { code }); toast('Duress code disarmed', 'ok'); TABS.security(); } catch (e) { fail(e); }
    });
    $('#rkRotate').onclick = async () => {
      const code = await askCode('Rotate the master key');
      if (!code) return;
      try { await invoke('sec_rekey', { code }); toast('Re-keying started: see Pull. Write down the new recovery key when it appears.', 'ok', 7000); } catch (e) { fail(e); }
    };
    $('#secDestroy').onclick = destroyFlow;
  },
};

async function askCode(title) {
  const r = await ask({ title, text: 'Confirm with your current code.', fields: [{ id: 'c', type: 'password', placeholder: 'Current code' }], ok: 'Confirm' });
  return r ? normCode(r.c) : null;
}
async function secondCode(_kind, label, cmd, arg, okMsg) {
  const r = await ask({
    title: label,
    text: `Must differ from your real code. ${MIN_CODE}+ keys.`,
    fields: [{ id: 'c', type: 'password', placeholder: 'Your current (real) code' }, { id: 'a', type: 'password', placeholder: label }, { id: 'b', type: 'password', placeholder: `${label} again` }],
    ok: 'Save',
    validate: v => codeProblem(normCode(v.a)) || (normCode(v.a) !== normCode(v.b) ? "Codes don't match" : null),
  });
  if (!r) return;
  const t = toast('Deriving keys…', 'info', 0, true);
  try { await invoke(cmd, { code: normCode(r.c), [arg]: normCode(r.a) }); t.done(okMsg, 'ok'); TABS.security(); }
  catch (e) { t.done(String(e), 'err'); }
}
async function destroyFlow() {
  const main = S.sec?.kind === 'main';
  const r = await ask({
    title: 'Destroy the whole vault?',
    text: `This erases all ${S.items.length} items${main ? ', every code and the recovery key' : ''}. There is no undo. Type DESTROY to confirm.`,
    fields: [...(main ? [{ id: 'c', type: 'password', placeholder: 'Current code' }] : []), { id: 'd', placeholder: 'DESTROY' }],
    ok: 'Destroy', danger: true,
    validate: v => (v.d !== 'DESTROY' ? 'Type DESTROY to confirm' : null),
  });
  if (!r) return;
  try {
    await invoke('destroy_vault', { code: main ? normCode(r.c) : null });
    vaultSetup = false;
    await lockVault(false, true);
  } catch (e) { fail(e); }
}
