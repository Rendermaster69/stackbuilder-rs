// Drill-down: Container > Pallet > Omdoos > Inner > Blister > Product.
//
// Each level is a "stage". Only the active stage is drawn in full detail; its parent is drawn as a
// faint ghost with the unit we entered hidden (the active stage draws that unit opened up instead);
// stages higher up are hidden. Stages are built lazily, only for the unit being looked at, so a
// container with 25 pallets x 58 cases x 24 blisters never needs to exist all at once.

import * as THREE from 'three';
import { InstanceSet } from './explode.js';
import {
  MODEL_TO_WORLD, orientMatrix, unitParts, palletGeometry, woodMaterial, containerShell, openCase,
  blisterLayout, disposeTree, ghostMaterial,
} from './builders.js';
import { layerRects, placed } from './layout.js';
import { easeInOutCubic } from './util.js';

const FLOOR_H = 160; // container floor height above the ground (mm)
const ROT90 = new THREE.Matrix4().makeRotationZ(Math.PI / 2);
const ID = new THREE.Matrix4();
const T = (x, y, z) => new THREE.Matrix4().makeTranslation(x, y, z);

/** Ordered list of levels present in a response. */
export function levelsFor(res) {
  const L = [];
  if (res.container?.viaPallets?.count > 0) L.push({ kind: 'container', level: 'container' });
  if (res.pallets?.length) L.push({ kind: 'pallet', level: 'pallet' });
  for (let k = (res.chain?.length || 0) - 1; k >= 0; k--) L.push({ kind: 'unit', level: res.chain[k].level, k });
  return L;
}

/** World AABB of an own-coords box (dims, centred) transformed by m. */
function boxOf(m, d, out = new THREE.Box3()) {
  out.makeEmpty();
  const v = new THREE.Vector3();
  for (const sx of [-0.5, 0.5]) for (const sy of [-0.5, 0.5]) for (const sz of [-0.5, 0.5]) {
    out.expandByPoint(v.set(sx * d.length, sy * d.width, sz * d.height).applyMatrix4(m));
  }
  return out;
}

class Stage {
  constructor(kind, level, opts = {}) {
    this.kind = kind;
    this.level = level;
    this.group = new THREE.Group();
    this.decor = new THREE.Group();
    this.group.add(this.decor);
    this.sets = [];
    this.set = null; // drillable set
    this.fromIndex = opts.fromIndex ?? -1;
    this.k = opts.k;
    this.box = new THREE.Box3();
    this.edgeU = { value: 1 };
    this.mode = 'active';
    this.openK = 1;
  }
  addSet(s, drill = false) {
    this.sets.push(s);
    this.group.add(s.group);
    if (drill) this.set = s;
    return s;
  }
  setMode(mode, hiddenIndex = -1) {
    this.mode = mode;
    this.group.visible = mode !== 'hidden';
    const ghost = mode === 'parent';
    for (const s of this.sets) {
      // faint: many instanced faces overlap, so the effective opacity adds up quickly
      s.setGhost(ghost, this.kind === 'container' ? 0.03 : 0.045);
      s.update({
        hidden: s === this.set && ghost ? hiddenIndex : -1,
        hiddenLayer: s !== this.set && ghost && this.kind === 'container' ? hiddenIndex : -1,
        ...(ghost ? { explode: 0, build: Infinity } : {}),
      });
    }
    if (!this.ghostDecor) this.ghostDecor = ghostMaterial();
    this.ghostDecor.opacity = this.kind === 'container' ? 0.025 : 0.04;
    this.decor.traverse((o) => {
      if (o.isLineSegments) { o.visible = !ghost; return; }
      if (!o.isMesh) return;
      if (ghost) {
        if (!o.userData.orig) o.userData.orig = { m: o.material, c: o.castShadow };
        o.material = this.ghostDecor;
        o.castShadow = false;
        o.userData.noAOGhost = true;
      } else if (o.userData.orig) {
        o.material = o.userData.orig.m;
        o.castShadow = o.userData.orig.c;
        o.userData.noAOGhost = false;
      }
    });
    this.edgeU.value = ghost ? 0 : 1;
  }
  dispose() {
    for (const s of this.sets) s.dispose();
    this.decor.traverse((o) => { if (o.userData.orig) { o.material = o.userData.orig.m; } });
    disposeTree(this.decor);
    this.ghostDecor?.dispose();
    this.group.removeFromParent();
  }
}

export class Drill {
  constructor(viewer) {
    this.v = viewer;
    this.stages = [];
    this.levels = [];
    this.res = null;
    this.opt = null;
    this.look = {};
    this.explode = 0;
    this.build = Infinity;
    this.sig = '';
  }

  get depth() { return this.stages.length - 1; }
  get active() { return this.stages[this.stages.length - 1] || null; }
  get parent() { return this.stages[this.stages.length - 2] || null; }

  /** Show a response. Keeps the current drill depth and indices when the structure allows. */
  setResult(res, optIndex, look) {
    const keepDepth = this.stages.length ? this.depth : null;
    const keepIdx = this.stages.map((s) => s.fromIndex);
    const oldLevels = this.levels.map((l) => l.level).join('>');
    this.clear();
    this.res = res;
    this.look = look || {};
    this.opt = res?.pallets?.[optIndex] || res?.pallets?.[0] || null;
    this.levels = res ? levelsFor(res) : [];
    if (!this.opt || !this.levels.length) { this.v.onLevel?.(); return { changed: true }; }
    const same = oldLevels === this.levels.map((l) => l.level).join('>');
    // default start: pallet level (container is one click up)
    const startDepth = this.levels[0].kind === 'container' ? 1 : 0;
    const want = keepDepth == null ? startDepth : same ? keepDepth : Math.min(keepDepth, this.levels.length - 1);
    const st0 = this.buildStage(0, -1);
    this.v.root.add(st0.group);
    this.stages.push(st0);
    for (let d = 1; d <= want; d++) {
      const set = this.active.set;
      if (!set || !set.items.length) break;
      let idx = same && keepIdx[d] != null && keepIdx[d] >= 0 ? Math.min(keepIdx[d], set.items.length - 1) : this.representative(set);
      this.pushStage(idx, false);
    }
    this.applyModes();
    this.v.onLevel?.();
    return { changed: !same || keepDepth == null };
  }

  clear() {
    // a running build animation belongs to the old scene: it must not hide layers of the new one
    this.buildTween?.stop?.();
    this.buildTween = null;
    for (const s of this.stages) s.dispose();
    this.stages = [];
    this.explode = 0;
    this.build = Infinity;
  }

  applyModes() {
    const n = this.stages.length;
    this.stages.forEach((s, i) => {
      if (i === n - 1) s.setMode('active');
      else if (i === n - 2) s.setMode('parent', this.stages[n - 1].fromIndex);
      else s.setMode('hidden');
    });
    this.v.invalidate();
  }

  /** A nice unit to open when navigating by breadcrumb: top layer, front-right. */
  representative(set) {
    let best = 0, bs = -Infinity;
    const p = new THREE.Vector3();
    set.items.forEach((it, i) => {
      p.setFromMatrixPosition(it.m);
      const s = it.layer * 1e7 + p.x - p.y * 1.01 + p.z * 0.001;
      if (s > bs) { bs = s; best = i; }
    });
    return best;
  }

  // ---------------------------------------------------------------------------------------------
  // building

  palletModelFrames() {
    const p = this.opt.pallet;
    const L = p.length, W = p.width, H = p.height || 0;
    const res = this.res;
    if (this.levels[0].kind !== 'container') return { frames: [T(-L / 2, -W / 2, H)], items: null };
    const c = res.container.container, vp = res.container.viaPallets;
    const Fc = T(-c.length / 2, -c.width / 2, FLOOR_H);
    const items = [];
    const floor = vp.floor;
    const tiers = Math.max(1, vp.tiers || 1);
    const order = floor.places.map((pl, i) => ({ pl, i })).sort((a, b) => a.pl.x - b.pl.x || a.pl.y - b.pl.y);
    let n = 0;
    for (let tier = 0; tier < tiers; tier++) {
      for (const { pl } of order) {
        if (n >= vp.count) break;
        const fw = pl.rot ? floor.b : floor.a, fd = pl.rot ? floor.a : floor.b;
        const m = T(pl.x + fw / 2, pl.y + fd / 2, tier * this.opt.totalHeight + H / 2).multiply(pl.rot ? ROT90 : ID);
        items.push({ m, layer: n, center: new THREE.Vector2(pl.x + fw / 2, pl.y + fd / 2), tier });
        n++;
      }
    }
    const frames = items.map((it) => Fc.clone().multiply(it.m).multiply(T(-L / 2, -W / 2, H / 2)));
    return { frames, items, Fc, c };
  }

  /** Items (shipping units) on one pallet, relative to the pallet frame (deck lower-left = origin). */
  palletUnitItems() {
    const opt = this.opt;
    const unit = this.res.chain[this.res.chain.length - 1];
    const L = opt.pallet.length, W = opt.pallet.width;
    const items = [];
    opt.stack.forEach((layer, li) => {
      const pat = opt.patterns[layer.pattern];
      const om = orientMatrix(pat.orient);
      const pl = placed(unit.dims, pat.orient);
      layerRects(pat, layer).forEach((r, j) => {
        const cx = r.x + r.w / 2, cy = r.y + r.d / 2, cz = layer.z + pl.height / 2;
        const m = T(cx, cy, cz).multiply(r.rot ? ROT90 : ID).multiply(om);
        items.push({
          m, layer: li, drop: Math.max(400, pat.height * 3),
          // lift by the layer's own height in the stack (layer.z), not li x its pattern height: with
          // taller layers below shorter ones the offsets must still grow upwards, or layers overlap
          ex: new THREE.Vector3((cx - L / 2) * 0.55, (cy - W / 2) * 0.55, layer.z * 0.7 + pat.height * 0.2),
          info: { level: unit.level, layer: li, n: j },
        });
      });
    });
    return items;
  }

  buildStage(depth, fromIndex) {
    const lv = this.levels[depth];
    if (lv.kind === 'container') return this.buildContainer();
    if (lv.kind === 'pallet') return this.buildPallet(fromIndex);
    return this.buildUnit(depth, lv.k, fromIndex);
  }

  buildContainer() {
    const st = new Stage('container', 'container');
    const { items, Fc, c } = this.palletModelFrames();
    const frame = new THREE.Matrix4().multiplyMatrices(MODEL_TO_WORLD, Fc);
    // shell
    const shell = containerShell(c);
    shell.matrixAutoUpdate = false;
    shell.matrix.copy(frame);
    st.decor.add(shell);
    // pallets (wood), instanced
    const p = this.opt.pallet;
    const cc = new THREE.Vector2(c.length / 2, c.width / 2);
    const pItems = items.map((it, i) => ({
      m: it.m, layer: it.layer, drop: 2600,
      ex: new THREE.Vector3((it.center.x - cc.x) * 0.35, (it.center.y - cc.y) * 1.1, it.tier * 400),
      info: { level: 'pallet', n: i },
    }));
    const loadH = this.opt.totalHeight - (p.height || 0);
    const palletSet = new InstanceSet({
      parts: [{ geometry: palletGeometry(p), material: woodMaterial(), cast: true }],
      frame, items: pItems, dims: { length: p.length, width: p.width, height: p.height || 144 }, buildDir: new THREE.Vector3(1, 0, 0), level: 'pallet',
    });
    // pick proxy should cover pallet + load: swap the proxy geometry
    palletSet.proxy.geometry.dispose();
    palletSet.proxy.geometry = new THREE.BoxGeometry(Math.max(p.length, this.opt.loadDims.length), Math.max(p.width, this.opt.loadDims.width), (p.height || 0) + loadH).translate(0, 0, loadH / 2);
    palletSet.update();
    st.addSet(palletSet, true);
    // loads: all units of all pallets as simple boxes (LOD)
    const unit = this.res.chain[this.res.chain.length - 1];
    const perPallet = this.palletUnitItems();
    const total = perPallet.length * pItems.length;
    if (total <= 160000) {
      const toOwn = T(-p.length / 2, -p.width / 2, (p.height || 0) / 2);
      const loadItems = [];
      pItems.forEach((pi) => {
        const base = pi.m.clone().multiply(toOwn);
        for (const u of perPallet) loadItems.push({ m: base.clone().multiply(u.m), layer: pi.layer, drop: pi.drop, ex: pi.ex, info: null });
      });
      const loadSet = new InstanceSet({
        parts: unitParts(unit, this.res.chain, { ...this.look, lod: 'simple', edgeU: st.edgeU }),
        frame, items: loadItems, dims: unit.dims, buildDir: new THREE.Vector3(1, 0, 0), level: unit.level, simple: true,
      });
      loadSet.proxy.raycast = () => {}; // pallets are picked, not single units
      st.addSet(loadSet);
    }
    st.box = boxOf(new THREE.Matrix4().multiplyMatrices(frame, T(c.length / 2, c.width / 2, c.height / 2)), { length: c.length, width: c.width, height: c.height });
    st.focusDims = { length: c.length, width: c.width, height: c.height };
    return st;
  }

  buildPallet(fromIndex) {
    const st = new Stage('pallet', 'pallet', { fromIndex });
    const p = this.opt.pallet;
    const L = p.length, W = p.width, H = p.height || 0;
    const { frames } = this.palletModelFrames();
    const F = frames[Math.max(0, fromIndex)] || frames[0];
    const frame = new THREE.Matrix4().multiplyMatrices(MODEL_TO_WORLD, F);
    // pallet wood
    if (H > 0) {
      const mesh = new THREE.Mesh(palletGeometry(p), woodMaterial());
      mesh.matrixAutoUpdate = false;
      mesh.matrix.multiplyMatrices(frame, T(L / 2, W / 2, -H / 2));
      mesh.castShadow = mesh.receiveShadow = true;
      st.decor.add(mesh);
    }
    const unit = this.res.chain[this.res.chain.length - 1];
    const items = this.palletUnitItems();
    const heavy = items.length > 9000;
    const set = new InstanceSet({
      parts: unitParts(unit, this.res.chain, { ...this.look, lod: heavy ? 'simple' : 'full', edgeU: st.edgeU, rich: false }),
      frame, items, dims: unit.dims, level: unit.level, chainIndex: this.res.chain.length - 1,
    });
    st.addSet(set, true);
    const ld = this.opt.loadDims;
    const minX = Math.min(0, (L - ld.length) / 2), minY = Math.min(0, (W - ld.width) / 2);
    const maxX = Math.max(L, (L + ld.length) / 2), maxY = Math.max(W, (W + ld.width) / 2);
    const d = { length: maxX - minX, width: maxY - minY, height: H + ld.height };
    st.box = boxOf(new THREE.Matrix4().multiplyMatrices(frame, T((minX + maxX) / 2, (minY + maxY) / 2, (ld.height - H) / 2)), d);
    st.focusDims = d;
    return st;
  }

  buildUnit(depth, k, fromIndex) {
    const chain = this.res.chain;
    const lvl = chain[k];
    const st = new Stage('unit', lvl.level, { fromIndex, k });
    const parentSet = this.active?.set;
    const M = parentSet ? parentSet.itemMatrix(fromIndex) : MODEL_TO_WORLD.clone();
    st.M = M;
    // decor: the unit itself, opened up
    if (lvl.level === 'outer' || lvl.level === 'inner') {
      const oc = openCase(lvl, this.look.color || '#ff4d6d');
      oc.matrixAutoUpdate = false;
      oc.matrix.copy(M);
      st.decor.add(oc);
      st.openCase = oc;
      st.openK = 0;
    } else {
      const parts = unitParts(lvl, chain, { ...this.look, lod: 'full', rich: true, withContents: false, edgeU: st.edgeU });
      for (const p of parts) {
        const mesh = new THREE.Mesh(p.geometry, p.material);
        mesh.matrixAutoUpdate = false;
        mesh.matrix.copy(M);
        mesh.castShadow = !!p.cast;
        mesh.receiveShadow = true;
        mesh.userData.noAO = !!p.noAO;
        if (p.order) mesh.renderOrder = p.order;
        st.decor.add(mesh);
      }
    }
    // children
    if (k > 0 && lvl.grid) {
      const child = chain[k - 1];
      const g = lvl.grid;
      const om = orientMatrix(g.orient);
      const cp = g.childPlaced;
      const items = [];
      if (lvl.level === 'blister') {
        // flat blister: the products lift up out of the bubble, spread along the width
        const bl = blisterLayout(lvl, chain, !!this.look.hangTab);
        bl.slots.forEach((s, n) => items.push({
          m: T(s.x, s.y, s.z).multiply(om), layer: s.k, drop: lvl.dims.height,
          ex: new THREE.Vector3((s.i - (g.nx - 1) / 2) * cp.length * 0.4, (s.j - (g.ny - 1) / 2) * cp.width * 0.4, lvl.dims.height * 1.6),
          info: { level: child.level, n },
        }));
      } else {
        const I = lvl.innerDims || lvl.dims;
        const z0 = -I.height / 2;
        let n = 0;
        for (let kz = 0; kz < g.nz; kz++) for (let j = 0; j < g.ny; j++) for (let i = 0; i < g.nx; i++) {
          const x = -(g.nx * cp.length) / 2 + cp.length * (i + 0.5);
          const y = -(g.ny * cp.width) / 2 + cp.width * (j + 0.5);
          const z = z0 + cp.height * (kz + 0.5);
          items.push({
            m: T(x, y, z).multiply(om), layer: kz, drop: lvl.dims.height * 0.9,
            ex: new THREE.Vector3((i - (g.nx - 1) / 2) * cp.length * 0.55, (j - (g.ny - 1) / 2) * cp.width * 0.55, kz * cp.height * 0.55 + lvl.dims.height * 0.45),
            info: { level: child.level, layer: kz, n: n++ },
          });
        }
      }
      const many = items.length > 400;
      const set = new InstanceSet({
        parts: unitParts(child, chain, { ...this.look, lod: 'full', rich: !many && items.length <= 64, edgeU: st.edgeU }),
        frame: M, items, dims: child.dims, level: child.level, chainIndex: k - 1,
      });
      st.addSet(set, true);
    }
    st.box = boxOf(M, lvl.dims);
    st.focusDims = { ...lvl.dims };
    return st;
  }

  pushStage(index, animate = true) {
    const depth = this.stages.length;
    if (depth >= this.levels.length) return null;
    const st = this.buildStage(depth, index);
    this.v.root.add(st.group);
    this.stages.push(st);
    if (st.openCase) {
      if (animate) {
        this.v.tween(750, (k) => { st.openK = easeInOutCubic(k); st.openCase.userData.setOpen(st.openK); });
      } else { st.openK = 1; st.openCase.userData.setOpen(1); }
    }
    return st;
  }

  // ---------------------------------------------------------------------------------------------
  // navigation

  /** Open item `index` of the active stage's drillable set. */
  drillInto(index) {
    const a = this.active;
    if (!a?.set || index < 0 || index >= a.set.items.length) return false;
    if (this.stages.length >= this.levels.length) return false;
    this.resetAnim();
    this.pushStage(index, true);
    this.applyModes();
    this.v.onLevel?.({ fly: true });
    return true;
  }

  /** Jump to a sibling: re-open another unit of the parent stage. */
  switchTo(index) {
    const p = this.parent;
    if (!p?.set) return false;
    this.stages.pop().dispose();
    return this.drillInto(index);
  }

  up() {
    if (this.stages.length <= 1) return false;
    this.resetAnim();
    this.stages.pop().dispose();
    this.applyModes();
    this.v.onLevel?.({ fly: true });
    return true;
  }

  goDepth(d) {
    d = Math.max(0, Math.min(d, this.levels.length - 1));
    if (d === this.depth) { this.v.onLevel?.({ fly: true }); return; }
    this.resetAnim();
    while (this.depth > d) this.stages.pop().dispose();
    while (this.depth < d) {
      const set = this.active.set;
      if (!set || !set.items.length) break;
      this.pushStage(this.representative(set), this.depth + 1 === d);
    }
    this.applyModes();
    this.v.onLevel?.({ fly: true });
  }

  resetAnim() {
    this.explode = 0;
    this.build = Infinity;
    this.buildTween?.stop?.();
    const a = this.active;
    if (a) for (const s of a.sets) s.update({ explode: 0, build: Infinity });
  }

  setExplode(t) {
    this.explode = t;
    const a = this.active;
    if (!a) return;
    for (const s of a.sets) s.update({ explode: t });
    this.v.invalidate();
  }

  layerCount() { return this.active?.set?.layers || 0; }

  setBuild(p) {
    this.build = p;
    const a = this.active;
    if (!a) return;
    for (const s of a.sets) s.update({ build: p });
    this.v.invalidate();
  }

  playBuild(onTick) {
    const n = this.layerCount();
    if (!n) return;
    const perLayer = this.active.kind === 'container' ? 260 : 380;
    this.buildTween?.stop?.();
    this.buildTween = this.v.tween(n * perLayer + 200, (k) => {
      const p = Math.min(n, k * (n + 0.5));
      this.setBuild(p >= n ? Infinity : p);
      onTick?.(p >= n ? n : p);
    });
  }

  crumbs() {
    return this.levels.map((l, i) => ({ level: l.level, depth: i, active: i === this.depth, visited: i <= this.depth }));
  }

  /** Pickable sets: [active drillable, parent drillable (siblings)]. */
  pickSets() {
    const out = [];
    if (this.active?.set && this.stages.length < this.levels.length) out.push({ set: this.active.set, role: 'child' });
    else if (this.active?.set) out.push({ set: this.active.set, role: 'leaf' });
    if (this.parent?.set) out.push({ set: this.parent.set, role: 'sibling' });
    return out;
  }
}
