// DOM side of the app: the input card, KPI strip, option cards, suggestions, alternatives,
// messages, breadcrumbs, tooltip and the margins sheet.

import { state } from './state.js';
import { t, tag, getLang } from './i18n.js';
import {
  $, $$, el, esc, fmtNum, fmtLen, fmtLenRaw, fmtDims, fmtKg, fmtPct, parseNum, parseLen, lenToInput, numToInput,
  tweenNumber, toast, levelName, getUnits,
} from './util.js';
import { patternSvg } from './svg.js';
import { DEFAULT_MARGINS } from './mock.js';

const SWATCHES = ['#ff4d6d', '#ff9f1c', '#ffd23f', '#3ddc97', '#4cc9f0', '#7b61ff', '#f72585', '#e9ecef'];

// ------------------------------------------------------------------------------------------------
// Form binding
// ------------------------------------------------------------------------------------------------

const binders = [];

/** kind: 'len' (mm, unit aware) | 'num' | 'int' | 'text' | 'check' */
function bind(node, kind, get, set) {
  if (!node) return;
  const b = { node, kind, get, set };
  binders.push(b);
  const ev = kind === 'check' ? 'change' : 'input';
  node.addEventListener(ev, () => {
    let v;
    if (kind === 'check') v = node.checked;
    else if (kind === 'len') v = parseLen(node.value);
    else if (kind === 'num') v = parseNum(node.value);
    else if (kind === 'int') { const x = parseNum(node.value); v = x == null ? null : Math.round(x); }
    else v = node.value;
    state.change((f) => set(f, v));
    afterChange();
  });
  if (kind !== 'check' && kind !== 'text') {
    // arrow keys nudge numbers (shift = x10)
    node.addEventListener('keydown', (e) => {
      if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return;
      const cur = kind === 'len' ? parseLen(node.value) : parseNum(node.value);
      if (cur == null) return;
      e.preventDefault();
      const step = (e.shiftKey ? 10 : 1) * (kind === 'len' && getUnits() === 'cm' ? 10 : 1) * (kind === 'num' && Math.abs(cur) < 5 ? 0.01 : 1);
      const v = Math.max(0, Math.round((cur + (e.key === 'ArrowUp' ? step : -step)) * 100) / 100);
      node.value = kind === 'len' ? lenToInput(v) : numToInput(v);
      node.dispatchEvent(new Event('input'));
    });
  }
}

export function syncForm() {
  const f = state.form;
  for (const b of binders) {
    if (document.activeElement === b.node) continue;
    const v = b.get(f);
    if (b.kind === 'check') b.node.checked = !!v;
    else if (b.kind === 'len') b.node.value = lenToInput(v);
    else if (b.kind === 'num' || b.kind === 'int') b.node.value = numToInput(v);
    else b.node.value = v ?? '';
  }
  afterChange();
}

function afterChange() {
  const f = state.form;
  for (const [k, id] of [['blister', 'blister'], ['inner', 'inner'], ['outer', 'outer']]) {
    $(`.lvl[data-lvl="${id}"]`).classList.toggle('off', !f[k].enabled);
  }
  const p = f.product;
  $('#pDims').classList.toggle('invalid', !(p.length > 0 && p.width > 0 && p.height > 0));
  $$('#prioChips .chip').forEach((c) => {
    const i = f.priority.indexOf(c.dataset.prio);
    c.classList.toggle('on', i === 0);
    c.classList.toggle('on2', i > 0);
    c.querySelector('i')?.remove();
    if (i > 0) c.append(el('i', { text: String(i + 1) }));
  });
  $$('#orientSeg button').forEach((b) => b.classList.toggle('on', b.dataset.or === (p.orientations || 'all')));
  $$('#shapeSeg button').forEach((b) => b.classList.toggle('on', b.dataset.shape === (p.shape || 'box')));
  $('#pColor').value = p.color || '#ff4d6d';
  const notes = state.profiles?.klanten?.[f.customer]?.notes;
  const box = $('#customerNotes');
  if (f.customer && notes?.length) { box.hidden = false; box.textContent = notes.join(' · '); } else box.hidden = true;
}

export function initForm() {
  const nb = (path) => ({
    get: (f) => path.reduce((o, k) => o?.[k], f),
    set: (f, v) => { const last = path[path.length - 1]; path.slice(0, -1).reduce((o, k) => o[k], f)[last] = v; },
  });
  const B = (id, kind, path) => { const x = nb(path); bind($('#' + id), kind, x.get, x.set); };
  B('pL', 'len', ['product', 'length']);
  B('pW', 'len', ['product', 'width']);
  B('pH', 'len', ['product', 'height']);
  B('pWeight', 'num', ['product', 'weight']);
  B('blOn', 'check', ['blister', 'enabled']);
  B('inOn', 'check', ['inner', 'enabled']);
  B('ouOn', 'check', ['outer', 'enabled']);
  B('blCount', 'int', ['blister', 'units']);
  for (const [id, k] of [['inCount', 'inner'], ['ouCount', 'outer']]) {
    bind($('#' + id), 'text', (f) => (f[k].count === 'auto' ? '' : f[k].count), (f, v) => { f[k].count = String(v || '').trim() || 'auto'; });
  }
  B('selPallet', 'text', ['pallet']);
  B('selContainer', 'text', ['container']);
  B('selCustomer', 'text', ['customer']);
  B('pName', 'text', ['product', 'name']);
  B('pSku', 'text', ['product', 'sku']);
  B('blHang', 'check', ['blister', 'hangTab']);
  B('blHeader', 'len', ['blister', 'headerHeight']);
  B('blCard', 'num', ['blister', 'cardThickness']);
  B('ouFlute', 'text', ['outer', 'flute']);
  B('ouWall', 'num', ['outer', 'wall']);
  B('cMaxH', 'len', ['constraints', 'maxHeight']);
  B('cMaxW', 'num', ['constraints', 'maxWeight']);
  B('cOvL', 'len', ['constraints', 'overhangL']);
  B('cOvW', 'len', ['constraints', 'overhangW']);
  B('cMaxLayers', 'int', ['constraints', 'maxLayers']);
  B('cMaxCount', 'int', ['constraints', 'maxCount']);
  B('cGap', 'len', ['constraints', 'caseGap']);
  B('cUpright', 'check', ['constraints', 'uprightOnly']);
  B('cMixL', 'check', ['constraints', 'allowMixedLayers']);
  B('cMixO', 'check', ['constraints', 'allowMixedOrientation']);
  B('cStack', 'check', ['constraints', 'palletsStackable']);
  B('qQty', 'int', ['quantity']);
  B('qFreight', 'num', ['costs', 'containerFreight']);
  B('qPallet', 'num', ['costs', 'perPallet']);
  B('qBoard', 'num', ['costs', 'boardPerM2']);
  B('qCo2', 'num', ['costs', 'co2PerContainer']);
  for (const box of $$('.dims-input[data-dims]')) {
    const lvl = box.dataset.dims;
    for (const inp of $$('input', box)) B2(inp, lvl, inp.dataset.k);
  }
  function B2(inp, lvl, k) { bind(inp, 'len', (f) => f[lvl].dims[k], (f, v) => { f[lvl].dims[k] = v; }); }

  // focus the first dims field on load selects its content for quick typing
  for (const id of ['pL', 'pW', 'pH']) $('#' + id).addEventListener('focus', (e) => e.target.select());

  $('#prioChips').addEventListener('click', (e) => {
    const c = e.target.closest('.chip');
    if (!c) return;
    const p = c.dataset.prio;
    state.change((f) => {
      const multi = e.ctrlKey || e.shiftKey || e.metaKey;
      if (!multi) f.priority = [p];
      else if (f.priority.includes(p)) f.priority = f.priority.filter((x) => x !== p).length ? f.priority.filter((x) => x !== p) : ['smart'];
      else f.priority = [...f.priority.filter((x) => x !== 'smart' || p === 'smart'), p];
    });
    afterChange();
  });
  $('#orientSeg').addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (b) { state.change((f) => { f.product.orientations = b.dataset.or; }); afterChange(); }
  });
  $('#shapeSeg').addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (b) { state.change((f) => { f.product.shape = b.dataset.shape; }); afterChange(); }
  });
  $('#pColor').addEventListener('input', (e) => state.change((f) => { f.product.color = e.target.value; }));
  const sw = $('#swatches');
  for (const c of SWATCHES) sw.append(el('button', { style: `background:${c}`, title: c, onclick: () => { state.change((f) => { f.product.color = c; }); afterChange(); } }));
  $('#btnAddExtra').addEventListener('click', () => { state.change((f) => { f.extra.push({ k: '', v: '' }); }, { silent: true }); renderExtra(); });
  renderExtra();
}

function renderExtra() {
  const list = $('#extraList');
  list.textContent = '';
  state.form.extra.forEach((row, i) => {
    const k = el('input', { value: row.k, placeholder: t('key'), autocomplete: 'off' });
    const v = el('input', { value: row.v, placeholder: t('value'), autocomplete: 'off' });
    k.addEventListener('input', () => state.change((f) => { f.extra[i].k = k.value; }));
    v.addEventListener('input', () => state.change((f) => { f.extra[i].v = v.value; }));
    list.append(el('div.extra-row', null, el('div.field', null, k), el('div.field', null, v),
      el('button.btn.icon.ghost.small', { 'aria-label': 'x', onclick: () => { state.change((f) => { f.extra.splice(i, 1); }); renderExtra(); }, html: '<svg class="ic"><use href="#i-x"/></svg>' })));
  });
}

export function fillPickers() {
  const { pallets, containers, flutes } = state.presets;
  const sp = $('#selPallet');
  sp.textContent = '';
  for (const p of pallets) sp.append(el('option', { value: p.id, text: `${p.name || p.id}` }));
  const sc = $('#selContainer');
  sc.textContent = '';
  sc.append(el('option', { value: '', text: t('none') }));
  for (const c of containers) sc.append(el('option', { value: c.id, text: `${c.id} · ${c.name || ''}` }));
  const cu = $('#selCustomer');
  cu.textContent = '';
  cu.append(el('option', { value: '', text: t('noCustomer') }));
  for (const k of Object.keys(state.profiles?.klanten || {})) cu.append(el('option', { value: k, text: k }));
  const fl = $('#ouFlute');
  fl.textContent = '';
  fl.append(el('option', { value: '', text: t('fluteAuto') }));
  for (const f of flutes) fl.append(el('option', { value: f.flute, text: `${f.name} · ${fmtNum(f.thickness, 1)} mm` }));
  syncForm();
}

export function refreshUnitLabels() {
  $$('.u-len').forEach((n) => { n.textContent = getUnits(); });
}

// ------------------------------------------------------------------------------------------------
// Results
// ------------------------------------------------------------------------------------------------

const shipping = (res) => res?.chain?.[res.chain.length - 1] || null;
const unitWord = (lvl) => (lvl === 'product' ? t('units') : lvl === 'blister' ? 'blisters' : t('cases'));

export function renderKpis(res, opt) {
  const tot = res?.totals || {};
  const ok = !!opt;
  const ship = shipping(res);
  const unitsFmt = (x) => fmtNum(Math.round(x));
  tweenNumber($('#kPallet'), ok ? opt.units : null, unitsFmt);
  $('#kPalletSub').textContent = ok ? `${fmtNum(opt.count)} ${unitWord(ship?.level)} · ${opt.layers} ${t('layers')}` : '';
  const isFirst = ok && opt.rank === res.pallets[0].rank;
  const vp = res?.container?.viaPallets;
  let perCont = null, contSub = '';
  if (vp) {
    perCont = isFirst ? tot.unitsPerContainerPallets : vp.count * opt.units;
    contSub = `${fmtNum(vp.count)} ${t('pallets')}${tot.unitsPerContainerLoose ? ` · ${t('loose')} ${fmtNum(tot.unitsPerContainerLoose)}` : ''}`;
    if (tot.containersNeeded) contSub += ` · ${fmtNum(tot.containersNeeded)}×`;
  }
  tweenNumber($('#kContainer'), perCont, (x) => (isFirst || !perCont ? '' : '≈') + unitsFmt(x));
  $('#kContainerSub').textContent = vp ? contSub : t('none');
  const air = ok ? (vp && isFirst ? tot.airShippedPct : opt.airPct) : null;
  tweenNumber($('#kAir'), air, (x) => `${fmtNum(x, 1)}%`);
  const bar = $('#kAirBar');
  bar.style.width = `${Math.min(100, air || 0)}%`;
  bar.style.backgroundPosition = `${Math.min(100, air || 0)}% 0`;
  $('#kTihi').textContent = ok ? opt.tiHi : '–';
  $('#kTihiSub').textContent = ok ? t('limitBy', { x: t('limit_' + opt.limit) }) : '';
  tweenNumber($('#kHeight'), ok ? opt.totalHeight : null, (x) => fmtLen(Math.round(x)));
  $('#kHeightSub').textContent = res?.resolved?.maxHeight ? `max ${fmtLen(res.resolved.maxHeight)}` : '';
  tweenNumber($('#kWeight'), ok ? opt.totalWeight : null, (x) => `${fmtNum(x, 0)} kg`);
  $('#kWeightSub').textContent = ok && opt.bct ? `${t('bct')} ${fmtNum(opt.bct.bctKg, 0)} kgf ${opt.bct.ok ? '✓' : '⚠'}` : ok ? `${fmtNum(opt.loadWeight, 0)} kg ${t('loose') === 'los' ? 'lading' : 'load'}` : '';
  const es = ship?.emptySpacePct;
  tweenNumber($('#kPpwr'), es ?? null, (x) => `${fmtNum(x, 1)}%`);
  $('#kPpwrSub').textContent = ship ? `${levelName(ship.level)} · ${es != null && es <= 50 ? '≤ 50% ✓' : '> 50% ⚠'}` : '';
}

export function renderOptions(res, sel, onPick) {
  const box = $('#options');
  box.textContent = '';
  const list = res?.pallets || [];
  $('#optCount').textContent = list.length ? `${list.length}` : '';
  if (!list.length) { box.append(el('div.empty', { text: '–' })); return; }
  list.forEach((o, i) => {
    const pat = o.patterns[o.stack[0]?.pattern ?? 0];
    const card = el('button.opt' + (i === sel ? '.active' : ''), { onclick: () => onPick(i), 'aria-pressed': i === sel ? 'true' : 'false' });
    const svgHost = el('div', { html: patternSvg(pat, o.pallet, { w: 96, h: 64, layer: o.stack[0] }) });
    const tags = el('div.tags', null, o.tags.slice(0, 4).map((x) => el('span.tag' + (/verband|Eén|BCT ok/.test(x) ? '.good' : /krap|Gewicht/.test(x) ? '.bad' : ''), { text: tag(x) })));
    card.append(svgHost, el('div', null,
      el('div.opt-top', null, el('span.rank' + (i === 0 ? '.best' : ''), { text: i === 0 ? t('recommended') : `#${o.rank}` }), el('span.opt-tihi', { text: o.tiHi })),
      el('div.opt-stats', null,
        el('span', { html: `<b>${fmtNum(o.units)}</b> ${t('units')}` }),
        el('span', { html: `<b>${fmtNum(o.airPct, 1)}%</b> ${t('air')}` }),
        el('span', { html: `<b>${fmtNum(o.stabilityPct, 0)}%</b> ${t('stability')}` }),
        el('span', { text: fmtLen(Math.round(o.totalHeight)) })),
      tags));
    box.append(card);
  });
}

export function renderSuggestions(res, onApply) {
  const box = $('#suggestions');
  box.textContent = '';
  const list = res?.suggestions || [];
  if (!list.length) { box.append(el('div.empty', { text: t('noSuggestions') })); return; }
  const en = getLang() === 'en';
  for (const s of list) {
    const ax = ['length', 'width', 'height'].find((k) => s.from[k] !== s.to[k]) || 'length';
    const letter = { length: 'L', width: en ? 'W' : 'B', height: 'H' }[ax];
    const per = s.metric === 'unitsPerContainer' ? `/ ${t('container').toLowerCase()}` : '/ pallet';
    box.append(el('div.sug', null,
      el('div.sug-top', null,
        el('span.gain', { text: `+${fmtNum(s.gainPct, 1)}%` }),
        el('span.sug-change', { text: `${levelName(s.level)} · ${letter} ${fmtLenRaw(s.from[ax])} → ${fmtLenRaw(s.to[ax])} ${getUnits()}` })),
      el('div.sug-text', { text: en ? s.textEn : s.text }),
      el('div.sug-flow', null, el('b', { text: fmtNum(s.before) }), el('span.arrow', { text: '→' }), el('b', { text: fmtNum(s.after) }), el('span', { text: per }),
        el('span', { text: `· ${t('air')} ${fmtNum(s.airBeforePct, 1)} → ${fmtNum(s.airAfterPct, 1)}%` })),
      el('div.sug-foot', null, el('span.sug-detail', { text: s.detail }),
        el('button.btn.primary.small', { text: t('apply'), onclick: () => onApply(s) }))));
  }
}

export function renderAlternatives(res, onUse) {
  const box = $('#alternatives');
  box.textContent = '';
  const list = res?.alternatives || [];
  if (!list.length) { box.append(el('div.empty', { text: t('noAlternatives') })); return; }
  const base = res.totals.unitsPerContainerPallets || res.totals.unitsPerPallet;
  for (const a of list) {
    const v = a.totals.unitsPerContainerPallets || a.totals.unitsPerPallet;
    const d = base ? ((v - base) * 100) / base : 0;
    const top = a.chain[a.chain.length - 1];
    box.append(el('div.alt', null,
      el('div.alt-main', null,
        el('div', { html: `<b>${fmtNum(top.units)}</b> / ${esc(levelName(top.level).toLowerCase())} · <b>${fmtNum(a.totals.unitsPerPallet)}</b> / pallet` }),
        el('div.alt-sub', { text: `${fmtDims(top.dims)}${a.totals.unitsPerContainerPallets ? ` · ${fmtNum(a.totals.unitsPerContainerPallets)} / container` : ''}`, title: a.summary })),
      el('span.delta' + (d < -0.05 ? '.neg' : d > 0.05 ? '.pos' : ''), { text: `${d > 0 ? '+' : ''}${fmtNum(d, 1)}%` }),
      el('button.btn.ghost.small', { text: t('use'), onclick: () => onUse(a) })));
  }
}

export function renderMessages(res, extra = []) {
  const box = $('#messages');
  box.textContent = '';
  const list = [...extra, ...(res?.messages || [])];
  if (!list.length) { box.append(el('div.empty', { text: '–' })); return; }
  for (const m of list) {
    const icon = m.level === 'info' ? 'i-info' : 'i-warn';
    box.append(el('div.msg.' + m.level, { html: `<svg class="ic"><use href="#${icon}"/></svg><span>${esc(m.text)}</span>` }));
  }
}

// ------------------------------------------------------------------------------------------------
// Breadcrumbs, tooltip, hint
// ------------------------------------------------------------------------------------------------

export function renderCrumbs(crumbs, res, onGo) {
  const nav = $('#crumbs');
  nav.textContent = '';
  if (!crumbs?.length) { nav.hidden = true; return; }
  nav.hidden = false;
  const tot = res?.totals || {};
  const countFor = (lvl) => {
    if (lvl === 'container') return res?.container?.viaPallets?.count;
    if (lvl === 'pallet') return tot.casesPerPallet;
    const c = res?.chain?.find((x) => x.level === lvl);
    return c && c.childCount ? c.childCount : null;
  };
  crumbs.forEach((c, i) => {
    if (i) nav.append(el('span', { html: '<svg class="crumb-sep"><use href="#i-chev"/></svg>' }));
    const n = countFor(c.level);
    const b = el('button.crumb' + (c.active ? '.active' : c.visited ? '.visited' : ''), { onclick: () => onGo(c.depth), title: levelName(c.level) },
      el('span', { text: levelName(c.level) }), n ? el('span.n', { text: `${fmtNum(n)}` }) : null);
    nav.append(b);
  });
}

export function showTooltip(h, x, y, res, depth) {
  const tip = $('#tooltip');
  if (!h || !res) { tip.hidden = true; return; }
  const lvl = h.set.level;
  const it = h.set.items[h.index];
  let rows = [];
  let title = levelName(lvl);
  if (lvl === 'pallet') {
    const o = res.pallets?.[0];
    rows = [[t('tip_units'), `${fmtNum(o?.units)} ${t('units')}`], [t('heightKpi'), fmtLen(o?.totalHeight)], [t('tip_weight'), fmtKg(o?.totalWeight)]];
    title += ` ${h.index + 1}`;
  } else {
    const c = res.chain.find((x) => x.level === lvl);
    if (c) {
      rows = [[t('tip_dims'), fmtDims(c.dims)], [t('tip_weight'), fmtKg(c.weight)]];
      if (c.units > 1) rows.push([t('tip_units'), `${fmtNum(c.units)} ${t('units')}`]);
    }
    if (it?.info?.layer != null) rows.push([t('tip_layer'), String(it.info.layer + 1)]);
    title += ` ${h.index + 1}`;
  }
  tip.innerHTML = `<div class="tt-title"><span class="lv">${esc(levelName(lvl))}</span>${esc(title)}</div>` +
    rows.map(([a, b]) => `<div class="tt-row"><span>${esc(a)}</span><b>${esc(b)}</b></div>`).join('') +
    (h.role !== 'leaf' ? `<div class="tt-hint">${esc(t('clickToOpen'))}</div>` : '');
  tip.hidden = false;
  const w = tip.offsetWidth, hh = tip.offsetHeight;
  const px = Math.min(x, window.innerWidth - w - 24), py = Math.min(y, window.innerHeight - hh - 24);
  tip.style.left = `${px}px`;
  tip.style.top = `${py}px`;
}

// ------------------------------------------------------------------------------------------------
// Margins sheet
// ------------------------------------------------------------------------------------------------

const MARGIN_GROUPS = [
  ['outer', ['productInBlister', 'inInner', 'inOuter', 'innerWall', 'outerWall', 'heightWallLayers', 'caseBulge']],
  ['container', ['containerDoorGap', 'containerSideGap', 'containerTopGap', 'palletGap']],
];

export function initMargins(onChange) {
  const sheet = $('#marginsSheet'), bd = $('#sheetBackdrop');
  const open = () => { renderMarginsForm(onChange); sheet.classList.add('open'); sheet.setAttribute('aria-hidden', 'false'); bd.hidden = false; setTimeout(() => $('input', sheet)?.focus(), 250); };
  const close = () => { sheet.classList.remove('open'); sheet.setAttribute('aria-hidden', 'true'); bd.hidden = true; };
  $('#btnMargins').addEventListener('click', open);
  $('#btnCloseSheet').addEventListener('click', close);
  $('#btnDoneSheet').addEventListener('click', close);
  bd.addEventListener('click', close);
  $('#btnResetMargins').addEventListener('click', () => { state.settings.margins = { ...DEFAULT_MARGINS }; renderMarginsForm(onChange); onChange(); });
  return { open, close, isOpen: () => sheet.classList.contains('open') };
}

function renderMarginsForm(onChange) {
  const host = $('#marginsForm');
  host.textContent = '';
  const m = state.settings.margins;
  for (const [g, keys] of MARGIN_GROUPS) {
    host.append(el('div.m-group', { text: g === 'outer' ? `${t('blister')} · ${t('inner')} · ${t('outer')}` : t('container') }));
    for (const k of keys) {
      const isCount = k === 'heightWallLayers';
      const inp = el('input', { inputmode: 'decimal', value: isCount ? String(m[k]) : lenToInput(m[k]) });
      const row = el('div.m-row' + (m[k] !== DEFAULT_MARGINS[k] ? '.changed' : ''), null,
        el('span.m-label', { text: t('m_' + k) }),
        el('div.field', null, inp, el('span.unit', { text: isCount ? '×' : getUnits() })),
        el('span.m-help', { text: t('m_' + k + '_h') }),
        el('span.m-def', { text: `std. ${isCount ? DEFAULT_MARGINS[k] : fmtLenRaw(DEFAULT_MARGINS[k])}` }));
      inp.addEventListener('input', () => {
        const v = isCount ? parseNum(inp.value) : parseLen(inp.value);
        if (v == null || v < 0) return;
        state.settings.margins[k] = isCount ? Math.round(v) : v;
        row.classList.toggle('changed', state.settings.margins[k] !== DEFAULT_MARGINS[k]);
        onChange();
      });
      host.append(row);
    }
  }
}

export function setEngineChip(kind, text, title) {
  const chip = $('#engineChip');
  chip.classList.toggle('busy', kind === 'busy');
  chip.classList.toggle('err', kind === 'err');
  $('#engineTime').textContent = text;
  if (title) chip.title = title;
}

export { toast };
