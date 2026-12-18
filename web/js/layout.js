// Pure geometry helpers shared by the mock engine, the SVG top-views and the 3D builders.
// Everything here follows crates/sb-core/src/model.rs: mm, x = length, y = width, z = up.

export const AXES = ['length', 'width', 'height'];

export const dims = (length, width, height) => ({ length, width, height });
export const dArr = (d) => [d.length, d.width, d.height];
export const vol = (d) => d.length * d.width * d.height;

/** Size of `d` along x, y, z when placed with orientation `o` ({vertical, swapped}). Mirrors Orient::placed. */
export function placed(d, o) {
  const a = dArr(d);
  const v = AXES.indexOf(o.vertical);
  const [i, j] = v === 0 ? [1, 2] : v === 1 ? [0, 2] : [0, 1];
  const [x, y] = o.swapped ? [a[j], a[i]] : [a[i], a[j]];
  return dims(x, y, a[v]);
}

/**
 * 3x3 row-major matrix that maps a box's own axes (L along x, W along y, H along z, centred)
 * to the placed axes for orientation `o`. Always a proper rotation (det = +1), so face
 * winding and normals stay correct; boxes are symmetric so a sign flip is invisible.
 */
export function orientRows(o) {
  const v = AXES.indexOf(o.vertical);
  const [i, j] = v === 0 ? [1, 2] : v === 1 ? [0, 2] : [0, 1];
  const [ax, ay] = o.swapped ? [j, i] : [i, j];
  const m = [0, 0, 0, 0, 0, 0, 0, 0, 0];
  m[0 * 3 + ax] = 1;
  m[1 * 3 + ay] = 1;
  m[2 * 3 + v] = 1;
  const det =
    m[0] * (m[4] * m[8] - m[5] * m[7]) - m[1] * (m[3] * m[8] - m[5] * m[6]) + m[2] * (m[3] * m[7] - m[4] * m[6]);
  if (det < 0) m[0 * 3 + ax] = -1;
  return m;
}

/** Orientation mask from the JSON forms "all" | "upright" | "flat" | [l,w,h]. */
export function orientMask(o) {
  if (Array.isArray(o)) return o.map(Boolean);
  switch (String(o ?? 'all').trim().toLowerCase()) {
    case 'upright': case 'up': case 'rechtop': return [false, false, true];
    case 'flat': case 'plat': return [false, true, true];
    default: return [true, true, true];
  }
}

/**
 * Rectangles of one stack layer in carrier coordinates (lower-left corners), honouring
 * `rot`, `flipX` and `flipY`. Flips mirror the layer about the centre of its own span.
 */
export function layerRects(pattern, layer) {
  const out = [];
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  for (const p of pattern.places) {
    const w = p.rot ? pattern.b : pattern.a;
    const d = p.rot ? pattern.a : pattern.b;
    out.push({ x: p.x, y: p.y, w, d, rot: !!p.rot });
    minX = Math.min(minX, p.x); minY = Math.min(minY, p.y);
    maxX = Math.max(maxX, p.x + w); maxY = Math.max(maxY, p.y + d);
  }
  if (layer && (layer.flipX || layer.flipY)) {
    for (const r of out) {
      if (layer.flipX) r.x = minX + maxX - r.x - r.w;
      if (layer.flipY) r.y = minY + maxY - r.y - r.d;
    }
  }
  return out;
}

/** Parse the count field: "" / "auto" -> "auto", "12" -> 12, "6-12" -> {min,max}, "6,8,12" -> [6,8,12]. */
export function parseCount(s) {
  const t = String(s ?? '').trim().toLowerCase();
  if (!t || t === 'auto') return 'auto';
  if (/^\d+$/.test(t)) return Math.max(1, parseInt(t, 10));
  const r = t.match(/^(\d+)\s*[-–]\s*(\d+)$/);
  if (r) {
    const a = parseInt(r[1], 10), b = parseInt(r[2], 10);
    return { min: Math.max(1, Math.min(a, b)), max: Math.max(a, b) };
  }
  const list = t.split(/[,;\s]+/).map((x) => parseInt(x, 10)).filter((x) => x > 0);
  if (list.length) return list;
  return 'auto';
}

/** Short level keys used by the UI and the contract. */
export const LEVELS = ['product', 'blister', 'inner', 'outer', 'pallet', 'container'];
