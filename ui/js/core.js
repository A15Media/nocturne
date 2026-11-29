'use strict';

const T = window.__TAURI__;
const invoke = (cmd, args) => T.core.invoke(cmd, args);
const listen = (ev, fn) => T.event.listen(ev, fn);
const appWin = T.window.getCurrentWindow();
const WIN = /Windows/i.test(navigator.userAgent);
const RES = WIN ? 'http://res.localhost/' : 'res://localhost/';
const NET = WIN ? 'http://net.localhost/' : 'net://localhost/';

const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];
const sleep = ms => new Promise(r => setTimeout(r, ms));
const rand = (a, b) => a + Math.random() * (b - a);
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const SPRING = getComputedStyle(document.documentElement).getPropertyValue('--spring').trim() || 'cubic-bezier(.34,1.56,.64,1)';
const OUT = 'cubic-bezier(.16,1,.3,1)';
const MIN_CODE = 12;

let mode = 'calc';
let busy = false;
let vaultSetup = false;

const S = { items: [], collections: [], settings: null, sec: null, kind: 'main', jobs: new Map(), view: 'home' };

const I = {
  home: '<path d="m3 10 9-7 9 7v10a2 2 0 0 1-2 2h-4v-7H9v7H5a2 2 0 0 1-2-2z"/>',
  grid: '<rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/>',
  list: '<path d="M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01"/>',
  folder: '<path d="M4 20h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.93a2 2 0 0 1-1.66-.9l-.82-1.2A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13c0 1.1.9 2 2 2Z"/>',
  globe: '<circle cx="12" cy="12" r="10"/><path d="M2 12h20M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"/>',
  rss: '<path d="M4 11a9 9 0 0 1 9 9M4 4a16 16 0 0 1 16 16"/><circle cx="5" cy="19" r="1"/>',
  chart: '<path d="M3 3v18h18"/><path d="M18 17V9M13 17V5M8 17v-3"/>',
  star: '<polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/>',
  film: '<rect x="2" y="2" width="20" height="20" rx="2.5"/><path d="M7 2v20M17 2v20M2 12h20M2 7h5M2 17h5M17 17h5M17 7h5"/>',
  image: '<rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.09-3.09a2 2 0 0 0-2.82 0L6 21"/>',
  music: '<path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/>',
  download: '<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/>',
  sliders: '<path d="M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M1 14h6M9 8h6M17 16h6"/>',
  lock: '<rect x="3" y="11" width="18" height="11" rx="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>',
  search: '<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  link: '<path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/>',
  x: '<path d="M18 6 6 18M6 6l12 12"/>',
  minus: '<path d="M5 12h14"/>',
  square: '<rect x="5" y="5" width="14" height="14" rx="1.5"/>',
  trash: '<path d="M3 6h18M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>',
  pen: '<path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z"/>',
  export: '<path d="M12 3v12M7 10l5 5 5-5M5 21h14"/>',
  play: '<polygon points="6 3 20 12 6 21 6 3"/>',
  pause: '<rect x="6" y="4" width="4" height="16" rx="1"/><rect x="14" y="4" width="4" height="16" rx="1"/>',
  chevL: '<path d="m15 18-6-6 6-6"/>',
  chevR: '<path d="m9 18 6-6-6-6"/>',
  file: '<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6"/>',
  shield: '<path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/><path d="m9 12 2 2 4-4"/>',
  eye: '<path d="M2 12s3-7 10-7 10 7 10 7-3 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/>',
  info: '<circle cx="12" cy="12" r="10"/><path d="M12 16v-4M12 8h.01"/>',
  refresh: '<path d="M21 12a9 9 0 0 0-9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/><path d="M3 12a9 9 0 0 0 9 9 9.75 9.75 0 0 0 6.74-2.74L21 16"/><path d="M16 16h5v5"/>',
  camera: '<path d="M14.5 4h-5L7 7H4a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V9a2 2 0 0 0-2-2h-3l-2.5-3z"/><circle cx="12" cy="13" r="3"/>',
  scissors: '<circle cx="6" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M20 4 8.12 15.88M14.47 14.48 20 20M8.12 8.12 12 12"/>',
  pip: '<rect x="2" y="4" width="20" height="16" rx="2"/><rect x="12" y="12" width="7" height="5" rx="1"/>',
  expand: '<path d="M8 3H5a2 2 0 0 0-2 2v3M21 8V5a2 2 0 0 0-2-2h-3M3 16v3a2 2 0 0 0 2 2h3M16 21h3a2 2 0 0 0 2-2v-3"/>',
  volume: '<polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="M15.54 8.46a5 5 0 0 1 0 7.07M19.07 4.93a10 10 0 0 1 0 14.14"/>',
  mute: '<polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="m22 9-6 6M16 9l6 6"/>',
  rewind: '<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/>',
  forward: '<path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/>',
  check: '<path d="M20 6 9 17l-5-5"/>',
  key: '<circle cx="7.5" cy="15.5" r="5.5"/><path d="m21 2-9.6 9.6M15.5 7.5l3 3L22 7l-3-3"/>',
  zap: '<polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2"/>',
};
const ic = n => `<svg class="ic" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${I[n] || ''}</svg>`;
const hydrateIcons = (root = document) => $$('[data-ic]', root).forEach(el => {
  if (!el.querySelector(':scope > svg.ic')) el.insertAdjacentHTML('afterbegin', ic(el.dataset.ic));
});
hydrateIcons();

const fmtSize = b => {
  if (!b) return '0 B';
  const u = ['B', 'KB', 'MB', 'GB', 'TB'], i = Math.min(4, Math.floor(Math.log(b) / Math.log(1024)));
  return `${(b / 1024 ** i).toFixed(i > 1 ? 1 : 0)} ${u[i]}`;
};
const fmtDur = s => {
  if (!isFinite(s) || s < 0) s = 0;
  s = Math.round(s);
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), x = String(s % 60).padStart(2, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${x}` : `${m}:${x}`;
};
const fmtDate = t => t ? new Date(t * 1000).toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' }) : '';
const fmtAgo = t => {
  const d = Date.now() / 1000 - t;
  if (d < 60) return 'just now';
  if (d < 3600) return `${Math.floor(d / 60)} min ago`;
  if (d < 86400) return `${Math.floor(d / 3600)} h ago`;
  return fmtDate(t);
};
const fmtNum = n => n == null ? '' : Intl.NumberFormat(undefined, { notation: 'compact' }).format(n);
const hue = id => parseInt(String(id).slice(0, 4), 16) % 360 || 270;

const calcEl = $('#calc'), cValue = $('#cValue'), cExpr = $('#cExpr'), cKeys = $('#cKeys'), cDot = $('#cDot');
const SYM = { '+': '+', '-': '−', '*': '×', '/': '÷' };
const CODE_KEYS = '0123456789.+-*/%nisr';
const C = { cur: '0', acc: null, op: null, fresh: false, expr: '', err: null, justEq: false, seq: [] };

function resetCalc(keepSeq = false) {
  const seq = C.seq;
  Object.assign(C, { cur: '0', acc: null, op: null, fresh: false, expr: '', err: null, justEq: false, seq: keepSeq ? seq : [] });
}
function compute(a, op, b) {
  let r;
  switch (op) {
    case '+': r = a + b; break;
    case '-': r = a - b; break;
    case '*': r = a * b; break;
    case '/': if (b === 0) throw 'Cannot divide by zero'; r = a / b; break;
  }
  if (!isFinite(r)) throw 'Overflow';
  return r;
}
function fmtCalc(n) {
  if (!isFinite(n)) throw 'Overflow';
  const a = Math.abs(n);
  if (a !== 0 && (a >= 1e16 || a < 1e-12)) return n.toExponential(10).replace(/\.?0+e/, 'e');
  return String(parseFloat(n.toPrecision(15)));
}
function group(s) {
  if (/e/.test(s)) return s;
  const neg = s.startsWith('-');
  const [i, f] = (neg ? s.slice(1) : s).split('.');
  return (neg ? '-' : '') + i.replace(/\B(?=(\d{3})+(?!\d))/g, ',') + (f !== undefined ? '.' + f : '');
}
function renderCalc() {
  const text = C.err ?? group(C.cur);
  cValue.textContent = text;
  cValue.className = 'c-value' + (text.length > 20 ? ' s3' : text.length > 15 ? ' s2' : text.length > 11 ? ' s1' : '');
  cExpr.textContent = C.expr;
}
function press(k) {
  if (C.err) {
    resetCalc(true);
    if (!/[0-9.CE]/.test(k)) { renderCalc(); return; }
  }
  if (k === 'C' || k === 'E') {
    if (k === 'C') resetCalc(); else { C.cur = '0'; C.fresh = false; }
    C.seq = [];
    renderCalc();
    if (!vaultSetup) setupHint(setupPending ? HINT_AGAIN : HINT_START);
    return;
  }
  if (k === 'B') {
    if (!C.fresh && !C.justEq) C.cur = C.cur.replace(/.$/, '') || '0';
    if (C.cur === '-') C.cur = '0';
    C.seq.pop();
    renderCalc();
    return;
  }
  if (CODE_KEYS.includes(k)) { C.seq.push(k); if (C.seq.length > 96) C.seq.shift(); }
  try {
    const v = parseFloat(C.cur);
    if (/[0-9]/.test(k)) {
      if (C.justEq) { C.expr = ''; C.justEq = false; }
      if (C.fresh || C.cur === '0') C.cur = k;
      else if (C.cur.replace(/[-.]/g, '').length < 16) C.cur += k;
      C.fresh = false;
    } else if (k === '.') {
      if (C.justEq) { C.expr = ''; C.justEq = false; }
      if (C.fresh) { C.cur = '0.'; C.fresh = false; } else if (!C.cur.includes('.')) C.cur += '.';
    } else if (k in SYM) {
      if (C.op && !C.fresh) { C.acc = compute(C.acc, C.op, v); C.cur = fmtCalc(C.acc); }
      else if (!C.op) C.acc = v;
      C.op = k; C.fresh = true; C.justEq = false;
      C.expr = `${group(fmtCalc(C.acc))} ${SYM[k]}`;
    } else if (k === 'n') {
      if (C.cur !== '0') C.cur = C.cur.startsWith('-') ? C.cur.slice(1) : '-' + C.cur;
    } else if (k === '%') {
      C.cur = fmtCalc(C.op ? (C.op === '+' || C.op === '-' ? C.acc * v / 100 : v / 100) : 0);
      C.fresh = true;
    } else if (k === 'i' || k === 's' || k === 'r') {
      let r, label;
      if (k === 'i') { if (v === 0) throw 'Cannot divide by zero'; r = 1 / v; label = `1/(${group(C.cur)})`; }
      if (k === 's') { r = v * v; label = `sqr(${group(C.cur)})`; }
      if (k === 'r') { if (v < 0) throw 'Invalid input'; r = Math.sqrt(v); label = `√(${group(C.cur)})`; }
      C.cur = fmtCalc(r); C.fresh = true;
      C.expr = C.op ? `${group(fmtCalc(C.acc))} ${SYM[C.op]} ${label}` : label;
    } else if (k === '=') {
      if (C.op) {
        const r = compute(C.acc, C.op, v);
        C.expr = `${group(fmtCalc(C.acc))} ${SYM[C.op]} ${group(fmtCalc(v))} =`;
        C.cur = fmtCalc(r); C.acc = null; C.op = null;
      } else C.expr = `${group(C.cur)} =`;
      C.fresh = true; C.justEq = true;
    }
  } catch (e) { C.err = typeof e === 'string' ? e : 'Error'; }
  renderCalc();
}

let setupPending = null;
const HINT_START = `New vault: type a code (${MIN_CODE}+ keys), then HOLD =`;
const HINT_AGAIN = 'Got it. Type the same code again, then HOLD =';
function setupHint(msg) {
  if (vaultSetup) return;
  C.expr = msg;
  cExpr.textContent = msg;
}
async function equals(held) {
  if (busy || mode !== 'calc') return;
  const code = C.seq.join('');
  C.seq = [];
  press('=');
  if (!vaultSetup && held) {
    if (code.length < MIN_CODE) return setupHint(`Too short (${code.length} keys). Use ${MIN_CODE}+, then HOLD =`);
    if (new Set(code).size < 3) return setupHint('Too simple. Mix more keys, then HOLD =');
    return setupStep(code);
  }
  if (!vaultSetup && !held) setupHint(setupPending ? HINT_AGAIN : HINT_START);
  if (code.length < MIN_CODE) return;
  try {
    const r = await invoke('try_unlock', { code });
    if (r) reveal({ kind: r.kind, viaRecovery: r.via_recovery });
  } catch (e) { console.error(e); }
}
async function setupStep(code) {
  if (!setupPending) {
    setupPending = code;
    cDot.classList.add('on');
    resetCalc(); renderCalc();
    setupHint(HINT_AGAIN);
    return;
  }
  const match = setupPending === code;
  setupPending = null;
  cDot.classList.remove('on');
  if (!match) { resetCalc(); renderCalc(); return setupHint("Codes didn't match. Start over: code, then HOLD ="); }
  setupHint('Creating vault…');
  try {
    const recovery = await invoke('create_vault', { code, bind: true });
    vaultSetup = true;
    reveal({ kind: 'main', recovery });
  } catch (e) { setupHint('Setup failed: ' + e); }
}

cKeys.addEventListener('click', e => {
  const b = e.target.closest('button');
  if (b && b.dataset.k !== '=') press(b.dataset.k);
});
const eqBtn = $('[data-k="="]');
let eqTimer = 0, eqHeld = false, eqDown = false;
eqBtn.addEventListener('pointerdown', () => {
  eqDown = true; eqHeld = false;
  clearTimeout(eqTimer);
  eqTimer = setTimeout(() => { eqHeld = true; eqBtn.classList.add('held'); }, 1000);
});
eqBtn.addEventListener('pointerup', () => {
  if (!eqDown) return;
  eqDown = false; clearTimeout(eqTimer); eqBtn.classList.remove('held');
  equals(eqHeld);
});
eqBtn.addEventListener('pointerleave', () => { eqDown = false; clearTimeout(eqTimer); eqBtn.classList.remove('held'); });

const KEYMAP = { '.': '.', ',': '.', '+': '+', '-': '-', '*': '*', x: '*', X: '*', '/': '/', '%': '%', Backspace: 'B', Escape: 'C', Delete: 'E', F9: 'n', r: 'i', q: 's', '@': 'r' };
function flashKey(k) {
  const b = $(`[data-k="${CSS.escape(k)}"]`, cKeys);
  if (!b) return;
  b.classList.add('pressed');
  setTimeout(() => b.classList.remove('pressed'), 110);
}
let enterDownAt = 0;
function calcKeydown(e) {
  if (e.ctrlKey || e.altKey || e.metaKey) return;
  if (e.key === 'Enter' || e.key === '=') {
    e.preventDefault();
    if (!enterDownAt) { enterDownAt = performance.now(); eqBtn.classList.add('pressed'); }
    return;
  }
  const k = /^[0-9]$/.test(e.key) ? e.key : KEYMAP[e.key];
  if (k) { e.preventDefault(); press(k); flashKey(k); }
}
addEventListener('keyup', e => {
  if (mode !== 'calc' || !(e.key === 'Enter' || e.key === '=') || !enterDownAt) return;
  const held = performance.now() - enterDownAt > 1000;
  enterDownAt = 0;
  eqBtn.classList.remove('pressed');
  equals(held);
});

const FX = (() => {
  const cv = $('#fx'), ctx = cv.getContext('2d');
  let W = 0, H = 0, parts = [], rings = [], running = false, trails = false;
  function size() {
    const dpr = devicePixelRatio || 1;
    W = innerWidth; H = innerHeight;
    cv.width = W * dpr; cv.height = H * dpr;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  }
  addEventListener('resize', size);
  size();
  function frame() {
    const now = performance.now();
    ctx.globalCompositeOperation = 'source-over';
    if (trails) { ctx.fillStyle = 'rgba(4,3,9,.26)'; ctx.fillRect(0, 0, W, H); } else ctx.clearRect(0, 0, W, H);
    ctx.globalCompositeOperation = 'lighter';
    for (let i = rings.length - 1; i >= 0; i--) {
      const r = rings[i];
      r.r += (r.max - r.r) * r.speed;
      r.life -= r.decay;
      if (r.life <= 0) { rings.splice(i, 1); continue; }
      ctx.beginPath();
      ctx.arc(r.x, r.y, r.r, 0, Math.PI * 2);
      ctx.strokeStyle = `hsla(${r.hue},100%,72%,${r.life})`;
      ctx.lineWidth = 1 + 26 * r.life * r.life;
      ctx.shadowBlur = 40; ctx.shadowColor = `hsla(${r.hue},100%,60%,${r.life})`;
      ctx.stroke();
      ctx.shadowBlur = 0;
    }
    for (let i = parts.length - 1; i >= 0; i--) {
      const p = parts[i];
      if (p.mode === 'seek' && now >= p.delay) {
        p.vx += (p.tx - p.x) * 0.075; p.vy += (p.ty - p.y) * 0.075;
        p.vx *= 0.76; p.vy *= 0.76;
      } else {
        p.vy += p.g; p.vx *= p.f; p.vy *= p.f;
        if (p.mode === 'free') p.life -= p.decay;
      }
      p.x += p.vx; p.y += p.vy;
      if (p.life <= 0) { parts.splice(i, 1); continue; }
      const tw = p.mode === 'seek' ? 0.75 + 0.25 * Math.sin(now / 90 + p.ph) : p.life;
      ctx.fillStyle = `hsla(${p.hue},100%,${62 + 18 * tw}%,${Math.min(1, tw)})`;
      ctx.fillRect(p.x, p.y, p.s, p.s);
    }
    if (parts.length || rings.length) requestAnimationFrame(frame);
    else { running = false; ctx.clearRect(0, 0, W, H); }
  }
  const kick = () => { if (!running) { running = true; requestAnimationFrame(frame); } };
  return {
    size,
    burst(x, y, n, hue = 280, power = 14) {
      for (let i = 0; i < n; i++) {
        const a = Math.random() * Math.PI * 2, s = rand(1, power);
        parts.push({ x, y, vx: Math.cos(a) * s, vy: Math.sin(a) * s, g: 0.18, f: 0.985, life: 1, decay: rand(0.008, 0.022), s: rand(1, 3), hue: hue + rand(-40, 40), mode: 'free', ph: 0 });
      }
      kick();
    },
    ring(x, y, max, hue = 290, decay = 0.022) { rings.push({ x, y, r: 0, max, hue, life: 1, decay, speed: 0.07 }); kick(); },
    async word(text, hold = 1500) {
      trails = true;
      const off = document.createElement('canvas');
      off.width = W; off.height = H;
      const o = off.getContext('2d', { willReadFrequently: true });
      const fs = Math.min(W * 0.15, 210);
      o.font = `900 ${fs}px "Segoe UI Variable Display","Segoe UI",sans-serif`;
      o.letterSpacing = `${fs * 0.06}px`;
      o.textAlign = 'center'; o.textBaseline = 'middle'; o.fillStyle = '#fff';
      o.fillText(text, W / 2, H / 2);
      const data = o.getImageData(0, 0, W, H).data;
      const step = Math.max(3, Math.round(fs / 42));
      let pts = [];
      for (let y = 0; y < H; y += step) for (let x = 0; x < W; x += step) if (data[(y * W + x) * 4 + 3] > 140) pts.push([x, y]);
      pts.sort(() => Math.random() - 0.5);
      pts = pts.slice(0, 3200);
      const now = performance.now(), cx = W / 2, cy = H / 2;
      for (const [x, y] of pts) {
        const a = Math.random() * Math.PI * 2, s = rand(4, 26);
        parts.push({ x: cx, y: cy, vx: Math.cos(a) * s, vy: Math.sin(a) * s, g: 0, f: 0.93, life: 1, decay: 0, tx: x, ty: y, mode: 'seek', delay: now + rand(220, 700), ph: Math.random() * 6, s: rand(1.2, 2.6), hue: Math.random() < 0.12 ? 190 : 255 + (x / W) * 85 + rand(-10, 10) });
      }
      this.ring(cx, cy, Math.hypot(W, H) * 0.7, 290, 0.014);
      kick();
      await sleep(hold);
    },
    disperse() {
      trails = false;
      for (const p of parts) {
        const a = Math.atan2(p.y - H / 2, p.x - W / 2) + rand(-0.6, 0.6), s = rand(3, 16);
        p.mode = 'free'; p.vx = Math.cos(a) * s; p.vy = Math.sin(a) * s; p.g = 0; p.f = 0.96; p.decay = rand(0.012, 0.03);
      }
    },
    clear() { parts = []; rings = []; trails = false; },
  };
})();

function flash(peak = 1, dur = 700) {
  $('#flash').animate([{ opacity: 0 }, { opacity: peak, offset: 0.12 }, { opacity: 0 }], { duration: dur, easing: 'ease-out' });
}
function scramble(el, finalText, dur) {
  const chars = '01#%&*+=/<>?@$ABCDEF89';
  const start = performance.now();
  return new Promise(res => {
    (function tick() {
      const t = Math.min(1, (performance.now() - start) / dur);
      const n = Math.floor(t * finalText.length);
      let s = '';
      for (let i = 0; i < finalText.length; i++) s += i < n ? finalText[i] : chars[(Math.random() * chars.length) | 0];
      el.textContent = s;
      if (t < 1) requestAnimationFrame(tick); else res();
    })();
  });
}

async function reveal({ kind = 'main', recovery = null, viaRecovery = false } = {}) {
  if (busy) return;
  busy = true;
  S.kind = kind;
  const loading = loadVault();
  const er = eqBtn.getBoundingClientRect();
  const ox = er.left + er.width / 2, oy = er.top + er.height / 2;

  calcEl.classList.add('glitch');
  cExpr.textContent = '';
  scramble(cValue, 'ACCESS', 520);
  FX.burst(ox, oy, 90, 300, 9);
  await sleep(420);

  for (const b of $$('button', cKeys)) {
    const r = b.getBoundingClientRect();
    const dx = r.left + r.width / 2 - ox, dy = r.top + r.height / 2 - oy;
    const d = Math.hypot(dx, dy) || 1, force = rand(260, 560);
    b.animate([
      { transform: 'translate3d(0,0,0)', opacity: 1 },
      { transform: 'translate3d(0,0,60px) scale(1.08)', opacity: 1, offset: 0.15 },
      { transform: `translate3d(${(dx / d) * force}px, ${(dy / d) * force + 160}px, ${rand(200, 600)}px) rotate3d(${rand(-1, 1)},${rand(-1, 1)},${rand(-1, 1)},${rand(-540, 540)}deg)`, opacity: 0 },
    ], { duration: rand(800, 1150), delay: d * 1.1, easing: 'cubic-bezier(.3,.6,.4,1)', fill: 'forwards' });
  }
  FX.burst(ox, oy, 220, 320, 16);
  FX.ring(ox, oy, 420, 330, 0.03);
  await sleep(560);

  calcEl.animate([
    { transform: 'scale(1,1)', filter: 'brightness(1)' },
    { transform: 'scale(1,.006)', filter: 'brightness(6)', offset: 0.55 },
    { transform: 'scale(0,.006)', filter: 'brightness(14)' },
  ], { duration: 520, easing: 'cubic-bezier(.7,0,.3,1)', fill: 'forwards' });
  document.body.classList.add('dark');
  await sleep(500);
  flash(1, 800);
  FX.ring(innerWidth / 2, innerHeight / 2, Math.max(innerWidth, innerHeight), 280, 0.03);
  calcEl.hidden = true;

  FX.clear();
  await invoke('set_mode', { vault: true }).catch(console.error);
  mode = 'vault';
  FX.size();
  await sleep(60);
  await FX.word('NOCTURNE', 1550);
  flash(0.55, 600);

  await loading;
  const v = $('#vault');
  v.hidden = false;
  v.classList.add('entering');
  FX.disperse();
  v.animate([{ opacity: 0, transform: 'scale(1.08)', filter: 'blur(20px) brightness(2)' }, { opacity: 1, transform: 'none', filter: 'none' }], { duration: 900, easing: OUT });
  setView('home', true);
  setTimeout(() => v.classList.remove('entering'), 2600);
  busy = false;
  lastActivity = Date.now();
  if (recovery) setTimeout(() => showRecovery(recovery, true), 1300);
  else if (viaRecovery) setTimeout(promptResetCode, 1200);
}

async function lockVault(fast = false, alreadyLocked = false) {
  if (mode !== 'vault') return;
  if (busy && !alreadyLocked) return;
  busy = true;
  closePlayer(true);
  closeDialog();
  closePalette();
  if (!alreadyLocked) await invoke('lock').catch(console.error);
  const v = $('#vault');
  if (!fast) await v.animate([{ opacity: 1 }, { opacity: 0, transform: 'scale(.9)', filter: 'blur(16px)' }], { duration: 360, easing: 'cubic-bezier(.7,0,.84,0)' }).finished;
  v.hidden = true;
  wipeVaultDom();
  FX.clear();
  await invoke('set_mode', { vault: false }).catch(console.error);
  mode = 'calc';
  document.body.classList.remove('dark');
  for (const el of [calcEl, ...$$('button', cKeys)]) el.getAnimations().forEach(a => a.cancel());
  calcEl.classList.remove('glitch');
  resetCalc();
  renderCalc();
  calcEl.hidden = false;
  if (!fast) $$('button', cKeys).forEach((b, i) => b.animate([{ transform: 'translateY(-26px) scale(.9)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 520, delay: i * 14, easing: SPRING, fill: 'backwards' }));
  const st = await invoke('app_state').catch(() => null);
  if (st) { vaultSetup = st.setup; if (!vaultSetup) setupHint(HINT_START); }
  busy = false;
}

function wipeVaultDom() {
  S.items = []; S.collections = []; S.settings = null; S.sec = null; S.jobs.clear();
  for (const id of ['#grid', '#jobs', '#sResults', '#colGrid', '#subList', '#statsBody', '#infoCard', '#homeStats']) { const el = $(id); if (el) el.innerHTML = ''; }
  $$('.shelf .row').forEach(r => (r.innerHTML = ''));
  $$('.tab-body').forEach(t => (t.innerHTML = ''));
  $$('input', $('#vault')).forEach(i => { if (i.type !== 'checkbox') i.value = ''; });
  $('#infoCard').hidden = true;
}

listen('force-lock', ({ payload }) => {
  if (mode !== 'vault') return;
  lockVault(true, true);
  if (payload === 'sleep' || payload === 'system-lock') console.info('auto-locked:', payload);
});

async function loadVault() {
  try {
    const [items, cols, st, sec, jobs] = await Promise.all([
      invoke('list_items'), invoke('list_collections'), invoke('get_settings'), invoke('security_info'), invoke('list_jobs'),
    ]);
    S.items = items; S.collections = cols; S.settings = st.settings; S.cookieCount = st.cookies; S.sec = sec; S.kind = sec.kind;
    S.jobs.clear();
    jobs.forEach(j => S.jobs.set(j.id, j));
  } catch (e) { console.error(e); }
}
async function refreshItems() {
  if (mode !== 'vault') return;
  S.items = await invoke('list_items').catch(() => S.items);
  renderCurrent();
  renderMeter();
}

const VIEWS = ['home', 'library', 'collections', 'search', 'pull', 'subs', 'stats', 'settings'];
const RENDER = {};
function setView(v, initial = false) {
  S.view = v;
  $$('.nav-btn').forEach(b => b.classList.toggle('active', b.dataset.view === v));
  $$('.view').forEach(el => el.classList.toggle('active', el.id === `view-${v}`));
  $('#main').scrollTop = 0;
  renderCurrent();
  renderMeter();
  if (initial) updateBadge();
}
function renderCurrent() { RENDER[S.view]?.(); }
$$('.nav-btn').forEach(b => b.addEventListener('click', () => setView(b.dataset.view)));

function renderMeter() {
  const total = S.items.reduce((s, i) => s + i.size, 0);
  $('#meterSize').textContent = fmtSize(total);
  $('#meterCount').textContent = `${S.items.length} item${S.items.length === 1 ? '' : 's'} · AES-256-GCM`;
  $('#meterBar').style.width = `${Math.min(100, 6 + Math.log10(1 + total / 1e6) * 22)}%`;
}

let dialogClose = null;
function ask({ title, text = '', html = '', input = null, fields = null, ok = 'OK', cancel = 'Cancel', danger = false, wide = false, noCancel = false, validate = null }) {
  return new Promise(res => {
    const d = $('#dialog');
    const f = fields || (input !== null ? [{ id: '_', value: input }] : []);
    d.innerHTML = `<div class="backdrop"></div><div class="box ${wide ? 'wide' : ''}"><h3>${esc(title)}</h3>
      ${text ? `<p>${esc(text)}</p>` : ''}${html}
      ${f.map(x => `<label class="field"><input data-f="${x.id}" type="${x.type || 'text'}" value="${esc(x.value || '')}" placeholder="${esc(x.placeholder || '')}" spellcheck="false" autocomplete="off"></label>`).join('')}
      <div class="row">${noCancel ? '' : `<button class="btn" data-r="0">${esc(cancel)}</button>`}<button class="btn ${danger ? 'danger' : 'primary'}" data-r="1">${esc(ok)}</button></div></div>`;
    d.hidden = false;
    hydrateIcons(d);
    const inputs = $$('input[data-f]', d);
    if (inputs[0]) { inputs[0].focus(); inputs[0].select(); } else $('[data-r="1"]', d).focus();
    const collect = () => {
      if (!fields && input !== null) return inputs[0].value;
      if (!fields) return true;
      return Object.fromEntries(inputs.map(i => [i.dataset.f, i.value]));
    };
    const done = v => {
      dialogClose = null;
      d.classList.add('out');
      setTimeout(() => { d.hidden = true; d.classList.remove('out'); d.innerHTML = ''; }, 200);
      res(v);
    };
    const submit = () => {
      const v = collect();
      if (validate) { const err = validate(v, d); if (err) { toast(err, 'err'); return; } }
      done(v);
    };
    dialogClose = noCancel ? null : () => done(false);
    d.onclick = e => {
      const r = e.target.closest('[data-r]');
      if (r) r.dataset.r === '1' ? submit() : done(false);
      else if (e.target.classList.contains('backdrop') && !noCancel) done(false);
    };
    inputs.forEach(i => (i.onkeydown = e => { if (e.key === 'Enter') submit(); }));
  });
}
function closeDialog() { if (dialogClose) dialogClose(); }

function toast(msg, kind = 'info', ttl = 3600, progress = false) {
  const el = document.createElement('div');
  el.className = `toast ${kind}`;
  el.innerHTML = `<div class="t-msg">${esc(msg)}</div><small hidden></small>${progress ? '<div class="bar"><i style="--p:2%"></i></div>' : ''}`;
  $('#toasts').append(el);
  const close = () => { el.classList.add('out'); setTimeout(() => el.remove(), 350); };
  if (ttl) setTimeout(close, ttl);
  return {
    set(m, sub, pct) {
      $('.t-msg', el).textContent = m;
      const s = $('small', el);
      s.hidden = !sub; s.textContent = sub || '';
      const b = $('.bar i', el);
      if (b && pct != null) b.style.setProperty('--p', `${pct}%`);
    },
    done(m, k = 'ok') {
      el.className = `toast ${k}`;
      $('.t-msg', el).textContent = m;
      $('small', el).hidden = true;
      $('.bar', el)?.remove();
      setTimeout(close, k === 'err' ? 6000 : 3200);
    },
    close,
  };
}
const fail = e => toast(String(e), 'err', 6000);

function showRecovery(code, first = false) {
  const groups = code.match(/.{1,5}/g).map(g => `<span>${g}</span>`).join('');
  return ask({
    title: first ? 'Your recovery key' : 'New recovery key',
    html: `<p>If you forget your code, or this PC dies, these 40 digits open the vault on any machine. Type them on the calculator and press <b>=</b>, just like your code.</p>
      <div class="rk">${groups}</div>
      <p><b>It will never be shown again.</b> Write it on paper. Don't screenshot it (screenshots of this window come out black anyway).</p>
      <label class="chk"><input type="checkbox" id="rkOk"> I've written it down</label>`,
    ok: 'Done', noCancel: true, wide: true,
    validate: (_, d) => ($('#rkOk', d).checked ? null : 'Tick the box once it is written down'),
  });
}
listen('recovery-key', ({ payload }) => {
  toast('Master key rotated. Every file is re-encrypted.', 'ok', 6000);
  showRecovery(payload);
  loadVault().then(renderCurrent);
});
async function promptResetCode() {
  const r = await ask({
    title: 'Opened with the recovery key',
    text: `Set a new code for this PC now. It is bound to this Windows account. ${MIN_CODE}+ calculator keys, e.g. 4821*93+7705.`,
    fields: [{ id: 'a', type: 'password', placeholder: 'New code' }, { id: 'b', type: 'password', placeholder: 'New code again' }],
    ok: 'Set code',
    validate: v => codeProblem(normCode(v.a)) || (normCode(v.a) !== normCode(v.b) ? "Codes don't match" : null),
  });
  if (!r) return;
  try { await invoke('sec_reset_code', { new: normCode(r.a), bind: true }); toast('New code set', 'ok'); S.sec = await invoke('security_info'); }
  catch (e) { fail(e); }
}

const normCode = s => String(s || '').replace(/\s+/g, '').replace(/=$/, '').replace(/×/g, '*').replace(/÷/g, '/').replace(/[−–]/g, '-').replace(/±/g, 'n').replace(/√/g, 'r').replace(/²/g, 's');
function codeProblem(c) {
  if (![...c].every(ch => CODE_KEYS.includes(ch))) return 'Use only calculator keys: 0-9 . + - * / %  (± √ ² too)';
  if (c.length < MIN_CODE) return `Use at least ${MIN_CODE} keys`;
  if (new Set(c).size < 3) return 'Too simple: mix more keys';
  return null;
}
function codeBits(c) {
  if (!c) return 0;
  let bits = c.length * Math.log2(20);
  const uniq = new Set(c).size;
  bits *= Math.min(1, 0.45 + uniq / 12);
  if (/(.)\1\1/.test(c)) bits *= 0.8;
  if (/0123|1234|2345|3456|4567|5678|6789|9876|8765|7654|6543|5432|4321/.test(c)) bits *= 0.8;
  return Math.round(bits);
}

let palItems = [], palSel = 0;
const COMMANDS = [
  { t: 'Home', i: 'home', run: () => setView('home') },
  { t: 'Library', i: 'grid', run: () => setView('library') },
  { t: 'Collections', i: 'folder', run: () => setView('collections') },
  { t: 'Search the web', i: 'globe', run: () => { setView('search'); $('#sQuery').focus(); } },
  { t: 'Pull a link', i: 'download', run: () => { setView('pull'); $('#pullUrl').focus(); } },
  { t: 'Subscriptions', i: 'rss', run: () => setView('subs') },
  { t: 'Stats', i: 'chart', run: () => setView('stats') },
  { t: 'Settings', i: 'sliders', run: () => setView('settings') },
  { t: 'Security settings', i: 'shield', run: () => { setView('settings'); setTab('security'); } },
  { t: 'Add files…', i: 'plus', run: () => pickImport() },
  { t: 'Generate hover previews & thumbnails', i: 'zap', run: () => invoke('regen_previews').then(() => toast('Queued preview generation')).catch(fail) },
  { t: 'Update yt-dlp', i: 'refresh', run: () => invoke('update_ytdlp').then(() => toast('Updating yt-dlp…')).catch(fail) },
  { t: 'Toggle grid / list view', i: 'list', run: () => setViewMode(S.settings?.view_mode === 'list' ? 'grid' : 'list') },
  { t: 'Lock vault', i: 'lock', k: 'Esc', run: () => lockVault() },
];
function openPalette() {
  if (mode !== 'vault' || busy) return;
  $('#palette').hidden = false;
  const inp = $('#palIn');
  inp.value = '';
  renderPalette('');
  inp.focus();
}
function closePalette() { $('#palette').hidden = true; }
function renderPalette(q) {
  q = q.trim().toLowerCase();
  const cmds = COMMANDS.filter(c => !q || c.t.toLowerCase().includes(q)).map(c => ({ ...c, kind: 'cmd' }));
  const its = q ? S.items.filter(i => i.name.toLowerCase().includes(q) || (i.tags || []).some(t => t.toLowerCase().includes(q))).slice(0, 12)
    .map(i => ({ t: i.name, i: i.kind === 'video' ? 'film' : i.kind === 'image' ? 'image' : i.kind === 'audio' ? 'music' : 'file', k: i.kind, run: () => openItem(i.id) })) : [];
  const web = q.length > 1 ? [{ t: `Search the web for “${q}”`, i: 'globe', run: () => { setView('search'); $('#sQuery').value = q; runSearch(); } }] : [];
  const link = /^https?:\/\//i.test(q) ? [{ t: 'Pull this link', i: 'download', run: () => pullUrl(q) }] : [];
  palItems = [...link, ...its, ...cmds, ...web];
  palSel = 0;
  $('#palList').innerHTML = palItems.map((p, i) => `<div class="pal-item ${i === 0 ? 'on' : ''}" data-i="${i}">${ic(p.i)}<span>${esc(p.t)}</span>${p.k ? `<small>${esc(p.k)}</small>` : ''}</div>`).join('');
}
function runPal(i) { const p = palItems[i]; closePalette(); p?.run(); }
$('#palIn').addEventListener('input', e => renderPalette(e.target.value));
$('#palIn').addEventListener('keydown', e => {
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault();
    palSel = (palSel + (e.key === 'ArrowDown' ? 1 : -1) + palItems.length) % Math.max(1, palItems.length);
    $$('.pal-item').forEach((el, i) => el.classList.toggle('on', i === palSel));
    $$('.pal-item')[palSel]?.scrollIntoView({ block: 'nearest' });
  } else if (e.key === 'Enter') { e.preventDefault(); runPal(palSel); }
  else if (e.key === 'Escape') { e.stopPropagation(); closePalette(); }
});
$('#palList').addEventListener('click', e => { const it = e.target.closest('.pal-item'); if (it) runPal(+it.dataset.i); });
$('#palette .backdrop').addEventListener('click', closePalette);
$('#paletteBtn').addEventListener('click', openPalette);

$('#lockBtn').addEventListener('click', () => lockVault());
$('#wMin').addEventListener('click', () => appWin.minimize());
$('#wMax').addEventListener('click', () => appWin.toggleMaximize());
$('#wClose').addEventListener('click', async () => { await invoke('lock').catch(() => {}); appWin.close(); });

const spot = $('#spot');
let spotRaf = 0;
addEventListener('pointermove', e => {
  if (mode !== 'vault' || spotRaf) return;
  spotRaf = requestAnimationFrame(() => {
    spot.style.setProperty('--sx', `${e.clientX}px`);
    spot.style.setProperty('--sy', `${e.clientY}px`);
    spotRaf = 0;
  });
}, { passive: true });

let lastActivity = Date.now();
['pointermove', 'pointerdown', 'keydown', 'wheel'].forEach(ev => addEventListener(ev, () => (lastActivity = Date.now()), { passive: true }));
setInterval(() => {
  if (mode !== 'vault' || busy || !S.settings?.autolock_min) return;
  if (typeof isPlaying === 'function' && isPlaying()) { lastActivity = Date.now(); return; }
  if (Date.now() - lastActivity > S.settings.autolock_min * 60000) lockVault();
}, 5000);

let snapT = 0;
addEventListener('resize', () => {
  if (mode !== 'calc' || busy || innerWidth < 420) return;
  clearTimeout(snapT);
  snapT = setTimeout(() => { if (mode === 'calc' && innerWidth >= 420) invoke('set_mode', { vault: false }).catch(() => {}); }, 60);
});

addEventListener('contextmenu', e => { if (!e.target.closest('input, textarea')) e.preventDefault(); });
