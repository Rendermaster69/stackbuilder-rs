// API client for the Rust server (same origin), with an automatic fallback to the in-browser mock.
//
//   POST /api/v1/solve            SolveRequest -> SolveResponse
//   GET  /api/v1/presets          -> { pallets, containers, flutes }
//   GET  /api/v1/profiles         -> CustomerBook
//   GET/PUT /api/v1/settings
//   POST /api/v1/batch            multipart (file + optional "defaults" JSON) -> { results, errors, warnings, downloadUrl }
//   POST /api/v1/export/{format}?option=N   SolveRequest -> file download (N = 1-based pallet option)
//        format: xlsx | csv | svg | png | report (HTML) | legacy (sbcli-compatible JSON)
//
// A token in the page URL (?token=...) is sent as header "x-sb-token" on every request.
// URL switches: ?mock=1 forces the browser model, ?api=http://host:port points at another server.
//
// Static hosting (e.g. `python -m http.server` inside web/): the page is not served by sb-server, so
// the API is never probed (no 404 noise in the console) and the mock is used. sb-server marks its
// static responses with `Referrer-Policy: no-referrer`; that is how we recognise it.
//
// Fallback rules: only a server that cannot be reached at all (no HTTP answer, or no API behind the
// URL) switches to the mock, and then it is probed again on a later solve/batch. A slow answer
// (timeout), a busy server (502/503) or an engine error is reported as an error and the next call
// tries the server again. A 401/403 at start-up is reported as `getProblem().kind === 'auth'`.

import * as mock from './mock.js';

const params = new URLSearchParams(location.search);
const token = params.get('token') || '';
const forceMock = params.get('mock') === '1' || location.protocol === 'file:';
const forceProbe = params.get('mock') === '0' || params.has('api');
const BASE = (params.get('api') || '').replace(/\/$/, '') + '/api/v1';
const REPROBE_MS = 10000;

let mode = forceMock ? 'mock' : 'unknown'; // 'server' | 'mock' | 'unknown'
let canProbe = false; // page served by sb-server (or ?api= / ?mock=0): the API may be probed
let problem = null; // why we run on the mock: { kind: 'unreachable' | 'auth' | 'error', status?, message }
let lastProbe = 0;
const modeListeners = new Set();
export const onMode = (f) => { modeListeners.add(f); f(mode); };
export const getMode = () => mode;
/** Why the mock is used instead of the server (null when forced, static hosting or all is well). */
export const getProblem = () => problem;
function setMode(m) {
  if (m === mode) return;
  mode = m;
  modeListeners.forEach((f) => f(mode));
}

async function http(path, { method = 'GET', body, timeout = 6000, raw = false } = {}) {
  const ctl = new AbortController();
  const h = setTimeout(() => ctl.abort(), timeout);
  const headers = {};
  if (token) headers['x-sb-token'] = token;
  if (body !== undefined && !(body instanceof FormData)) headers['content-type'] = 'application/json';
  try {
    let r;
    try {
      r = await fetch(BASE + path, {
        method, headers, signal: ctl.signal,
        body: body === undefined ? undefined : body instanceof FormData ? body : JSON.stringify(body),
      });
    } catch (e) {
      if (e.name === 'AbortError') throw Object.assign(new Error(`timeout (${Math.round(timeout / 1000)} s)`), { code: 'timeout' });
      throw Object.assign(new Error(e.message || 'network error'), { code: 'network' });
    }
    if (!r.ok) {
      let json = null;
      try { json = await r.json(); } catch { /* not json */ }
      // sb-server errors: { ok: false, error: { status, code, message }, messages: [{ level, code, text }] }
      const msg = json?.error?.message || json?.messages?.find((m) => m?.text)?.text || `HTTP ${r.status}`;
      throw Object.assign(new Error(msg), { status: r.status, body: json, code: json?.error?.code || 'http' });
    }
    if (raw) return r;
    const ct = r.headers.get('content-type') || '';
    if (!ct.includes('json')) throw Object.assign(new Error('not json'), { status: 0, code: 'notJson' });
    return await r.json();
  } finally {
    clearTimeout(h);
  }
}

/**
 * No sb-server API behind the URL: no HTTP answer at all, an HTML page instead of JSON, or a 404
 * that is not one of the API's own JSON errors. Timeouts and HTTP errors do not count.
 */
const isUnreachable = (e) => e.code === 'network' || e.code === 'notJson' || (e.status === 404 && !e.body?.error);

/** Is this page served by sb-server (and not by a plain static file server)? */
async function servedBySb() {
  if (forceProbe) return true;
  try {
    const r = await fetch(location.pathname, { method: 'HEAD', cache: 'no-store' });
    return (r.headers.get('referrer-policy') || '').toLowerCase() === 'no-referrer';
  } catch {
    return false;
  }
}

/** One probe of the API; sets the mode and `problem`. */
async function probe() {
  lastProbe = Date.now();
  try {
    await http('/presets', { timeout: 1500 });
    problem = null;
    setMode('server');
    return true;
  } catch (e) {
    problem = e.status === 401 || e.status === 403
      ? { kind: 'auth', status: e.status, message: e.message }
      : { kind: isUnreachable(e) ? 'unreachable' : 'error', status: e.status, message: e.message };
    setMode('mock');
    return false;
  }
}

/** In fallback mode: try the server again (at most every REPROBE_MS; not after an auth failure). */
async function reprobe() {
  if (mode !== 'mock' || forceMock || !canProbe || problem?.kind === 'auth') return;
  if (Date.now() - lastProbe < REPROBE_MS) return;
  await probe();
}

/** Lost the server mid-session: fall back to the mock until a later probe succeeds. */
function fallBack(e) {
  problem = { kind: 'unreachable', message: e.message };
  lastProbe = Date.now();
  setMode('mock');
}

/** Probe the server at start-up. */
export async function init() {
  if (mode === 'mock') return mode;
  canProbe = await servedBySb();
  if (!canProbe) { setMode('mock'); return mode; }
  await probe();
  return mode;
}

// Presets and profiles are reference data: when the server cannot give them (a timeout, a busy
// server) the built-in copies are used, so start-up never fails on them. Only an unreachable
// server switches the mode.
export async function presets() {
  if (mode === 'server') {
    try { return await http('/presets'); } catch (e) { if (isUnreachable(e)) fallBack(e); else console.warn('presets:', e.message); }
  }
  return structuredClone(mock.PRESETS);
}

export async function profiles() {
  if (mode === 'server') {
    try { return await http('/profiles'); } catch (e) { if (isUnreachable(e)) fallBack(e); else console.warn('profiles:', e.message); }
  }
  return structuredClone(mock.PROFILES);
}

const LS_SETTINGS = 'sb.settings';
export async function getSettings() {
  let local = null;
  try { local = JSON.parse(localStorage.getItem(LS_SETTINGS) || 'null'); } catch { /* ignore */ }
  if (mode === 'server') {
    try {
      const s = await http('/settings');
      return { ...mock.DEFAULT_SETTINGS, ...s, margins: { ...mock.DEFAULT_MARGINS, ...(s.margins || {}) } };
    } catch { /* fall through to local */ }
  }
  return { ...mock.DEFAULT_SETTINGS, ...(local || {}), margins: { ...mock.DEFAULT_MARGINS, ...(local?.margins || {}) } };
}

export async function putSettings(s) {
  try { localStorage.setItem(LS_SETTINGS, JSON.stringify(s)); } catch { /* private mode */ }
  if (mode === 'server') {
    try { await http('/settings', { method: 'PUT', body: s }); } catch { /* keep local copy */ }
  }
}

/** Solve one request. Returns { res, ms (round trip), source }. */
export async function solve(req) {
  const t0 = performance.now();
  await reprobe();
  if (mode !== 'mock') {
    try {
      const res = await http('/solve', { method: 'POST', body: req, timeout: 15000 });
      if (res && res.ok === false && (res.messages || []).some((m) => m.code === 'notImplemented')) {
        setMode('mock'); // engine placeholder still in place
      } else {
        setMode('server');
        return { res, ms: performance.now() - t0, source: 'server' };
      }
    } catch (e) {
      if (!isUnreachable(e)) {
        // A real engine error with a JSON body is still a SolveResponse-like answer.
        if (e.body && typeof e.body === 'object' && 'ok' in e.body) return { res: e.body, ms: performance.now() - t0, source: 'server' };
        throw e;
      }
      fallBack(e);
    }
  }
  const res = mock.solve(req, await profiles());
  return { res, ms: performance.now() - t0, source: 'mock' };
}

/**
 * Batch: file (xlsx/csv) + defaults (SolveRequest without product).
 * Returns { results, errors: [{ row, message }] (rows that were skipped), warnings: [string], ... }.
 */
export async function batch(file, defaults) {
  const t0 = performance.now();
  await reprobe();
  if (mode === 'server') {
    const fd = new FormData();
    fd.append('file', file, file.name);
    fd.append('defaults', JSON.stringify(defaults));
    try {
      const r = await http('/batch', { method: 'POST', body: fd, timeout: 120000 });
      let url = r.downloadUrl || null;
      if (url && token) url += (url.includes('?') ? '&' : '?') + 'token=' + encodeURIComponent(token);
      return {
        results: r.results || [], errors: r.errors || [], warnings: r.warnings || [],
        downloadUrl: url, ms: performance.now() - t0, source: 'server',
      };
    } catch (e) {
      if (!isUnreachable(e)) throw e;
      fallBack(e);
    }
  }
  if (/\.xlsx?$/i.test(file.name)) {
    const err = new Error('xlsx-mock');
    err.code = 'xlsxMock';
    throw err;
  }
  const text = await file.text();
  const errors = [];
  const reqs = mock.csvToRequests(text, defaults, errors);
  if (!reqs.length) {
    const msg = errors.slice(0, 5).map((e) => `rij ${e.row}: ${e.message}`).join('; ') || 'geen bruikbare regels gevonden (controleer de kolomkoppen)';
    throw Object.assign(new Error(msg), { code: 'noRows' });
  }
  const results = mock.batch(reqs, await profiles());
  return { results, errors, warnings: [], requests: reqs, downloadUrl: null, ms: performance.now() - t0, source: 'mock' };
}

/** Formats the server can export; all of them need the server (not available in mock mode). */
export const EXPORT_FORMATS = ['xlsx', 'csv', 'svg', 'png', 'report', 'legacy'];
/** Formats that draw the pallet option passed as `option`; the others describe the recommended option. */
export const OPTION_FORMATS = new Set(['svg', 'png']);
const EXT = { xlsx: 'xlsx', csv: 'csv', svg: 'svg', png: 'png', report: 'html', legacy: 'json' };

/**
 * Server-side export of one solve. `option` is the 1-based pallet option (rank), as the server
 * expects it. Returns { blob, filename }.
 * Throws { code: 'mock' } in mock mode and { code: 'unsupported' } when the server lacks the route;
 * other server errors carry the server's own message.
 */
export async function exportFile(format, req, option = 1) {
  if (mode !== 'server') throw Object.assign(new Error('mock'), { code: 'mock' });
  const opt = Math.max(1, Math.round(+option) || 1);
  let r;
  try {
    r = await http(`/export/${encodeURIComponent(format === 'legacy' ? 'sbcli' : format)}?option=${opt}`, { method: 'POST', body: req, timeout: 60000, raw: true });
  } catch (e) {
    // a missing route: 405 from the static fallback, or a bare 404 (an API 404 has a JSON error body)
    if (e.status === 405 || (e.status === 404 && !e.body?.error)) throw Object.assign(new Error('unsupported'), { code: 'unsupported' });
    throw e;
  }
  const blob = await r.blob();
  const cd = r.headers.get('content-disposition') || '';
  const m = /filename\*?=(?:UTF-8'')?"?([^";]+)"?/i.exec(cd);
  const filename = m ? decodeURIComponent(m[1]) : `stackbuilder.${EXT[format] || format}`;
  return { blob, filename };
}

export const hasToken = () => !!token;

/** Reload the page with `?token=` set (the token is then sent on every request). */
export function useToken(value) {
  const u = new URL(location.href);
  if (value) u.searchParams.set('token', value);
  else u.searchParams.delete('token');
  location.href = u.toString();
}
