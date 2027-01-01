/* Sky pictures: FITS files, read here. parse(buf) -> parts, open(host, buf, o) -> the handle the tools use */

export interface READState {
  "8": (string | number)[];
  "16": (string | number)[];
  "32": (string | number)[];
  "64": (string | number)[];
  "-32": (string | number)[];
  "-64": (string | number)[];
}
export interface TState {
  L: number;
  X: number;
  B: number;
  I: number;
  J: number;
  K: number;
  A: number;
  E: number;
  D: number;
  C: number;
  M: number;
  P: number;
  Q: number;
}
export interface GState {
  B: (p: number) => number;
  I: (p: number) => number;
  J: (p: number) => number;
  K: (p: number) => number;
  E: (p: number) => number;
  D: (p: number) => number;
  L: (p: number) => "true" | "false";
}
export interface MAPSState {
  gray: (string | string[])[];
  heat: (string | string[])[];
  viridis: (string | string[])[];
  inferno: (string | string[])[];
  cool: (string | string[])[];
  plasma: (string | string[])[];
}
export interface SCState {
  linear: (x: number) => any;
  log: (x: number) => number;
  sqrt: (x: number) => number;
  square: (x: number) => number;
  asinh: (x: number) => number;
}

import { board, css } from "./board.js";

export interface PlaneHost {
  H: (string | number | boolean)[][];
  K: Record<string, string | number | boolean>;
  A: (string | number | boolean)[];
  at: number;
  size: number;
  kind: string;
  name: string;
}

export function parse(buf: any) {
  const u = new Uint8Array(buf), D = new TextDecoder("latin1"), out = []; let p = 0; if (D.decode(u.subarray(0, 6)) !== "SIMPLE") throw new Error("not fits");
  while (p + 2880 <= u.length) { const H = [], K: Record<string, string | number | boolean> = {}; let end = false; while (!end && p + 2880 <= u.length) { for (let i = 0; i < 36; i++) { const l = D.decode(u.subarray(p + i * 80, p + i * 80 + 80)), k = l.slice(0, 8).trim(); if (k === "END") { end = true; break; } if (!l.trim()) continue; let v: string | number | boolean = "", c = ""; if (l.slice(8, 10) === "= ") { const r = l.slice(10), m = /^\s*'((?:[^']|'')*)'\s*(?:\/\s*(.*))?$/.exec(r) || null; if (m) { v = m[1].replace(/''/g, "'").trimEnd(); c = m[2] || ""; } else { const q = r.split("/"); v = q[0].trim(); c = q.slice(1).join("/").trim(); v = v === "T" ? true : v === "F" ? false : v !== "" && !Number.isNaN(+v.replace("D", "E")) ? +v.replace("D", "E") : v; } } else c = l.slice(8).trim(); H.push([k, v, c.trim()]); if (!(k in K)) K[k] = v; } p += 2880; } if (!end) break; const n: any = K.NAXIS || 0, A: any = [...Array(n).keys()].map((i) => K["NAXIS" + (i + 1)]), size = n ? Math.abs(K.BITPIX as number) / 8 * ((K.GCOUNT || 1) as number) * (((K.PCOUNT || 0)) + A.reduce((a: number, b: number) => a * (b as number), 1)) : 0; out.push({ H, K, A, at: p, size, kind: K.XTENSION === "BINTABLE" ? "table" : K.XTENSION === "TABLE" ? "text" : n > 1 && A[0] && A[1] ? "image" : "head", name: String(K.EXTNAME || (out.length ? "Part " + (out.length + 1) : "Main")) }); p += Math.ceil(size / 2880) * 2880; } return out;
}
const READ: any = { 8: ["getUint8", 1], 16: ["getInt16", 2], 32: ["getInt32", 4], 64: ["getBigInt64", 8], "-32": ["getFloat32", 4], "-64": ["getFloat64", 8] };
function plane(buf: any, h: PlaneHost | undefined, z: number) { const [w, t] = h!.A, n = (w as number) * (t as number), [f, s] = READ[h!.K.BITPIX as string], v: any = new DataView(buf, h!.at + z * n * s), o = new Float32Array(n), a: any = h!.K.BZERO || 0, b: any = h!.K.BSCALE ?? 1, bl = h!.K.BLANK; for (let i = 0; i < n; i++) { const x = Number(v[f](i * s)); o[i] = bl !== undefined && x === bl ? NaN : x * b + a; } return o; }
export function rows(buf: ArrayBuffer, h: any, max = 1e9) { const T: any = { L: 1, X: 0, B: 1, I: 2, J: 4, K: 8, A: 1, E: 4, D: 8, C: 8, M: 16, P: 8, Q: 16 }, C = [], D = new TextDecoder("latin1"); let off = 0; for (let i = 1; i <= h.K.TFIELDS; i++) { const m = /^\s*(\d*)([A-Z])/.exec(h.K["TFORM" + i]) || [0, "1", "A"], n = m[1] === "" ? 1 : +m[1], t = m[2]; C.push({ n: String(h.K["TTYPE" + i] || "col" + i), u: h.K["TUNIT" + i] || "", c: n, t, off, z: h.K["TZERO" + i] || 0, s: h.K["TSCAL" + i] ?? 1 }); off += t === "X" ? Math.ceil(n / 8) : n * T[t]; } const v = new DataView(buf), G: any = { B: (p: number) => v.getUint8(p), I: (p: number) => v.getInt16(p), J: (p: number) => v.getInt32(p), K: (p: number) => Number(v.getBigInt64(p)), E: (p: number) => +v.getFloat32(p).toPrecision(7), D: (p: number) => v.getFloat64(p), L: (p: number) => (v.getUint8(p) === 84 ? "true" : "false") }, R = [C.map((c) => c.n + (c.u ? ` (${c.u})` : ""))]; for (let r = 0; r < Math.min(max, h.A[1]); r++) { const b = h.at + r * h.A[0]; R.push(C.map((c) => { if (c.t === "A") return D.decode(new Uint8Array(buf, b + c.off, c.c)).replace(/\0.*$/, "").trim(); if (!G[c.t]) return "…"; const x = [...Array(Math.min(c.c, 12)).keys()].map((i) => { const q = (G as Record<string, any>)[c.t](b + c.off + i * (T as Record<string, number>)[c.t]); return typeof q === "number" ? q * c.s + c.z : q; }); return c.c === 1 ? x[0] : x.join(" ") + (c.c > 12 ? " …" : ""); })); } return R; }
export const MAPS: any = { gray: ["Grey", ["#000", "#fff"]], heat: ["Heat", ["#000", "#7a0010", "#e2400a", "#ffb000", "#ffffe0"]], viridis: ["Viridis", ["#440154", "#3b528b", "#21918c", "#5ec962", "#fde725"]], inferno: ["Inferno", ["#000004", "#57106e", "#bc3754", "#f98e09", "#fcffa4"]], cool: ["Cool", ["#000510", "#0a2a6b", "#1a78c2", "#7fd6f2", "#ffffff"]], plasma: ["Plasma", ["#0d0887", "#7e03a8", "#cc4778", "#f89540", "#f0f921"]] }; const LUT: Record<string, Uint8Array<ArrayBuffer>> = {}; const lut = (k: string) => { if (LUT[k]) return LUT[k]; const C = MAPS[k][1].map((c: string) => { c = c.slice(1); if (c.length === 3) c = [...c].map((x) => x + x).join(""); return [0, 2, 4].map((i) => parseInt(c.slice(i, i + 2), 16)); }), o = new Uint8Array(768); for (let i = 0; i < 256; i++) { const t = i / 255 * (C.length - 1), a = Math.min(C.length - 2, Math.floor(t)), f = t - a; for (let j = 0; j < 3; j++) o[i * 3 + j] = Math.round(C[a][j] + (C[a + 1][j] - C[a][j]) * f); } return (LUT[k] = o); };
/* the levels that show faint things: the slope of the sorted values around their middle (the usual "zscale" idea) */
function good(a: Float32Array<ArrayBuffer>) { const s = [], st = Math.max(1, Math.floor(a.length / 20000)); for (let i = 0; i < a.length; i += st) if (Number.isFinite(a[i])) s.push(a[i]); s.sort((x, y) => x - y); const n = s.length; if (!n) return { lo: 0, hi: 1, s: [0, 1] }; const m = s[n >> 1], q = s.map((x) => Math.abs(x - m)).sort((x, y) => x - y)[n >> 1] * 1.4826 || (s[n - 1] - s[0]) / 100 || 1; return { lo: Math.max(s[0], m - 2.5 * q), hi: Math.min(s[n - 1], Math.max(m + 12 * q, s[Math.floor(n * .995)])), s }; }
const SC: any = { linear: (x: number) => x, log: (x: number) => Math.log1p(1000 * x) / Math.log(1001), sqrt: Math.sqrt, square: (x: number) => x * x, asinh: (x: number) => Math.asinh(x * 10) / Math.asinh(10) };
/* where in the sky a pixel is, for the common flat projection */
export function wcs(K: Record<string, string | number | boolean>) { if (!/RA/.test(((K.CTYPE1 || "") as string)) || !/DEC/.test(((K.CTYPE2 || "") as string))) return null; const r = Math.PI / 180, c = K.CROTA2 ? Math.cos((K.CROTA2 as number) * r) : 1, s = K.CROTA2 ? Math.sin((K.CROTA2 as number) * r) : 0, d1: any = K.CDELT1 ?? 1, d2: any = K.CDELT2 ?? 1, M: any = K.CD1_1 !== undefined || K.CD2_2 !== undefined ? [K.CD1_1 || 0, K.CD1_2 || 0, K.CD2_1 || 0, K.CD2_2 || 0] : K.PC1_1 !== undefined ? [(K.PC1_1 as number) * d1, ((K.PC1_2 || 0) as number) * (d1 as number), ((K.PC2_1 || 0) as number) * d2, ((K.PC2_2 ?? 1) as number) * (d2 as number)] : [(d1 as number) * c, -d2 * s, (d1 as number) * s, (d2 as number) * c]; return (x: number, y: number) => { const u = x - (K.CRPIX1 as number), v = y - (K.CRPIX2 as number), X = (M[0] * u + (M[1] as number) * v) * r, Y = ((M[2] as number) * u + (M[3] as number) * v) * r, a0 = (K.CRVAL1 as number) * r, d0 = (K.CRVAL2 as number) * r, t = Math.hypot(X, Y), b = Math.atan(t); if (!t) return [K.CRVAL1, K.CRVAL2]; const dec = Math.asin(Math.cos(b) * Math.sin(d0) + Y * Math.sin(b) * Math.cos(d0) / t), ra = a0 + Math.atan2(X * Math.sin(b), t * Math.cos(d0) * Math.cos(b) - Y * Math.sin(d0) * Math.sin(b)); return [((ra / r) % 360 + 360) % 360, dec / r]; }; }
const sexa = (v: any, h?: boolean) => { const n = h ? v / 15 : Math.abs(v as number), a = Math.floor(n), m = Math.floor((n - a) * 60), s = ((n - a) * 60 - m) * 60; return h ? `${a}h ${String(m).padStart(2, "0")}m ${s.toFixed(1).padStart(4, "0")}s` : `${(v as number) < 0 ? "−" : "+"}${a}° ${String(m).padStart(2, "0")}′ ${s.toFixed(0).padStart(2, "0")}″`; };
export async function open(host: HTMLElement, buf: any, o: { compact: boolean }) {
  const P = parse(buf); let h = P.find((x) => x.kind === "image"), z = 0, A: Float32Array<ArrayBuffer> = null!, L: { lo: number; hi: number; s: number[] } = null!, S = { scale: "asinh", map: "gray", lo: 0, hi: 1, inv: false }, c = document.createElement("canvas"), W: ((x: number, y: number) => (string | number | boolean)[]) = null!; if (!h) { const t = P.find((x) => x.kind === "table"); if (!t) throw Object.assign(new Error("empty"), { say: "This file has no picture in it." }); return { P, buf, table: t, draw: null }; }
  host.innerHTML = '<div class="bd-h bd-sky"><div class="bd-r" role="status"></div></div>'; const box = host.firstChild as HTMLElement, r = box.querySelector(".bd-r");
  const load = () => { A = plane(buf, h, z); L = good(A); S.lo = L.lo; S.hi = L.hi; W = wcs(h!.K)!; c.width = h!.A[0] as number; c.height = h!.A[1] as number; }, paint = () => { const [w, t] = h!.A, g = c.getContext("2d"), d = g!.createImageData(w, t), q = lut(S.map), f = SC[S.scale] || null, k = 1 / (S.hi - S.lo || 1); let eq = null; if (S.scale === "hist") { eq = (x: number) => { let a = 0, b = L.s.length; while (a < b) { const m = (a + b) >> 1; if (L.s[m] < x) a = m + 1; else b = m; } return a / L.s.length; }; } for (let y = 0; y < (t as number); y++) for (let x = 0; x < (w as number); x++) { const v = A[y * (w as number) + x], i = (((t as number) - 1 - y) * (w as number) + x) * 4; let n = Number.isFinite(v) ? (eq ? eq(v) : f(Math.max(0, Math.min(1, (v - S.lo) * k)))) : 0; if (S.inv) n = 1 - n; const j = Math.max(0, Math.min(255, Math.round(n * 255))) * 3; d.data[i] = q[j]; d.data[i + 1] = q[j + 1]; d.data[i + 2] = q[j + 2]; d.data[i + 3] = 255; } g!.putImageData(d, 0, 0); }; load(); paint();
  const B = board(box, { box: [0, 0, h.A[0], h.A[1]], max: 60, compact: o.compact, wheel: true, draw(g: CanvasRenderingContext2D, v: { k: number; x: number; y: number }) { g.imageSmoothingEnabled = v.k < 3; g.drawImage(c, v.x, v.y, c.width * v.k, c.height * v.k); }, over(x: number, y: number) { const [w, t] = h!.A, i = Math.floor(x), j = (t as number) - 1 - Math.floor(y); if (i < 0 || j < 0 || i >= (w as number) || j >= (t as number)) { r.textContent = ""; return; } const q = W && W(i + 1, j + 1); r.textContent = `${i + 1}, ${j + 1}   ${Number.isFinite(A[j * (w as number) + i]) ? +A[j * (w as number) + i].toPrecision(6) : "–"}${q ? `   ${sexa(q[0], true)}  ${sexa(q[1])}` : ""}`; } }); void css;
  return { P, buf, B, state: S, now: () => h, plane: () => z, data: () => A, canvas: () => c, set(n: any) { Object.assign(S, n); paint(); B.redraw(); }, auto() { S.lo = L.lo; S.hi = L.hi; paint(); B.redraw(); }, part(i: number, q = 0) { h = P[i]; z = q; load(); paint(); B.fit([0, 0, h.A[0], h.A[1]]); }, slice(q: number) { z = q; A = plane(buf, h, z); paint(); B.redraw(); }, stats() { let n = 0, m = 0, q = 0, lo = Infinity, hi = -Infinity; for (const x of A) if (Number.isFinite(x)) { n++; const d = x - m; m += d / n; q += d * (x - m); if (x < lo) lo = x; if (x > hi) hi = x; } return { n, mean: m, sd: Math.sqrt(q / Math.max(1, n - 1)), lo, hi, mid: L.s[L.s.length >> 1] }; }, hist(k = 120) { const a = L.s[Math.floor(L.s.length * .001)], b = L.s[Math.floor(L.s.length * .999)], H = new Array(k).fill(0); L.s.forEach((x) => { const i = Math.floor((x - a) / (b - a || 1) * k); if (i >= 0 && i < k) H[i]++; }); return { a, b, H }; }, destroy: B.destroy };
}
