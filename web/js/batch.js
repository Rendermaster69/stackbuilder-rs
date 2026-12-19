// Batch tab: drop an Excel/CSV file -> POST /api/v1/batch -> results table with mini top-views.

import * as api from './api.js';
import { batchDefaults } from './state.js';
import { $, el, esc, fmtNum, fmtMs, fmtPct, download } from './util.js';
import { t } from './i18n.js';
import { patternSvg } from './svg.js';

// One row = one product that is stacked as it is (the server import reads no packaging columns, the
// mock follows it), so the template has no case/outer column.
const TEMPLATE = 'naam;sku;lengte;breedte;hoogte;gewicht;aantal\nKnuffel beer;RT-1001;385;285;230;6,4;1200\nPuzzel 1000;RT-2040;310;230;240;7,1;800\nSpeelgoedauto;RT-3300;140;55;75;0,18;24000\n';

let last = null;

export function initBatch(onOpenDesign) {
  const zone = $('#dropZone'), file = $('#batchFile');
  zone.addEventListener('dragover', (e) => { e.preventDefault(); zone.classList.add('over'); });
  zone.addEventListener('dragleave', () => zone.classList.remove('over'));
  zone.addEventListener('drop', (e) => {
    e.preventDefault();
    zone.classList.remove('over');
    const f = e.dataTransfer.files?.[0];
    if (f) run(f, onOpenDesign);
  });
  file.addEventListener('change', () => { if (file.files[0]) run(file.files[0], onOpenDesign); file.value = ''; });
  $('#btnTemplate').addEventListener('click', () => download('stackbuilder-batch-voorbeeld.csv', '\ufeff' + TEMPLATE, 'text/csv'));
}

async function run(f, onOpenDesign) {
  const status = $('#batchStatus');
  status.textContent = t('batchRunning', { n: '…' });
  $('#batchTable').textContent = '';
  renderIssues();
  try {
    const r = await api.batch(f, batchDefaults());
    last = r;
    const errors = r.errors || [], warnings = r.warnings || [];
    status.textContent = '';
    status.append(el('span', { text: t('batchDone', { n: fmtNum(r.results.length), ms: fmtMs(r.ms) }) }));
    if (errors.length) status.append(el('span.batch-warn', { text: t('batchSkipped', { n: fmtNum(errors.length) }) }));
    else if (warnings.length) status.append(el('span.batch-warn', { text: t('batchWarnings', { n: fmtNum(warnings.length) }) }));
    if (r.downloadUrl) status.append(el('a.btn.primary.small', { href: r.downloadUrl, download: '', text: t('batchDownload') }));
    else status.append(el('button.btn.primary.small', { text: t('batchDownload'), onclick: () => download(`stackbuilder-batch.csv`, '\ufeff' + toCsv(r.results), 'text/csv') }));
    renderIssues(errors, warnings);
    renderTable(r.results, r.requests, onOpenDesign);
  } catch (e) {
    status.textContent = e.code === 'xlsxMock' ? t('batchXlsxMock') : t('batchErr', { err: e.code === 'timeout' ? t('errTimeout') : e.message });
  }
}

/** Rows the import skipped (with the reason) and import warnings, between the status line and the table. */
function renderIssues(errors = [], warnings = []) {
  let box = $('#batchIssues');
  if (!box) {
    box = el('div.batch-issues#batchIssues', { role: 'status' });
    $('#batchStatus').after(box);
  }
  box.textContent = '';
  const lines = [
    ...errors.map((e) => ({ cls: 'err', text: t('batchRow', { row: e.row, msg: e.message }) })),
    ...warnings.map((w) => ({ cls: 'warn', text: String(w) })),
  ];
  box.hidden = !lines.length;
  const MAX = 50;
  if (lines.length) box.append(el('ul', null, lines.slice(0, MAX).map((l) => el('li.' + l.cls, { text: l.text }))));
  if (lines.length > MAX) box.append(el('div', { text: `+ ${fmtNum(lines.length - MAX)}` }));
}

function renderTable(results, reqs, onOpenDesign) {
  const rows = results.map((res, i) => {
    const o = res.pallets?.[0];
    const top = res.chain?.[res.chain.length - 1];
    const prod = res.chain?.[0];
    const name = prod?.name || reqs?.[i]?.product?.name || `#${i + 1}`;
    const pat = o ? o.patterns[o.stack[0]?.pattern ?? 0] : null;
    const tr = el('tr', null,
      el('td', null, el('b', { text: name })),
      el('td', { text: prod ? `${prod.dims.length}×${prod.dims.width}×${prod.dims.height}` : '–' }),
      el('td', { text: top && top.level !== 'product' ? `${top.units} · ${top.dims.length}×${top.dims.width}×${top.dims.height}` : '–' }),
      el('td', { html: pat ? patternSvg(pat, o.pallet, { w: 72, h: 48, layer: o.stack[0] }) : '' }),
      el('td', { text: o?.tiHi || '–' }),
      el('td.num', { text: o ? fmtNum(o.units) : '–' }),
      el('td.num', { text: res.totals?.unitsPerContainerPallets ? fmtNum(res.totals.unitsPerContainerPallets) : '–' }),
      el('td.num', { text: o ? fmtPct(res.totals.airShippedPct) : '–' }),
      el('td', null, res.ok ? openButton(res, i, reqs, onOpenDesign) : el('span.err', { text: res.messages?.find((m) => m.level === 'error')?.text || 'error' })));
    return tr;
  });
  const head = ['colName', 'colDims', 'colCase', 'colPattern', 'colTihi', 'colPallet', 'colContainer', 'colAir', ''].map((k) => el('th', { text: k ? t(k) : '' }));
  $('#batchTable').append(el('table.bt', null, el('thead', null, el('tr', null, head)), el('tbody', null, rows)));
}

/** The request behind a row: from the mock's request list, or rebuilt from the result chain (server). */
function requestFor(res, i, reqs) {
  if (reqs?.[i]) return reqs[i];
  const chain = res.chain || [];
  const prod = chain[0];
  if (!prod?.dims) return null;
  const req = { product: { name: prod.name || '', length: prod.dims.length, width: prod.dims.width, height: prod.dims.height, weight: prod.weight } };
  for (const l of chain.slice(1)) {
    if (l.level === 'blister') req.blister = { enabled: true, units: l.childCount || 1 };
    else if (l.level === 'inner' || l.level === 'outer') req[l.level] = { enabled: true, count: l.childCount };
  }
  return req;
}

function openButton(res, i, reqs, onOpenDesign) {
  const req = requestFor(res, i, reqs);
  return req ? el('button.btn.ghost.small', { text: t('open'), onclick: () => onOpenDesign(req) }) : '';
}

function toCsv(results) {
  const head = ['naam', 'lengte', 'breedte', 'hoogte', 'per_omdoos', 'omdoos_l', 'omdoos_b', 'omdoos_h', 'tihi', 'dozen_per_pallet', 'stuks_per_pallet', 'pallets_per_container', 'stuks_per_container', 'lucht_pct', 'hoogte_mm', 'gewicht_kg'];
  const lines = [head.join(';')];
  for (const r of results) {
    const p = r.chain?.[0], top = r.chain?.[r.chain.length - 1], o = r.pallets?.[0];
    const v = [p?.name, p?.dims.length, p?.dims.width, p?.dims.height, top?.units, top?.dims.length, top?.dims.width, top?.dims.height, o?.tiHi, o?.count, o?.units,
      r.totals?.palletsPerContainer, r.totals?.unitsPerContainerPallets, r.totals?.airShippedPct, o?.totalHeight, o?.totalWeight];
    lines.push(v.map((x) => (x == null ? '' : String(x).replace('.', ','))).map((x) => (/[;"\n]/.test(x) ? `"${x.replace(/"/g, '""')}"` : x)).join(';'));
  }
  return lines.join('\n');
}

export const lastBatch = () => last;
export { esc };
