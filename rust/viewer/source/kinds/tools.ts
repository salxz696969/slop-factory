/* Small things that the views share. */
const IC: Record<string, string> = {
  file: '<path d="M6 3.5h8l4 4v13H6zM14 3.5v4h4"/>',
  back: '<path d="M14.5 6l-6 6 6 6"/>',
  clip: '<path d="M19 11.5l-7.3 7.3a4.5 4.5 0 0 1-6.400-6.400L13 4.800a3 3 0 0 1 4.200 4.200l-7.5 7.5a1.5 1.5 0 0 1-2.100-2.100L14 8"/>',
  folder: '<path d="M3.5 7a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>',
  next: '<path d="M9 5l7 7-7 7"/>',
  x: '<path d="M6 6l12 12M18 6L6 18"/>',
};
const P = (d: string) => `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${d}</svg>`;
export const svg = (k: string) => P(IC[k] || "");
export const esc = (s: unknown) => String(s == null ? "" : s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
export const base = (n: string) => n.replace(/\.[^.]+$/, "");
export const el = <K extends keyof HTMLElementTagNameMap>(t: K, c?: string | null | false, h?: string | number | null) => { const e = document.createElement(t); if (c) e.className = c; if (h != null) e.innerHTML = h as string; return e; };
export const size = (n: number) => (n < 1024 ? n + " B" : n < 1048576 ? Math.round(n / 1024) + " KB" : n < 1073741824 ? (n / 1048576).toFixed(n < 10485760 ? 1 : 0) + " MB" : (n / 1073741824).toFixed(1) + " GB");
/** reads a zip: [{ name, size, get() -> Blob }] */
export async function unzip(buf: any) {
  const b = new Uint8Array(buf), v = new DataView(b.buffer, b.byteOffset, b.byteLength), T = new TextDecoder(); let e = b.length - 22; while (e >= 0 && v.getUint32(e, true) !== 0x06054b50) e--; if (e < 0) throw new Error("This zip can’t be read."); let p = v.getUint32(e + 16, true); const n = v.getUint16(e + 10, true), out = [];
  for (let i = 0; i < n && v.getUint32(p, true) === 0x02014b50; i++) { const how = v.getUint16(p + 10, true), cs = v.getUint32(p + 20, true), us = v.getUint32(p + 24, true), nl = v.getUint16(p + 28, true), at = v.getUint32(p + 42, true), name = T.decode(b.subarray(p + 46, p + 46 + nl)), lock = v.getUint16(p + 8, true) & 1; p += 46 + nl + v.getUint16(p + 30, true) + v.getUint16(p + 32, true); if (name.endsWith("/")) continue;
    out.push({ name, size: us, get: async () => { if (lock) throw new Error("This zip has a password."); const s = at + 30 + v.getUint16(at + 26, true) + v.getUint16(at + 28, true), d = b.subarray(s, s + cs); return how === 0 ? new Blob([d]) : new Response(new Blob([d]).stream().pipeThrough(new DecompressionStream("deflate-raw"))).blob(); } }); }
  return out;
}
/** the rows of a file with commas or tabs */
export function rows(t: string, sep?: string) { const o: any[][] = [[]]; let q = false, s = ""; sep = sep || (/^[^\n]*\t/.test(t) ? "\t" : /^[^\n,]*;/.test(t) ? ";" : ","); t = t.replace(/^\ufeff/, ""); for (let i = 0; i < t.length; i++) { const c = t[i]; if (q) { if (c === '"') { if (t[i + 1] === '"') { s += '"'; i++; } else q = false; } else s += c; } else if (c === '"' && !s) q = true; else if (c === sep) { o[o.length - 1].push(s); s = ""; } else if (c === "\n" || c === "\r") { if (c === "\r" && t[i + 1] === "\n") i++; o[o.length - 1].push(s); s = ""; o.push([]); } else s += c; } o[o.length - 1].push(s); return o.filter((r) => r.length > 1 || r[0]); }
/** a value as a tree that opens */
export function tree(k: string, v: ToolValues) { if (!v || typeof v !== "object") return el("p", "", `<b>${esc(k)}</b> <span class="${v === null ? "null" : typeof v}">${esc(JSON.stringify(v))}</span>`); const go = (n: string, x: {  }, open: boolean): any => { if (!x || typeof x !== "object") return tree(n, x); const E = Object.entries(x), d = el("details"); d.open = open; d.innerHTML = `<summary><b>${esc(n)}</b> <small>${Array.isArray(x) ? `[${E.length}]` : `{${E.length}}`}</small></summary>`; let done = false; const fill = () => { if (done) return; done = true; E.slice(0, 500).forEach(([q, y]) => d.appendChild(go(q, y, false))); if (E.length > 500) d.appendChild(el("p", "", `and ${E.length - 500} more`)); }; if (open) fill(); d.addEventListener("toggle", fill); return d; }; return go(k, v, true); }
