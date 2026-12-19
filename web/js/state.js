// App state: the form (all lengths in mm, numbers or null), settings, presets and the last result.
// buildRequest() turns the form into a minimal SolveRequest (model.rs): only what the user set is sent
// (plus the margins shown in the UI, see there).

import { parseCount } from './layout.js';
import { DEFAULT_MARGINS } from './mock.js';

const LS_FORM = 'sb.form.v1';

export const DEFAULT_FORM = {
  product: { name: 'Speelgoedauto', sku: '', length: 140, width: 55, height: 75, weight: 0.18, orientations: 'all', shape: 'box', color: '#ff4d6d' },
  blister: { enabled: true, units: '', hangTab: true, headerHeight: 30, cardThickness: 1, dims: { length: null, width: null, height: null } },
  inner: { enabled: true, count: 'auto', dims: { length: null, width: null, height: null }, flute: '', wall: null },
  outer: { enabled: true, count: 'auto', dims: { length: null, width: null, height: null }, flute: '', wall: null },
  pallet: 'EUR', // preset id or CUSTOM
  palletCustom: { length: 1200, width: 1000, height: 144, weight: 25, maxLoad: null },
  container: '40HC', // preset id, '' (none) or CUSTOM
  containerCustom: { length: 12032, width: 2352, height: 2698, maxPayload: null },
  customer: '',
  priority: ['smart'],
  constraints: {
    maxHeight: null, maxWeight: null, overhangL: null, overhangW: null, maxLayers: null, maxCount: null,
    uprightOnly: false, allowMixedLayers: true, allowMixedOrientation: true, palletsStackable: false, caseGap: null,
  },
  quantity: null,
  costs: { containerFreight: null, perPallet: null, boardPerM2: null, co2PerContainer: null },
  suggest: { enabled: true, tolerance: 10, direction: 'both', level: '', max: 4 },
  extra: [],
};

/** Select value for "own size" (custom pallet / container). */
export const CUSTOM = '__custom';
export const SUGGEST_DEFAULTS = { tolerance: 10, direction: 'both', max: 4 };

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

/** Does the customer's profile (matched like sb-core profiles::find: trimmed, case-insensitive) set margins? */
function profileMargins(customer, profiles) {
  const name = String(customer || '').trim().toLowerCase();
  if (!name) return false;
  const hit = Object.entries(profiles?.klanten || {}).find(([k]) => k.trim().toLowerCase() === name);
  return !!hit?.[1]?.margins;
}

/** Minimal SolveRequest from the form. */
export function buildRequest(form = state.form, settings = state.settings, profiles = state.profiles) {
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
  if (f.pallet === CUSTOM) {
    const d = f.palletCustom;
    const dd = dimsOrNull(d);
    req.pallet = dd ? { id: 'custom', name: 'Eigen pallet', ...dd, weight: n(d.weight) ?? 0 } : 'EUR';
    if (dd && n(d.maxLoad)) req.pallet.maxLoad = +d.maxLoad;
  } else req.pallet = f.pallet || 'EUR';
  if (f.container === CUSTOM) {
    const d = f.containerCustom;
    const dd = dimsOrNull(d);
    if (dd) {
      req.container = { id: 'custom', name: 'Eigen container', ...dd };
      if (n(d.maxPayload)) req.container.maxPayload = +d.maxPayload;
    }
  } else if (f.container) req.container = f.container;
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

  // Margins: the margins shown in the UI are always sent. A request without margins makes the server
  // use its stored settings, which may differ from what the UI shows (another client changed them,
  // or "Standaard herstellen" solves before the debounced PUT /settings has landed). Exception: with
  // a customer profile that has its own margins and UI margins at the defaults, leave them out so the
  // profile's margins apply (request margins would override them).
  const m = { ...DEFAULT_MARGINS, ...(settings?.margins || {}) };
  const customMargins = Object.keys(DEFAULT_MARGINS).some((k) => m[k] != null && +m[k] !== DEFAULT_MARGINS[k]);
  if (customMargins || !profileMargins(f.customer, profiles)) req.margins = m;

  const pr = f.priority?.length ? f.priority : ['smart'];
  req.priority = pr.join(',');
  if (n(f.quantity)) req.quantity = Math.round(+f.quantity);
  const costs = {};
  for (const [k, v] of Object.entries(f.costs)) if (n(v) != null) costs[k] = +v;
  if (Object.keys(costs).length) req.costs = costs;
  req.top = 5;
  const sg = f.suggest || {};
  if (sg.enabled === false) req.suggest = { enabled: false };
  else {
    req.suggest = { enabled: true, maxSuggestions: Math.max(1, Math.round(n(sg.max) ?? SUGGEST_DEFAULTS.max)) };
    const tol = n(sg.tolerance);
    if (tol != null && tol > 0 && tol !== SUGGEST_DEFAULTS.tolerance) req.suggest.tolerance = [tol, tol, tol];
    if (sg.direction && sg.direction !== 'both') req.suggest.direction = sg.direction;
    if (sg.level) req.suggest.levels = [sg.level];
  }
  const extra = {};
  for (const { k, v } of f.extra || []) if (k) extra[k] = v;
  if (Object.keys(extra).length) req.extra = extra;
  return req;
}

/**
 * Base request for batch runs: pallet, container, customer, constraints, margins, priority, costs.
 * Not the product and not the packaging levels: per row the product is the shipping case (the batch
 * import of the server and of the mock reads no packaging columns).
 */
export function batchDefaults() {
  const r = buildRequest();
  for (const k of ['product', 'quantity', 'extra', 'blister', 'inner', 'outer']) delete r[k];
  r.suggest = { enabled: false };
  return r;
}
