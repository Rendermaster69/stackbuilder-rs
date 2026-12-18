// Small DOM / formatting helpers. No dependencies.
import { getLang, t } from './i18n.js';

export const $ = (sel, root = document) => root.querySelector(sel);
export const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];

/** el('div.card#id', {attrs}, children...) */
export function el(spec, attrs, ...kids) {
  const m = spec.match(/^([a-z0-9]+)?((?:[.#][\w-]+)*)$/i);
  const node = document.createElement(m[1] || 'div');
  for (const part of m[2].match(/[.#][\w-]+/g) || []) {
    if (part[0] === '.') node.classList.add(part.slice(1));
    else node.id = part.slice(1);
  }
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      if (v == null || v === false) continue;
      if (k.startsWith('on')) node.addEventListener(k.slice(2), v);
      else if (k === 'html') node.innerHTML = v;
      else if (k === 'text') node.textContent = v;
      else if (k === 'dataset') Object.assign(node.dataset, v);
      else node.setAttribute(k, v === true ? '' : v);
    }
  }
  for (const k of kids.flat()) if (k != null && k !== false) node.append(k.nodeType ? k : document.createTextNode(String(k)));
  return node;
}

export function debounce(fn, ms) {
  let h;
  const d = (...a) => { clearTimeout(h); h = setTimeout(() => fn(...a), ms); };
  d.flush = (...a) => { clearTimeout(h); fn(...a); };
  return d;
}

export const clamp = (x, a, b) => Math.min(b, Math.max(a, x));
export const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

// ---- units & numbers -------------------------------------------------------------------------

let units = 'mm';
export const setUnits = (u) => { units = u === 'cm' ? 'cm' : 'mm'; };
export const getUnits = () => units;

const locale = () => (getLang() === 'en' ? 'en-GB' : 'nl-NL');

export function fmtNum(x, digits = 0) {
  if (x == null || !Number.isFinite(+x)) return '–';
  return (+x).toLocaleString(locale(), { minimumFractionDigits: digits, maximumFractionDigits: digits });
}
/** Length in the current unit, without unit suffix. */
export function fmtLenRaw(mm) {
  if (mm == null || !Number.isFinite(+mm)) return '';
  return units === 'cm' ? fmtNum(mm / 10, Number.isInteger(mm / 10) ? 0 : 1) : fmtNum(mm, Number.isInteger(+mm) ? 0 : 1);
}
export const fmtLen = (mm) => `${fmtLenRaw(mm)} ${units}`;
export const fmtDims = (d) => (d ? `${fmtLenRaw(d.length)} × ${fmtLenRaw(d.width)} × ${fmtLenRaw(d.height)} ${units}` : '–');
export const fmtKg = (kg) => (kg == null ? '–' : `${fmtNum(kg, kg < 10 ? 2 : 1)} kg`);
export const fmtPct = (p, d = 1) => (p == null ? '–' : `${fmtNum(p, d)}%`);
export const fmtMs = (ms) => (ms < 1 ? `${fmtNum(ms, 2)} ms` : ms < 10 ? `${fmtNum(ms, 1)} ms` : `${fmtNum(ms, 0)} ms`);

/** Parse a number typed by a human: "1.200,5" / "1200.5" / "0,45". Returns null when empty/invalid. */
export function parseNum(s) {
  if (s == null) return null;
  let x = String(s).trim().replace(/\s/g, '');
  if (!x) return null;
  if (x.includes(',') && x.includes('.')) x = x.lastIndexOf(',') > x.lastIndexOf('.') ? x.replace(/\./g, '').replace(',', '.') : x.replace(/,/g, '');
  else x = x.replace(',', '.');
  const v = Number(x);
  return Number.isFinite(v) ? v : null;
}
/** Input value in the current unit -> mm. */
export const parseLen = (s) => { const v = parseNum(s); return v == null ? null : units === 'cm' ? Math.round(v * 100) / 10 : v; };
/** mm -> input value in the current unit (plain, dot decimals avoided for nl). */
export function lenToInput(mm) {
  if (mm == null || mm === '') return '';
  const v = units === 'cm' ? mm / 10 : mm;
  const s = String(Math.round(v * 10) / 10);
  return getLang() === 'nl' ? s.replace('.', ',') : s;
}
export function numToInput(v) {
  if (v == null || v === '') return '';
  const s = String(v);
  return getLang() === 'nl' ? s.replace('.', ',') : s;
}

// ---- animation -------------------------------------------------------------------------------

export const easeOutCubic = (x) => 1 - Math.pow(1 - x, 3);
export const easeInOutCubic = (x) => (x < 0.5 ? 4 * x * x * x : 1 - Math.pow(-2 * x + 2, 3) / 2);

/** Tween the number shown in `node` to `to`, formatted with `fmt`. */
export function tweenNumber(node, to, fmt, ms = 420) {
  if (to == null || !Number.isFinite(+to)) { node.textContent = '–'; node._v = null; return; }
  const from = node._v ?? to;
  node._v = to;
  if (node._raf) cancelAnimationFrame(node._raf);
  if (from === to || matchMedia('(prefers-reduced-motion: reduce)').matches) { node.textContent = fmt(to); return; }
  const t0 = performance.now();
  const step = (now) => {
    const k = Math.min(1, (now - t0) / ms);
    node.textContent = fmt(from + (to - from) * easeOutCubic(k));
    if (k < 1) node._raf = requestAnimationFrame(step);
    else { node.textContent = fmt(to); node._raf = 0; }
  };
  node._raf = requestAnimationFrame(step);
  node.classList.remove('flash');
  void node.offsetWidth; // restart the CSS flash (one forced layout, only when the value changed)
  node.classList.add('flash');
}

// ---- toasts & downloads ----------------------------------------------------------------------

export function toast(msg, { kind = 'info', action, ms = 3200 } = {}) {
  const host = $('#toasts');
  if (!host) return;
  const node = el('div.toast.' + kind, null, el('span', { text: msg }));
  if (action) node.append(el('button.btn.link', { onclick: () => { action.fn(); node.remove(); }, text: action.label }));
  host.append(node);
  requestAnimationFrame(() => node.classList.add('in'));
  setTimeout(() => { node.classList.remove('in'); setTimeout(() => node.remove(), 300); }, ms);
}

export function download(name, data, type = 'application/octet-stream') {
  const url = typeof data === 'string' && data.startsWith('data:') ? data : URL.createObjectURL(data instanceof Blob ? data : new Blob([data], { type }));
  const a = el('a', { href: url, download: name });
  document.body.append(a);
  a.click();
  a.remove();
  if (!url.startsWith('data:')) setTimeout(() => URL.revokeObjectURL(url), 4000);
}

export const levelName = (lvl) => t('lvl_' + lvl);
