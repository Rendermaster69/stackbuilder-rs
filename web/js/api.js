// API client for the Rust server (same origin), with an automatic fallback to the in-browser mock.
//
//   POST /api/v1/solve            SolveRequest -> SolveResponse
//   GET  /api/v1/presets          -> { pallets, containers, flutes }
//   GET  /api/v1/profiles         -> CustomerBook
//   GET/PUT /api/v1/settings
//   POST /api/v1/batch            multipart (file + optional "defaults" JSON) -> { results, downloadUrl }
//   POST /api/v1/export/{format}?option=N   SolveRequest -> file download
//        format: xlsx | csv | svg | png | report (HTML) | legacy (sbcli-compatible JSON)
//
// A token in the page URL (?token=...) is sent as header "x-sb-token" on every request.
// URL switches: ?mock=1 forces the browser model, ?api=http://host:port points at another server.
//
// Static hosting (e.g. `python -m http.server` inside web/): the page is not served by sb-server, so
// the API is never probed (no 404 noise in the console) and the mock is used. sb-server marks its
// static responses with `Referrer-Policy: no-referrer`; that is how we recognise it.

import * as mock from './mock.js';

const params = new URLSearchParams(location.search);
const token = params.get('token') || '';
const forceMock = params.get('mock') === '1' || location.protocol === 'file:';
const forceProbe = params.get('mock') === '0' || params.has('api');
const BASE = (params.get('api') || '').replace(/\/$/, '') + '/api/v1';

let mode = forceMock ? 'mock' : 'unknown'; // 'server' | 'mock' | 'unknown'
const modeListeners = new Set();
export const onMode = (f) => { modeListeners.add(f); f(mode); };
export const getMode = () => mode;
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
    const r = await fetch(BASE + path, {
      method, headers, signal: ctl.signal,
      body: body === undefined ? undefined : body instanceof FormData ? body : JSON.stringify(body),
    });
    if (!r.ok) {
      const err = new Error(`HTTP ${r.status}`);
      err.status = r.status;
      try { err.body = await r.json(); } catch { /* not json */ }
      throw err;
    }
    if (raw) return r;
    const ct = r.headers.get('content-type') || '';
    if (!ct.includes('json')) throw Object.assign(new Error('not json'), { status: 0 });
    return await r.json();
  } finally {
    clearTimeout(h);
  }
}

const isNetErr = (e) => !e.status || e.status === 404 || e.status === 502 || e.status === 503 || e.name === 'AbortError';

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

/** Probe the server once. */
export async function init() {
  if (mode === 'mock') return mode;
  if (!(await servedBySb())) { setMode('mock'); return mode; }
  try {
    await http('/presets', { timeout: 1500 });
    setMode('server');
  } catch {
    setMode('mock');
  }
  return mode;
}

export async function presets() {
  if (mode === 'server') {
    try { return await http('/presets'); } catch (e) { if (!isNetErr(e)) throw e; setMode('mock'); }
  }
  return structuredClone(mock.PRESETS);
}

export async function profiles() {
  if (mode === 'server') {
    try { return await http('/profiles'); } catch (e) { if (!isNetErr(e)) throw e; setMode('mock'); }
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
      if (!isNetErr(e)) {
        // A real engine error with a JSON body is still a SolveResponse-like answer.
        if (e.body && typeof e.body === 'object' && 'ok' in e.body) return { res: e.body, ms: performance.now() - t0, source: 'server' };
        throw e;
      }
      setMode('mock');
    }
  }
  const res = mock.solve(req, await profiles());
  return { res, ms: performance.now() - t0, source: 'mock' };
}

/** Batch: file (xlsx/csv) + defaults (SolveRequest without product). */
export async function batch(file, defaults) {
  const t0 = performance.now();
  if (mode === 'server') {
    const fd = new FormData();
    fd.append('file', file, file.name);
    fd.append('defaults', JSON.stringify(defaults));
    try {
      const r = await http('/batch', { method: 'POST', body: fd, timeout: 120000 });
      let url = r.downloadUrl || null;
      if (url && token) url += (url.includes('?') ? '&' : '?') + 'token=' + encodeURIComponent(token);
      return { results: r.results || [], downloadUrl: url, ms: performance.now() - t0, source: 'server' };
    } catch (e) {
      if (!isNetErr(e)) throw e;
      setMode('mock');
    }
  }
  if (/\.xlsx?$/i.test(file.name)) {
    const err = new Error('xlsx-mock');
    err.code = 'xlsxMock';
    throw err;
  }
  const text = await file.text();
  const reqs = mock.csvToRequests(text, defaults);
  const results = mock.batch(reqs, await profiles());
  return { results, requests: reqs, downloadUrl: null, ms: performance.now() - t0, source: 'mock' };
}

/** Formats the server can export; all of them need the server (not available in mock mode). */
export const EXPORT_FORMATS = ['xlsx', 'csv', 'svg', 'png', 'report', 'legacy'];
const EXT = { xlsx: 'xlsx', csv: 'csv', svg: 'svg', png: 'png', report: 'html', legacy: 'json' };

/**
 * Server-side export of one solve. Returns { blob, filename }.
 * Throws { code: 'mock' } in mock mode and { code: 'unsupported' } when the server lacks the route.
 */
export async function exportFile(format, req, option = 0) {
  if (mode !== 'server') throw Object.assign(new Error('mock'), { code: 'mock' });
  let r;
  try {
    r = await http(`/export/${encodeURIComponent(format === 'legacy' ? 'sbcli' : format)}?option=${option | 0}`, { method: 'POST', body: req, timeout: 60000, raw: true });
  } catch (e) {
    if (e.status === 404 || e.status === 405) throw Object.assign(new Error('unsupported'), { code: 'unsupported' });
    throw e;
  }
  const blob = await r.blob();
  const cd = r.headers.get('content-disposition') || '';
  const m = /filename\*?=(?:UTF-8'')?"?([^";]+)"?/i.exec(cd);
  const filename = m ? decodeURIComponent(m[1]) : `stackbuilder.${EXT[format] || format}`;
  return { blob, filename };
}

export const hasToken = () => !!token;
