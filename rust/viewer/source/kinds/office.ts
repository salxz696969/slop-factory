/* Office and archive previews for the notes app. Everything runs in the browser; nothing is uploaded. */

export interface OState {
  f?: string;
  b: number;
  i: number;
  u: number;
  k: number;
  c: string;
  fs: number;
}
export interface OState2 {
  b: number;
  i: number;
  u: number;
  k: number;
  c: string;
  fs: number;
}
export interface SState {
  n: string;
  hide: number;
  cells: (number | Record<string, any>)[][];
  widths: (number | OState | null)[][];
  heights: number[][];
  mg: number[][];
  dv: OState3[];
  cf: OState4[];
  rows: number;
  cols: number;
  fr: number;
  fc: number;
  grid: number;
  flt: string;
  c: string;
}
export interface OPSState {
  between: string;
  notBetween: string;
  equal: string;
  notEqual: string;
  greaterThan: string;
  lessThan: string;
  greaterThanOrEqual: string;
  lessThanOrEqual: string;
}
export interface OState3 {
  r: string;
  no: number;
  say: string;
  t: string;
  o: string[];
  from: string;
  op: string;
  a: string;
  b: string;
}
export interface OState4 {
  r: string;
  s?: {  };
  p?: number;
  op: string;
  a: string;
  b: string;
  cs?: string[];
}

import mammoth from "mammoth/mammoth.browser.js";
import * as XLSX from "xlsx";
import JSZip from "jszip";

const MATH_MARK = /\ue000(\d+)\ue001/g, NARY: Record<string, string> = { "∑": "\\sum", "∏": "\\prod", "∫": "\\int", "∬": "\\iint", "∭": "\\iiint", "∮": "\\oint", "⋃": "\\bigcup", "⋂": "\\bigcap" }, HATS: Record<string, string> = { "\u0302": "\\hat", "\u0303": "\\tilde", "\u0304": "\\bar", "\u0305": "\\overline", "\u0307": "\\dot", "\u0308": "\\ddot", "\u20d7": "\\vec" };
/** a Word equation as TeX */
export function texOf(n: Element): string {
  const kid = (e: Element, k: string) => [...e.children].find((c) => c.localName === k), all = (e: Element) => [...e.children].map(texOf).join(""), g = (k: string, e = n) => { const c = kid(e, k); return c ? all(c) : ""; }, prop = (k: string) => { const p = kid(n, n.localName + "Pr"), c = p && kid(p, k); return c ? c.getAttribute("m:val") ?? "" : null; }, fence = (c: string) => (c ? c.replace(/[{}]/g, "\\$&") : ".");
  switch (n.localName) {
    case "r": { const p = kid(n, "rPr"), plain = p && (kid(p, "nor") || [...p.children].some((c) => c.localName === "sty" && c.getAttribute("m:val") === "p")), t = [...n.children].filter((c) => c.localName === "t").map((c) => c.textContent).join("").normalize("NFKC").replace(/[\\{}%&#$_^~]/g, (c) => (c === "\\" ? "\\backslash " : c === "^" || c === "~" ? `\\text{\\${c}{}}` : "\\" + c)); return plain && /[a-z]{2}/i.test(t) ? `\\text{${t}}` : t; }
    case "f": return prop("type") === "lin" ? `${g("num")}/${g("den")}` : `\\frac{${g("num")}}{${g("den")}}`;
    case "sSup": return `{${g("e")}}^{${g("sup")}}`;
    case "sSub": return `{${g("e")}}_{${g("sub")}}`;
    case "sSubSup": return `{${g("e")}}_{${g("sub")}}^{${g("sup")}}`;
    case "sPre": return `{}_{${g("sub")}}^{${g("sup")}}{${g("e")}}`;
    case "rad": return g("deg") ? `\\sqrt[${g("deg")}]{${g("e")}}` : `\\sqrt{${g("e")}}`;
    case "nary": { const c = prop("chr") || "∫"; return `${NARY[c] || c}${g("sub") ? `_{${g("sub")}}` : ""}${g("sup") ? `^{${g("sup")}}` : ""}{${g("e")}}`; }
    case "d": return `\\left${fence(prop("begChr") ?? "(")}${[...n.children].filter((c) => c.localName === "e").map(all).join(prop("sepChr") || "|")}\\right${fence(prop("endChr") ?? ")")}`;
    case "func": { const f = g("fName"), k = /^\\text\{(sin|cos|tan|cot|sec|csc|log|ln|lim|exp|min|max|det|sinh|cosh|tanh)\}(.*)$/s.exec(f) || /^\{\\text\{(lim|max|min|log)\}\}(.*)$/s.exec(f); return `${k ? "\\" + k[1] + k[2] : f}{${g("e")}}`; }
    case "limLow": return /lim|max|min/.test(g("e")) ? `{${g("e")}}_{${g("lim")}}` : `\\underset{${g("lim")}}{${g("e")}}`;
    case "limUpp": return `\\overset{${g("lim")}}{${g("e")}}`;
    case "acc": return `${HATS[prop("chr") || "\u0302"] || "\\hat"}{${g("e")}}`;
    case "bar": return `${prop("pos") === "top" ? "\\overline" : "\\underline"}{${g("e")}}`;
    case "m": return `\\begin{matrix}${[...n.children].filter((c) => c.localName === "mr").map((r) => [...r.children].map(all).join(" & ")).join(" \\\\ ")}\\end{matrix}`;
    case "eqArr": return `\\begin{aligned}${[...n.children].filter((c) => c.localName === "e").map(all).join(" \\\\ ")}\\end{aligned}`;
  }
  return /Pr$/.test(n.localName) ? "" : all(n);
}
/* Word: .docx to HTML (the notes sanitiser cleans it before it is shown) */
export async function docx(buf: ArrayBuffer) {
  const eq: string[] = []; let from = buf;
  try {
    const zip = await JSZip.loadAsync(buf), f = zip.file("word/document.xml"), x = f ? await f.async("string") : "";
    if (/<m:oMath\b|<mc:Choice\b/.test(x)) {
      const d = new DOMParser().parseFromString(x, "application/xml"), W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main", span = (e: Element, block: boolean) => { const t = texOf(e).trim(), r = d.createElementNS(W, "w:r"), w = d.createElementNS(W, "w:t"); w.textContent = `\ue000${eq.push(t ? `<span class="math"${block ? ' data-block="1"' : ""} data-tex="${t.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;")}"></span>` : "") - 1}\ue001`; r.appendChild(w); return r; };
      for (const p of [...d.getElementsByTagName("m:oMathPara")]) p.replaceWith(...[...p.children].filter((c) => c.localName === "oMath").map((c) => span(c, true)));
      for (const m of [...d.getElementsByTagName("m:oMath")]) m.replaceWith(span(m, false));
      for (const a of [...d.getElementsByTagName("mc:AlternateContent")]) { const box = a.getElementsByTagName("mc:Choice")[0]?.getElementsByTagName("w:txbxContent")[0]; let p: Element | null = a; while (p && p.localName !== "p") p = p.parentElement; if (!box || !p || a.getElementsByTagName("mc:Fallback")[0]?.getElementsByTagName("w:t").length) continue; let at: Element = p; const M = (p as any).__at as Element | undefined; if (M) at = M; for (const q of [...box.children]) { at.after(q); at = q; } (p as any).__at = at; }
      if (!d.querySelector("parsererror")) { zip.file("word/document.xml", new XMLSerializer().serializeToString(d)); from = await zip.generateAsync({ type: "arraybuffer" }); }
    }
  } catch (e) { console.warn(e); eq.length = 0; from = buf; }
  const r = await mammoth.convertToHtml({ arrayBuffer: from }, { styleMap: ["u => u"] });
  return eq.length ? r.value.replace(MATH_MARK, (_: string, i: string) => eq[+i]) : r.value;
}

/* Spreadsheets: xlsx, xls, ods, csv, numbers. Returns [{ name, html }] with the first 2000 rows of each sheet */
export function sheets(buf: any) {
  const wb = XLSX.read(buf, { type: "array", cellDates: true, dateNF: "yyyy-mm-dd", sheetRows: 2000 });
  return wb.SheetNames.map((n) => ({ name: n, html: XLSX.utils.sheet_to_html(wb.Sheets[n], { header: "", footer: "" }) }));
}

/* The same, as plain rows for the tools of a file */
export function rowsOf(buf: ArrayBuffer) { const wb = XLSX.read(buf, { type: "array", cellDates: true, dateNF: "yyyy-mm-dd" }); for (const n of wb.SheetNames) for (const c of Object.values(wb.Sheets[n]) as any[]) if (c && c.t === "e") { c.v = c.w || "#ERROR!"; c.t = "s"; } return wb.SheetNames.map((n) => ({ name: n, rows: XLSX.utils.sheet_to_json(wb.Sheets[n], { header: 1, raw: false, defval: "", blankrows: false }) })); }

/* PowerPoint: the text and pictures of each slide, in order */
export async function slides(buf: ArrayBuffer) {
  const zip = await JSZip.loadAsync(buf);
  const names = Object.keys(zip.files).filter((f) => /^ppt\/slides\/slide\d+\.xml$/.test(f)).sort((a, b) => +a.match(/\d+/)![0] - +b.match(/\d+/)![0]);
  const out = [];
  for (const f of names) {
    const xml = await zip.file(f)!.async("string");
    const doc = new DOMParser().parseFromString(xml, "application/xml");
    const paras = [...doc.getElementsByTagName("a:p")].map((p) => [...p.getElementsByTagName("a:t")].map((t) => t.textContent).join("")).filter((t) => t.trim());
    const rels = zip.file(f.replace("slides/", "slides/_rels/") + ".rels");
    const imgs = [];
    if (rels) {
      const rx = new DOMParser().parseFromString(await rels.async("string"), "application/xml");
      for (const r of rx.getElementsByTagName("Relationship")) {
        const t = r.getAttribute("Target") || "";
        if (!/\.(png|jpe?g|gif|webp|bmp|svg)$/i.test(t)) continue;
        const p = new URL(t, "http://x/ppt/slides/").pathname.slice(1);
        const file = zip.file(p); if (!file) continue;
        const ext = t.split(".").pop()!.toLowerCase();
        imgs.push(URL.createObjectURL(new Blob([await file.async("arraybuffer")], { type: ext === "svg" ? "image/svg+xml" : "image/" + (ext === "jpg" ? "jpeg" : ext) })));
      }
    }
    out.push({ texts: paras, images: imgs.slice(0, 4) });
  }
  return out;
}

/* Zip archives: the list of files inside */
export async function zipList(buf: ArrayBuffer) {
  const zip = await JSZip.loadAsync(buf);
  return Object.values(zip.files).filter((f) => !f.dir).map((f) => ({ name: f.name, size: (f as any)._data && (f as any)._data.uncompressedSize || 0, date: f.date }));
}

/* Spreadsheets again, this time to go on working in (src/frontend/features/sheet/sheet-files.ts): the cells with their formulas, and from .xlsx also how it all looks,
   which SheetJS leaves out. Returns { names: [{ n, r }], sheets: [{ n, hide, c, rows, cols, fr, fc, grid, cells: [[row, col, { v | f, nf, l, n, s }]], widths, heights, mg, flt, dv, cf }] } */
const MAX_R = 20000, MAX_C = 300;
const INDEXED = "000000 ffffff ff0000 00ff00 0000ff ffff00 ff00ff 00ffff 000000 ffffff ff0000 00ff00 0000ff ffff00 ff00ff 00ffff 800000 008000 000080 808000 800080 008080 c0c0c0 808080 9999ff 993366 ffffcc ccffff 660066 ff8080 0066cc ccccff 000080 ff00ff ffff00 00ffff 800080 800000 008080 0000ff 00ccff ccffff ccffcc ffff99 99ccff ff99cc cc99ff ffcc99 3366ff 33cccc 99cc00 ffcc00 ff9900 ff6600 666699 969696 003366 339966 003300 333300 993300 993366 333399 333333".split(" ");
const xmlOf = (s: string) => new DOMParser().parseFromString(s, "application/xml"), kids = (e: HTMLElement, n: string) => (e ? [...e.children].filter((x) => x.localName === n) : []), kid = (e: HTMLElement, n: string) => kids(e, n)[0], att = (e: HTMLElement, n: string) => (e ? e.getAttribute(n) : null);
function tinted(hex: string, t: number) {
  if (!t) return "#" + hex; const c = [0, 2, 4].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255), hi = Math.max(...c), lo = Math.min(...c), l = (hi + lo) / 2, d = hi - lo, L = t < 0 ? l * (1 + t) : l + (1 - l) * t;
  let h = 0; const s = d ? d / (1 - Math.abs(2 * l - 1)) : 0; if (d) h = hi === c[0] ? ((c[1] - c[2]) / d + 6) % 6 : hi === c[1] ? (c[2] - c[0]) / d + 2 : (c[0] - c[1]) / d + 4;
  const C = (1 - Math.abs(2 * L - 1)) * s, x = C * (1 - Math.abs((h % 2) - 1)), m = L - C / 2, r = [[C, x, 0], [x, C, 0], [0, C, x], [0, x, C], [x, 0, C], [C, 0, x]][Math.floor(h) % 6]; return "#" + r.map((v) => Math.round(Math.min(1, Math.max(0, v + m)) * 255).toString(16).padStart(2, "0")).join("");
}
async function looks(zip: JSZip) {
  const text = (f: string) => (zip.file(f) ? zip.file(f)!.async("string") : Promise.resolve("")), sty = await text("xl/styles.xml"), th = await text("xl/theme/theme1.xml"); if (!sty) return { at: () => null, dxf: () => ({}) };
  const T: string[] = []; if (th) { const cs = xmlOf(th).getElementsByTagNameNS("*", "clrScheme")[0]; if (cs) for (const e of cs.children) { const c = e.firstElementChild; T.push((att(c as HTMLElement, "lastClr") || att(c as HTMLElement, "val") || "000000").toLowerCase()); } [T[0], T[1], T[2], T[3]] = [T[1], T[0], T[3], T[2]]; }
  const color = (e: HTMLElement) => { if (!e || att(e, "auto")) return ""; const rgb = att(e, "rgb"), t = att(e, "theme"), i = att(e, "indexed"), k = +(att(e, "tint") || 0); if (rgb && /^[0-9a-f]{6,8}$/i.test(rgb)) return tinted(rgb.slice(-6).toLowerCase(), k); if (t !== null && T[+t]) return tinted(T[+t], k); if (i !== null && INDEXED[+i]) return "#" + INDEXED[+i]; return ""; };
  const d = xmlOf(sty).documentElement, on = (e: HTMLElement) => !!e && att(e, "val") !== "0" && att(e, "val") !== "false" && att(e, "val") !== "none";
  const font = (e: HTMLElement) => { const o = {} as OState; if (!e) return o; if (on(kid(e, "b") as HTMLElement)) o.b = 1; if (on(kid(e, "i") as HTMLElement)) o.i = 1; if (on(kid(e, "u") as HTMLElement)) o.u = 1; if (on(kid(e, "strike") as HTMLElement)) o.k = 1; const c = color(kid(e, "color") as HTMLElement), z = Math.round(+att(kid(e, "sz") as HTMLElement, "val")!); if (c && c !== "#000000") o.c = c; if (z >= 5 && z <= 96) o.fs = z; return o; };
  const fill = (e: HTMLElement, dxf?: boolean) => { const p = kid(e, "patternFill"), g = kid(e, "gradientFill"); if (g) { const c = color(kid(kid(g as HTMLElement, "stop") as HTMLElement, "color") as HTMLElement); return c ? { f: c } : {}; } if (!p || (att(p as HTMLElement, "patternType") || "") === "none") return {}; const c = dxf ? color(kid(p as HTMLElement, "bgColor") as HTMLElement) || color(kid(p as HTMLElement, "fgColor") as HTMLElement) : color(kid(p as HTMLElement, "fgColor") as HTMLElement); return c && c !== "#ffffff" ? { f: c } : {}; };
  const KIND: Record<string, number> = { thin: 1, hair: 4, medium: 2, thick: 3, dotted: 4, dashed: 5, double: 6, mediumDashed: 5, dashDot: 5, mediumDashDot: 5, dashDotDot: 5, mediumDashDotDot: 5, slantDashDot: 5 };
  const border = (e: HTMLElement) => { const o: Record<string, unknown[]> = {}; for (const [k, n] of [["bt", "top"], ["br", "right"], ["bb", "bottom"], ["bl", "left"]]) { const b = kid(e, n), s = b && KIND[att(b as HTMLElement, "style")!]; if (s) o[k] = [s, color(kid(b as HTMLElement, "color") as HTMLElement) || "#000000"]; } return o; };
  const F = kids(kid(d, "fonts") as HTMLElement, "font").map(font as unknown as ((value: Element, index: number, array: Element[]) => OState2)), L = kids(kid(d, "fills") as HTMLElement, "fill").map((e) => fill(e as HTMLElement)), Bd = kids(kid(d, "borders") as HTMLElement, "border").map(border as any), base = (F[0] || {}).fs || 11;
  const X = kids(kid(d, "cellXfs") as HTMLElement, "xf").map((x) => { const o: any = { ...F[+att(x as HTMLElement, "fontId")!], ...L[+att(x as HTMLElement, "fillId")!], ...(Bd as {}[])[+att(x as HTMLElement, "borderId")!] } as { f?: string }, a = kid(x as HTMLElement, "alignment"); if (o.fs === base || !o.fs) delete o.fs; else o.fs = Math.max(5, Math.round(o.fs * 10 / base)); if (a) { const h = att(a as HTMLElement, "horizontal"), v = att(a as HTMLElement, "vertical"), i = +(att(a as HTMLElement, "indent") || 0); if (/^(left|center|right)$/.test(h!)) o.a = h![0]; else if (h === "centerContinuous") o.a = "c"; if (v === "top") o.va = "t"; if (v === "center") o.va = "m"; if (/^(1|true)$/.test(att(a as HTMLElement, "wrapText")!)) o.w = 1; if (i) o.ind = Math.min(12, i); } return o; });
  const D = kids(kid(d, "dxfs") as HTMLElement, "dxf").map((x) => { const o: any = { ...font(kid(x as HTMLElement, "font") as HTMLElement), ...fill(kid(x as HTMLElement, "fill") as HTMLElement, true) }; delete o.fs; return o; }); return { at: (i: number) => X[i] || null, dxf: (i: number) => D[i] || {}, color };
}
export async function book(buf: ArrayBuffer) {
  const wb = XLSX.read(buf, { type: "array", cellDates: false, cellNF: true, cellFormula: true, cellHTML: false, sheetRows: MAX_R }), out: { names: { n: string; r: string }[]; sheets: SState[] } = { names: [], sheets: [] }, head = new Uint8Array(buf.slice(0, 4)); let zip = null, sty = null, files: Record<string, any> = {};
  if (head[0] === 0x50 && head[1] === 0x4b) try { zip = await JSZip.loadAsync(buf); if (!zip.file("xl/workbook.xml")) zip = null; } catch { zip = null; }
  if (zip) { sty = await looks(zip); const rel: Record<string, string> = {}, base = (t: string) => (t[0] === "/" ? t.slice(1) : "xl/" + t); const rx = zip.file("xl/_rels/workbook.xml.rels"); if (rx) for (const r of xmlOf(await rx.async("string")).getElementsByTagNameNS("*", "Relationship")) rel[att(r as HTMLElement, "Id")!] = base(att(r as HTMLElement, "Target") || ""); for (const s of xmlOf(await zip.file("xl/workbook.xml")!.async("string")).getElementsByTagNameNS("*", "sheet")) files[att(s as HTMLElement, "name")!] = rel[(s.getAttributeNS("http://schemas.openxmlformats.org/officeDocument/2006/relationships", "id") || att(s as HTMLElement, "r:id"))!]; }
  for (const n of (wb.Workbook && wb.Workbook.Names) || []) if (n.Name && n.Ref && !/^_xlnm|^_/.test(n.Name) && !(n as any).Hidden && n.Sheet == null) out.names.push({ n: n.Name, r: n.Ref });
  for (let q = 0; q < wb.SheetNames.length && q < 60; q++) {
    const n = wb.SheetNames[q], ws = wb.Sheets[n], vis = wb.Workbook && wb.Workbook.Sheets && wb.Workbook.Sheets[q]; if (!ws || ws["!type"] === "chart") continue; const S: SState = { n, hide: vis && vis.Hidden ? 1 : 0, cells: [], widths: [], heights: [], mg: [], dv: [], cf: [], rows: 0, cols: 0, fr: 0, fc: 0, grid: 1 } as unknown as SState, at: Record<number, Record<string, any>> = {}; out.sheets.push(S);
    const cell = (r: number, c: number) => { if (r >= MAX_R || c >= MAX_C) return {}; const k = r * 512 + c; if (!at[k]) { at[k] = {}; S.cells.push([r, c, at[k]]); S.rows = Math.max(S.rows, r + 1); S.cols = Math.max(S.cols, c + 1); } return at[k]; };
    for (const a of Object.keys(ws)) {
      if (a[0] === "!") continue; const p = XLSX.utils.decode_cell(a), c = ws[a]; if (p.c >= MAX_C || p.r >= MAX_R) continue; const inner = c.F && XLSX.utils.decode_range(c.F), top = !inner || (inner.s.r === p.r && inner.s.c === p.c); if (c.t === "z" && !c.f && !c.l && !(c.c && c.c.length)) continue; const o = cell(p.r, p.c); if (!top) continue;
      if (c.f) o.f = c.f; else if (c.t === "n" || c.t === "b") o.v = c.v; else if (c.t === "s") o.v = String(c.v).replace(/\r\n?/g, "\n"); else if (c.t === "d") { o.v = XLSX.SSF ? (((new Date(c.v)) as unknown as number) - Date.UTC(1899, 11, 30)) / 864e5 : String(c.w || ""); } else if (c.t === "e") o.v = String(c.w || "#N/A"); if (c.z && c.z !== "General") o.nf = String(c.z); if (c.l && c.l.Target) o.l = String(c.l.Target); if (c.c && c.c.length) o.n = c.c.map((x: { t: string }) => String(x.t || "").trim()).join("\n");
    }
    (ws["!merges"] || []).forEach((m) => { if (m.e.r < MAX_R && m.e.c < MAX_C) S.mg.push([m.s.r, m.s.c, m.e.r, m.e.c]); }); if (ws["!autofilter"]) S.flt = ws["!autofilter"].ref;
    if (!zip || !files[n] || !zip.file(files[n])) { (ws["!cols"] || []).forEach((c, i) => { if (c && i < MAX_C && (c.wpx || c.hidden)) S.widths.push([i, Math.round(c.wpx!) || 0, c.hidden ? 1 : 0]); }); (ws["!rows"] || []).forEach((r, i) => { if (r && (r.hpx || r.hidden)) S.heights.push([i, Math.round(r.hpx!) || 0, r.hidden ? 1 : 0]); }); continue; }
    /* .xlsx: the look comes from the file itself */
    const d = xmlOf(await zip.file(files[n])!.async("string")).documentElement, px = (w: number) => Math.round(w * 7 + 5), sv = kid(kid(d, "sheetViews") as HTMLElement, "sheetView"), pane = kid(sv as HTMLElement, "pane"), pr = kid(d, "sheetPr"), tab = pr && sty!.color!(kid(pr as HTMLElement, "tabColor") as HTMLElement); if (tab) S.c = tab;
    if (att(sv as HTMLElement, "showGridLines") === "0") S.grid = 0; if (pane && /^frozen/.test(att(pane as HTMLElement, "state") || "")) { S.fr = Math.min(60, Math.round(+att(pane as HTMLElement, "ySplit")! || 0)); S.fc = Math.min(26, Math.round(+att(pane as HTMLElement, "xSplit")! || 0)); }
    for (const c of kids(kid(d, "cols") as HTMLElement, "col")) { const a = +att(c as HTMLElement, "min")! - 1, b = Math.min(+att(c as HTMLElement, "max")! - 1, MAX_C - 1), w = +att(c as HTMLElement, "width")!, hid = /^(1|true)$/.test(att(c as HTMLElement, "hidden")!), s = sty!.at(+att(c as HTMLElement, "style")!); for (let i = a; i <= b && (b - a < 60 || i < 60); i++) S.widths.push([i, w ? px(w) : 0, hid ? 1 : 0, s && Object.keys(s).length ? s : null]); }
    const mg: Record<number, number> = {}; S.mg.forEach((m) => { mg[m[0] * 512 + m[1]] = 1; });
    for (const r of kids(kid(d, "sheetData") as HTMLElement, "row")) { const i = +att(r as HTMLElement, "r")! - 1, h = +att(r as HTMLElement, "ht")!, hid = /^(1|true)$/.test(att(r as HTMLElement, "hidden")!); if (i >= MAX_R) break; if ((h && att(r as HTMLElement, "customHeight")) || hid) S.heights.push([i, h ? Math.round(h / 0.75) : 0, hid ? 1 : 0]); for (const c of r.children) { const s = sty!.at(+att(c as HTMLElement, "s")!); if (!s || !Object.keys(s).length) continue; const p = XLSX.utils.decode_cell(att(c as HTMLElement, "r")!); if (p.c < MAX_C) cell(p.r, p.c).s = s; } }
    const OPS: Record<string, string> = { between: "bt", notBetween: "nb", equal: "eq", notEqual: "ne", greaterThan: "gt", lessThan: "lt", greaterThanOrEqual: "ge", lessThanOrEqual: "le" }, val = (e: HTMLElement) => (e ? e.textContent.trim() : "");
    for (const v of kids(kid(d, "dataValidations") as HTMLElement, "dataValidation")) { const t = att(v as HTMLElement, "type"), a = val(kid(v as HTMLElement, "formula1") as HTMLElement), b = val(kid(v as HTMLElement, "formula2") as HTMLElement), op = OPS[att(v as HTMLElement, "operator") || "between"], o: OState3 = { r: att(v as HTMLElement, "sqref") || "", no: /^(1|true)$/.test(att(v as HTMLElement, "showErrorMessage")!) && !att(v as HTMLElement, "errorStyle") ? 1 : 0, say: att(v as HTMLElement, "error") || "" } as OState3; if (t === "list") { o.t = "list"; if (/^"/.test(a)) o.o = a.slice(1, -1).split(",").map((x) => x.trim()).filter(Boolean); else o.from = a; } else if (t === "custom") { o.t = "fx"; o.op = "fx"; o.a = "=" + a; } else if (/^(whole|decimal|date|time)$/.test(t!)) { o.t = t === "whole" || t === "decimal" ? "num" : "date"; if (!/^-?[\d.]+$/.test(a)) continue; o.op = op; o.a = a; if (b) o.b = b; } else continue; S.dv.push(o); }
    for (const g of kids(d, "conditionalFormatting")) for (const c of kids(g as HTMLElement, "cfRule")) { const t = att(c as HTMLElement, "type"), F1 = kids(c as HTMLElement, "formula").map(val as unknown as ((value: Element, index: number, array: Element[]) => string)), o: OState4 = { r: att(g as HTMLElement, "sqref") || "", s: sty!.dxf(+att(c as HTMLElement, "dxfId")!), p: +att(c as HTMLElement, "priority")! || 0 } as unknown as OState3, cs = (e: HTMLElement) => kids(e, "color").map((x) => sty!.color!(x as HTMLElement)).filter(Boolean), plain = (x: string) => (/^"[^"]*"$/.test(x) ? x.slice(1, -1) : /^-?[\d.]+%?$/.test(x) ? x : null);
      if (t === "cellIs") { const a = plain(F1[0] || ""), b = F1[1] === undefined ? "" : plain(F1[1]); if (a === null || b === null) { const f = ({ gt: ">", lt: "<", ge: ">=", le: "<=", eq: "=", ne: "<>" } as Record<string, string>)[OPS[att(c as HTMLElement, "operator")!]]; if (!f) continue; o.op = "fx"; o.a = "=" + (o.r.split(/[: ]/)[0]) + f + F1[0]; } else { o.op = OPS[att(c as HTMLElement, "operator")!]; o.a = a; o.b = b; } } else if (t === "expression") { o.op = "fx"; o.a = "=" + F1[0]; } else if (/^(containsText|notContainsText|beginsWith|endsWith)$/.test(t!)) { o.op = ({ containsText: "has", notContainsText: "no", beginsWith: "st", endsWith: "en" } as Record<string, string>)[t!]; o.a = att(c as HTMLElement, "text") || ""; } else if (t === "duplicateValues") o.op = "dup"; else if (t === "uniqueValues") o.op = "uni"; else if (t === "top10") { if (/^(1|true)$/.test(att(c as HTMLElement, "percent")!)) continue; o.op = att(c as HTMLElement, "bottom") === "1" ? "bot" : "top"; o.a = att(c as HTMLElement, "rank") || "10"; } else if (t === "aboveAverage") o.op = att(c as HTMLElement, "aboveAverage") === "0" ? "blw" : "avg"; else if (t === "containsBlanks") o.op = "em"; else if (t === "notContainsBlanks") o.op = "nem"; else if (t === "containsErrors") o.op = "err"; else if (t === "colorScale") { o.op = "scale"; o.cs = cs(kid(c as HTMLElement, "colorScale") as HTMLElement); if (o.cs.length < 2) continue; } else if (t === "dataBar") { o.op = "bar"; o.cs = cs(kid(c as HTMLElement, "dataBar") as HTMLElement).slice(0, 1); if (!o.cs.length) continue; } else continue; S.cf.push(o); }
    S.cf.sort((a, b) => a.p! - b.p!);
  }
  return out;
}
