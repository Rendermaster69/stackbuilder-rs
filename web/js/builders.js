// Procedural materials and geometry for the 3D view: cardboard with tape, white inner boxes,
// blister card + PET bubble, toy product, EUR pallet, cut-away corrugated container.
// All geometry is built in the object's OWN model coordinates (mm, x = length, y = width,
// z = height, centred on the origin). Placement happens through instance matrices.

import * as THREE from 'three';
import { RoundedBoxGeometry, BufferGeometryUtils } from 'three-addons';
import { orientRows } from './layout.js';

export const S = 0.001; // mm -> world metres

/** Model (mm, z up) -> three world (m, y up). Right handed: (x, y, z) -> (x, z, -y). */
export const MODEL_TO_WORLD = new THREE.Matrix4().set(
  S, 0, 0, 0,
  0, 0, S, 0,
  0, -S, 0, 0,
  0, 0, 0, 1,
);

export function orientMatrix(o) {
  const r = orientRows(o || { vertical: 'height', swapped: false });
  return new THREE.Matrix4().set(r[0], r[1], r[2], 0, r[3], r[4], r[5], 0, r[6], r[7], r[8], 0, 0, 0, 0, 1);
}

// ---------------------------------------------------------------------------------------------
// Canvas textures
// ---------------------------------------------------------------------------------------------

let maxAniso = 4;
export const setMaxAnisotropy = (a) => { maxAniso = Math.min(8, a || 4); };

function canvas(w, h) {
  const c = document.createElement('canvas');
  c.width = w; c.height = h;
  return [c, c.getContext('2d')];
}

function tex(c, srgb = true, repeat = false) {
  const t = new THREE.CanvasTexture(c);
  if (srgb) t.colorSpace = THREE.SRGBColorSpace;
  t.anisotropy = maxAniso;
  if (repeat) t.wrapS = t.wrapT = THREE.RepeatWrapping;
  return t;
}

// Deterministic PRNG so textures look the same every load.
function rng(seed = 7) {
  let s = seed >>> 0;
  return () => ((s = (s * 1664525 + 1013904223) >>> 0) / 4294967296);
}

let kraftCanvas = null;
function kraftBase() {
  if (kraftCanvas) return kraftCanvas;
  const [c, g] = canvas(512, 512);
  const r = rng(11);
  g.fillStyle = '#c4935b';
  g.fillRect(0, 0, 512, 512);
  // soft mottling
  for (let i = 0; i < 90; i++) {
    const x = r() * 512, y = r() * 512, rad = 20 + r() * 90;
    const grd = g.createRadialGradient(x, y, 0, x, y, rad);
    const lum = r() < 0.5 ? '255,226,180' : '120,80,40';
    grd.addColorStop(0, `rgba(${lum},${0.05 + r() * 0.05})`);
    grd.addColorStop(1, `rgba(${lum},0)`);
    g.fillStyle = grd;
    g.fillRect(x - rad, y - rad, rad * 2, rad * 2);
  }
  // fibres
  for (let i = 0; i < 2600; i++) {
    const x = r() * 512, y = r() * 512, l = 3 + r() * 10, a = r() * Math.PI;
    g.strokeStyle = r() < 0.5 ? `rgba(95,60,25,${0.06 + r() * 0.1})` : `rgba(255,235,200,${0.05 + r() * 0.08})`;
    g.lineWidth = 0.6 + r() * 0.6;
    g.beginPath();
    g.moveTo(x, y);
    g.lineTo(x + Math.cos(a) * l, y + Math.sin(a) * l);
    g.stroke();
  }
  // faint flute lines (corrugation showing through the liner)
  for (let x = 0; x < 512; x += 7) {
    g.fillStyle = 'rgba(90,55,20,0.045)';
    g.fillRect(x, 0, 2.5, 512);
  }
  kraftCanvas = c;
  return c;
}

// Textures with a bounded set of keys (kraft, wood, tape widths) live for the whole session.
const texCache = new Map();
function cached(key, make) {
  if (!texCache.has(key)) texCache.set(key, make());
  return texCache.get(key);
}

// Textures keyed by product colour / name / blister size would pile up with every colour or name the
// user tries, so they are reference counted per material: a material holds its texture until it is
// disposed (Stage / InstanceSet dispose their materials). Unused ones are kept for a quick switch
// back (the scene is rebuilt on every recompute) and disposed beyond DYN_IDLE_MAX.
const DYN_IDLE_MAX = 6;
const dynTex = new Map(); // key -> { tex, refs }, in order of last use
function acquireTex(key, make, mat) {
  let e = dynTex.get(key);
  if (e) dynTex.delete(key); // re-insert: most recently used last
  else e = { tex: make(), refs: 0 };
  dynTex.set(key, e);
  e.refs++;
  let held = true;
  mat.addEventListener('dispose', () => {
    if (!held) return; // a material shared by several faces may be disposed more than once
    held = false;
    e.refs--;
    trimIdleTex();
  });
  return e.tex;
}
function trimIdleTex() {
  let idle = 0;
  for (const e of dynTex.values()) if (e.refs <= 0) idle++;
  for (const [k, e] of dynTex) {
    if (idle <= DYN_IDLE_MAX) break;
    if (e.refs > 0) continue;
    dynTex.delete(k);
    e.tex.dispose();
    idle--;
  }
}
/** Live colour/name textures (for debugging leaks). */
export const dynamicTextureCount = () => dynTex.size;

/** Kraft side texture (shared). */
export const kraftSideTex = () => cached('kraftSide', () => tex(kraftBase()));

/** Kraft top texture with a packing-tape stripe along u (the case length). `frac` = tape width / case width. */
export function kraftTopTex(frac) {
  const k = Math.round(Math.min(0.6, Math.max(0.04, frac)) * 100);
  return cached('kraftTop' + k, () => {
    const [c, g] = canvas(512, 512);
    g.drawImage(kraftBase(), 0, 0);
    const bw = (k / 100) * 512;
    const y0 = 256 - bw / 2;
    const grd = g.createLinearGradient(0, y0, 0, y0 + bw);
    grd.addColorStop(0, 'rgba(150,98,45,0.75)');
    grd.addColorStop(0.15, 'rgba(178,120,58,0.62)');
    grd.addColorStop(0.5, 'rgba(196,138,72,0.55)');
    grd.addColorStop(0.85, 'rgba(178,120,58,0.62)');
    grd.addColorStop(1, 'rgba(150,98,45,0.75)');
    g.fillStyle = grd;
    g.fillRect(0, y0, 512, bw);
    // glossy streaks
    const r = rng(3);
    for (let i = 0; i < 18; i++) {
      g.fillStyle = `rgba(255,240,215,${0.05 + r() * 0.07})`;
      g.fillRect(r() * 512, y0 + r() * bw, 30 + r() * 120, 1 + r() * 2);
    }
    return tex(c);
  });
}

export function kraftTopRough(frac) {
  const k = Math.round(Math.min(0.6, Math.max(0.04, frac)) * 100);
  return cached('kraftTopR' + k, () => {
    const [c, g] = canvas(64, 64);
    g.fillStyle = 'rgb(225,225,225)';
    g.fillRect(0, 0, 64, 64);
    const bw = (k / 100) * 64;
    g.fillStyle = 'rgb(80,80,80)';
    g.fillRect(0, 32 - bw / 2, 64, bw);
    return tex(c, false);
  });
}

/** White folding-carton inner box with a band in the product colour (held by material `mat`). */
function innerTex(color, mat) {
  return acquireTex('inner' + color, () => {
    const [c, g] = canvas(256, 256);
    g.fillStyle = '#f1ede6';
    g.fillRect(0, 0, 256, 256);
    const r = rng(5);
    for (let i = 0; i < 900; i++) {
      g.fillStyle = `rgba(120,110,100,${r() * 0.05})`;
      g.fillRect(r() * 256, r() * 256, 1 + r() * 2, 1);
    }
    g.fillStyle = color;
    g.globalAlpha = 0.9;
    g.fillRect(0, 168, 256, 34);
    g.globalAlpha = 0.35;
    g.fillRect(0, 206, 256, 6);
    g.globalAlpha = 1;
    return tex(c);
  }, mat);
}

/**
 * Printed blister card face (held by material `mat`). The canvas is the card seen from above:
 * u along the blister length, v along its width (aspect = width / length). `headerFrac` = part of the
 * length taken by the hang-tab header at the +u end, with the euro hole in it (0 = no header).
 */
function cardTex(color, name, headerFrac, aspect, mat) {
  const hf = Math.min(0.6, Math.max(0, headerFrac || 0));
  const key = `card${color}|${name}|${Math.round(hf * 100)}|${Math.round(aspect * 10)}`;
  return acquireTex(key, () => {
    const W = 256, H = Math.round(Math.max(64, Math.min(512, 256 * aspect)));
    const [c, g] = canvas(W, H);
    const base = new THREE.Color(color);
    const dark = base.clone().multiplyScalar(0.45).getStyle();
    const light = base.clone().lerp(new THREE.Color('#ffffff'), 0.35).getStyle();
    const grd = g.createLinearGradient(0, 0, W, H);
    grd.addColorStop(0, light);
    grd.addColorStop(0.55, color);
    grd.addColorStop(1, dark);
    g.fillStyle = grd;
    g.fillRect(0, 0, W, H);
    const bodyW = W * (1 - hf); // the part under the bubble
    // burst
    g.save();
    g.translate(bodyW * 0.5, H * 0.5);
    for (let i = 0; i < 24; i++) {
      g.rotate((Math.PI * 2) / 24);
      g.fillStyle = i % 2 ? 'rgba(255,255,255,0.06)' : 'rgba(255,255,255,0.0)';
      g.beginPath(); g.moveTo(0, 0); g.lineTo(W, -24); g.lineTo(W, 24); g.fill();
    }
    g.restore();
    const fs = Math.round(Math.min(W * 0.11, H * 0.32));
    g.fillStyle = 'rgba(255,255,255,0.92)';
    g.font = `800 ${fs}px system-ui, Segoe UI, sans-serif`;
    g.textAlign = 'center';
    g.fillText((name || 'TOY').slice(0, 14).toUpperCase(), bodyW / 2, H * 0.5 + fs * 0.35, bodyW * 0.92);
    const bw = W * 0.1, bh = Math.max(10, H * 0.16);
    g.fillStyle = 'rgba(0,0,0,0.35)';
    g.fillRect(W * 0.03, H - bh - H * 0.05, bw, bh);
    g.fillStyle = '#fff';
    g.font = `700 ${Math.round(Math.min(W * 0.06, bh * 0.8))}px system-ui, sans-serif`;
    g.fillText('3+', W * 0.03 + bw / 2, H - H * 0.05 - bh * 0.22);
    if (hf > 0) {
      // header strip with a fold line, and the euro slot (circle + wings across the hang direction)
      g.fillStyle = 'rgba(255,255,255,0.12)';
      g.fillRect(bodyW, 0, W - bodyW, H);
      g.fillStyle = 'rgba(0,0,0,0.2)';
      g.fillRect(bodyW - 1, 0, 2, H);
      g.globalCompositeOperation = 'destination-out';
      g.fillStyle = '#000'; // opaque: cut the hole out completely
      const cx = W - (W - bodyW) / 2, cy = H / 2, rr = Math.min((W - bodyW) * 0.16, H * 0.09);
      g.beginPath();
      g.arc(cx, cy, rr, 0, Math.PI * 2);
      g.fill();
      g.beginPath();
      g.ellipse(cx, cy, rr * 0.42, rr * 2.4, 0, 0, Math.PI * 2);
      g.fill();
      g.globalCompositeOperation = 'source-over';
    }
    return tex(c);
  }, mat);
}

export function woodTex() {
  return cached('wood', () => {
    const [c, g] = canvas(256, 256);
    g.fillStyle = '#d2ad7c';
    g.fillRect(0, 0, 256, 256);
    const r = rng(17);
    for (let i = 0; i < 70; i++) {
      const y = r() * 256;
      g.strokeStyle = `rgba(${120 + r() * 30},${80 + r() * 20},${40},${0.12 + r() * 0.18})`;
      g.lineWidth = 0.6 + r() * 1.8;
      g.beginPath();
      g.moveTo(0, y);
      for (let x = 0; x <= 256; x += 16) g.lineTo(x, y + Math.sin(x * 0.05 + i) * (1 + r() * 2));
      g.stroke();
    }
    for (let i = 0; i < 4; i++) {
      const x = r() * 256, y = r() * 256;
      const grd = g.createRadialGradient(x, y, 0, x, y, 6 + r() * 6);
      grd.addColorStop(0, 'rgba(90,55,25,0.55)');
      grd.addColorStop(1, 'rgba(90,55,25,0)');
      g.fillStyle = grd;
      g.fillRect(x - 14, y - 14, 28, 28);
    }
    return tex(c);
  });
}

function floorTex() {
  return cached('cfloor', () => {
    const [c, g] = canvas(512, 512);
    const r = rng(23);
    const n = 8;
    for (let i = 0; i < n; i++) {
      const v = 58 + r() * 22;
      g.fillStyle = `rgb(${v + 30},${v + 8},${v - 12})`;
      g.fillRect(0, (i * 512) / n, 512, 512 / n);
      g.fillStyle = 'rgba(0,0,0,0.45)';
      g.fillRect(0, (i * 512) / n, 512, 2);
      for (let k = 0; k < 40; k++) {
        g.fillStyle = `rgba(0,0,0,${r() * 0.12})`;
        g.fillRect(r() * 512, (i * 512) / n + r() * (512 / n), 20 + r() * 80, 1);
      }
    }
    const t = tex(c, true, true);
    return t;
  });
}

// ---------------------------------------------------------------------------------------------
// Materials
// ---------------------------------------------------------------------------------------------

/** Adds crisp, screen-space edge lines on box faces (uses the per-face UVs of BoxGeometry). */
export function addEdges(mat, uniform, color = new THREE.Color(0x1a120a)) {
  mat.defines = { ...(mat.defines || {}), USE_UV: '' };
  mat.userData.edgeUniform = uniform;
  mat.onBeforeCompile = (sh) => {
    sh.uniforms.uEdge = uniform;
    sh.uniforms.uEdgeColor = { value: color };
    sh.fragmentShader = 'uniform float uEdge;\nuniform vec3 uEdgeColor;\n' + sh.fragmentShader.replace(
      '#include <dithering_fragment>',
      `#include <dithering_fragment>
      {
        vec2 fw = max(fwidth(vUv), vec2(1e-5));
        vec2 dd = min(vUv, 1.0 - vUv) / fw;
        float e = 1.0 - smoothstep(0.35, 1.35, min(dd.x, dd.y));
        float fade = 1.0 - smoothstep(0.012, 0.05, max(fw.x, fw.y));
        gl_FragColor.rgb = mix(gl_FragColor.rgb, uEdgeColor, e * fade * uEdge);
      }`,
    );
  };
  mat.customProgramCacheKey = () => 'sb-edges-1';
  return mat;
}

/** 6 materials for a corrugated shipping case (px, nx, py, ny, pz, nz). */
export function kraftMaterials(caseDims, edgeU) {
  const frac = 50 / Math.max(60, caseDims.width);
  const side = addEdges(new THREE.MeshStandardMaterial({ map: kraftSideTex(), roughness: 0.88, metalness: 0, bumpMap: kraftSideTex(), bumpScale: 0.6 }), edgeU);
  const top = addEdges(new THREE.MeshStandardMaterial({ map: kraftTopTex(frac), roughnessMap: kraftTopRough(frac), roughness: 1, metalness: 0 }), edgeU);
  return [side, side, side, side, top, top];
}

export function innerMaterials(color, edgeU) {
  const m = addEdges(new THREE.MeshStandardMaterial({ roughness: 0.55, metalness: 0 }), edgeU, new THREE.Color(0x3a3a40));
  m.map = innerTex(color, m);
  const top = addEdges(new THREE.MeshStandardMaterial({ color: 0xf1ede6, roughness: 0.55 }), edgeU, new THREE.Color(0x3a3a40));
  return [m, m, m, m, top, top];
}

export function productMaterial(color) {
  return new THREE.MeshPhysicalMaterial({ color, roughness: 0.32, metalness: 0, clearcoat: 0.7, clearcoatRoughness: 0.25, sheen: 0.2 });
}

/** Blister card: `headerFrac` = hang-tab header part of the length (0 = none), `aspect` = width / length. */
export function cardMaterial(color, name, headerFrac, aspect) {
  const m = new THREE.MeshStandardMaterial({ roughness: 0.45, alphaTest: 0.5, side: THREE.DoubleSide });
  m.map = cardTex(color, name, headerFrac, aspect, m);
  return m;
}

export function bubbleMaterial(rich) {
  return rich
    ? new THREE.MeshPhysicalMaterial({ color: 0xffffff, roughness: 0.06, metalness: 0, transmission: 1, thickness: 0.6, ior: 1.5, clearcoat: 1, clearcoatRoughness: 0.05, specularIntensity: 1, envMapIntensity: 1.2 })
    : new THREE.MeshPhysicalMaterial({ color: 0xdfe9ff, roughness: 0.08, transparent: true, opacity: 0.28, clearcoat: 1, depthWrite: false, envMapIntensity: 1.4 });
}

let woodMat = null;
export function woodMaterial() {
  if (!woodMat) woodMat = new THREE.MeshStandardMaterial({ map: woodTex(), roughness: 0.82, vertexColors: true });
  return woodMat;
}

let ghostBase = null;
export function ghostMaterial() {
  if (!ghostBase) ghostBase = new THREE.MeshBasicMaterial({ color: 0x9fb2ff, transparent: true, opacity: 0.07, depthWrite: false });
  return ghostBase.clone();
}

// ---------------------------------------------------------------------------------------------
// Unit geometry ("parts") per packaging level, in own coordinates
// ---------------------------------------------------------------------------------------------

const boxGeom = (d) => new THREE.BoxGeometry(d.length, d.width, d.height);

function productGeom(d, shape) {
  if (shape === 'cylinder') {
    const g = new THREE.CylinderGeometry(0.5, 0.5, 1, 32, 1);
    g.rotateX(Math.PI / 2);
    g.scale(d.length, d.width, d.height);
    return g;
  }
  const r = Math.min(d.length, d.width, d.height) * (shape === 'bag' ? 0.3 : 0.12);
  return new RoundedBoxGeometry(d.length, d.width, d.height, shape === 'bag' ? 3 : 2, r);
}

/**
 * Geometry + material parts that draw one unit of `lvl` (a LevelInfo).
 * opts: { color, name, lod: 'full'|'simple', edgeU, rich (transmission bubble), withContents }
 * Returns [{ geometry, material, cast, noAO }].
 */
export function unitParts(lvl, chain, opts) {
  const d = lvl.dims;
  const color = opts.color || '#ff4d6d';
  switch (lvl.level) {
    case 'product':
      if (opts.lod === 'simple') return [{ geometry: boxGeom(d), material: productMaterial(color), cast: true }];
      return [{ geometry: productGeom(d, lvl.shape), material: productMaterial(color), cast: true }];
    case 'blister': {
      const hole = !!opts.hangTab;
      if (opts.lod === 'simple') {
        return [{ geometry: boxGeom(d), material: cardMaterial(color, opts.name, 0, d.width / d.length), cast: true }];
      }
      return blisterParts(lvl, chain, opts, hole);
    }
    case 'inner':
      return [{ geometry: boxGeom(d), material: innerMaterials(color, opts.edgeU), cast: true }];
    default:
      return [{ geometry: boxGeom(d), material: kraftMaterials(d, opts.edgeU), cast: true }];
  }
}

/**
 * Layout of the blister card / bubble and the product slots, in blister own coordinates.
 * Same convention as the engine (sb-core chain.rs): a flat blister. The card lies in the L x W plane
 * at the bottom (its thickness is part of the height), the products sit side by side along the width
 * (grid nx=1, ny=units) under a PET bubble, and with a hang tab the header strip with the euro hole
 * takes the +L end (the header height is part of the length).
 */
export function blisterLayout(lvl, chain, hangTab = false) {
  const d = lvl.dims;
  // a blister with fixed dims has no grid from the engine: draw its products side by side as well
  const g = lvl.grid || { nx: 1, ny: Math.max(1, lvl.childCount || 1), nz: 1, childPlaced: chain[0].dims };
  const cp = g.childPlaced;
  const content = { x: g.nx * cp.length, y: g.ny * cp.width, z: g.nz * cp.height };
  const card = Math.max(0.3, Math.min(1.2, d.height * 0.2));
  // length left over next to the products: clearance, plus the header when there is a hang tab
  const spare = Math.max(0, d.length - content.x);
  const hdr = hangTab ? spare - Math.min(4, spare / 2) : 0;
  const header = hdr >= 8 ? hdr : 0;
  const bodyL = d.length - header;
  const bub = {
    l: Math.max(1, Math.min(bodyL - 1, content.x + 2)),
    w: Math.max(1, Math.min(d.width - 1, content.y + 2)),
    h: Math.max(1, Math.min(d.height - card, content.z + 2)),
  };
  const bx = -d.length / 2 + bodyL / 2;
  const floor = -d.height / 2 + card;
  const bubble = { x: bx, y: 0, z: floor + bub.h / 2 };
  const slots = [];
  for (let i = 0; i < g.nx; i++) for (let j = 0; j < g.ny; j++) for (let k = 0; k < g.nz; k++) {
    slots.push({
      x: bx - content.x / 2 + cp.length * (i + 0.5),
      y: -content.y / 2 + cp.width * (j + 0.5),
      z: floor + cp.height * (k + 0.5),
      i, j, k,
    });
  }
  return { card, header, bub, bubble, slots, grid: g };
}

function blisterParts(lvl, chain, opts, hole) {
  const d = lvl.dims;
  const L = blisterLayout(lvl, chain, hole);
  const card = new THREE.BoxGeometry(d.length, d.width, L.card);
  card.translate(0, 0, -d.height / 2 + L.card / 2);
  const r = Math.min(L.bub.l, L.bub.w, L.bub.h) * 0.22;
  const bubble = new RoundedBoxGeometry(L.bub.l, L.bub.w, L.bub.h, 2, r);
  bubble.translate(L.bubble.x, L.bubble.y, L.bubble.z);
  const parts = [
    { geometry: card, material: cardMaterial(opts.color, opts.name, L.header / d.length, d.width / d.length), cast: true },
    { geometry: bubble, material: bubbleMaterial(opts.rich), cast: false, noAO: true, order: 2 },
  ];
  if (opts.withContents !== false) {
    const prod = chain[0];
    const om = orientMatrix(L.grid.orient);
    const base = productGeom(prod.dims, prod.shape);
    base.applyMatrix4(om);
    const geos = L.slots.map((s) => base.clone().translate(s.x, s.y, s.z));
    const merged = geos.length > 1 ? BufferGeometryUtils.mergeGeometries(geos) : geos[0];
    parts.push({ geometry: merged, material: productMaterial(opts.color), cast: true });
    base.dispose();
    if (geos.length > 1) geos.forEach((x) => x.dispose());
  }
  return parts;
}

// ---------------------------------------------------------------------------------------------
// Pallet
// ---------------------------------------------------------------------------------------------

/** Procedural pallet (EUR style) centred on the origin, own coords (mm). Single geometry with vertex colours. */
export function palletGeometry(p) {
  const L = p.length, W = p.width, H = p.height || 144;
  const deck = 22, str = 22, bot = 22;
  const blockH = Math.max(40, H - deck - str - bot);
  const top = H / 2;
  const parts = [];
  const r = rng(Math.round(L + W));
  const add = (lx, ly, lz, cx, cy, cz) => {
    const g = new THREE.BoxGeometry(lx, ly, lz);
    g.translate(cx, cy, cz);
    const tone = 0.86 + r() * 0.2;
    const col = new Float32Array(g.attributes.position.count * 3).fill(tone);
    g.setAttribute('color', new THREE.BufferAttribute(col, 3));
    parts.push(g);
  };
  // top deck boards along x
  const nBoards = W <= 650 ? 4 : W <= 850 ? 5 : 7;
  const wide = Math.min(145, W / (nBoards + 1)), narrow = Math.min(100, wide * 0.7);
  const ys = [];
  for (let i = 0; i < nBoards; i++) ys.push(-W / 2 + (i / (nBoards - 1)) * W);
  ys.forEach((y, i) => {
    const bw = i === 0 || i === nBoards - 1 || i === (nBoards - 1) / 2 ? wide : narrow;
    const cy = Math.min(W / 2 - bw / 2, Math.max(-W / 2 + bw / 2, y));
    add(L, bw - 2, deck, 0, cy, top - deck / 2);
  });
  // stringer boards along y, blocks, bottom boards along x
  const bx = [-L / 2 + 72.5, 0, L / 2 - 72.5];
  const by = [-W / 2 + 50, 0, W / 2 - 50];
  bx.forEach((x) => add(145, W, str, x, 0, top - deck - str / 2));
  for (const x of bx) for (const y of by) add(145, y === 0 ? 145 : 100, blockH, x, y, top - deck - str - blockH / 2);
  by.forEach((y) => add(L, y === 0 ? 145 : 100, bot, 0, y, -H / 2 + bot / 2));
  const g = BufferGeometryUtils.mergeGeometries(parts);
  parts.forEach((x) => x.dispose());
  return g;
}

// ---------------------------------------------------------------------------------------------
// Container (cut-away corrugated shell), in container frame (origin = floor lower-left-front)
// ---------------------------------------------------------------------------------------------

/** Corrugated panel strip: profile along `len` (u), extruded along `h` (v), wave depth along w. */
function corrugated(len, h, depth = 36, period = 278) {
  const pos = [], nor = [];
  const prof = [];
  const flat = period * 0.26, slope = (period - 2 * flat) / 2;
  for (let u = 0; u < len; u += period) {
    prof.push([u, 0], [u + flat, 0], [u + flat + slope, depth], [u + 2 * flat + slope, depth], [u + period, 0]);
  }
  const pts = prof.map(([u, w]) => [Math.min(u, len), w]).filter((p, i, a) => i === 0 || p[0] > a[i - 1][0] - 1e-6);
  for (let i = 0; i < pts.length - 1; i++) {
    const [u0, w0] = pts[i], [u1, w1] = pts[i + 1];
    if (u1 - u0 < 1e-6) continue;
    const du = u1 - u0, dw = w1 - w0, ln = Math.hypot(du, dw);
    const n = [-dw / ln, du / ln]; // normal in (u,w)
    const q = [[u0, w0, 0], [u1, w1, 0], [u1, w1, h], [u0, w0, 0], [u1, w1, h], [u0, w0, h]];
    for (const [u, w, v] of q) { pos.push(u, w, v); nor.push(n[0], n[1], 0); }
  }
  const g = new THREE.BufferGeometry();
  g.setAttribute('position', new THREE.Float32BufferAttribute(pos, 3));
  g.setAttribute('normal', new THREE.Float32BufferAttribute(nor, 3));
  return g;
}

export function containerShell(c) {
  const grp = new THREE.Group();
  const L = c.length, W = c.width, H = c.height;
  const steel = new THREE.MeshStandardMaterial({ color: 0x35506b, metalness: 0.45, roughness: 0.5, side: THREE.DoubleSide });
  const steelDark = new THREE.MeshStandardMaterial({ color: 0x243649, metalness: 0.5, roughness: 0.45 });
  const ft = floorTex();
  ft.repeat.set(Math.max(1, L / 3000), 1);
  const floorMat = new THREE.MeshStandardMaterial({ map: ft, roughness: 0.8 });
  const mesh = (g, m, cast = true) => { const x = new THREE.Mesh(g, m); x.castShadow = cast; x.receiveShadow = true; grp.add(x); return x; };
  // floor
  const fl = new THREE.BoxGeometry(L, W, 28); fl.translate(L / 2, W / 2, -14);
  mesh(fl, floorMat, false);
  // bottom side rails + cross members (visible under the floor)
  for (const y of [-30, W + 30]) { const g = new THREE.BoxGeometry(L, 60, 160); g.translate(L / 2, y, -80); mesh(g, steelDark, false); }
  // back wall (y = W) — corrugation along x, wave outward (+y)
  const back = corrugated(L, H);
  back.translate(0, W, 0); // (u,w,v) -> (x, y, z): u = x, w = y offset, v = z
  mesh(back, steel);
  // front end wall (x = 0): profile along y, wave outward (-x)
  const end = corrugated(W, H);
  end.applyMatrix4(new THREE.Matrix4().set(0, -1, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1));
  mesh(end, steel);
  // corner posts, top rails, header
  const post = (x, y) => { const g = new THREE.BoxGeometry(110, 110, H + 160); g.translate(x, y, (H - 160) / 2 + 0); mesh(g, steelDark); };
  post(-55, -55); post(-55, W + 55); post(L + 55, -55); post(L + 55, W + 55);
  for (const y of [-40, W + 40]) { const g = new THREE.BoxGeometry(L + 220, 80, 90); g.translate(L / 2, y, H + 45); mesh(g, steelDark); }
  for (const x of [-40, L + 40]) { const g = new THREE.BoxGeometry(80, W + 220, 110); g.translate(x, W / 2, H + 55); mesh(g, steelDark); }
  // open doors at x = L, swung outwards
  const doorW = W / 2;
  for (const side of [0, 1]) {
    const dg = corrugated(doorW, H * 0.97, 22, 180);
    const pivot = new THREE.Group();
    // panel built along u from the hinge
    const m = new THREE.Mesh(dg, steel);
    m.castShadow = true;
    m.rotation.z = Math.PI / 2; // u -> y
    if (side === 1) { m.scale.x = -1; }
    pivot.add(m);
    pivot.position.set(L + 60, side ? W + 55 : -55, 10);
    pivot.rotation.z = side ? Math.PI * 0.92 : -Math.PI * 0.92;
    // locking bars
    for (const f of [0.25, 0.75]) {
      const bar = new THREE.Mesh(new THREE.CylinderGeometry(14, 14, H * 0.95, 10), steelDark);
      bar.rotation.x = Math.PI / 2;
      bar.position.set(-20, (side ? -1 : 1) * doorW * f, H * 0.49);
      pivot.add(bar);
    }
    grp.add(pivot);
  }
  grp.traverse((o) => { if (o.isMesh) o.userData.decor = true; });
  return grp;
}

// ---------------------------------------------------------------------------------------------
// Open (ghosted) case with flaps, own coordinates
// ---------------------------------------------------------------------------------------------

export function openCase(lvl, color) {
  const d = lvl.dims;
  const L = d.length, W = d.width, H = d.height;
  const grp = new THREE.Group();
  const white = lvl.level === 'inner';
  const wallMat = new THREE.MeshStandardMaterial({
    roughness: 0.85, transparent: true, opacity: 0.22,
    depthWrite: false, side: THREE.DoubleSide,
  });
  const flapMat = new THREE.MeshStandardMaterial({ roughness: 0.85, side: THREE.DoubleSide });
  for (const m of [wallMat, flapMat]) m.map = white ? innerTex(color, m) : kraftSideTex();
  const plane = (w, h) => new THREE.PlaneGeometry(w, h);
  const add = (g, m, f) => { const x = new THREE.Mesh(g, m); f(x); x.userData.noAO = m.transparent; grp.add(x); return x; };
  add(plane(L, W), flapMat, (m) => { m.position.z = -H / 2 + 0.5; m.receiveShadow = true; });
  add(plane(L, H), wallMat, (m) => { m.rotation.x = Math.PI / 2; m.position.y = -W / 2; });
  add(plane(L, H), wallMat, (m) => { m.rotation.x = Math.PI / 2; m.position.y = W / 2; });
  add(plane(W, H), wallMat, (m) => { m.rotation.set(Math.PI / 2, Math.PI / 2, 0); m.position.x = -L / 2; });
  add(plane(W, H), wallMat, (m) => { m.rotation.set(Math.PI / 2, Math.PI / 2, 0); m.position.x = L / 2; });
  // flaps (RSC: all flaps W/2 deep), hinged on the top edges
  const flaps = [];
  const mkFlap = (len, depth, pos, axis, sign, angle) => {
    const pivot = new THREE.Group();
    pivot.position.copy(pos);
    const g = plane(axis === 'x' ? len : depth, axis === 'x' ? depth : len);
    // closed: pointing inwards from the hinge
    if (axis === 'x') g.translate(0, -sign * depth / 2, 0);
    else g.translate(-sign * depth / 2, 0, 0);
    const m = new THREE.Mesh(g, flapMat);
    m.castShadow = true;
    pivot.add(m);
    grp.add(pivot);
    flaps.push({ pivot, axis, sign, angle });
  };
  const fd = W / 2 - 1;
  mkFlap(L, fd, new THREE.Vector3(0, W / 2, H / 2), 'x', 1, 2.15);
  mkFlap(L, fd, new THREE.Vector3(0, -W / 2, H / 2), 'x', -1, 2.15);
  mkFlap(W, fd, new THREE.Vector3(L / 2, 0, H / 2), 'y', 1, 1.85);
  mkFlap(W, fd, new THREE.Vector3(-L / 2, 0, H / 2), 'y', -1, 1.85);
  const edges = new THREE.LineSegments(new THREE.EdgesGeometry(new THREE.BoxGeometry(L, W, H)), new THREE.LineBasicMaterial({ color: white ? 0x5b6170 : 0x3b2611, transparent: true, opacity: 0.85 }));
  grp.add(edges);
  /** k = 0 closed .. 1 open */
  grp.userData.setOpen = (k) => {
    for (const f of flaps) {
      const a = f.angle * k;
      if (f.axis === 'x') f.pivot.rotation.set(-f.sign * a, 0, 0);
      else f.pivot.rotation.set(0, f.sign * a, 0);
    }
  };
  grp.userData.setOpen(0);
  return grp;
}

// ---------------------------------------------------------------------------------------------
// Ground: shadow catcher + fading grid
// ---------------------------------------------------------------------------------------------

export function ground() {
  const grp = new THREE.Group();
  const shadow = new THREE.Mesh(new THREE.PlaneGeometry(400, 400), new THREE.ShadowMaterial({ opacity: 0.42, color: 0x000000 }));
  shadow.rotation.x = -Math.PI / 2;
  shadow.receiveShadow = true;
  shadow.userData.ground = true;
  grp.add(shadow);
  const gridMat = new THREE.ShaderMaterial({
    transparent: true, depthWrite: false,
    uniforms: {
      uCenter: { value: new THREE.Vector2() }, uRadius: { value: 4 }, uMinor: { value: 0.1 }, uMajor: { value: 1 },
      uColor: { value: new THREE.Color(0x8ea2d6) }, uGlow: { value: new THREE.Color(0xff6a5a) },
    },
    vertexShader: `varying vec3 vW; void main(){ vec4 w = modelMatrix * vec4(position,1.); vW = w.xyz; gl_Position = projectionMatrix * viewMatrix * w; }`,
    fragmentShader: `
      uniform vec2 uCenter; uniform float uRadius, uMinor, uMajor; uniform vec3 uColor, uGlow; varying vec3 vW;
      float grid(float s){ vec2 c = vW.xz / s; vec2 g = abs(fract(c - .5) - .5) / fwidth(c); return 1. - min(min(g.x, g.y), 1.); }
      void main(){
        float d = length(vW.xz - uCenter) / uRadius;
        float fade = 1. - smoothstep(.15, 1., d);
        float a = grid(uMinor) * .10 + grid(uMajor) * .22;
        float glow = (1. - smoothstep(0., .9, d)) * .07;
        gl_FragColor = vec4(mix(uColor, uGlow, .15) * (a + glow) , (a + glow) * fade);
      }`,
  });
  const grid = new THREE.Mesh(new THREE.PlaneGeometry(400, 400), gridMat);
  grid.rotation.x = -Math.PI / 2;
  grid.position.y = 0.0004;
  grid.userData.noAO = true;
  grid.renderOrder = -1;
  grp.add(grid);
  grp.userData.grid = gridMat;
  return grp;
}

export function disposeTree(obj) {
  obj.traverse((o) => {
    if (o.geometry) o.geometry.dispose();
    const mats = o.material ? (Array.isArray(o.material) ? o.material : [o.material]) : [];
    for (const m of mats) if (!m.userData?.shared) m.dispose();
    if (o.userData?.origMaterial) {
      const om = Array.isArray(o.userData.origMaterial) ? o.userData.origMaterial : [o.userData.origMaterial];
      om.forEach((m) => m.dispose());
    }
    if (o.isInstancedMesh) o.dispose();
  });
}
