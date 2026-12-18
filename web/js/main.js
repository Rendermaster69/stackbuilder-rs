// Boot + wiring. Live recompute on every input change (debounced 120 ms).

import { state, buildRequest } from './state.js';
import * as api from './api.js';
import { setLang, getLang, t, onLang, applyStatic } from './i18n.js';
import { $, $$, debounce, setUnits, getUnits, fmtMs, fmtLen, toast } from './util.js';
import * as ui from './ui.js';
import { initBatch } from './batch.js';
import { exportPng, exportJson, copyRequest, printReport } from './report.js';

const LS_PREFS = 'sb.prefs';
let prefs = { ao: true, dims: true };
try { prefs = { ...prefs, ...JSON.parse(localStorage.getItem(LS_PREFS) || '{}') }; } catch { /* ignore */ }
const savePrefs = () => { try { localStorage.setItem(LS_PREFS, JSON.stringify(prefs)); } catch { /* ignore */ } };

let viewer = null;
let seq = 0;
let lastReq = null;

// ---- settings (language / units / margins) ------------------------------------------------------

function applySettings() {
  setUnits(state.settings.units);
  setLang(state.settings.language);
  $$('#unitSeg button').forEach((b) => b.classList.toggle('on', b.dataset.unit === getUnits()));
  $$('#langSeg button').forEach((b) => b.classList.toggle('on', b.dataset.lang === getLang()));
  ui.refreshUnitLabels();
}
const saveSettings = debounce(() => api.putSettings(state.settings), 400);

// ---- solve ------------------------------------------------------------------------------------

async function solve() {
  const my = ++seq;
  const req = buildRequest();
  lastReq = req;
  const busy = setTimeout(() => { if (my === seq) ui.setEngineChip('busy', t('calcBusy')); }, 150);
  let out;
  try {
    out = await api.solve(req);
  } catch (e) {
    clearTimeout(busy);
    if (my !== seq) return;
    ui.setEngineChip('err', t('calcErr'), e.message);
    ui.renderMessages(null, [{ level: 'error', code: 'engine', text: `${t('errEngine')}: ${e.message}` }]);
    return;
  }
  clearTimeout(busy);
  if (my !== seq) return; // a newer request is on its way
  const { res, ms, source } = out;
  state.request = req;
  state.response = res;
  state.option = 0;
  ui.setEngineChip(res.ok ? 'ok' : 'err', t('calcIn', { ms: fmtMs(res.elapsedMs ?? ms) }), `${res.engine} · ${source} · round trip ${fmtMs(ms)}`);
  render();
}

function look() {
  const p = state.form.product;
  return { color: p.color || '#ff4d6d', name: p.name || 'Toy', hangTab: !!state.form.blister.hangTab };
}

function render() {
  const res = state.response;
  const opt = res?.pallets?.[state.option] || null;
  ui.renderKpis(res, opt);
  ui.renderOptions(res, state.option, (i) => { state.option = i; render(); });
  ui.renderSuggestions(res, applySuggestion);
  ui.renderAlternatives(res, useAlternative);
  ui.renderMessages(res);
  viewer?.setResult(res?.ok || res?.pallets?.length ? res : null, state.option, look());
  syncToolbar();
  hideBoot();
}

function applySuggestion(s) {
  const before = state.snapshot();
  state.change((f) => {
    if (s.level === 'product') Object.assign(f.product, { length: s.to.length, width: s.to.width, height: s.to.height });
    else if (s.level === 'blister' || s.level === 'inner' || s.level === 'outer') {
      f[s.level].enabled = true;
      f[s.level].dims = { length: s.to.length, width: s.to.width, height: s.to.height };
    }
  });
  ui.syncForm();
  toast(t('applied', { what: `${s.to.length}×${s.to.width}×${s.to.height}` }), { action: { label: t('undo'), fn: () => { state.restore(before); ui.syncForm(); } }, ms: 6000 });
}

function useAlternative(a) {
  const top = a.chain[a.chain.length - 1];
  const before = state.snapshot();
  state.change((f) => {
    if (top.level === 'outer') f.outer.count = String(top.childCount);
    else if (top.level === 'inner') f.inner.count = String(top.childCount);
  });
  ui.syncForm();
  toast(t('applied', { what: `${top.units} / ${top.level}` }), { action: { label: t('undo'), fn: () => { state.restore(before); ui.syncForm(); } } });
}

// ---- toolbar & 3D -----------------------------------------------------------------------------

function setRange(input, v) {
  input.value = v;
  const max = +input.max || 1;
  input.style.setProperty('--p', `${((+input.value - +input.min) / (max - +input.min || 1)) * 100}%`);
}

function syncToolbar() {
  if (!viewer) return;
  const n = viewer.layerCount();
  const lr = $('#layers');
  lr.max = String(Math.max(1, n));
  setRange(lr, n);
  $('#layersOut').textContent = n ? `${n}/${n}` : '–';
  lr.disabled = !n;
  setRange($('#explode'), 0);
  $('#explodeOut').textContent = '0%';
  $('#tbOrtho').classList.toggle('on', viewer.isOrtho());
  $('#tbDims').classList.toggle('on', viewer.getDims());
  $('#tbAO').classList.toggle('on', viewer.getAO());
}

function setExplodeAnimated(to) {
  const inp = $('#explode');
  const from = +inp.value / 100;
  const t0 = performance.now();
  const step = (now) => {
    const k = Math.min(1, (now - t0) / 450);
    const e = 1 - Math.pow(1 - k, 3);
    const v = from + (to - from) * e;
    viewer.setExplode(v);
    setRange(inp, Math.round(v * 100));
    $('#explodeOut').textContent = `${Math.round(v * 100)}%`;
    if (k < 1) requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
}

function initToolbar() {
  $$('#toolbar [data-view]').forEach((b) => b.addEventListener('click', () => viewer.setView(b.dataset.view)));
  $('#tbOrtho').addEventListener('click', () => { viewer.setOrtho(!viewer.isOrtho()); syncToolbar(); });
  $('#tbFit').addEventListener('click', () => viewer.fit());
  $('#tbDims').addEventListener('click', () => { prefs.dims = !viewer.getDims(); viewer.setDims(prefs.dims); savePrefs(); syncToolbar(); });
  $('#tbAO').addEventListener('click', () => { prefs.ao = !viewer.getAO(); viewer.setAO(prefs.ao); savePrefs(); syncToolbar(); });
  const ex = $('#explode');
  ex.addEventListener('input', () => {
    viewer.setExplode(+ex.value / 100);
    setRange(ex, ex.value);
    $('#explodeOut').textContent = `${ex.value}%`;
  });
  const lr = $('#layers');
  lr.addEventListener('input', () => {
    const n = +lr.max;
    viewer.setBuild(+lr.value >= n ? Infinity : +lr.value);
    setRange(lr, lr.value);
    $('#layersOut').textContent = `${lr.value}/${n}`;
  });
  $('#tbBuild').addEventListener('click', playBuild);
}

function playBuild() {
  const lr = $('#layers');
  const n = viewer.layerCount();
  if (!n) return;
  viewer.playBuild((p) => {
    setRange(lr, Math.floor(p));
    $('#layersOut').textContent = `${Math.min(n, Math.floor(p))}/${n}`;
  });
}

function onLevel() {
  ui.renderCrumbs(viewer.drill.crumbs(), state.response, (d) => viewer.goDepth(d));
  syncToolbar();
  requestAnimationFrame(() => viewer.layout());
  const a = viewer.drill.active;
  $('#hint').textContent = a && viewer.drill.depth < viewer.drill.levels.length - 1 ? `${t('clickToOpen')} · ${t('escUp')}` : viewer.drill.depth > 0 ? t('escUp') : '';
}

function freeRect() {
  const host = $('#viewport').getBoundingClientRect();
  const l = $('#inputCard').getBoundingClientRect();
  const r = $('#results').getBoundingClientRect();
  const c = $('#crumbs').getBoundingClientRect();
  const k = $('#kpis').getBoundingClientRect();
  const tb = $('#toolbar').getBoundingClientRect();
  const left = l.right - host.left + 12;
  const right = r.left > host.width * 0.55 ? r.left - host.left - 12 : host.width - 12;
  const top = Math.max(c.bottom, k.bottom) - host.top + 12;
  const bottom = Math.min(tb.top, r.top > host.height * 0.5 ? r.top : Infinity) - host.top - 12;
  return { left, right: Math.max(left + 100, right), top, bottom: Math.max(top + 100, bottom) };
}

// ---- keyboard ---------------------------------------------------------------------------------

function initKeys(sheet) {
  window.addEventListener('keydown', (e) => {
    const tag = (e.target.tagName || '').toLowerCase();
    if (e.key === 'Escape') {
      if (sheet.isOpen()) { sheet.close(); return; }
      if (!$('#exportMenu').hidden) { $('#exportMenu').hidden = true; return; }
      if (tag === 'input' || tag === 'select') { e.target.blur(); return; }
      viewer?.up();
      return;
    }
    if (tag === 'input' || tag === 'select' || tag === 'textarea' || e.ctrlKey || e.metaKey || e.altKey) return;
    if (document.body.classList.contains('batch')) return;
    const k = e.key.toLowerCase();
    if (k === 'e') setExplodeAnimated(+$('#explode').value > 5 ? 0 : 0.6);
    else if (k === '1') viewer.setView('iso');
    else if (k === '2') viewer.setView('front');
    else if (k === '3') viewer.setView('side');
    else if (k === '4') viewer.setView('top');
    else if (k === 'f') viewer.fit();
    else if (k === 'b') playBuild();
    else if (k === 'o') { viewer.setOrtho(!viewer.isOrtho()); syncToolbar(); }
    else if (k === 'd') $('#tbDims').click();
    else return;
    e.preventDefault();
  });
}

// ---- top bar ----------------------------------------------------------------------------------

function initTopbar() {
  $('#unitSeg').addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    state.settings.units = b.dataset.unit;
    applySettings();
    ui.syncForm();
    saveSettings();
    render();
  });
  $('#langSeg').addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    state.settings.language = b.dataset.lang;
    applySettings();
    ui.fillPickers();
    saveSettings();
    render();
  });
  const menu = $('#exportMenu');
  $('#btnExport').addEventListener('click', (e) => { e.stopPropagation(); menu.hidden = !menu.hidden; });
  document.addEventListener('click', () => { menu.hidden = true; });
  menu.addEventListener('click', (e) => {
    const b = e.target.closest('[data-export]');
    if (!b) return;
    menu.hidden = true;
    const name = state.form.product.name;
    if (b.dataset.export === 'png') exportPng(viewer, name);
    else if (b.dataset.export === 'json') exportJson(state.request, state.response, name);
    else if (b.dataset.export === 'copy') copyRequest(state.request || lastReq);
    else if (b.dataset.export === 'report') printReport(viewer, state.request, state.response, state.option);
  });
  $$('.tabs .tab').forEach((b) => b.addEventListener('click', () => setTab(b.dataset.tab)));
}

function setTab(tab) {
  $$('.tabs .tab').forEach((b) => b.classList.toggle('active', b.dataset.tab === tab));
  const batch = tab === 'batch';
  $('#batchView').hidden = !batch;
  $('#app').classList.toggle('batch-mode', batch);
  document.body.classList.toggle('batch', batch);
}

let booted = false;
function hideBoot() {
  if (booted) return;
  booted = true;
  requestAnimationFrame(() => $('#boot').classList.add('done'));
}

// ---- boot -------------------------------------------------------------------------------------

async function boot() {
  // Paint the static UI immediately in the stored language, then load the 3D + data.
  try {
    const local = JSON.parse(localStorage.getItem('sb.settings') || 'null');
    if (local) state.settings = { ...state.settings, ...local, margins: { ...state.settings.margins, ...(local.margins || {}) } };
  } catch { /* ignore */ }
  applySettings();
  ui.initForm();
  ui.syncForm();
  initTopbar();
  const sheet = ui.initMargins(() => { saveSettings(); solve(); });
  initKeys(sheet);
  initBatch((req) => {
    // open a batch row in the designer
    state.change((f) => {
      Object.assign(f.product, { name: req.product.name || '', sku: req.product.sku || '', length: req.product.length, width: req.product.width, height: req.product.height, weight: req.product.weight ?? null });
    });
    ui.syncForm();
    setTab('design');
  });
  onLang(() => { applyStatic(document); });
  api.onMode((m) => { $('#demoBadge').hidden = m !== 'mock'; });

  const debounced = debounce(solve, 120);
  state.on('form', () => debounced());
  state.on('formReplaced', () => { ui.syncForm(); });

  // 3D viewer (three.js is ~750 kB; the UI above is already usable while it loads)
  const scenePromise = import('./scene.js').then(({ createViewer }) => {
    viewer = createViewer($('#viewport'), {
      getFreeRect: freeRect,
      onLevel,
      onHover: (h, x, y) => ui.showTooltip(h, x, y, state.response),
      fmtLen: (mm) => fmtLen(Math.round(mm)),
    });
    viewer.setAO(prefs.ao);
    viewer.setDims(prefs.dims);
    initToolbar();
    window.addEventListener('resize', () => viewer.layout());
    window.__sb = { viewer, state };
  });

  await api.init();
  const [presets, profiles, settings] = await Promise.all([api.presets(), api.profiles(), api.getSettings()]);
  state.presets = presets;
  state.profiles = profiles;
  state.settings = { ...state.settings, ...settings };
  applySettings();
  ui.fillPickers();
  await scenePromise.catch((e) => {
    console.error(e);
    toast('WebGL: ' + e.message, { kind: 'error', ms: 8000 });
  });
  await solve();
  setTimeout(hideBoot, 2500);
}

boot();
