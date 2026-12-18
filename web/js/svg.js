// Tiny SVG top-views of layer patterns (option cards, batch table, report).
import { layerRects } from './layout.js';

let uid = 0;

/**
 * @param {object} pattern LayerPattern
 * @param {object} carrier {length,width} (pallet or container floor)
 * @param {object} [o] { w, h, layer (StackLayer), print (light colours) }
 */
export function patternSvg(pattern, carrier, o = {}) {
  if (!pattern || !carrier) return '';
  const W = o.w || 120, H = o.h || 80, pad = 4;
  const rects = layerRects(pattern, o.layer);
  let minX = 0, minY = 0, maxX = carrier.length, maxY = carrier.width;
  for (const r of rects) {
    minX = Math.min(minX, r.x); minY = Math.min(minY, r.y);
    maxX = Math.max(maxX, r.x + r.w); maxY = Math.max(maxY, r.y + r.d);
  }
  const s = Math.min((W - 2 * pad) / (maxX - minX), (H - 2 * pad) / (maxY - minY));
  const ox = (W - (maxX - minX) * s) / 2 - minX * s;
  const oy = (H - (maxY - minY) * s) / 2 - minY * s;
  // SVG y grows downwards; model y grows "away" from the front -> flip so the front is at the bottom
  const Y = (y, d) => H - (oy + (y + d) * s);
  const id = `g${++uid}`;
  const a = o.print ? '#d9a066' : `url(#${id}a)`;
  const b = o.print ? '#b97f45' : `url(#${id}b)`;
  const stroke = o.print ? '#5a3a1a' : 'rgba(10,8,6,.75)';
  let out = `<svg class="pat" viewBox="0 0 ${W} ${H}" width="${W}" height="${H}" xmlns="http://www.w3.org/2000/svg" aria-hidden="true">`;
  if (!o.print) {
    out += `<defs><linearGradient id="${id}a" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ffb46b"/><stop offset="1" stop-color="#e98a4b"/></linearGradient>`;
    out += `<linearGradient id="${id}b" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ff7a8f"/><stop offset="1" stop-color="#e0486a"/></linearGradient></defs>`;
  }
  out += `<rect x="${(ox + 0 * s).toFixed(1)}" y="${Y(0, carrier.width).toFixed(1)}" width="${(carrier.length * s).toFixed(1)}" height="${(carrier.width * s).toFixed(1)}" rx="2" fill="${o.print ? '#f3ead9' : 'rgba(255,255,255,.05)'}" stroke="${o.print ? '#8b6b45' : 'rgba(255,255,255,.22)'}" stroke-dasharray="3 2" stroke-width="1"/>`;
  for (const r of rects) {
    out += `<rect x="${(ox + r.x * s + 0.5).toFixed(1)}" y="${(Y(r.y, r.d) + 0.5).toFixed(1)}" width="${Math.max(0.5, r.w * s - 1).toFixed(1)}" height="${Math.max(0.5, r.d * s - 1).toFixed(1)}" rx="1" fill="${r.rot ? b : a}" stroke="${stroke}" stroke-width=".6"/>`;
  }
  return out + '</svg>';
}
