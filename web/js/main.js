// Boot + wiring. Live recompute on every input change (debounced 120 ms).

import { state, buildRequest, DEFAULT_FORM } from './state.js';
import * as api from './api.js';
import { setLang, getLang, t, onLang, applyStatic } from './i18n.js';
import { $, $$, el, debounce, setUnits, getUnits, fmtMs, fmtLen, fmtNum, toast, download, levelName } from './util.js';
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
let pendingApply = null; // { what, metric, expected, before } of an applied suggestion/alternative, reported after the recompute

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
    const msg = e.code === 'timeout' || e.name === 'AbortError' ? t('errTimeout') : e.message;
    ui.setEngineChip('err', t('calcErr'), msg);
    ui.renderMessages(null, [{ level: 'error', code: 'engine', text: `${t('errEngine')}: ${msg}` }]);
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
  if (pendingApply) reportApplied(res);
}

function look() {
  const p = state.form.product;
  return { color: p.color || '#ff4d6d', name: p.name || 'Toy', hangTab: !!state.form.blister.hangTab };
}

function render() {
  const res = state.response;
  const opt = res?.pallets?.[state.option] || null;
  ui.renderKpis(res, opt);
  $$('#kpis .k-sub').forEach((n) => { n.title = n.textContent; });
  ui.renderDetails(res, opt, state.option);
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
  pendingApply = { what: `${s.to.length}×${s.to.width}×${s.to.height}`, metric: s.metric, expected: s.after, before };
}

/** After the recompute: tell what the applied change really gave (the full solve may pick other case counts). */
function reportApplied(res) {
  const { what, metric, expected, before } = pendingApply;
  pendingApply = null;
  const tot = res.totals || {};
  const got = metric === 'unitsPerContainer' ? tot.unitsPerContainerPallets : tot.unitsPerPallet;
  const per = metric === 'unitsPerContainer' ? t('container').toLowerCase() : 'pallet';
  let msg = t('applied', { what });
  if (got != null) {
    msg += ` → ${fmtNum(got)} / ${per}`;
    if (expected != null && Math.abs(got - expected) > 0.5) msg += ` (${t('predicted')} ${fmtNum(expected)})`;
  }
  toast(msg, { action: { label: t('undo'), fn: () => { state.restore(before); ui.syncForm(); } }, ms: 7000 });
}

/**
 * "Gebruik" on an alternative: pin the whole chain it shows, not only the top count. With only the
 * top count fixed the engine would re-pick the inner count and the arrangements, which can give a
 * different chain than the one on the card. Designed cases get their count and size fixed; levels
 * the user had fixed already keep their size.
 */
function useAlternative(a) {
  const top = a.chain[a.chain.length - 1];
  const before = state.snapshot();
  state.change((f) => {
    for (const l of a.chain) {
      if (l.level === 'blister') {
        const cur = Math.max(1, Math.round(+f.blister.units) || 1);
        if (l.childCount && l.childCount !== cur) f.blister.units = l.childCount;
      } else if (l.level === 'inner' || l.level === 'outer') {
        const c = f[l.level];
        c.enabled = true;
        c.count = String(l.childCount);
        if (l.designed !== false && l.dims) c.dims = { length: l.dims.length, width: l.dims.width, height: l.dims.height };
      }
    }
  });
  ui.syncForm();
  // reported after the recompute, with what the engine really gives for the pinned chain
  pendingApply = { what: `${fmtNum(top.units)} / ${levelName(top.level).toLowerCase()}`, metric: 'unitsPerPallet', expected: a.totals?.unitsPerPallet, before };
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
  $('#tbKeys').addEventListener('click', (e) => { e.stopPropagation(); toggleKeys(); });
  document.addEventListener('click', (e) => { if (!e.target.closest('#keysPop')) toggleKeys(false); });
}

function playBuild() {
  const lr = $('#layers');
  if (!viewer.layerCount()) return;
  viewer.playBuild((p) => {
    // the layer count of the scene now shown (a recompute stops the animation, see Drill.clear)
    const n = viewer.layerCount();
    setRange(lr, Math.min(n, Math.floor(p)));
    $('#layersOut').textContent = `${Math.min(n, Math.floor(p))}/${n}`;
  });
}

function onLevel() {
  // the pallet crumb counts the cases of the option shown in 3D (the selected one, not always rank 1)
  ui.renderCrumbs(viewer.drill.crumbs(), state.response, (d) => viewer.goDepth(d), viewer.drill.opt);
  syncToolbar();
  requestAnimationFrame(() => viewer.layout());
  const a = viewer.drill.active;
  $('#hint').textContent = a && viewer.drill.depth < viewer.drill.levels.length - 1 ? `${t('clickToOpen')} · ${t('escUp')}` : viewer.drill.depth > 0 ? t('escUp') : '';
}

/** The part of the 3D viewport not covered by floating panels (the camera frames the load in it). */
function freeRect() {
  const host = $('#viewport').getBoundingClientRect();
  const rect = (sel) => $(sel).getBoundingClientRect();
  // only panels that float over the viewport count (in the stacked phone layout they sit below it)
  const over = (r) => r.width > 0 && r.height > 0 && r.bottom > host.top + 1 && r.top < host.bottom - 1 && r.right > host.left + 1 && r.left < host.right - 1;
  let left = 12, right = host.width - 12, top = 12, bottom = host.height - 12;
  const l = rect('#inputCard');
  if (over(l)) left = Math.max(left, l.right - host.left + 12);
  const r = rect('#results');
  if (over(r)) {
    if (r.left > host.left + host.width * 0.55) right = Math.min(right, r.left - host.left - 12);
    else if (r.top > host.top + host.height * 0.5) bottom = Math.min(bottom, r.top - host.top - 12);
  }
  for (const sel of ['#crumbs', '#kpis', '.topbar']) {
    const c = rect(sel);
    if (over(c)) top = Math.max(top, c.bottom - host.top + 12);
  }
  const tb = rect('#toolbar');
  if (over(tb)) bottom = Math.min(bottom, tb.top - host.top - 12);
  return { left, right: Math.max(left + 100, right), top, bottom: Math.max(top + 100, bottom) };
}

// ---- keyboard ---------------------------------------------------------------------------------

function initKeys(sheet) {
  window.addEventListener('keydown', (e) => {
    const tag = (e.target.tagName || '').toLowerCase();
    if (e.key === 'Escape') {
      if (sheet.isOpen()) { sheet.close(); return; }
      if (!$('#exportMenu').hidden) { $('#exportMenu').hidden = true; return; }
      if (!$('#keysPop').hidden) { toggleKeys(false); return; }
      if (tag === 'input' || tag === 'select') { e.target.blur(); return; }
      viewer?.up();
      return;
    }
    if (tag === 'input' || tag === 'select' || tag === 'textarea' || e.ctrlKey || e.metaKey || e.altKey) return;
    if (document.body.classList.contains('batch')) return;
    if (!viewer) return;
    const k = e.key.toLowerCase();
    if (e.key === '?') toggleKeys();
    else if (k === 'e') setExplodeAnimated(+$('#explode').value > 5 ? 0 : 0.6);
    else if (k === 'l') stepLayer();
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
    e.stopPropagation();
    const b = e.target.closest('[data-export]');
    if (!b || b.disabled) return;
    menu.hidden = true;
    doExport(b.dataset.export);
  });
  $$('.tabs .tab').forEach((b) => b.addEventListener('click', () => setTab(b.dataset.tab)));
}

// ---- exports ----------------------------------------------------------------------------------

const SERVER_FORMAT = { xlsx: 'xlsx', csv: 'csv', svg: 'svg', srvpng: 'png', srvreport: 'report', legacy: 'legacy' };

async function doExport(kind) {
  const name = state.form.product.name;
  if (kind === 'png') { if (viewer) exportPng(viewer, name); return; }
  if (kind === 'json') { exportJson(state.request, state.response, name); return; }
  if (kind === 'copy') { copyRequest(state.request || lastReq); return; }
  if (kind === 'report') { if (viewer) printReport(viewer, state.request, state.response, state.option); return; }
  const fmt = SERVER_FORMAT[kind];
  if (!fmt) return;
  if (api.getMode() !== 'server') { toast(t('serverOnlyLong'), { kind: 'warn' }); return; }
  try {
    // state.option is the 0-based index of the selected option card; the server counts options from 1
    const { blob, filename } = await api.exportFile(fmt, state.request || buildRequest(), state.option + 1);
    download(filename, blob);
    // xlsx/csv/report/legacy always describe the recommended option: say so when another one is selected
    const adviceOnly = state.option > 0 && !api.OPTION_FORMATS.has(fmt);
    toast(`${t('saved')}: ${filename}${adviceOnly ? ` · ${t('exportAdviceOnly')}` : ''}`, adviceOnly ? { kind: 'warn', ms: 7000 } : undefined);
  } catch (e) {
    toast(e.code === 'unsupported' ? t('exportUnsupported') : `${t('exportFailed')}: ${e.code === 'timeout' ? t('errTimeout') : e.message}`, { kind: 'error', ms: 6000 });
  }
}

// ---- server status (demo badge, token prompt, reconnect) ---------------------------------------

function askToken() {
  const v = window.prompt(t('tokenPrompt'));
  if (v && v.trim()) api.useToken(v.trim());
}

/** Explain at start-up why the demo model is used when the server answered but could not be used. */
function reportServerProblem() {
  const pb = api.getProblem();
  if (pb?.kind === 'auth') toast(t('authNeeded', { msg: pb.message }), { kind: 'error', ms: 20000, action: { label: t('enterToken'), fn: askToken } });
  else if (pb?.kind === 'error') toast(t('serverErrDemo', { msg: pb.message }), { kind: 'warn', ms: 9000 });
}

function syncDemoBadge(m) {
  const badge = $('#demoBadge');
  badge.hidden = m !== 'mock';
  const pb = api.getProblem();
  badge.dataset.i18nTitle = pb?.kind === 'auth' ? 'demoAuthTitle' : pb?.kind === 'error' ? 'demoErrTitle' : 'demoTitle';
  badge.title = t(badge.dataset.i18nTitle);
  badge.style.cursor = pb?.kind === 'auth' ? 'pointer' : '';
}

/** The server came back after a fallback: load its presets and customer profiles again. */
async function refreshServerData() {
  try {
    const [presets, profiles] = await Promise.all([api.presets(), api.profiles()]);
    state.presets = presets;
    state.profiles = profiles;
    ui.fillPickers();
  } catch { /* keep what we have */ }
}

function syncExportMode(m) {
  const server = m === 'server';
  $$('#exportMenu [data-server]').forEach((b) => {
    b.disabled = !server;
    b.title = server ? '' : t('serverOnlyLong');
  });
  $('#exportNote').hidden = server;
}

// ---- shortcuts popover --------------------------------------------------------------------------

const SHORTCUTS = [['1 – 4', 'sc_14'], ['E', 'sc_e'], ['B', 'sc_b'], ['L', 'sc_l'], ['F', 'sc_f'], ['O', 'sc_o'], ['D', 'sc_d'], ['Esc', 'sc_esc'], ['↑ ↓', 'sc_arrows'], ['?', 'sc_help']];

function toggleKeys(force) {
  const pop = $('#keysPop');
  const show = force ?? pop.hidden;
  if (show) {
    pop.textContent = '';
    pop.append(el('div.kp-title', { text: t('shortcuts') }), ...SHORTCUTS.map(([k, d]) => el('div.kp-row', null, el('kbd', { text: k }), el('span', { text: t(d) }))));
  }
  pop.hidden = !show;
}

/** Layer-by-layer stepping (L): 1, 2, ... n, then everything again. */
function stepLayer() {
  if (!viewer) return;
  const lr = $('#layers');
  const n = viewer.layerCount();
  if (!n) return;
  const cur = +lr.value >= n ? 0 : +lr.value;
  const next = cur + 1;
  viewer.setBuild(next >= n ? Infinity : next);
  setRange(lr, next);
  $('#layersOut').textContent = `${next}/${n}`;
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
  // no requestAnimationFrame here: it does not run in a hidden/minimised window, the CSS transition is enough
  $('#boot').classList.add('done');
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
      // the packaging levels of the row (product = case when the row has none); fixed sizes, flutes
      // and walls of an earlier design do not belong to this row
      for (const k of ['blister', 'inner', 'outer']) {
        const def = structuredClone(DEFAULT_FORM[k]);
        f[k].dims = def.dims;
        if ('flute' in def) { f[k].flute = def.flute; f[k].wall = def.wall; }
      }
      f.blister.enabled = !!req.blister?.enabled;
      f.blister.units = req.blister?.units || DEFAULT_FORM.blister.units;
      for (const k of ['inner', 'outer']) {
        f[k].enabled = !!req[k]?.enabled;
        f[k].count = req[k]?.count ? String(req[k].count) : 'auto';
      }
      if (req.quantity) f.quantity = req.quantity;
    });
    ui.syncForm();
    setTab('design');
  });
  onLang(() => { applyStatic(document); syncExportMode(api.getMode()); });
  let dataLoaded = false;
  api.onMode((m) => {
    syncDemoBadge(m);
    syncExportMode(m);
    if (!dataLoaded) return; // start-up transitions are reported by reportServerProblem()
    if (m === 'server') { toast(t('serverBack')); refreshServerData(); }
    else if (m === 'mock' && api.getProblem()?.kind === 'unreachable') toast(t('errNetwork'), { kind: 'warn', ms: 6000 });
  });
  $('#demoBadge').addEventListener('click', () => { if (api.getProblem()?.kind === 'auth') askToken(); });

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
      axisLabel: (ax) => ({ length: 'L', width: getLang() === 'en' ? 'W' : 'B', height: 'H' })[ax],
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
  dataLoaded = true;
  applySettings();
  ui.fillPickers();
  syncDemoBadge(api.getMode());
  reportServerProblem();
  await scenePromise.catch((e) => {
    console.error(e);
    toast('WebGL: ' + e.message, { kind: 'error', ms: 8000 });
  });
  await solve();
  setTimeout(hideBoot, 2500);
}

boot();
