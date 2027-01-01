/* Looking at a file: maps, sky pictures, drawings, fonts, books, mail, calendars, contacts, notebooks, archives, and text next to how it looks.
   open(host, blob, { kind, ext, name, compact, app }) -> a handle for the tools, with destroy(). text(host, text, { ext, app }) draws a text file. */

/** What a view may ask of the page around it. */
export interface ToolApp { toast: (words: string) => void; clean: (html: string) => string; download: (name: string, blob: Blob) => void; renderBlob: (host: Element | null, blob: Blob, name: string) => () => void }
type ToolContext = any;
export interface OState {
  H: Record<string, string>;
  type: string;
  kids: OState[];
  data: Uint8Array<ArrayBuffer>;
  name: string;
  id: string;
  text: () => string;
}
export interface NowState {
  files: { name: string; blob: Blob; id: string ; in?: boolean }[];
  H: Record<string, string>;
  html: string;
  text: string;
  F?: { name: string; blob: Blob; id: string; }[];
}

import { el, esc, rows, size, svg, tree, unzip } from "./tools.js";

export interface OpenField {
  names: Record<number, string>;
  chars: number[];
  em: number | null;
  glyphs: number | null;
  weight: number | null;
  vary: boolean;
  tables: Record<string, { at: number; z?: number; n: number }>;
  woff: boolean;
  kind: string;
}

export interface ViewsOpen {
  F: OpenField | null;
  family: string;
  chars: number[];
  text: () => string;
  state: { text: string; size: number };
  destroy(): void;
}

export interface ViewsOpen2 {
  title: string;
  by: string;
  lang: string;
  pub: string;
  date: string;
  parts: number;
  toc: string[][];
  go(h: any, id: any): void;
  set(n: any): void;
  state: { size: number; look: string };
  all(): Promise<HTMLElement[]>;
  destroy(): void;
}

export interface ViewsOpen3 {
  people: { tel: never[]; mail: never[]; adr: never[] }[];
  destroy(): void;
  events?: undefined;
  count?: undefined;
  now?: undefined;
}

export interface OpenNow {
  subject: string;
  from: string;
  to: string;
  files: { name: any; blob: Blob; id: any }[];
  H: unknown;
  html: string;
  text: string;
}

export interface ViewsOpen4 {
  list: { name: string; size: number; get: () => Promise<Blob> }[];
  folder: string;
  keep: (f: { get: () => any; name: string }) => Promise<any>;
  destroy(): void;
}

export interface ViewsMail {
  todo: boolean;
  all?: boolean;
  DTSTART?: any;
  DUE?: any;
  DTEND?: Date;
  SUMMARY?: string;
  LOCATION?: any;
  RRULE?: unknown;
  DESCRIPTION?: any;
}

export interface ViewsMail2 {
  tel: any[];
  mail: any[];
  adr: any[];
  name?: string;
  org?: string;
  title?: string;
  born?: string;
  note?: any;
  photo?: string;
}

const T = (b: BufferSource | undefined) => new TextDecoder().decode(b);
export async function open(host: HTMLElement, blob: File, o: { kind: string; ext: string; name: string; compact: boolean; app: ToolApp }) {
  const buf = await blob.arrayBuffer(), k = o.kind, two = async (m: Promise<any>) => { const h = await (await m).open(host, buf, o); if (h.draw === null) { table(host, (await import("./view-sky.js")).rows(buf, h.table, 1000)); } return h; };
  if (k === "map") return two(import("./view-map.js")); if (k === "sky") return two(import("./view-sky.js")); if (k === "draw") return two(import("./view-draw.js"));
  return ({ font, book, mail, nb, zip: archive } as Record<string, (host: HTMLElement, buf: ArrayBuffer, o: unknown) => Promise<{ destroy(): void }>>)[k](host, buf, o);
}
function table(host: HTMLElement, R: string[][]) { host.innerHTML = `<div class="fv-doc vw-t"><table><thead><tr>${(R[0] || []).map((c) => `<th>${esc(c)}</th>`).join("")}</tr></thead><tbody>${R.slice(1, 3001).map((r) => `<tr>${R[0].map((_, i) => `<td>${esc(r[i] ?? "")}</td>`).join("")}</tr>`).join("")}</tbody></table>${R.length > 3001 ? `<p>${(R.length - 3001).toLocaleString()} more rows</p>` : ""}</div>`; }

/* ---------- fonts ---------- */
export async function sfnt(buf: any) { let v = new DataView(buf); const t = v.getUint32(0), W = t === 0x774f4646; if (t === 0x774f4632) return null; const n = v.getUint16(W ? 12 : 4), T1: Record<string, { at: number; z?: number; n: number }> = {}; for (let i = 0; i < n; i++) { const p = W ? 44 + i * 20 : 12 + i * 16, k = String.fromCharCode(...new Uint8Array((buf), p, 4)); T1[k] = W ? { at: v.getUint32(p + 4), z: v.getUint32(p + 8), n: v.getUint32(p + 12) } : { at: v.getUint32(p + 8), n: v.getUint32(p + 12) }; } const get = async (k: string) => { const x = T1[k]; if (!x) return null; let b = buf.slice(x.at, x.at + (x.z || x.n)); if (x.z && x.z < x.n) b = await new Response(new Blob([b]).stream().pipeThrough(new DecompressionStream("deflate"))).arrayBuffer(); return new DataView(b); };
  const N: Record<number, string> = {}, nm = await get("name"); if (nm) { const c = nm.getUint16(2), so = nm.getUint16(4); for (let i = 0; i < c; i++) { const p = 6 + i * 12, pl = nm.getUint16(p), id = nm.getUint16(p + 6), l = nm.getUint16(p + 8), o = nm.getUint16(p + 10) + so; if (N[id] && nm.getUint16(p + 4) !== 0x409) continue; const u = new Uint8Array(nm.buffer, nm.byteOffset + o, l); N[id] = pl === 1 ? String.fromCharCode(...u) : new TextDecoder("utf-16be").decode(u); } }
  const C = [], cm = await get("cmap"); if (cm) { let best = 0, f = 0; for (let i = 0; i < cm.getUint16(2); i++) { const o = cm.getUint32(4 + i * 8 + 4), q = cm.getUint16(o); if (q === 12 || (q === 4 && f !== 12)) { best = o; f = q; } } if (f === 4) { const s = cm.getUint16(best + 6) / 2; for (let i = 0; i < s; i++) { const e = cm.getUint16(best + 14 + i * 2), a = cm.getUint16(best + 16 + s * 2 + i * 2); for (let c = a; c <= e && c < 0xffff; c++) C.push(c); } } if (f === 12) for (let i = 0; i < cm.getUint32(best + 12); i++) { const a = cm.getUint32(best + 16 + i * 12), e = cm.getUint32(best + 20 + i * 12); for (let c = a; c <= e && C.length < 70000; c++) C.push(c); } }
  const hd = await get("head"), mx = await get("maxp"), os = await get("OS/2"); return { names: N, chars: C, em: hd && hd.getUint16(18), glyphs: mx && mx.getUint16(4), weight: os && os.getUint16(4), vary: !!T1.fvar, tables: T1, woff: W, kind: T1["CFF "] ? "OpenType (CFF)" : "TrueType" }; }
let nth = 0;
async function font(host: HTMLElement, buf: string | ArrayBuffer | ArrayBufferView<ArrayBuffer>, o: { name: string; compact: boolean; app: { toast: (a0: string) => any } }) {
  const id = "ff" + ++nth, f = new FontFace(id, buf); await f.load(); document.fonts.add(f); const F = await sfnt(buf).catch(() => null), S = { text: "", size: 44 }; let C = F ? F.chars.filter((c) => c > 32 && !(c >= 0x7f && c < 0xa0) && !(c >= 0xd800 && c < 0xf900)) : null; if (!C || !C.length) C = [...Array(94).keys()].map((i) => i + 33).concat([...Array(96).keys()].map((i) => i + 160));
  const km = C.some((c) => c >= 0x1780 && c < 0x17e0), say = km ? "ភាសាខ្មែរ The quick brown fox jumps over the lazy dog" : C.includes(97) ? "The quick brown fox jumps over the lazy dog" : String.fromCodePoint(...C.slice(0, 24)); host.innerHTML = `<div class="vw-f" style="--f:'${id}'"><h3>${esc((F && (F.names[4] || F.names[1])) || base(o.name))}</h3><p class="big" contenteditable="plaintext-only" spellcheck="false" aria-label="Your own text">${esc(say)}</p>${o.compact ? "" : `<div class="sz">${[14, 18, 24, 32, 48, 72].map((s) => `<p style="font-size:${s}px"><small>${s}</small>${esc(say)}</p>`).join("")}</div><div class="gl"></div>`}</div>`;
  const g = host.querySelector(".gl"); if (g) { let at = 0; const more = () => { g.insertAdjacentHTML("beforeend", C.slice(at, at + 400).map((c) => `<button type="button" data-c="${c}" title="U+${c.toString(16).toUpperCase().padStart(4, "0")}">${esc(String.fromCodePoint(c))}</button>`).join("")); at += 400; if (at < C.length) { const b = el("button", "mo", "Show more"); b.type = "button"; b.addEventListener("click", () => { b.remove(); more(); }); g.appendChild(b); } }; more(); g.addEventListener("click", (e) => { const b = (e.target as HTMLElement).closest("[data-c]"); if (b) navigator.clipboard.writeText(b.textContent).then(() => o.app.toast("Copied " + b.title)); }); } const big = host.querySelector(".big"); big.addEventListener("input", () => { host.querySelectorAll(".sz p").forEach((p) => { p.lastChild!.nodeValue = big.textContent; }); });
  return { F, family: id, chars: C, text: () => big.textContent, state: S, destroy() { document.fonts.delete(f); } };
}
/* ---------- books ---------- */
async function book(host: HTMLElement, buf: string | Blob | ArrayBuffer | Iterable<number> | ArrayBufferView<ArrayBuffer>, o: { name: any }) {
  const Z = await unzip(buf), get = (n: string) => Z.find((f) => f.name === n) || Z.find((f) => f.name.toLowerCase() === n.toLowerCase()), text = async (n: string | null) => (get(n!) ? (await get(n!)!.get()).text() : ""), X = (s: string, t: DOMParserSupportedType = "application/xml") => new DOMParser().parseFromString(s, t), opf = X(await text("META-INF/container.xml")).getElementsByTagNameNS("*", "rootfile")[0].getAttribute("full-path"), d = X(await text(opf)), join = (a: string | null, b: string | null) => decodeURIComponent(new URL(b!, "http://x/" + a).pathname.slice(1)), I: Record<string, any> = {}, urls: string[] = [], made: Record<string, string> = {}, q = (n: string) => (d.getElementsByTagNameNS("*", n)[0] || { textContent: "" }).textContent.trim();
  for (const i of d.getElementsByTagNameNS("*", "item")) I[i.getAttribute("id")!] = { h: join(opf, i.getAttribute("href")), t: i.getAttribute("media-type"), p: i.getAttribute("properties") || "" }; const P = [...d.getElementsByTagNameNS("*", "itemref")].map((r) => I[r.getAttribute("idref")!]).filter((x) => x && get(x.h)); if (!P.length) throw new Error("empty");
  const url = async (n: string) => { if (made[n]) return made[n]; const f = get(n); if (!f) return ""; const e = n.split(".").pop()!.toLowerCase(), t = ({ svg: "image/svg+xml", jpg: "image/jpeg", css: "text/css", ttf: "font/ttf", otf: "font/otf", woff: "font/woff", woff2: "font/woff2" } as Record<string, string>)[e] || "image/" + e; let b = await f.get(); if (e === "css") { let s = await b.text(); for (const m of [...s.matchAll(/url\(\s*['"]?([^'")]+)['"]?\s*\)/g)]) if (!/^(data|https?):/.test(m[1])) s = s.replace(m[0], `url("${await url(join(n, m[1]))}")`); b = new Blob([s]); } const u = URL.createObjectURL(new Blob([b], { type: t })); urls.push(u); return (made[n] = u); };
  const part = async (i: number, links = true) => { const n = P[i].h, x = X(await text(n), "text/html"); x.querySelectorAll("script,iframe,object,embed,base,meta[http-equiv]").forEach((e) => e.remove()); x.querySelectorAll("*").forEach((e) => { for (const a of [...e.attributes]) if (/^on/i.test(a.name) || (/href|src/i.test(a.name) && /^\s*javascript:/i.test(a.value))) e.removeAttribute(a.name); }); for (const e of x.querySelectorAll("img[src],image,link[rel=stylesheet][href]")) { const k = e.hasAttribute("src") ? "src" : e.hasAttribute("href") ? "href" : "xlink:href", v = e.getAttribute(k); if (v && !/^(data|https?):/.test(v)) e.setAttribute(k, await url(join(n, v))); } if (!links) x.querySelectorAll("a[href]").forEach((a) => { if (!/^https?:/.test(a.getAttribute("href")!)) a.replaceWith(...a.childNodes); }); return x; };
  let toc: string[][] = []; const nav = Object.values(I).find((i: any) => /\bnav\b/.test(i.p)), ncx = Object.values(I).find((i: any) => /ncx/.test(i.t)); if (nav) { const x = X(await text(nav.h), "text/html"), n = x.querySelector('nav[epub\\:type="toc"]') || x.querySelector("nav"); if (n) toc = [...n.querySelectorAll("a[href]")].map((a) => [a.textContent.trim(), join(nav.h, a.getAttribute("href")), (a.getAttribute("href")!.split("#")[1] || "")]); } if (!toc.length && ncx) toc = [...X(await text(ncx.h)).getElementsByTagNameNS("*", "navPoint")].map((p) => { const s = p.getElementsByTagNameNS("*", "content")[0].getAttribute("src"); return [p.getElementsByTagNameNS("*", "text")[0].textContent.trim(), join(ncx.h, s), s!.split("#")[1] || ""]; });
  host.innerHTML = `<div class="vw-b"><iframe title="${esc(q("title") || o.name)}" sandbox="allow-same-origin"></iframe><div class="nv"><button type="button" data-g="-1" aria-label="Back">${svg("back")}</button><span></span><button type="button" data-g="1" aria-label="Next">${svg("next")}</button></div></div>`; const fr = host.querySelector<HTMLIFrameElement>("iframe"), lab = host.querySelector(".nv span"); let at = 0, st = { size: 18, look: "" }, my = 0;
  const css = () => { const s = getComputedStyle(host), dk = parseInt((s.getPropertyValue("--bg").match(/\w\w/) || ["ff"])[0], 16) < 100; return `<style>html{background:${s.getPropertyValue("--bg")}}body{max-width:42em;margin:0 auto!important;padding:36px 24px 80px!important;font-size:${st.size}px;line-height:1.65;${dk ? "color:#e6e6e6!important;" : ""}${st.look ? `font-family:${st.look}!important;` : ""}}${dk ? "body *{color:inherit!important;background-color:transparent!important}a{color:#8ab4ff!important}" : ""}img,svg{max-width:100%;height:auto}</style>`; };
  const go = async (i: number, id?: string | undefined) => { const m = ++my; at = Math.max(0, Math.min(P.length - 1, i)); const x = await part(at); if (m !== my) return; x.head.insertAdjacentHTML("beforeend", css()); fr.onload = () => { const e = id && fr.contentDocument!.getElementById(id); if (e) e.scrollIntoView(); fr.contentDocument!.addEventListener("click", (v) => { const a = (v.target as HTMLElement).closest("a[href]"); if (!a) return; v.preventDefault(); const h = a.getAttribute("href"); if (/^https?:/.test(h!)) return void open_(h!); const [f, q1] = h!.split("#"), n = f ? join(P[at].h, f) : P[at].h, j = P.findIndex((p) => p.h === n); if (j >= 0) go(j, q1); }); fr.contentDocument!.addEventListener("keydown", keys); }; fr.srcdoc = "<!doctype html>" + x.documentElement.outerHTML; lab.textContent = `${at + 1} / ${P.length}`; }, open_ = (u: string) => window.open(u, "_blank", "noopener"), keys = (e: KeyboardEvent) => { if (e.key === "ArrowRight" || e.key === "PageDown" && e.altKey) go(at + 1); if (e.key === "ArrowLeft") go(at - 1); }; host.addEventListener("click", (e) => { const b = (e.target as HTMLElement).closest("[data-g]"); if (b) go(at + +b.dataset.g!); }); await go(0);
  return { title: q("title"), by: q("creator"), lang: q("language"), pub: q("publisher"), date: q("date"), parts: P.length, toc, go(h: any, id: string | undefined) { const j = P.findIndex((p) => p.h === h); if (j >= 0) go(j, id); }, set(n: any) { Object.assign(st, n); go(at); }, state: st, async all() { const L = []; for (let i = 0; i < P.length; i++) { const x = await part(i, false); x.querySelectorAll("style,link,title").forEach((e) => e.remove()); L.push(x.body); } return L; }, destroy() { my++; urls.forEach((u) => URL.revokeObjectURL(u)); } };
}
/* ---------- mail, calendars and contacts ---------- */
const words = (s: string) => s.replace(/=\?([^?]+)\?([BQ])\?([^?]*)\?=(\s+(?==\?))?/gi, (_, c, e, t) => { try { return new TextDecoder(c).decode(e.toUpperCase() === "B" ? b64(t) : qp(t.replace(/_/g, " "))); } catch { return t; } }), b64 = (s: string) => Uint8Array.from(atob(s.replace(/[^A-Za-z0-9+/]/g, "")), (c) => c.charCodeAt(0)), qp = (s: string) => { s = s.replace(/=\r?\n/g, ""); const o = []; for (let i = 0; i < s.length; i++) if (s[i] === "=" && /^[0-9a-f]{2}$/i.test(s.slice(i + 1, i + 3))) { o.push(parseInt(s.slice(i + 1, i + 3), 16)); i += 2; } else o.push(s.charCodeAt(i) & 255); return Uint8Array.from(o); };
function mime(s: string) { const i = /\r?\n\r?\n/.exec(s), hd = (i ? s.slice(0, i.index) : s).replace(/\r?\n[ \t]+/g, " "), body = i ? s.slice(i.index + i[0].length) : "", H: Record<string, string> = {}; hd.split(/\r?\n/).forEach((l) => { const m = /^([\w-]+):\s*(.*)$/.exec(l); if (m && !H[m[1].toLowerCase()]) H[m[1].toLowerCase()] = m[2]; }); const ct = H["content-type"] || "text/plain", p = (n: string, v = ct) => { const m = new RegExp(n + '\\*?=(?:"([^"]*)"|([^;\\s]*))', "i").exec(v); return m ? m[1] ?? m[2] : ""; }, type = ct.split(";")[0].trim().toLowerCase(), o: OState = { H, type, kids: [] } as unknown as OState; if (/^multipart\//.test(type) && p("boundary")) { const b = "--" + p("boundary"); o.kids = body.split(new RegExp("(?:^|\\r?\\n)" + b.replace(/[.*+?^${}()|[\]\\]/g, "\\$&") + "(?:--)?[ \\t]*(?=\\r?\\n|$)")).slice(1).map((x) => x.replace(/^\r?\n/, "")).filter((x) => x.trim()).map(mime); } else { const e = (H["content-transfer-encoding"] || "").toLowerCase(); o.data = e === "base64" ? b64(body) : e === "quoted-printable" ? qp(body) : Uint8Array.from(body, (c) => c.charCodeAt(0) & 255); o.name = words(p("filename", H["content-disposition"] || "") || p("name")); o.id = (H["content-id"] || "").replace(/[<>]/g, ""); o.text = () => { try { return new TextDecoder(p("charset") || "utf-8").decode(o.data); } catch { return T(o.data); } }; } return o; }
const lines = (s: string) => s.replace(/\r?\n[ \t]/g, "").split(/\r?\n/).map((l) => { const m = /^([\w-]+)((?:;(?:[^":;]|"[^"]*")*)*):(.*)$/.exec(l.replace(/^item\d+\./i, "")); return m ? [m[1].toUpperCase(), m[2].slice(1), m[3].replace(/\\n/gi, "\n").replace(/\\([,;\\])/g, "$1")] : null; }).filter(Boolean), day = (v: string) => { const m: any = /^(\d{4})(\d\d)(\d\d)(?:T(\d\d)(\d\d)(\d\d)?(Z)?)?/.exec(v || ""); return m ? (m[4] ? (m[7] ? new Date(Date.UTC(+m[1], m[2] - 1, +m[3], +m[4], +m[5])) : new Date(+m[1], (m[2] as number) - 1, +m[3], +m[4], +m[5])) : new Date(+m[1], (m[2] as number) - 1, +m[3])) : null; };
async function mail(host: HTMLElement, buf: BufferSource | undefined, o: ToolContext) {
  if (/^(ics|ical)$/.test(o.ext)) { const E = []; let e: any = null; for (const [k, p, v] of lines(T(buf)) as string[][]) { if (k === "BEGIN" && /^V(EVENT|TODO)$/.test(v)) e = { todo: v === "VTODO" } as ViewsMail; else if (k === "END" && e && /^V(EVENT|TODO)$/.test(v)) { E.push(e); e = null; } else if (e) { if (k === "DTSTART" || k === "DTEND" || k === "DUE") { e[k] = day(v); if (/VALUE=DATE(?!-)/.test(p) || /^\d{8}$/.test(v)) e.all = true; } else if (!(e as Record<string, any>)[k]) (e as Record<string, any>)[k] = v; } } E.sort((a, b) => (a.DTSTART || a.DUE || 0) - (b.DTSTART || b.DUE || 0)); let last = ""; const now = Date.now(), t = (d: Date) => d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" }); host.innerHTML = `<div class="fv-doc vw-c">${E.map((x) => { const d = x.DTSTART || x.DUE, h = d ? d.toLocaleDateString(undefined, { weekday: "long", year: "numeric", month: "long", day: "numeric" }) : "No date", s = h === last ? "" : `<h3>${h}</h3>`; last = h; return `${s}<article${d && +(x.DTEND || d) < now ? ' class="past"' : ""}><time>${x.all || !d ? "All day" : t(d) + (x.DTEND ? " – " + t(x.DTEND) : "")}</time><div><b>${esc(x.SUMMARY || "Untitled")}</b>${x.LOCATION ? `<p>${esc(x.LOCATION)}</p>` : ""}${x.RRULE ? "<p>Repeats</p>" : ""}${x.DESCRIPTION ? `<p class="d">${esc(x.DESCRIPTION)}</p>` : ""}</div></article>`; }).join("") || "<p>There is nothing in this calendar.</p>"}</div>`; return { events: E, destroy() {} }; }
  if (o.ext === "vcf") { const C = []; let c = null; for (const [k, p, v] of lines(T(buf)) as string[][]) { if (k === "BEGIN") c = { tel: [], mail: [], adr: [] } as ViewsMail2; else if (k === "END" && c) { C.push(c); c = null; } else if (c) { const q = /QUOTED-PRINTABLE/i.test(p) ? T(qp(v)) : v; if (k === "FN") c.name = q; if (k === "N" && !c.name) c.name = q.split(";").slice(0, 2).reverse().join(" ").trim(); if (k === "TEL") c.tel.push(q); if (k === "EMAIL") c.mail.push(q); if (k === "ORG") c.org = q.split(";").filter(Boolean).join(", "); if (k === "TITLE") c.title = q; if (k === "ADR") c.adr.push(q.split(";").filter(Boolean).join(", ")); if (k === "BDAY") c.born = q; if (k === "NOTE") c.note = q; if (k === "PHOTO") c.photo = /^data:image\//.test(q) ? q : /ENCODING=(b|BASE64)/i.test(p) ? "data:image/jpeg;base64," + q.replace(/[^A-Za-z0-9+/=]/g, "") : ""; } } C.sort((a, b) => (a.name || "").localeCompare(b.name || "")); host.innerHTML = `<div class="fv-doc vw-p">${C.map((x) => `<article>${x.photo ? `<img src="${esc(x.photo)}" alt="">` : `<i>${esc((x.name || "?").trim()[0].toUpperCase())}</i>`}<div><b>${esc(x.name || "No name")}</b>${[x.title, x.org].filter(Boolean).length ? `<p>${esc([x.title, x.org].filter(Boolean).join(", "))}</p>` : ""}${x.tel.map((t) => `<a href="tel:${esc(t)}">${esc(t)}</a>`).join("")}${x.mail.map((t) => `<a href="mailto:${esc(t)}">${esc(t)}</a>`).join("")}${x.adr.map((t) => `<p>${esc(t)}</p>`).join("")}</div></article>`).join("")}</div>`; return { people: C, destroy() {} }; }
  let raw = new TextDecoder("latin1").decode(buf), box = [raw]; if (o.ext === "mbox") box = raw.split(/(?:^|\r?\n)From [^\n]*\n/).filter((x) => x.trim()); const urls: string[] = [], M = box.map(mime), read = (m: OState) => { const F = [], out = { html: "", text: "" }; (function go(x) { if (x.kids.length) return x.kids.forEach(go); const at = /attachment/i.test(x.H["content-disposition"] || ""); if (!at && x.type === "text/html" && !out.html) out.html = x.text(); else if (!at && x.type === "text/plain" && !out.text) out.text = x.text(); else F.push({ name: x.name || (x.type.split("/")[1] || "file"), blob: new Blob([x.data], { type: x.type }), id: x.id }); })(m); return { ...out, files: F, H: m.H }; }; let now: NowState = null!;
  const show = (i: number) => { now = read(M[i]); const d = new DOMParser().parseFromString(now.html || `<pre style="white-space:pre-wrap;font:inherit">${esc(now.text)}</pre>`, "text/html"); d.querySelectorAll("script,iframe,object,embed,base,meta,link,form").forEach((e) => e.remove()); let far = 0; d.querySelectorAll("*").forEach((e) => { for (const a of [...e.attributes]) if (/^on/i.test(a.name)) e.removeAttribute(a.name); if (e.getAttribute("src")) { const s = e.getAttribute("src"); if (/^cid:/i.test(s!)) { const f = now.files.find((x) => x.id === s!.slice(4)); if (f) { const u = URL.createObjectURL(f.blob); urls.push(u); e.setAttribute("src", u); f.in = true; } } else if (!/^data:image/.test(s!)) { far++; e.removeAttribute("src"); } } e.removeAttribute("srcset"); e.removeAttribute("background"); if (/url\(/i.test(e.getAttribute("style") || "")) e.setAttribute("style", e.getAttribute("style")!.replace(/url\([^)]*\)/gi, "none")); }); d.querySelectorAll("style").forEach((s) => { s.textContent = s.textContent.replace(/url\([^)]*\)|@import[^;]*;/gi, ""); }); d.querySelectorAll<HTMLAnchorElement>("a[href]").forEach((a) => { if (/^(https?|mailto):/i.test(a.getAttribute("href")!)) { a.target = "_blank"; a.rel = "noopener noreferrer"; } else a.removeAttribute("href"); });
    const h = (k: string) => esc(words(now.H[k] || "")), when = new Date(now.H.date), F = now.files.filter((f) => !f.in); host.innerHTML = `<div class="vw-m">${M.length > 1 ? `<nav>${M.map((m, j) => `<button type="button" data-m="${j}" class="${j === i ? "on" : ""}"><b>${esc(words(m.H.subject || "No subject"))}</b><small>${esc(words(m.H.from || "").replace(/<.*/, ""))}</small></button>`).join("")}</nav>` : ""}<div class="vw-mm"><header><h3>${h("subject") || "No subject"}</h3><p><b>${h("from")}</b>${now.H.date && !Number.isNaN(+when) ? `<time>${when.toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" })}</time>` : ""}</p>${now.H.to ? `<p>To ${h("to")}</p>` : ""}${now.H.cc ? `<p>Cc ${h("cc")}</p>` : ""}${F.length ? `<div class="at">${F.map((f, j) => `<button type="button" data-f="${j}">${svg("clip")}${esc(f.name)} <small>${size(f.blob.size)}</small></button>`).join("")}</div>` : ""}${far ? `<p class="far">Pictures from the internet are not shown, so the sender can’t see that you opened this.</p>` : ""}</header><iframe title="Message" sandbox="allow-popups allow-popups-to-escape-sandbox" srcdoc="${esc('<!doctype html><style>body{font:15px/1.6 system-ui;margin:18px 22px;overflow-wrap:break-word}img{max-width:100%}</style>' + d.documentElement.outerHTML)}"></iframe></div></div>`; now.F = F; }; show(0); host.addEventListener("click", (e) => { const m = (e.target as HTMLElement).closest("[data-m]"), f = (e.target as HTMLElement).closest("[data-f]"); if (m) show(+m.dataset.m!); if (f) (o.app.download)(now.F![+f.dataset.f!].name, now.F![+f.dataset.f!].blob); }); return { count: M.length, now: () => ({ ...now, subject: words(now.H.subject || ""), from: words(now.H.from || ""), to: words(now.H.to || "") }), destroy() { urls.forEach((u) => URL.revokeObjectURL(u)); } };
}
/* ---------- notebooks ---------- */
const J = (x: unknown[]) => (Array.isArray(x) ? x.join("") : String(x ?? ""));
export function cells(j: { cells: any; worksheets: { cells: any }[]; metadata: any }) { const L = j.cells || (j.worksheets && j.worksheets[0].cells) || []; return { lang: ((j.metadata || {}).kernelspec || {}).language || ((j.metadata || {}).language_info || {}).name || "python", L: L.map((c: { cell_type: string; source: any; input: number; execution_count: unknown; prompt_number: unknown; outputs: any }) => ({ t: c.cell_type, s: J(c.source ?? c.input), n: c.execution_count ?? c.prompt_number, out: (c.outputs || []).map((o: { data: any; output_type: string; text: any[]; name: string; traceback: any }) => { const d = o.data || o; if (o.output_type === "stream") return { text: J(o.text), err: o.name === "stderr" }; if (o.output_type === "error" || o.output_type === "pyerr") return { text: J((o.traceback || []).join("\n")).replace(/\u001b\[[\d;]*m/g, ""), err: true }; const p = d["image/png"] || d.png, q = d["image/jpeg"] || d.jpeg, v = d["image/svg+xml"] || d.svg, h = d["text/html"] || d.html, l = d["text/latex"] || d.latex; if (p || q) return { img: `data:image/${p ? "png" : "jpeg"};base64,${J(p || q).replace(/\s/g, "")}` }; if (v) return { img: "data:image/svg+xml;charset=utf-8," + encodeURIComponent(J(v)) }; if (h) return { html: J(h) }; if (l) return { tex: J(l) }; return { text: J(d["text/plain"] || d.text) }; }) })) }; }
async function nb(host: HTMLElement, buf: BufferSource | undefined, o: ToolContext) { const N = cells(JSON.parse(T(buf))), { html, fill, colour, langId } = await import("./md.js"), id = langId(N.lang) || "py"; host.innerHTML = `<div class="fv-doc vw-n md-v">${N.L.map((c: { t: string; s: string; n: any; out: { img: any; html: any; tex: string; err: number; text: any }[] }) => (c.t === "markdown" ? `<section class="md">${html(c.s).html}</section>` : c.t === "code" ? `<section><div class="in"><small>${c.n ?? ""}</small><pre>${colour(id, c.s)}</pre></div>${c.out.map((x) => (x.img ? `<img src="${esc(x.img)}" alt="">` : x.html ? `<div class="ht">${(o.app.clean)(x.html)}</div>` : x.tex ? `<div class="md">${html(x.tex).html}</div>` : `<pre class="out${x.err ? " err" : ""}">${esc(x.text)}</pre>`)).join("")}</section>` : `<section><pre>${esc(c.s)}</pre></section>`)).join("")}</div>`; await fill(host, { dark: document.documentElement.dataset.theme === "dark" }); return { N, destroy() {} }; }
/* ---------- archives ---------- */
export async function entries(buf: any, ext: any) { const u = new Uint8Array(buf); if (u[0] === 0x1f && u[1] === 0x8b) { const b = await new Response(new Blob([(buf as BlobPart)]).stream().pipeThrough(new DecompressionStream("gzip"))).arrayBuffer(), L = tar(b); return L.length ? L : [{ name: "", size: b.byteLength, get: async () => new Blob([b]) }]; } if (u[0] === 0x50 && u[1] === 0x4b) return (await unzip(buf)).filter((f) => !/\/$/.test(f.name)); return tar(buf); void ext; }
function tar(b: ArrayBuffer) { const u = new Uint8Array((b)), D = new TextDecoder(), s = (p: number, n: number) => D.decode(u.subarray(p, p + n)).replace(/\0.*$/s, ""), L: { name: string; size: number; get: () => Promise<Blob> }[] = []; let p = 0, long = ""; if (s(257, 5) !== "ustar") return L; while (p + 512 <= u.length && u[p]) { const n = parseInt(s(p + 124, 12).trim(), 8) || 0, t = String.fromCharCode(u[p + 156]), a = p + 512; if (t === "L") long = s(a, n); else if (t === "x") { const m = /\d+ path=([^\n]*)\n/.exec(D.decode(u.subarray(a, a + n))); if (m) long = m[1]; } else { if (t === "0" || t === "\0") { const pre = s(p + 345, 155), nm = long || (pre ? pre + "/" : "") + s(p, 100); L.push({ name: nm, size: n, get: async () => new Blob([u.subarray(a, a + n)]) }); } long = ""; } p = a + Math.ceil(n / 512) * 512; } return L; }
async function archive(host: HTMLElement, buf: BlobPart, o: { ext: any; name: string; app: ToolApp }) {
  const L = (await entries(buf, o.ext)).filter((f) => !/(^|\/)(__MACOSX\/|\.DS_Store)/.test(f.name)); L.forEach((f) => { if (!f.name) f.name = o.name.replace(/\.t?gz$/i, "") || "file"; }); const tree: any = {}; for (const f of L) { let t = tree; const p = f.name.split("/"); p.slice(0, -1).forEach((d) => { t = (t[d + "/"] = (t as Record<string, any>)[d + "/"] || {}); }); (t as Record<string, any>)[p[p.length - 1]] = f; } const draw = (t: any, d: number) => Object.entries(t).sort((a, b) => (/\/$/.test(b[0]) as unknown as number) - (/\/$/.test(a[0]) as unknown as number) || a[0].localeCompare(b[0], undefined, { numeric: true })).map(([k, f]): any => (/\/$/.test(k) ? `<details${d < 1 || L.length < 40 ? " open" : ""}><summary>${svg("folder")}${esc(k.slice(0, -1))}</summary>${draw(f, d + 1)}</details>` : `<button type="button" data-n="${L.indexOf(f as ({ name: string; size: number; get: () => Promise<Blob>; }))}"><i>${svg("file")}</i><span>${esc(k)}</span><small>${size((f as HTMLInputElement).size)}</small></button>`)).join("");
  host.innerHTML = `<div class="vw-z">${draw(tree, 0) || "<p>This archive is empty.</p>"}</div>`; host.addEventListener("click", (e) => { const b = (e.target as HTMLElement).closest<HTMLElement>("[data-n]"); if (b) peek(L[+b.dataset.n!]); });
  let kill: (() => void) = null!; const peek = async (f: { name: string; size: number; get: () => Promise<Blob> }) => { const b = await f.get(), n = f.name.split("/").pop(), d = el("div", "vw-peek"); d.innerHTML = `<header><b>${esc(n)}</b><button type="button" aria-label="Close">${svg("x")}</button></header><div class="fv-body"></div>`; host.appendChild(d); d.querySelector("button").addEventListener("click", end); d.tabIndex = -1; d.focus(); d.addEventListener("keydown", (e) => { if (e.key === "Escape") { e.stopPropagation(); end(); } }); kill = o.app.renderBlob(d.querySelector(".fv-body"), b, n!); }, end = () => { if (kill) kill(); kill = null!; const d = host.querySelector(".vw-peek"); if (d) d.remove(); };
  const h = { list: L, folder: "", destroy() { if (kill) kill(); } }; return h;
}
/* ---------- a text file as it looks when it is done ---------- */
export async function text(host: HTMLElement, t: string, o: { ext: string; dark: boolean }) {
  const e = o.ext;
  if (e === "csv" || e === "tsv") return table(host, rows(t, e === "tsv" ? "\t" : ""));
  if (e === "mmd" || e === "mermaid") { const d = el("div", "vw-dg"); d.innerHTML = await (await import("./mermaid.js")).svg(t, o.dark); return host.replaceChildren(d); }
  if (/^html?$|^xhtml$/.test(e)) { const f = el("iframe", "vw-h"); f.title = "Preview"; f.sandbox.add("allow-popups"); f.srcdoc = t; return host.replaceChildren(f); }
  const j = e === "json" ? JSON.parse(t) : t.split("\n").filter((l) => l.trim()).map((l) => JSON.parse(l)), d = el("div", "vw-j"); d.appendChild(tree("", j)); host.replaceChildren(d);
}
