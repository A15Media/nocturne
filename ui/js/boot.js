'use strict';

addEventListener('keydown', e => {
  if (mode === 'calc') { if (!busy) calcKeydown(e); return; }
  if (busy || !$('#palette').hidden) return;
  const k = e.key.toLowerCase();
  if ((e.ctrlKey || e.metaKey) && k === 'k') { e.preventDefault(); return openPalette(); }
  if ((e.ctrlKey || e.metaKey) && k === 'l') { e.preventDefault(); return lockVault(); }
  if (!$('#dialog').hidden) { if (e.key === 'Escape') { e.preventDefault(); closeDialog(); } return; }
  if (PL.open) { if (playerKey(e)) e.preventDefault(); return; }
  if (e.key === 'Escape') {
    e.preventDefault();
    if (document.activeElement?.matches('input, textarea')) return document.activeElement.blur();
    if (selected.size) { selected.clear(); return RENDER.library(); }
    return lockVault(true);
  }
  if (e.key === '/' && !e.target.closest('input, textarea, select')) {
    e.preventDefault();
    if (S.view !== 'library') setView('library');
    $('#search').focus();
  }
});

(async () => {
  renderCalc();
  const st = await invoke('app_state').catch(() => ({ setup: false }));
  vaultSetup = st.setup;
  if (!vaultSetup) setupHint(HINT_START);
})();
