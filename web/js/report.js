// Exports: PNG screenshot, print-friendly report (window.print -> PDF), JSON of request + response.

import { $, esc, fmtNum, fmtLen, fmtDims, fmtKg, fmtPct, download, levelName, toast } from './util.js';
import { t, tag, getLang } from './i18n.js';
import { patternSvg } from './svg.js';

const stamp = () => new Date().toISOString().slice(0, 16).replace(/[:T]/g, '-');
const slug = (s) => String(s || 'stackbuilder').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'stackbuilder';

export function exportPng(viewer, name) {
  download(`${slug(name)}-${stamp()}.png`, viewer.screenshot());
}

export function exportJson(req, res, name) {
  download(`${slug(name)}-${stamp()}.json`, JSON.stringify({ request: req, response: res }, null, 2), 'application/json');
}

export async function copyRequest(req) {
  const text = JSON.stringify(req, null, 2);
  try { await navigator.clipboard.writeText(text); toast(t('copied')); } catch { download('request.json', text, 'application/json'); }
}

export function printReport(viewer, req, res, optIndex) {
  if (!res?.pallets?.length) return;
  const opt = res.pallets[optIndex] || res.pallets[0];
  const views = ['iso', 'front', 'side', 'top'].map((v) => ({ v, url: viewer.snapshot(v) }));
  const tot = res.totals;
  const name = req?.product?.name || 'Product';
  const kpi = (label, val) => `<div class="r-kpi"><span>${esc(label)}</span><b>${esc(val)}</b></div>`;
  const rows = res.chain.map((l) => `<tr><td>${esc(levelName(l.level))}</td><td>${esc(fmtDims(l.dims))}</td><td>${l.childCount ? `${fmtNum(l.childCount)} (${l.grid ? `${l.grid.nx}×${l.grid.ny}×${l.grid.nz}` : ''})` : '–'}</td><td>${fmtNum(l.units)}</td><td>${esc(fmtKg(l.weight))}</td><td>${fmtPct(l.fillPct)}</td><td>${fmtPct(l.emptySpacePct)}</td></tr>`).join('');
  const pats = opt.patterns.map((p, i) => `<div>${patternSvg(p, opt.pallet, { w: 180, h: 120, print: true })}<br>${esc(t('layer'))} ${String.fromCharCode(65 + i)} · ${fmtNum(p.count)} · ${esc(fmtLen(p.height))}</div>`).join('');
  const stack = opt.stack.map((s, i) => `${i + 1}: ${String.fromCharCode(65 + s.pattern)}${s.flipX ? '↔' : ''}${s.flipY ? '↕' : ''}`).join(' · ');
  const sugg = (res.suggestions || []).map((s) => `<li><b>+${fmtNum(s.gainPct, 1)}%</b> ${esc(getLang() === 'en' ? s.textEn : s.text)}</li>`).join('');
  const html = `
    <div class="r-head">
      <div><h1>${esc(t('reportTitle'))} — ${esc(name)}</h1><div>${esc(req?.product?.sku || '')}</div></div>
      <div class="r-meta">${esc(t('reportDate'))}: ${new Date().toLocaleString(getLang() === 'en' ? 'en-GB' : 'nl-NL')}<br>${esc(res.engine)}${req?.customer ? `<br>${esc(t('customer'))}: ${esc(req.customer)}` : ''}</div>
    </div>
    <div class="r-kpis">
      ${kpi(t('perPalletKpi'), `${fmtNum(opt.units)} ${t('units')}`)}
      ${kpi(t('perContainerKpi'), tot.unitsPerContainerPallets ? `${fmtNum(tot.unitsPerContainerPallets)} ${t('units')}` : '–')}
      ${kpi(t('tihiKpi'), opt.tiHi)}
      ${kpi(t('airKpi'), fmtPct(tot.airShippedPct))}
      ${kpi(t('heightKpi'), fmtLen(opt.totalHeight))}
      ${kpi(t('weightKpi'), fmtKg(opt.totalWeight))}
      ${kpi(t('pallets') + ' / container', tot.palletsPerContainer ? fmtNum(tot.palletsPerContainer) : '–')}
      ${kpi(t('ppwrKpi'), fmtPct(res.chain[res.chain.length - 1]?.emptySpacePct))}
    </div>
    <h2>${esc(t('reportViews'))}</h2>
    <div class="r-views">${views.map((x) => `<figure><img src="${x.url}" alt=""><figcaption>${esc(t(x.v))}</figcaption></figure>`).join('')}</div>
    <h2 class="r-break">${esc(t('reportChain'))}</h2>
    <table><thead><tr><th>${esc(t('level'))}</th><th>${esc(t('dimsCol'))}</th><th>${esc(t('countCol'))}</th><th>${esc(t('units'))}</th><th>${esc(t('weightCol'))}</th><th>${esc(t('fillCol'))}</th><th>${esc(t('emptyCol'))}</th></tr></thead><tbody>${rows}</tbody></table>
    <h2>${esc(t('reportPallet'))}: ${esc(opt.pallet.name || opt.pallet.id)}</h2>
    <table><tbody>
      <tr><td>${esc(t('tihiKpi'))}</td><td>${esc(opt.tiHi)} (${fmtNum(opt.count)} ${esc(t('cases'))}, ${opt.layers} ${esc(t('layers'))})</td></tr>
      <tr><td>${esc(t('heightKpi'))}</td><td>${esc(fmtLen(opt.totalHeight))} · ${esc(t('limitBy', { x: t('limit_' + opt.limit) }))}</td></tr>
      <tr><td>${esc(t('weightKpi'))}</td><td>${esc(fmtKg(opt.totalWeight))}</td></tr>
      <tr><td>${esc(t('airKpi'))} / ${esc(t('stability'))}</td><td>${fmtPct(opt.airPct)} / ${fmtPct(opt.stabilityPct, 0)}</td></tr>
      ${opt.bct ? `<tr><td>BCT</td><td>${fmtNum(opt.bct.bctKg, 0)} kgf · ${fmtNum(opt.bct.loadKg, 0)} kg · SF ${fmtNum(opt.bct.safetyFactor, 1)} ${opt.bct.ok ? '✓' : '⚠'}</td></tr>` : ''}
      <tr><td>Tags</td><td>${opt.tags.map((x) => esc(tag(x))).join(', ')}</td></tr>
      ${tot.palletsNeeded ? `<tr><td>${esc(t('palletsNeeded'))}</td><td>${fmtNum(tot.palletsNeeded)}${tot.containersNeeded ? ` · ${fmtNum(tot.containersNeeded)} ${esc(t('containersNeeded'))}` : ''}</td></tr>` : ''}
      ${tot.freightPerUnit != null ? `<tr><td>${esc(t('freightUnit'))}</td><td>€ ${fmtNum(tot.freightPerUnit, 3)}</td></tr>` : ''}
      ${tot.co2GPerUnit != null ? `<tr><td>${esc(t('co2Unit'))}</td><td>${fmtNum(tot.co2GPerUnit, 1)} g</td></tr>` : ''}
      ${tot.boardM2PerUnit != null ? `<tr><td>${esc(t('boardUnit'))}</td><td>${fmtNum(tot.boardM2PerUnit, 4)} m²</td></tr>` : ''}
    </tbody></table>
    <h2>${esc(t('reportLayers'))}</h2>
    <div class="r-pats">${pats}</div>
    <p style="font-size:8pt;color:#555">${esc(stack)}</p>
    ${sugg ? `<h2>${esc(t('suggestions'))}</h2><ul>${sugg}</ul>` : ''}
    <div class="r-foot">StackBuilder RS · ${esc(res.engine)} · ${fmtNum(res.elapsedMs, 1)} ms</div>`;
  const host = $('#report');
  host.innerHTML = html;
  const imgs = [...host.querySelectorAll('img')];
  Promise.all(imgs.map((i) => (i.complete ? 0 : new Promise((r) => { i.onload = i.onerror = r; })))).then(() => {
    window.print();
  });
}
