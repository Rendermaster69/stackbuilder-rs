// The 3D viewer: renderer, cameras (perspective + orthographic), smooth camera-controls, PBR
// lighting (RoomEnvironment PMREM), soft shadows, GTAO ambient occlusion, picking, hover,
// dimension lines and snapshots. Renders on demand only (idle = no GPU work).

import * as THREE from 'three';
import CameraControls from 'camera-controls';
import { EffectComposer, RenderPass, GTAOPass, OutputPass, RoomEnvironment, CSS2DRenderer, CSS2DObject } from 'three-addons';
import { Drill } from './drill.js';
import { ground, setMaxAnisotropy, S } from './builders.js';

CameraControls.install({
  THREE: {
    Vector2: THREE.Vector2, Vector3: THREE.Vector3, Vector4: THREE.Vector4, Quaternion: THREE.Quaternion,
    Matrix4: THREE.Matrix4, Spherical: THREE.Spherical, Box3: THREE.Box3, Sphere: THREE.Sphere, Raycaster: THREE.Raycaster,
  },
});

const ORTHO_U = 0.004; // metres per pixel at ortho zoom 1
const VIEWS = {
  iso: { theta: 0.6, phi: 1.0 },
  front: { theta: 0, phi: Math.PI / 2 - 0.001 },
  side: { theta: Math.PI / 2, phi: Math.PI / 2 - 0.001 },
  top: { theta: 0, phi: 0.0001 },
};
const dirFrom = (theta, phi) => new THREE.Vector3(Math.sin(phi) * Math.sin(theta), Math.cos(phi), Math.sin(phi) * Math.cos(theta));

export function createViewer(host, hooks = {}) {
  // ---- renderer ------------------------------------------------------------------------------
  const renderer = new THREE.WebGLRenderer({ antialias: false, powerPreference: 'high-performance', stencil: false });
  renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
  renderer.outputColorSpace = THREE.SRGBColorSpace;
  renderer.toneMapping = THREE.NeutralToneMapping;
  renderer.toneMappingExposure = 1.0;
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = THREE.PCFShadowMap;
  renderer.domElement.className = 'gl';
  host.append(renderer.domElement);
  setMaxAnisotropy(renderer.capabilities.getMaxAnisotropy());

  const labels = new CSS2DRenderer();
  labels.domElement.className = 'labels';
  host.append(labels.domElement);

  // ---- scene ---------------------------------------------------------------------------------
  const scene = new THREE.Scene();
  scene.background = new THREE.Color(0x0a0c12);
  const pmrem = new THREE.PMREMGenerator(renderer);
  scene.environment = pmrem.fromScene(new RoomEnvironment(), 0.04).texture;
  scene.environmentIntensity = 0.75;
  pmrem.dispose();

  const key = new THREE.DirectionalLight(0xfff0dc, 2.3);
  key.castShadow = true;
  key.shadow.mapSize.set(2048, 2048);
  key.shadow.radius = 4;
  key.shadow.blurSamples = 12;
  key.shadow.bias = -0.0003;
  scene.add(key, key.target);
  const rim = new THREE.DirectionalLight(0xa9bcff, 0.55);
  scene.add(rim, rim.target);
  const KEY_DIR = new THREE.Vector3(0.55, 1.0, 0.75).normalize();
  const RIM_DIR = new THREE.Vector3(-0.8, 0.6, -0.9).normalize();

  const floor = ground();
  scene.add(floor);
  const root = new THREE.Group();
  scene.add(root);

  // ---- cameras & controls --------------------------------------------------------------------
  const persp = new THREE.PerspectiveCamera(30, 1, 0.01, 500);
  const ortho = new THREE.OrthographicCamera(-1, 1, 1, -1, 0.01, 2000);
  let camera = persp;
  persp.position.set(3, 2.5, 4);
  const controls = new CameraControls(persp, renderer.domElement);
  controls.smoothTime = 0.32;
  controls.draggingSmoothTime = 0.07;
  controls.dollyToCursor = true;
  controls.maxPolarAngle = Math.PI / 2;
  controls.minDistance = 0.02;
  controls.maxDistance = 150;
  controls.restThreshold = 0.002;

  // ---- post processing -----------------------------------------------------------------------
  const rt = new THREE.WebGLRenderTarget(1, 1, { type: THREE.HalfFloatType, samples: 4 });
  const composer = new EffectComposer(renderer, rt);
  const renderPass = new RenderPass(scene, camera);
  composer.addPass(renderPass);
  const gtao = new GTAOPass(scene, persp, 1, 1);
  gtao.blendIntensity = 0.9;
  gtao.updatePdMaterial({ lumaPhi: 10, depthPhi: 2, normalPhi: 3, radius: 6, rings: 2, samples: 16 });
  const ovr = gtao._overrideVisibility.bind(gtao);
  gtao._overrideVisibility = function () {
    ovr();
    scene.traverse((o) => {
      if (!o.visible || !(o.isMesh || o.isInstancedMesh)) return;
      if (o.userData.noAO || o.userData.noAOGhost || (o.material?.transparent && !o.userData.ground)) {
        o.visible = false;
        this._visibilityCache.push(o);
      }
    });
  };
  composer.addPass(gtao);
  composer.addPass(new OutputPass());
  let aoWanted = true;
  let aoDuringMotion = true;

  // ---- layout (free area between the floating panels) ------------------------------------------
  let W = 1, H = 1;
  let free = { left: 0, top: 0, right: 1, bottom: 1 };
  let full = { w: 1, h: 1 };
  function layout() {
    W = Math.max(1, host.clientWidth);
    H = Math.max(1, host.clientHeight);
    renderer.setSize(W, H);
    composer.setSize(W, H);
    labels.setSize(W, H);
    const fr = hooks.getFreeRect?.() || { left: 0, top: 0, right: W, bottom: H };
    free = fr;
    applyViewOffset();
    invalidate();
  }
  function applyViewOffset(useFree = true) {
    const fr = useFree ? free : { left: 0, top: 0, right: W, bottom: H };
    const sx = Math.round((fr.left + fr.right) / 2 - W / 2);
    const sy = Math.round((fr.top + fr.bottom) / 2 - H / 2);
    full = { w: W + 2 * Math.abs(sx), h: H + 2 * Math.abs(sy) };
    const ox = Math.abs(sx) - sx, oy = Math.abs(sy) - sy;
    persp.aspect = full.w / full.h;
    persp.setViewOffset(full.w, full.h, ox, oy, W, H);
    persp.updateProjectionMatrix();
    ortho.left = (-full.w / 2) * ORTHO_U; ortho.right = (full.w / 2) * ORTHO_U;
    ortho.top = (full.h / 2) * ORTHO_U; ortho.bottom = (-full.h / 2) * ORTHO_U;
    ortho.setViewOffset(full.w, full.h, ox, oy, W, H);
    ortho.updateProjectionMatrix();
  }
  const ro = new ResizeObserver(() => layout());
  ro.observe(host);

  // ---- render loop ---------------------------------------------------------------------------
  let needs = 2;
  const invalidate = (n = 2) => { needs = Math.max(needs, n); };
  const tweens = new Set();
  function tween(ms, fn, done) {
    const tw = { t0: performance.now(), ms, fn, done, stopped: false, stop() { this.stopped = true; tweens.delete(this); } };
    tweens.add(tw);
    invalidate();
    return tw;
  }
  let moving = false;
  let lastMove = 0;
  let slowFrames = 0;
  let lastFrame = performance.now();
  function frame() {
    requestAnimationFrame(frame);
    const now = performance.now();
    const dt = Math.min(0.1, Math.max(0, (now - lastFrame) / 1000)); // seconds, clamped after tab switches
    lastFrame = now;
    if (controls.update(dt)) { moving = true; lastMove = now; needs = Math.max(needs, 1); }
    else if (moving && now - lastMove > 140) { moving = false; needs = Math.max(needs, 1); }
    for (const tw of [...tweens]) {
      const k = Math.min(1, (now - tw.t0) / tw.ms);
      tw.fn(k);
      if (k >= 1) { tweens.delete(tw); tw.done?.(); }
      needs = Math.max(needs, 1);
    }
    if (hoverPending) doHover();
    if (needs > 0) {
      // adaptive AO: if frames get slow while moving, keep AO for still frames only
      if (moving && dt > 0.028) { if (++slowFrames > 20) aoDuringMotion = false; } else slowFrames = Math.max(0, slowFrames - 1);
      gtao.enabled = aoWanted && camera === persp && (!moving || aoDuringMotion);
      render();
      needs--;
    }
  }
  function render() {
    updateClip();
    composer.render();
    labels.render(scene, camera);
  }
  function updateClip() {
    if (camera !== persp) return;
    const d = camera.position.distanceTo(controls.getTarget(_t));
    persp.near = Math.max(0.0008, d * 0.01);
    persp.far = Math.max(60, d * 30);
    persp.updateProjectionMatrix();
  }
  const _t = new THREE.Vector3();
  controls.addEventListener('control', () => invalidate());

  // ---- focus / fitting -----------------------------------------------------------------------
  let focusR = 1;
  function fitDistance(r) {
    const tanPerPx = Math.tan(THREE.MathUtils.degToRad(persp.fov) / 2) / (full.h / 2);
    const fw = Math.max(80, free.right - free.left), fh = Math.max(80, free.bottom - free.top);
    const half = Math.atan((tanPerPx * Math.min(fw, fh)) / 2);
    return r / Math.sin(half);
  }
  function currentDir() {
    const p = controls.getPosition(new THREE.Vector3());
    const t = controls.getTarget(new THREE.Vector3());
    return p.sub(t).normalize();
  }
  /** Fly the camera to a world box. opts: { dir, transition, keepDir, polarClamp } */
  function fly(box, opts = {}) {
    if (!box || box.isEmpty()) return;
    const sphere = box.getBoundingSphere(new THREE.Sphere());
    const r = Math.max(sphere.radius, 0.01);
    focusR = r;
    let dir = opts.dir ? opts.dir.clone() : currentDir();
    if (!opts.dir && opts.polarClamp !== false) {
      const sph = new THREE.Spherical().setFromVector3(dir);
      sph.phi = THREE.MathUtils.clamp(sph.phi, 0.62, 1.22);
      dir.setFromSpherical(sph);
    }
    const tr = opts.transition !== false;
    const c = sphere.center;
    if (camera === ortho) {
      const dist = r * 4 + 2;
      controls.setLookAt(c.x + dir.x * dist, c.y + dir.y * dist, c.z + dir.z * dist, c.x, c.y, c.z, tr);
      const fw = Math.max(80, free.right - free.left), fh = Math.max(80, free.bottom - free.top);
      controls.zoomTo((ORTHO_U * Math.min(fw, fh)) / (2 * r * 1.04), tr);
    } else {
      const dist = fitDistance(r) * (opts.tight || 0.98);
      controls.setLookAt(c.x + dir.x * dist, c.y + dir.y * dist, c.z + dir.z * dist, c.x, c.y, c.z, tr);
    }
    controls.minDistance = r * 0.25;
    controls.maxDistance = Math.max(30, r * 12);
    adaptEnvironment(box, r);
    invalidate();
  }
  function adaptEnvironment(box, r) {
    const c = box.getCenter(new THREE.Vector3());
    const R = Math.max(r, 0.05);
    key.position.copy(c).addScaledVector(KEY_DIR, R * 4);
    key.target.position.copy(c);
    const sc = key.shadow.camera;
    const ext = R * 1.35;
    sc.left = -ext; sc.right = ext; sc.top = ext; sc.bottom = -ext;
    sc.near = R * 0.5; sc.far = R * 8;
    sc.updateProjectionMatrix();
    key.shadow.normalBias = R * 0.0025;
    key.shadow.needsUpdate = true;
    rim.position.copy(c).addScaledVector(RIM_DIR, R * 4);
    rim.target.position.copy(c);
    const g = floor.userData.grid.uniforms;
    g.uCenter.value.set(c.x, c.z);
    g.uRadius.value = Math.max(0.6, R * 3.4);
    const step = R < 0.15 ? 0.01 : R < 0.6 ? 0.05 : R < 3 ? 0.1 : 0.5;
    g.uMinor.value = step;
    g.uMajor.value = step * 10;
    gtao.updateGtaoMaterial({ radius: THREE.MathUtils.clamp(R * 0.16, 0.004, 0.9), distanceExponent: 1.2, thickness: Math.max(0.01, R * 0.2), scale: 1, samples: 16, distanceFallOff: 1, screenSpaceRadius: false });
  }

  function setView(name, transition = true) {
    const v = VIEWS[name] || VIEWS.iso;
    const box = drill.active?.box;
    fly(box, { dir: dirFrom(v.theta, v.phi), transition });
  }

  function setOrtho(on) {
    if ((camera === ortho) === on) return;
    const target = controls.getTarget(new THREE.Vector3());
    const pos = controls.getPosition(new THREE.Vector3());
    const dist = pos.distanceTo(target);
    const dir = pos.clone().sub(target).normalize();
    if (on) {
      const hVis = 2 * dist * Math.tan(THREE.MathUtils.degToRad(persp.fov) / 2);
      ortho.zoom = (full.h * ORTHO_U) / hVis;
      camera = ortho;
      const d2 = Math.max(dist, focusR * 4 + 2);
      ortho.position.copy(target).addScaledVector(dir, d2);
      ortho.updateProjectionMatrix();
    } else {
      const hVis = (full.h * ORTHO_U) / ortho.zoom;
      const d2 = hVis / (2 * Math.tan(THREE.MathUtils.degToRad(persp.fov) / 2));
      camera = persp;
      persp.position.copy(target).addScaledVector(dir, d2);
    }
    controls.camera = camera;
    controls.setLookAt(camera.position.x, camera.position.y, camera.position.z, target.x, target.y, target.z, false);
    renderPass.camera = camera;
    applyViewOffset();
    invalidate();
  }

  // ---- picking & hover -----------------------------------------------------------------------
  const raycaster = new THREE.Raycaster();
  const ndc = new THREE.Vector2();
  let hoverPending = false;
  let hover = null;
  let pointer = { x: 0, y: 0, inside: false };
  const HOVER_TINT = new THREE.Color(1.35, 1.12, 0.95);
  const SIB_TINT = new THREE.Color(2.2, 1.6, 1.4);
  function pick() {
    const rect = renderer.domElement.getBoundingClientRect();
    ndc.set(((pointer.x - rect.left) / rect.width) * 2 - 1, -((pointer.y - rect.top) / rect.height) * 2 + 1);
    raycaster.setFromCamera(ndc, camera);
    for (const ps of drill.pickSets()) {
      const hits = raycaster.intersectObject(ps.set.proxy, false);
      if (hits.length) return { set: ps.set, index: hits[0].instanceId, role: ps.role, point: hits[0].point };
    }
    return null;
  }
  function doHover() {
    hoverPending = false;
    const h = pointer.inside && !dragging ? pick() : null;
    const same = h && hover && h.set === hover.set && h.index === hover.index;
    if (!same) {
      if (hover) hover.set.setHover(-1);
      hover = h;
      if (h) h.set.setHover(h.index, h.role === 'sibling' ? SIB_TINT : HOVER_TINT);
      renderer.domElement.style.cursor = h && h.role !== 'leaf' ? 'pointer' : '';
      invalidate();
    }
    hooks.onHover?.(h, pointer.x, pointer.y);
  }
  let down = null;
  let dragging = false;
  const el = renderer.domElement;
  el.addEventListener('pointermove', (e) => {
    pointer = { x: e.clientX, y: e.clientY, inside: true };
    if (down && Math.hypot(e.clientX - down.x, e.clientY - down.y) > 5) dragging = true;
    hoverPending = true;
  });
  el.addEventListener('pointerleave', () => { pointer.inside = false; hoverPending = true; });
  el.addEventListener('pointerdown', (e) => { down = { x: e.clientX, y: e.clientY, t: performance.now(), b: e.button }; dragging = false; });
  el.addEventListener('pointerup', (e) => {
    const d = down;
    down = null;
    if (!d || dragging || d.b !== 0) { dragging = false; return; }
    dragging = false;
    pointer = { x: e.clientX, y: e.clientY, inside: true };
    const h = pick();
    if (!h) return;
    if (h.role === 'child') drill.drillInto(h.index);
    else if (h.role === 'sibling') drill.switchTo(h.index);
  });
  el.addEventListener('dblclick', () => { if (!hover) drill.up(); });

  // ---- dimension lines -----------------------------------------------------------------------
  let dimsOn = true;
  let dimsGroup = null;
  const dimMat = new THREE.LineBasicMaterial({ color: 0xffb070, transparent: true, opacity: 0.95, depthTest: false });
  const extMat = new THREE.LineBasicMaterial({ color: 0xffb070, transparent: true, opacity: 0.35, depthTest: false });
  function clearDims() {
    if (!dimsGroup) return;
    // Removing the group only fires 'removed' on the group itself, so the label <div>s of the
    // CSS2DObjects inside it would stay in the DOM: remove them explicitly.
    dimsGroup.traverse((o) => { o.geometry?.dispose(); if (o.isCSS2DObject) o.element.remove(); });
    dimsGroup.removeFromParent();
    dimsGroup = null;
  }
  function buildDims() {
    clearDims();
    const a = drill.active;
    if (!dimsOn || !a || drill.explode > 0.02) { invalidate(); return; }
    const box = a.box;
    const size = box.getSize(new THREE.Vector3());
    const r = size.length() / 2;
    const off = r * 0.1, tk = r * 0.025;
    const { min, max } = box;
    const segs = [], exts = [];
    const v = (x, y, z) => new THREE.Vector3(x, y, z);
    const line = (p, q, tickDir) => {
      segs.push(p, q);
      segs.push(p.clone().addScaledVector(tickDir, tk), p.clone().addScaledVector(tickDir, -tk));
      segs.push(q.clone().addScaledVector(tickDir, tk), q.clone().addScaledVector(tickDir, -tk));
    };
    const g = new THREE.Group();
    const label = (p, txt, cls) => {
      const d = document.createElement('div');
      d.className = 'dimlabel ' + cls;
      d.textContent = txt;
      const o = new CSS2DObject(d);
      o.position.copy(p);
      g.add(o);
    };
    const fmt = hooks.fmtLen || ((mm) => `${Math.round(mm)} mm`);
    // axis letters in the UI language (hooks.axisLabel: NL "B" for breedte, EN "W" for width)
    const letter = (ax) => hooks.axisLabel?.(ax) || { length: 'L', width: 'B', height: 'H' }[ax];
    const cls = { length: 'l', width: 'b' };
    // A rotated unit (e.g. a pallet turned 90° in the container) has its length along world z:
    // name each edge after the dimension it really is, not after the world axis.
    let ax = 'length', az = 'width';
    const fd = a.focusDims;
    if (fd && Math.abs(size.x / S - fd.width) + 0.5 < Math.abs(size.x / S - fd.length)) { ax = 'width'; az = 'length'; }
    // length (world x) along the front-bottom edge
    const zf = max.z + off;
    line(v(min.x, min.y, zf), v(max.x, min.y, zf), v(0, 0, 1));
    exts.push(v(min.x, min.y, max.z), v(min.x, min.y, zf + tk), v(max.x, min.y, max.z), v(max.x, min.y, zf + tk));
    label(v((min.x + max.x) / 2, min.y, zf), `${letter(ax)} ${fmt(size.x / S)}`, cls[ax]);
    // width (world z) along the right-bottom edge
    const xr = max.x + off;
    line(v(xr, min.y, min.z), v(xr, min.y, max.z), v(1, 0, 0));
    exts.push(v(max.x, min.y, min.z), v(xr + tk, min.y, min.z), v(max.x, min.y, max.z), v(xr + tk, min.y, max.z));
    label(v(xr, min.y, (min.z + max.z) / 2), `${letter(az)} ${fmt(size.z / S)}`, cls[az]);
    // height (world y) at the front-right corner
    const hx = max.x + off * 0.7, hz = max.z + off * 0.7;
    line(v(hx, min.y, hz), v(hx, max.y, hz), v(1, 0, -1).normalize());
    exts.push(v(max.x, max.y, max.z), v(hx, max.y, hz));
    label(v(hx, (min.y + max.y) / 2, hz), `${letter('height')} ${fmt(size.y / S)}`, 'h');
    const ls = new THREE.LineSegments(new THREE.BufferGeometry().setFromPoints(segs), dimMat);
    ls.renderOrder = 20;
    const le = new THREE.LineSegments(new THREE.BufferGeometry().setFromPoints(exts), extMat);
    le.renderOrder = 20;
    g.add(ls, le);
    dimsGroup = g;
    scene.add(g);
    invalidate();
  }

  // ---- drill hookup --------------------------------------------------------------------------
  const viewerApi = {
    root, invalidate, tween,
    onLevel(info) {
      buildDims();
      if (info?.fly && drill.active) fly(drill.active.box, { polarClamp: true });
      hooks.onLevel?.(info);
    },
  };
  const drill = new Drill(viewerApi);

  let firstResult = true;
  function setResult(res, optIndex, look) {
    if (hover) { hover.set.setHover(-1); hover = null; }
    const prevBox = drill.active?.box?.clone();
    const { changed } = drill.setResult(res, optIndex, look);
    const a = drill.active;
    if (!a) { clearDims(); invalidate(); return; }
    if (firstResult) {
      firstResult = false;
      fly(a.box, { dir: dirFrom(VIEWS.iso.theta, VIEWS.iso.phi), transition: false });
      // gentle intro dolly
      const p = controls.getPosition(new THREE.Vector3()), t = controls.getTarget(new THREE.Vector3());
      const d = p.clone().sub(t);
      controls.setLookAt(t.x + d.x * 1.5, t.y + d.y * 1.25, t.z + d.z * 1.5, t.x, t.y, t.z, false);
      fly(a.box, { dir: dirFrom(VIEWS.iso.theta, VIEWS.iso.phi), transition: true });
    } else if (changed || !prevBox || Math.abs(prevBox.getSize(new THREE.Vector3()).length() - a.box.getSize(new THREE.Vector3()).length()) > 0.12 * a.box.getSize(new THREE.Vector3()).length()) {
      fly(a.box, { polarClamp: false });
    } else {
      adaptEnvironment(a.box, a.box.getBoundingSphere(new THREE.Sphere()).radius);
    }
    buildDims();
    invalidate();
  }

  // ---- snapshots -----------------------------------------------------------------------------
  function snapshot(view) {
    const pos = controls.getPosition(new THREE.Vector3());
    const tgt = controls.getTarget(new THREE.Vector3());
    const zoom = camera.zoom;
    const savedFree = free;
    free = { left: W * 0.04, top: H * 0.04, right: W * 0.96, bottom: H * 0.96 };
    applyViewOffset();
    if (view) {
      const v = VIEWS[view];
      fly(drill.active.box, { dir: dirFrom(v.theta, v.phi), transition: false });
    }
    controls.update(0);
    const hadHover = hover;
    if (hadHover) hadHover.set.setHover(-1);
    gtao.enabled = aoWanted && camera === persp;
    render();
    const url = renderer.domElement.toDataURL('image/png');
    free = savedFree;
    applyViewOffset();
    controls.setLookAt(pos.x, pos.y, pos.z, tgt.x, tgt.y, tgt.z, false);
    if (camera === ortho) controls.zoomTo(zoom, false);
    controls.update(0);
    if (drill.active) {
      focusR = drill.active.box.getBoundingSphere(new THREE.Sphere()).radius;
      adaptEnvironment(drill.active.box, focusR);
    }
    invalidate();
    return url;
  }

  function screenshot() {
    if (hover) hover.set.setHover(-1);
    gtao.enabled = aoWanted && camera === persp;
    render();
    return renderer.domElement.toDataURL('image/png');
  }

  layout();
  requestAnimationFrame(frame);

  return {
    setResult,
    drill,
    setView,
    setOrtho,
    isOrtho: () => camera === ortho,
    fit: () => drill.active && fly(drill.active.box, { polarClamp: false }),
    up: () => drill.up(),
    goDepth: (d) => drill.goDepth(d),
    setExplode: (t) => { drill.setExplode(t); if ((t > 0.02) !== (dimsGroup == null)) buildDims(); },
    setBuild: (p) => drill.setBuild(p),
    playBuild: (onTick) => drill.playBuild(onTick),
    layerCount: () => drill.layerCount(),
    setDims: (on) => { dimsOn = on; buildDims(); },
    getDims: () => dimsOn,
    refreshDims: buildDims,
    setAO: (on) => { aoWanted = on; aoDuringMotion = true; invalidate(); },
    getAO: () => aoWanted,
    layout,
    snapshot,
    screenshot,
    invalidate,
    renderer,
  };
}
