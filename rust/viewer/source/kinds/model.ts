/* 3D preview for the notes app: mount(host, arrayBuffer, ext) -> the model's handle: destroy, and what the tools of features/files ask for (looks, cuts, measuring, parts, saving as another kind).
   The kinds most people have are read at once; the rarer ones load their reader when one is opened. */

export interface MsState {
  f: (a0: { n: number; a: number; b: number; angle: number; d: number[] | null; }) => void;
  P: THREE.Vector3[];
  g: THREE.Group;
  d: number[];
}

import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { RoomEnvironment } from "three/examples/jsm/environments/RoomEnvironment.js";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { OBJLoader } from "three/examples/jsm/loaders/OBJLoader.js";
import { STLLoader } from "three/examples/jsm/loaders/STLLoader.js";
import { PLYLoader } from "three/examples/jsm/loaders/PLYLoader.js";
import { FBXLoader } from "three/examples/jsm/loaders/FBXLoader.js";
import { ThreeMFLoader } from "three/examples/jsm/loaders/3MFLoader.js";
import { ColladaLoader } from "three/examples/jsm/loaders/ColladaLoader.js";
import { USDZLoader } from "three/examples/jsm/loaders/USDZLoader.js";

export interface ModelTools {
  THREE: typeof THREE;
  scene: THREE.Scene;
  cam: THREE.PerspectiveCamera;
  ctl: OrbitControls<THREE.PerspectiveCamera>;
  obj: any;
  renderer: THREE.WebGLRenderer;
  r: number;
  size: THREE.Vector3;
  host: ChildNode | null;
  clips: any;
  mixer: () => THREE.AnimationMixer<THREE.AnimationMixerEventMap> | null;
  play: (i: number) => void;
}

export interface ClipMatch {
  visible: boolean;
  position: Response;
  name: any;
  parent: { name: any };
  geometry: { index: any; attributes: any };
  material: any;
  add: (a0: THREE.LineSegments<THREE.EdgesGeometry<THREE.BufferGeometry>, THREE.LineBasicMaterial>) => void;
}

export interface EachMatch {
  visible: boolean;
  position: Response;
  name: any;
  parent: { name: any };
  geometry: { index: any; attributes: any };
  material: THREE.MeshBasicMaterial | THREE.MeshStandardMaterial | THREE.MeshNormalMaterial;
  add: (a0: THREE.LineSegments<THREE.EdgesGeometry<THREE.BufferGeometry>, THREE.LineBasicMaterial>) => void ;
  matrixWorld?: any;
}


export const EXTS = ["glb", "gltf", "obj", "stl", "ply", "fbx", "3mf", "dae", "usdz", "usd", "usda", "usdc", "3ds", "amf", "wrl", "vrml", "vox", "pcd", "xyz", "vtk", "vtp", "lwo", "md2", "bvh", "gcode", "nc", "step", "stp", "iges", "igs", "brep", "brp"];

function parse(buf: any, ext: string) {
  const mat = new THREE.MeshStandardMaterial({ color: 0xb9c2cf, roughness: 0.55, metalness: 0.1 });
  const text = () => new TextDecoder().decode(buf);
  return new Promise((res, rej) => {
    try {
      if (ext === "glb" || ext === "gltf") new GLTFLoader().parse(buf as string | ArrayBuffer, "", (g) => res({ obj: g.scene, clips: g.animations }), rej);
      else if (ext === "obj") res({ obj: new OBJLoader().parse(text()) });
      else if (ext === "stl" || ext === "ply") {
        const geo = (ext === "stl" ? new STLLoader() : new PLYLoader()).parse(buf as string | ArrayBuffer);
        geo.computeVertexNormals();
        const m = geo.hasAttribute("color") ? new THREE.MeshStandardMaterial({ vertexColors: true, roughness: 0.6 }) : mat;
        res({ obj: geo.index || geo.attributes.normal ? new THREE.Mesh(geo, m) : new THREE.Points(geo, new THREE.PointsMaterial({ size: 0.01, vertexColors: geo.hasAttribute("color") })) });
      } else if (ext === "fbx") { const o = new FBXLoader().parse(buf as string | ArrayBuffer, ""); res({ obj: o, clips: o.animations }); }
      else if (ext === "3mf") res({ obj: new ThreeMFLoader().parse(buf as ArrayBuffer) });
      else if (ext === "dae") res({ obj: new ColladaLoader().parse(text(), "")!.scene });
      else if (ext === "usdz") { const l = new USDZLoader(); Promise.resolve(l.parse(buf as string | ArrayBuffer)).then((o) => res({ obj: o }), rej); }
      else rare(buf, ext, mat).then(res, rej);
    } catch (e) { rej(e); }
  });
}

/* a CAD drawing, read by runner.html: its parts by name, with the colours of the drawing (also those of single faces) */
function cad(r: any) {
  const paint = (c: number[]) => new THREE.MeshStandardMaterial({ color: c ? new THREE.Color().setRGB(c[0], c[1], c[2], THREE.SRGBColorSpace) : 0xb9c2cf, roughness: 0.5, metalness: 0.15, side: THREE.DoubleSide }), all = r.L.map((x: { p: THREE.TypedArray; q: THREE.TypedArray; i: any; f: any[]; c: number[]; n: string }) => {
    const g = new THREE.BufferGeometry(); g.setAttribute("position", new THREE.BufferAttribute(x.p, 3)); if (x.q) g.setAttribute("normal", new THREE.BufferAttribute(x.q, 3)); g.setIndex(new THREE.BufferAttribute(x.i, 1)); if (!x.q) g.computeVertexNormals();
    if (!x.f.length) { const m = new THREE.Mesh(g, paint(x.c)); m.name = x.n; return m; }
    const mats = [paint(x.c)], seen = new Map(); let at = 0; const add = (a: number, z: number, m: number) => { if (z > a) g.addGroup(a * 3, (z - a) * 3, m); };
    x.f.forEach(([a, z, c]) => { const k = c.join(); if (!seen.has(k)) { seen.set(k, mats.length); mats.push(paint(c)); } add(at, a, 0); add(a, z + 1, seen.get(k)); at = z + 1; }); add(at, x.i.length / 3, 0); const m = new THREE.Mesh(g, mats); m.name = x.n; return m;
  });
  const plain = /^(solid|compound|shell|face|part|product|)$/i, tree = (o: { n: string; m: any[]; k: { n: string; m: unknown[]; k: any[] }[] }, up = "") => { const g = new THREE.Group(), n = plain.test(o.n) ? up : o.n; g.name = o.n; o.m.forEach((i) => { if (plain.test(all[i].name)) all[i].name = n || all[i].name; g.add(all[i]); }); o.k.forEach((k) => g.add(tree(k, n))); return g; }, obj = new THREE.Group(); obj.add(tree(r.tree)); obj.rotation.x = -Math.PI / 2; /* drawings have z upwards */ return { obj };
}

async function rare(buf: any, ext: string, mat: THREE.MeshStandardMaterial) {
  const text = () => new TextDecoder().decode(buf), geo = (g: any) => { if (!g.index && !g.attributes.normal && ext === "xyz") return new THREE.Points(g, new THREE.PointsMaterial({ size: 2, sizeAttenuation: false, color: g.hasAttribute("color") ? 0xffffff : 0x5b8def, vertexColors: g.hasAttribute("color") })); g.computeVertexNormals(); return new THREE.Mesh(g, g.hasAttribute("color") ? new THREE.MeshStandardMaterial({ vertexColors: true, roughness: 0.6, side: 2 }) : mat); };
  switch (ext) {
    case "3ds": return { obj: new (await import("three/examples/jsm/loaders/TDSLoader.js")).TDSLoader().parse(buf as ArrayBuffer, "") };
    case "amf": return { obj: new (await import("three/examples/jsm/loaders/AMFLoader.js")).AMFLoader().parse(buf as ArrayBuffer) };
    case "wrl": case "vrml": return { obj: new (await import("three/examples/jsm/loaders/VRMLLoader.js")).VRMLLoader().parse(text(), "") };
    case "vox": { const m = await import("three/examples/jsm/loaders/VOXLoader.js"), r: any = new m.VOXLoader().parse(buf as ArrayBuffer); if (r.scene) return { obj: r.scene }; const g = new THREE.Group(); for (const c of [].concat(r)) g.add(m.buildMesh ? m.buildMesh(c) : new m.VOXMesh(c)); return { obj: g }; }
    case "pcd": { const o = new (await import("three/examples/jsm/loaders/PCDLoader.js")).PCDLoader().parse(buf as string | ArrayBuffer); o.material.size = 2; o.material.sizeAttenuation = false; return { obj: o }; }
    case "xyz": return { obj: geo((new (await import("three/examples/jsm/loaders/XYZLoader.js")).XYZLoader().parse as any)(text())) };
    case "vtk": case "vtp": return { obj: geo((new (await import("three/examples/jsm/loaders/VTKLoader.js")).VTKLoader().parse as any)(buf)) };
    case "md2": return { obj: geo(new (await import("three/examples/jsm/loaders/MD2Loader.js")).MD2Loader().parse(buf as ArrayBuffer)) };
    case "lwo": { const r = new (await import("three/examples/jsm/loaders/LWOLoader.js")).LWOLoader().parse(buf as ArrayBuffer, "", "model"), g = new THREE.Group(); r.meshes.forEach((m) => g.add(m)); return { obj: g }; }
    case "usd": case "usda": case "usdc": return { obj: await new (await import("three/examples/jsm/loaders/USDLoader.js")).USDLoader().parse(buf as string | ArrayBuffer) };
    case "gcode": case "nc": return { obj: new (await import("three/examples/jsm/loaders/GCodeLoader.js")).GCodeLoader().parse(text()) };
    case "bvh": { const r = new (await import("three/examples/jsm/loaders/BVHLoader.js")).BVHLoader().parse(text()), g = new THREE.Group(), h = new THREE.SkeletonHelper(r.skeleton.bones[0]); g.add(r.skeleton.bones[0]); g.add(h); (h.material as any).linewidth = 2; g.userData.root = r.skeleton.bones[0]; return { obj: g, clips: [r.clip] }; }
  }
  throw new Error("unsupported");
}

export async function mount(host: ChildNode | null, buf: string | BufferSource | undefined, ext: string, opt: { wheel?: boolean ; spin?: boolean } = {}) {
  const W = () => (host as HTMLElement).clientWidth || 600, H = () => (host as HTMLElement).clientHeight || 400;
  const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: false });
  renderer.setPixelRatio(Math.min(2, devicePixelRatio || 1));
  renderer.setSize(W(), H());
  renderer.outputColorSpace = THREE.SRGBColorSpace;
  renderer.toneMapping = THREE.ACESFilmicToneMapping;
  host!.appendChild(renderer.domElement);
  renderer.domElement.style.cssText = "display:block;width:100%;height:100%;touch-action:none";
  const scene = new THREE.Scene();
  const pm = new THREE.PMREMGenerator(renderer);
  scene.environment = pm.fromScene(new RoomEnvironment(), 0.04).texture;
  scene.add(new THREE.HemisphereLight(0xffffff, 0x444455, 1.2));
  const sun = new THREE.DirectionalLight(0xffffff, 1.6); sun.position.set(3, 5, 4); scene.add(sun);
  const cam = new THREE.PerspectiveCamera(40, W() / H(), 0.001, 5000);
  const ctl = new OrbitControls(cam, renderer.domElement);
  ctl.enableDamping = true; ctl.enableZoom = opt.wheel !== false; ctl.autoRotate = opt.spin !== false; ctl.autoRotateSpeed = 1.2;
  ctl.addEventListener("start", () => { ctl.autoRotate = false; });

  /* a CAD drawing needs its reader first: say so when that takes a moment */
  const wait = document.createElement("div"), late = setTimeout(() => host!.appendChild(wait), 350); wait.textContent = "Loading\u2026"; wait.setAttribute("role", "status"); wait.style.cssText = "position:absolute;inset:0;display:grid;place-items:center;color:var(--muted);font:600 14px var(--f-body,system-ui);pointer-events:none";
  const { obj, clips } = ((await parse(buf, ext).finally(() => { clearTimeout(late); wait.remove(); })) as any);
  scene.add(obj);
  /* centre it and fit the camera */
  const box = new THREE.Box3().setFromObject(obj), size = box.getSize(new THREE.Vector3()), c = box.getCenter(new THREE.Vector3());
  const r = Math.max(size.x, size.y, size.z) || 1;
  obj.position.sub(c);
  /* far enough for the whole of it, also in a narrow window */
  const from = () => { const half = Math.min(20, Math.atan(Math.tan(Math.PI / 9) * cam.aspect) * 180 / Math.PI) * Math.PI / 180; cam.position.set(1.1, 0.7, 1.5).multiplyScalar(r * Math.max(1, size.length() / 2 / r / Math.sin(half) / 1.987)); };
  from(); cam.near = r / 500; cam.far = r * 100; cam.updateProjectionMatrix();
  ctl.target.set(0, 0, 0); ctl.update();
  let mixer = null;
  if (clips && clips.length) { mixer = new THREE.AnimationMixer(obj.userData.root || obj); mixer.clipAction(clips[0]).play(); }
  let tris = 0; obj.traverse((o: { isMesh: unknown; geometry: any }) => { if (o.isMesh && o.geometry) { const g = o.geometry; tris += (g.index ? g.index.count : g.attributes.position.count) / 3; } });

  const clock = new THREE.Clock();
  let raf = 0, seen = true;
  const loop = () => { raf = requestAnimationFrame(loop); if (!seen) return; const d = clock.getDelta(); if (mixer) mixer.update(d); ctl.update(); renderer.render(scene, cam); };
  loop();
  const ro = new ResizeObserver(() => { renderer.setSize(W(), H()); cam.aspect = W() / H(); cam.updateProjectionMatrix(); });
  ro.observe(host as Element);
  const io = new IntersectionObserver((es) => { seen = es[es.length - 1].isIntersecting; });
  io.observe(host as Element);
  const more = tools({ THREE, scene, cam, ctl, obj, renderer, r, size, host, clips, mixer: () => mixer, play(i) { if (!mixer) return; mixer.stopAllAction(); if (i >= 0) mixer.clipAction(clips[i]).reset().play(); } });
  return {
    ...more,
    info: { triangles: Math.round(tris), animated: !!mixer, size: [size.x, size.y, size.z] },
    reset() { from(); ctl.target.set(0, 0, 0); ctl.autoRotate = true; },
    destroy() {
      more.end(); cancelAnimationFrame(raf); ro.disconnect(); io.disconnect(); ctl.dispose();
      scene.traverse((o) => { if ((o as any).geometry) (o as any).geometry.dispose(); if ((o as any).material) [].concat((o as any).material).forEach((m) => { for (const k in m) if (m[k] && (m[k] as any).isTexture) (m[k] as any).dispose(); (m as any).dispose(); }); });
      pm.dispose(); renderer.dispose(); renderer.domElement.remove();
    }
  };
}

/* what the tools do with a model that is open */
function tools({ scene, cam, ctl, obj, renderer, r, size, host, clips, play }: ModelTools) {
  const M: any[] = [], V = new THREE.Vector3(), W = new THREE.Vector3(), mats = new Map(), c0 = new THREE.Vector3(); obj.updateWorldMatrix(true, true); obj.traverse((o: any) => { if (o.isMesh && o.geometry && (o.geometry.attributes).position) { M.push(o); mats.set(o, o.material); } });
  const base = M.map((m) => ({ m, p: m.position.clone(), c: new THREE.Box3().setFromObject(m).getCenter(new THREE.Vector3()) })); let look = "solid", plane: THREE.Plane = null!, extra: THREE.MeshStandardMaterial | THREE.MeshNormalMaterial | THREE.MeshBasicMaterial = null!, wires: any = [], grid: THREE.GridHelper = null!, ms: MsState = null!;
  const clip = (m: ClipMatch) => { [].concat(m.material).forEach((x) => { (x as any).clippingPlanes = plane ? [plane] : null; (x as any).side = plane || (x as any)._two ? 2 : (x as HTMLElement)._side ?? (x as any).side; (x as any).needsUpdate = true; }); }, each = (m: EachMatch, f: (p: { dot: (a0: THREE.Vector3) => any; }, q: THREE.Vector3Like | { x: number; y: number; z: number; }, s: THREE.Vector3Like | { x: number; y: number; z: number; }) => void) => { const x = m.matrixWorld, g = m.geometry, p = g.attributes.position, n = g.index ? g.index.count : p.count, a = new THREE.Vector3(), b = new THREE.Vector3(), c = new THREE.Vector3(), i = (k: number) => (g.index ? g.index.getX(k) : k); for (let k = 0; k + 2 < n; k += 3) f(a.fromBufferAttribute(p, i(k)).applyMatrix4(x), b.fromBufferAttribute(p, i(k + 1)).applyMatrix4(x), c.fromBufferAttribute(p, i(k + 2)).applyMatrix4(x)); };
  M.forEach((m) => [].concat(m.material).forEach((x) => { (x as HTMLElement)._side = (x as any).side; })); renderer.localClippingEnabled = true;
  const ray = new THREE.Raycaster(), hit = (e: PointerEvent) => { const b = renderer.domElement.getBoundingClientRect(); ray.setFromCamera(new THREE.Vector2((e.clientX - b.left) / b.width * 2 - 1, 1 - (e.clientY - b.top) / b.height * 2), cam); return ray.intersectObjects(M.filter((m) => m.visible), false).find((h) => !plane || plane.distanceToPoint(h.point) >= 0); };
  const clear = () => { if (!ms) return; ms.g.children.slice().forEach((o) => { ms.g.remove(o); (o as any).geometry && (o as any).geometry.dispose(); }); ms.P = []; };
  const down = (e: PointerEvent) => { ms.d = [e.clientX, e.clientY]; }, up = (e: PointerEvent) => { if (!ms || !ms.d || Math.hypot(e.clientX - ms.d[0], e.clientY - ms.d[1]) > 5) return; const h = hit(e); if (!h) return; if (ms.P.length > 2) clear(); let p = h.point; const f = h.face, g = (h.object as any).geometry.attributes.position; if (f) for (const i of [f.a, f.b, f.c]) { const q = new THREE.Vector3().fromBufferAttribute(g, i).applyMatrix4(h.object.matrixWorld), a = q.clone().project(cam), b = h.point.clone().project(cam); if (Math.hypot((a.x - b.x) * (host as HTMLElement).clientWidth / 2, (a.y - b.y) * (host as HTMLElement).clientHeight / 2) < 12) p = q; } ms.P.push(p.clone()); const d = new THREE.Mesh(new THREE.SphereGeometry(r * .008, 12, 8), new THREE.MeshBasicMaterial({ color: 0xe03131, depthTest: false })); d.position.copy(p); d.renderOrder = 9; ms.g.add(d); if (ms.P.length > 1) { const l = new THREE.Line(new THREE.BufferGeometry().setFromPoints(ms.P.slice(-2)), new THREE.LineBasicMaterial({ color: 0xe03131, depthTest: false })); l.renderOrder = 9; ms.g.add(l); } const [a, b, c] = ms.P; ms.f({ n: ms.P.length, a: b ? a.distanceTo(b) : 0, b: c ? b.distanceTo(c) : 0, angle: c ? V.copy(a).sub(b).angleTo(W.copy(c).sub(b)) * 180 / Math.PI : 0, d: b ? [Math.abs(a.x - b.x), Math.abs(a.y - b.y), Math.abs(a.z - b.z)] : null }); };
  return {
    clips: (clips || []).map((c: { name: any }, i: number) => c.name || "Movement " + (i + 1)), play, meshes: M.length,
    look(k: string) { look = k; wires.forEach((w: any) => { w.parent.remove(w); w.geometry.dispose(); w.material.dispose(); }); wires = []; if (extra) extra.dispose(); extra = null!; M.forEach((m) => { m.material = mats.get(m); [].concat(m.material).forEach((x) => { if ((x as any).opacity !== undefined && (x as any)._o !== undefined) { (x as any).opacity = (x as any)._o; (x as any).transparent = (x as HTMLElement)._t; (x as any).depthWrite = (x as HTMLElement)._d; } }); }); if (k === "clay") extra = new THREE.MeshStandardMaterial({ color: 0xc9b8a4, roughness: .9 }); if (k === "normal") extra = new THREE.MeshNormalMaterial(); if (k === "wire") extra = new THREE.MeshBasicMaterial({ color: 0x5b8def, wireframe: true }); if (extra) { (extra as unknown as HTMLElement)._side = extra.side; M.forEach((m) => { m.material = extra; }); } if (k === "edges") M.forEach((m) => { const w = new THREE.LineSegments(new THREE.EdgesGeometry((m.geometry), 25), new THREE.LineBasicMaterial({ color: 0x111111 })); w.raycast = () => {}; m.add(w); wires.push(w); }); if (k === "glass") M.forEach((m) => [].concat(m.material).forEach((x) => { if ((x as any)._o === undefined) { (x as any)._o = (x as any).opacity; (x as HTMLElement)._t = (x as any).transparent; (x as HTMLElement)._d = (x as any).depthWrite; } (x as any).transparent = true; (x as any).opacity = .32; (x as any).depthWrite = false; })); M.concat(wires).forEach(clip); },
    cut(ax: string, t: number, flip: boolean) { plane = null!; if (ax) { const n = new THREE.Vector3(ax === "x" ? 1 : 0, ax === "y" ? 1 : 0, ax === "z" ? 1 : 0).multiplyScalar(flip ? 1 : -1), at = (t / 100 - .5) * (size as any)[ax] * 1.001; plane = new THREE.Plane(n, flip ? -at : at); } M.concat(wires).forEach(clip); },
    explode(k: number) { base.forEach(({ m, p, c }) => { (m.position).copy(p); if (!k || m.isSkinnedMesh) return; const q = V.copy(c).sub(c0).multiplyScalar(k / 60).add(c), w = m.parent.worldToLocal(q.clone()), o = m.parent.worldToLocal(c.clone()); (m.position as HTMLSelectElement).add(w.sub(o)); }); obj.updateWorldMatrix(true, true); },
    parts() { return M.map((m, i) => ({ i, n: m.name || (m.parent && m.parent.name) || "Part " + (i + 1), on: m.visible, t: Math.round((m.geometry.index ? m.geometry.index.count : m.geometry.attributes.position.count) / 3) })); }, show(i: number, on: any) { M[i].visible = on; }, only(i: number) { M.forEach((m, j) => { m.visible = i < 0 || i === j; }); },
    view(k: string) { const d = r * 1.9, P = { front: [0, 0, d], back: [0, 0, -d], left: [-d, 0, 0], right: [d, 0, 0], top: [0, d, .001], bottom: [0, -d, .001], corner: [r * 1.1, r * .7, r * 1.5] }[k]; cam.position.set(...(P as [number, number, number | undefined])); ctl.target.set(0, 0, 0); ctl.autoRotate = false; ctl.update(); }, spin(v: any) { ctl.autoRotate = v; }, spinning: () => ctl.autoRotate,
    grid(v: any) { if (grid) { scene.remove(grid); grid.geometry.dispose(); grid.material.dispose(); grid = null!; } if (v) { grid = new THREE.GridHelper(r * 2, 20, 0x888888, 0x888888); grid.material.transparent = true; grid.material.opacity = .35; grid.position.y = -size.y / 2; scene.add(grid); } },
    measure(f: ((a0: { n: number; a: any; b: any; angle: number; d: number[] | null; }) => void) | null) { const e = renderer.domElement; if (ms) { clear(); scene.remove(ms.g); e.removeEventListener("pointerdown", down); e.removeEventListener("pointerup", up); e.style.cursor = ""; ms = null!; } if (f) { ms = (({ f, P: [], g: new THREE.Group() }) as unknown as MsState); scene.add(ms.g); ctl.autoRotate = false; e.addEventListener("pointerdown", down); e.addEventListener("pointerup", up); e.style.cursor = "crosshair"; } }, wipe: clear,
    facts() { let v = 0, a = 0, t = 0, n = 0; const x = new THREE.Vector3(), y = new THREE.Vector3(), E = new Map(); let open = 0; M.forEach((m) => { n += m.geometry.attributes.position.count; each(m, (p, q, s) => { t++; v += p.dot(x.copy(q).cross(s)) / 6; a += x.copy(q).sub(p as any).cross(y.copy(s).sub(p as any)).length() / 2; if (t < 300000) { const k = (w: { dot?: (a0: THREE.Vector3) => unknown; x?: number; y?: number; z?: number } | THREE.Vector3Like) => `${w.x!.toFixed(5)},${w.y!.toFixed(5)},${w.z!.toFixed(5)}`, K = [k(p), k(q), k(s)]; for (let i = 0; i < 3; i++) { const u = K[i], w = K[(i + 1) % 3], e = u < w ? u + "|" + w : w + "|" + u; E.set(e, (E.get(e) || 0) + 1); } } }); }); if (t < 300000) for (const c of E.values()) if (c !== 2) open++; return { size: [size.x, size.y, size.z], volume: Math.abs(v), area: a, faces: t, points: n, parts: M.length, mats: new Set(M.flatMap((m) => [].concat(mats.get(m)))).size, open: t && t < 300000 ? open : null }; },
    shot(w = 2400, bg: string) { const W0 = (host as HTMLElement).clientWidth, H0 = (host as HTMLElement).clientHeight, pr = renderer.getPixelRatio(), k = w / Math.max(W0, H0); renderer.setPixelRatio(1); renderer.setSize(Math.round(W0 * k), Math.round(H0 * k), false); renderer.render(scene, cam); const c = document.createElement("canvas"); c.width = renderer.domElement.width; c.height = renderer.domElement.height; const g = c.getContext("2d"); if (bg) { g!.fillStyle = bg; g!.fillRect(0, 0, c.width, c.height); } g!.drawImage(renderer.domElement, 0, 0); renderer.setPixelRatio(pr); renderer.setSize(W0, H0); renderer.domElement.style.width = renderer.domElement.style.height = "100%"; return c; },
    async film(n: number, w: number | undefined, f: (a0: number) => void) { const was = cam.position.clone(), L = [], a = was.clone().sub(ctl.target); for (let i = 0; i < n; i++) { cam.position.copy(a).applyAxisAngle(new THREE.Vector3(0, 1, 0), i / n * 2 * Math.PI).add(ctl.target); cam.lookAt(ctl.target); L.push(this.shot(w, "#ffffff")); if (f) f(i / n); await new Promise((ok) => setTimeout(ok)); } cam.position.copy(was); cam.lookAt(ctl.target); return L; },
    /* saves as another kind. up: turn so that Z points up, as printers want it */
    async save(ext: string, k = 1, up = false) { const g = new THREE.Group(), o = obj.clone(true); o.position.copy(obj.position); if (look !== "solid") { const A: any[] = []; obj.traverse((x: number) => A.push(x)); let i = 0; o.traverse((x: { material: any }) => { const s = A[i++]; if (s && mats.has(s)) x.material = mats.get(s); }); } o.traverse((x: { isLineSegments: any; visible: boolean }) => { if (x.isLineSegments && !x.visible) x.visible = false; }); g.add(o); g.scale.setScalar(k); if (up) g.rotation.x = Math.PI / 2; g.updateMatrixWorld(true); const im = { stl: async () => new (await import("three/examples/jsm/exporters/STLExporter.js")).STLExporter().parse(g, { binary: true }), obj: async () => new (await import("three/examples/jsm/exporters/OBJExporter.js")).OBJExporter().parse(g), ply: async () => new Promise((ok) => import("three/examples/jsm/exporters/PLYExporter.js").then((m) => new m.PLYExporter().parse(g, ok, { binary: true }))), glb: async () => new Promise((ok, no) => import("three/examples/jsm/exporters/GLTFExporter.js").then((m) => new m.GLTFExporter().parse(g, ok, no, { binary: true, animations: clips || [] }))), usdz: async () => new (await import("three/examples/jsm/exporters/USDZExporter.js")).USDZExporter().parseAsync(g) }[ext]; return new Blob([((await im!()) as BlobPart)], { type: ({ glb: "model/gltf-binary", stl: "model/stl", usdz: "model/vnd.usdz+zip" } as Record<string, string>)[ext] || "text/plain" }); },
    end() { this.measure(null); if (extra) extra.dispose(); }
  };
}
