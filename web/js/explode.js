// InstanceSet: many identical units drawn with InstancedMesh (one per visual part), plus an
// invisible proxy for picking. Handles exploded view, the layer-by-layer build animation,
// hiding the unit we drilled into, hover tint and ghosting.
//
// Item matrix (own coords mm -> world) = frame * T(ex * explode + buildOffset) * item.m
// where item.m maps own coords into the content frame (mm, model axes).

import * as THREE from 'three';
import { easeOutCubic } from './util.js';
import { ghostMaterial } from './builders.js';

const _a = new THREE.Matrix4();
const _b = new THREE.Matrix4();
const _v = new THREE.Vector3();
const ZERO = new THREE.Matrix4().makeScale(0, 0, 0);
const WHITE = new THREE.Color(1, 1, 1);

export class InstanceSet {
  /**
   * @param {object} o
   * @param {Array}  o.parts  [{ geometry, material, cast, noAO, order }]
   * @param {THREE.Matrix4} o.frame content frame -> world
   * @param {Array}  o.items  [{ m: Matrix4, ex: Vector3 (mm at explode = 1), layer: int, info: any }]
   * @param {object} o.dims   own dims of one unit (for the pick proxy)
   * @param {THREE.Vector3} [o.buildDir] direction (content frame, mm) units come from when built
   */
  constructor({ parts, frame, items, dims, buildDir, level, chainIndex, simple }) {
    this.frame = frame.clone();
    this.items = items;
    this.level = level;
    this.chainIndex = chainIndex;
    this.simple = !!simple;
    this.buildDir = buildDir || new THREE.Vector3(0, 0, 1);
    this.layers = items.reduce((m, it) => Math.max(m, it.layer + 1), 0);
    this.group = new THREE.Group();
    this.group.matrixAutoUpdate = false;
    const n = items.length;
    this.meshes = parts.map((p) => {
      const mesh = new THREE.InstancedMesh(p.geometry, p.material, n);
      mesh.castShadow = !!p.cast;
      mesh.receiveShadow = true;
      mesh.frustumCulled = false;
      mesh.userData.noAO = !!p.noAO;
      mesh.userData.origMaterial = p.material;
      mesh.userData.origCast = !!p.cast;
      if (p.order) mesh.renderOrder = p.order;
      for (let i = 0; i < n; i++) mesh.setColorAt(i, WHITE);
      this.group.add(mesh);
      return mesh;
    });
    this.proxy = new THREE.InstancedMesh(new THREE.BoxGeometry(dims.length, dims.width, dims.height), new THREE.MeshBasicMaterial(), n);
    this.proxy.visible = false;
    this.proxy.userData.set = this;
    this.group.add(this.proxy);
    this.state = { explode: 0, build: Infinity, hidden: -1, hiddenLayer: -1 };
    this.hover = -1;
    this.ghosted = false;
    this.ghostMat = null;
    this.update();
  }

  /** World matrix of item i (without explode), own coords -> world. */
  itemMatrix(i, out = new THREE.Matrix4()) {
    return out.multiplyMatrices(this.frame, this.items[i].m);
  }

  /** Current (exploded/built) world matrix of item i. */
  currentMatrix(i, out = new THREE.Matrix4()) {
    this.proxy.getMatrixAt(i, out);
    return out;
  }

  update(patch) {
    if (patch) Object.assign(this.state, patch);
    const { explode, build, hidden, hiddenLayer } = this.state;
    const n = this.items.length;
    const arr = this.meshes.length ? this.meshes[0].instanceMatrix.array : null;
    const full = Math.floor(build);
    const frac = build - full;
    const dropK = 1 - easeOutCubic(frac);
    for (let i = 0; i < n; i++) {
      const it = this.items[i];
      let m;
      if (i === hidden || it.layer === hiddenLayer || it.layer > full || (it.layer === full && frac <= 0)) {
        m = ZERO;
      } else {
        _v.copy(it.ex).multiplyScalar(explode);
        if (it.layer === full) _v.addScaledVector(this.buildDir, dropK * (it.drop || 600));
        _a.makeTranslation(_v.x, _v.y, _v.z);
        _b.multiplyMatrices(this.frame, _a).multiply(it.m);
        m = _b;
      }
      this.proxy.setMatrixAt(i, m);
      if (arr) m.toArray(arr, i * 16);
    }
    for (let k = 0; k < this.meshes.length; k++) {
      const mesh = this.meshes[k];
      if (k > 0) mesh.instanceMatrix.array.set(arr);
      mesh.instanceMatrix.needsUpdate = true;
    }
    this.proxy.instanceMatrix.needsUpdate = true;
    this.proxy.computeBoundingSphere();
    this.proxy.computeBoundingBox?.();
  }

  setTint(i, color) {
    if (i < 0 || i >= this.items.length) return;
    for (const m of this.meshes) {
      m.setColorAt(i, color || WHITE);
      m.instanceColor.needsUpdate = true;
    }
  }

  setHover(i, color) {
    if (this.hover === i) return;
    if (this.hover >= 0) this.setTint(this.hover, null);
    this.hover = i;
    if (i >= 0) this.setTint(i, color);
  }

  /** Swap to a faint ghost material (siblings when we drilled deeper) or back. */
  setGhost(on, opacity = 0.07) {
    if (on === this.ghosted) return;
    this.ghosted = on;
    if (on) {
      if (!this.ghostMat) this.ghostMat = ghostMaterial();
      this.ghostMat.opacity = opacity;
      for (const m of this.meshes) { m.material = this.ghostMat; m.castShadow = false; m.userData.noAOWas = m.userData.noAO; m.userData.noAO = true; }
    } else {
      for (const m of this.meshes) { m.material = m.userData.origMaterial; m.castShadow = m.userData.origCast; m.userData.noAO = m.userData.noAOWas ?? m.userData.noAO; }
    }
  }

  /** World-space bounding box of the (current) instances. */
  bounds(out = new THREE.Box3()) {
    this.proxy.computeBoundingBox();
    return out.copy(this.proxy.boundingBox);
  }

  dispose() {
    for (const m of this.meshes) {
      m.geometry.dispose();
      const mats = Array.isArray(m.userData.origMaterial) ? m.userData.origMaterial : [m.userData.origMaterial];
      mats.forEach((x) => !x.userData?.shared && x.dispose());
      m.dispose();
    }
    this.ghostMat?.dispose();
    this.proxy.geometry.dispose();
    this.proxy.material.dispose();
    this.proxy.dispose();
  }
}
