// App state: the form (all lengths in mm, numbers or null), settings, presets and the last result.
// buildRequest() turns the form into a minimal SolveRequest (model.rs): only what the user set is sent.

import { parseCount } from './layout.js';
import { DEFAULT_MARGINS } from './mock.js';

const LS_FORM = 'sb.form.v1';

export const DEFAULT_FORM = {
  product: { name: 'Speelgoedauto', sku: '', length: 140, width: 55, height: 75, weight: 0.18, orientations: 'all', shape: 'box', color: '#ff4d6d' },
  blister: { enabled: true, units: '', hangTab: true, headerHeight: 30, cardThickness: 1, dims: { length: null, width: null, height: null } },
  inner: { enabled: true, count: 'auto', dims: { length: null, width: null, height: null }, flute: '', wall: null },
  outer: { enabled: true, count: 'auto', dims: { length: null, width: null, height: null }, flute: '', wall: null },
  pallet: 'EUR',
  container: '40HC',
  customer: '',
  priority: ['smart'],
  constraints: {
    maxHeight: null, maxWeight: null, overhangL: null, overhangW: null, maxLayers: null, maxCount: null,
    uprightOnly: false, allowMixedLayers: true, allowMixedOrientation: true, palletsStackable: false, caseGap: null,
  },
  quantity: null,
  costs: { containerFreight: null, perPallet: null, boardPerM2: null, co2PerContainer: null },
  extra: [],
};

function deepMerge(base, over) {
  if (Array.isArray(base)) return Array.isArray(over) ? over : base;
  if (base && typeof base === 'object') {
    const out = { ...base };
    if (over && typeof over === 'object') for (const k of Object.keys(base)) if (k in over) out[k] = deepMerge(base[k], over[k]);
    return out;
  }
  return over === undefined ? base : over;
}

class State extends EventTarget {
  constructor() {
    super();
    let saved = null;
    try { saved = JSON.parse(localStorage.getItem(LS_FORM) || 'null'); } catch { /* ignore */ }
    this.form = deepMerge(structuredClone(DEFAULT_FORM), saved);
    this.settings = { margins: { ...DEFAULT_MARGINS }, units: 'mm', language: 'nl' };
    this.presets = { pallets: [], containers: [], flutes: [] };
    this.profiles = { klanten: {} };
    this.response = null;
    this.request = null;
    this.option = 0; // selected pallet option index
    this.history = [];
  }
  emit(type, detail) { this.dispatchEvent(new CustomEvent(type, { detail })); }
  on(type, fn) { this.addEventListener(type, (e) => fn(e.detail)); }

  /** Update the form via a mutator and schedule a recompute. */
  change(mut, { silent = false } = {}) {
    mut(this.form);
    try { localStorage.setItem(LS_FORM, JSON.stringify(this.form)); } catch { /* ignore */ }
    if (!silent) this.emit('form', this.form);
  }
  snapshot() { return structuredClone(this.form); }
  restore(f) { this.form = structuredClone(f); this.change(() => {}); this.emit('formReplaced', this.form); }
  resetForm() { this.restore(DEFAULT_FORM); }
}

export const state = new State();

const n = (v) => (v == null || v === '' || !Number.isFinite(+v) ? undefined : +v);
const dimsOrNull = (d) => (d && n(d.length) && n(d.width) && n(d.height) ? { length: +d.length, width: +d.width, height: +d.height } : null);

/** Minimal SolveRequest from the form. */
export function buildRequest(form = state.form, settings = state.settings) {
  const f = form;
  const p = f.product;
  const req = {
    product: { name: p.name || '', length: n(p.length), width: n(p.width), height: n(p.height) },
  };
  if (p.sku) req.product.sku = p.sku;
  if (n(p.weight)) req.product.weight = +p.weight;
  if (p.orientations && p.orientations !== 'all') req.product.orientations = p.orientations;
  if (p.shape && p.shape !== 'box') req.product.shape = p.shape;
  if (p.color) req.product.color = p.color;

  if (f.blister.enabled) {
    const b = { enabled: true, hangTab: !!f.blister.hangTab };
    if (n(f.blister.units)) b.units = Math.max(1, Math.round(+f.blister.units));
    if (f.blister.hangTab && n(f.blister.headerHeight) != null) b.headerHeight = +f.blister.headerHeight;
    if (n(f.blister.cardThickness)) b.cardThickness = +f.blister.cardThickness;
    const d = dimsOrNull(f.blister.dims);
    if (d) b.dims = d;
    req.blister = b;
  }
  for (const k of ['inner', 'outer']) {
    const c = f[k];
    if (!c.enabled) continue;
    const spec = { enabled: true, count: parseCount(c.count) };
    const d = dimsOrNull(c.dims);
    if (d) spec.dims = d;
    if (c.flute) spec.flute = c.flute;
    if (n(c.wall)) spec.wall = +c.wall;
    req[k] = spec;
  }
  req.pallet = f.pallet || 'EUR';
  if (f.container) req.container = f.container;
  if (f.customer) req.customer = f.customer;

  const c = f.constraints;
  const cons = {};
  if (n(c.maxHeight)) cons.maxHeight = +c.maxHeight;
  if (n(c.maxWeight)) cons.maxWeight = +c.maxWeight;
  if (n(c.overhangL) != null || n(c.overhangW) != null) cons.overhang = [n(c.overhangL) ?? 0, n(c.overhangW) ?? 0];
  if (n(c.maxLayers)) cons.maxLayers = Math.round(+c.maxLayers);
  if (n(c.maxCount)) cons.maxCount = Math.round(+c.maxCount);
  if (c.uprightOnly) cons.uprightOnly = true;
  if (c.allowMixedLayers === false) cons.allowMixedLayers = false;
  if (c.allowMixedOrientation === false) cons.allowMixedOrientation = false;
  if (c.palletsStackable) cons.palletsStackable = true;
  if (n(c.caseGap)) cons.caseGap = +c.caseGap;
  if (Object.keys(cons).length) req.constraints = cons;

  // Margins: only when they differ from the defaults (keeps the request minimal).
  const m = settings?.margins || {};
  if (Object.keys(DEFAULT_MARGINS).some((k) => m[k] != null && +m[k] !== DEFAULT_MARGINS[k])) req.margins = { ...DEFAULT_MARGINS, ...m };

  const pr = f.priority?.length ? f.priority : ['smart'];
  req.priority = pr.join(',');
  if (n(f.quantity)) req.quantity = Math.round(+f.quantity);
  const costs = {};
  for (const [k, v] of Object.entries(f.costs)) if (n(v) != null) costs[k] = +v;
  if (Object.keys(costs).length) req.costs = costs;
  req.top = 5;
  req.suggest = { enabled: true, maxSuggestions: 4 };
  const extra = {};
  for (const { k, v } of f.extra || []) if (k) extra[k] = v;
  if (Object.keys(extra).length) req.extra = extra;
  return req;
}

/** Base request for batch runs: everything except the product. */
export function batchDefaults() {
  const r = buildRequest();
  delete r.product;
  delete r.quantity;
  delete r.extra;
  r.suggest = { enabled: false };
  return r;
}
