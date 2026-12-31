/* Markdown to HTML for .md files: headings, tables, task lists, footnotes, callouts, code with colours, maths ($…$), diagrams (```mermaid) and safe HTML.
   html(text) -> { html, title, heads: [{ n level, t text, id }], meta }. The maths and diagrams are places to fill: fill(root, doc) draws them. */

export interface LANGSState {
  python: string;
  py: string;
  javascript: string;
  js: string;
  jsx: string;
  mjs: string;
  typescript: string;
  ts: string;
  tsx: string;
  "c++": string;
  cc: string;
  hpp: string;
  h: string;
  csharp: string;
  "c#": string;
  bash: string;
  shell: string;
  zsh: string;
  console: string;
  golang: string;
  rs: string;
  rb: string;
  kt: string;
  yml: string;
  ps1: string;
  hs: string;
  ex: string;
  exs: string;
  erl: string;
  rkt: string;
  jl: string;
  pl: string;
  m: string;
  f90: string;
  asm: string;
  s: string;
  tex: string;
  objc: string;
  "objective-c": string;
  dockerfile: string;
  htm: string;
  vue: string;
  svelte: string;
  scss: string;
  less: string;
  fs: string;
  ml: string;
  clj: string;
  sol: string;
  v: string;
  sv: string;
  vhd: string;
  pas: string;
  cob: string;
  vb: string;
  text: string;
  txt: string;
  plain: string;
  svg: string;
}
export interface CALLState {
  note: string;
  tip: string;
  important: string;
  warning: string;
  caution: string;
}

const E = (s: unknown) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
export const LANGS: Record<string, string> = { python: "py", py: "py", javascript: "js", js: "js", jsx: "js", mjs: "js", typescript: "ts", ts: "ts", tsx: "ts", "c++": "cpp", cc: "cpp", hpp: "cpp", h: "c", csharp: "cs", "c#": "cs", bash: "sh", shell: "sh", zsh: "sh", console: "sh", golang: "go", rs: "rust", rb: "ruby", kt: "kotlin", yml: "yaml", ps1: "powershell", hs: "haskell", ex: "elixir", exs: "elixir", erl: "erlang", rkt: "racket", jl: "julia", pl: "perl", m: "matlab", f90: "fortran", asm: "asm", s: "asm", tex: "latex", objc: "objc", "objective-c": "objc", dockerfile: "docker", htm: "html", vue: "html", svelte: "html", scss: "css", less: "css", fs: "fsharp", ml: "ocaml", clj: "clojure", sol: "solidity", v: "verilog", sv: "verilog", vhd: "vhdl", pas: "pascal", cob: "cobol", vb: "vb", text: "text", txt: "text", plain: "text", svg: "xml" };
export const langId = (l: string) => { l = String(l || "").toLowerCase(); return LANGS[l] || ""; };
export const colour = (_lang: string, s: string) => E(s);
/* own words of HTML are allowed, but nothing that runs */
function safe(h: string) { const d = new DOMParser().parseFromString("<body>" + h + "</body>", "text/html"); d.querySelectorAll("script,style,iframe,object,embed,form,link,meta,base,svg script,foreignObject,template").forEach((x) => x.remove()); d.querySelectorAll("*").forEach((x) => { for (const a of [...x.attributes]) if (/^on/i.test(a.name) || (/^(href|src|xlink:href|action|formaction)$/i.test(a.name) && /^\s*(javascript|vbscript|data:text)/i.test(a.value))) x.removeAttribute(a.name); }); return d.body.innerHTML; }
export function html(md: string) {
  md = String(md).replace(/\r\n?/g, "\n").replace(/^\ufeff/, ""); const heads: { n: any; t: string; id: string }[] = [], used: Record<string, number> = {}, notes: Record<string, string> = {}, order: string[] = [], refs: Record<string, string> = {}, hold: string[] = []; let meta: Record<string, string> = {}, title = "";
  const fm = /^---\n([\s\S]*?)\n(?:---|\.\.\.)\n/.exec(md); if (fm && /^[\w-]+\s*:/m.test(fm[1])) { fm[1].split("\n").forEach((l) => { const m = /^([\w-]+)\s*:\s*(.*)$/.exec(l); if (m) meta[m[1].toLowerCase()] = m[2].replace(/^["']|["']$/g, ""); }); md = md.slice(fm[0].length); }
  const keep = (h: string) => { hold.push(h); return `\u0002${hold.length - 1}\u0003`; }, slug = (t: string) => { let s = t.toLowerCase().replace(/<[^>]+>/g, "").replace(/[^\p{L}\p{N}\p{M}\s-]/gu, "").trim().replace(/\s+/g, "-") || "part", b = s, i = 1; while (used[s]) s = b + "-" + i++; used[s] = 1; return s; };
  const math = (t: string, b?: boolean) => keep(`<span class="math" data-tex="${E(t.trim())}"${b ? ' data-block="1"' : ""}></span>`), href = (u: string) => { u = u.replace(/^<|>$/g, ""); return /^\s*(javascript|vbscript|data:(?!image\/))/i.test(u) ? "#" : E(u); };
  function inl(s: string) {
    s = s.replace(/\\([\\`*_{}[\]()#+\-.!|~$<>])/g, (_, c) => keep(E(c))).replace(/(`+)([\s\S]*?[^`])\1(?!`)/g, (_, q, c) => keep(`<code>${E(c.replace(/^ (.*) $/, "$1"))}</code>`)).replace(/\$\$([^$]+?)\$\$/g, (_, t) => math(t, true)).replace(/\\\((.+?)\\\)/g, (_, t) => math(t)).replace(/(^|[^\\$\w])\$(?=\S)([^$\n]*?[^\s\\$])\$(?![\d$])/g, (_, a, t) => a + math(t));
    s = s.replace(/<(https?:\/\/[^\s>]+|[\w.+-]+@[\w.-]+\.\w+)>/g, (_, u) => keep(`<a href="${E(/@/.test(u) && !/^http/.test(u) ? "mailto:" + u : u)}">${E(u)}</a>`)).replace(/<\/?[a-z][^<>]*>|<!--[\s\S]*?-->/gi, (h) => (h.startsWith("<!--") ? "" : keep(h))); s = s.replace(/&(?!#?\w+;)/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    s = s.replace(/!\[([^\]]*)\]\(\s*(<[^>]+>|[^\s)]+)(?:\s+["'(](.*?)["')])?\s*\)/g, (_, a, u, t) => keep(`<img src="${href(u)}" alt="${E(a)}"${t ? ` title="${E(t)}"` : ""}>`)).replace(/\[\^([^\]]+)\]/g, (m, k) => { if (!(k in notes)) return m; let n = order.indexOf(k); if (n < 0) n = order.push(k) - 1; return keep(`<sup class="fn"><a href="#fn-${n + 1}" id="fr-${n + 1}">${n + 1}</a></sup>`); });
    s = s.replace(/\[((?:[^[\]]|\[[^\]]*\])+)\]\(\s*(<[^>]+>|[^\s)]*(?:\([^\s)]*\)[^\s)]*)?)(?:\s+["'(](.*?)["')])?\s*\)/g, (_, a, u, t) => `${keep(`<a href="${href(u)}"${t ? ` title="${E(t)}"` : ""}>`)}${a}${keep("</a>")}`).replace(/\[([^\]]+)\](?:\[([^\]]*)\])?/g, (m, a, k) => { const r = refs[(k || a).toLowerCase()]; return r ? `${keep(`<a href="${href(r)}">`)}${a}${keep("</a>")}` : m; });
    s = s.replace(/(^|[\s(])(https?:\/\/[^\s<)\u0002]+[^\s<)\u0002.,;:!?'"])/g, (_, a, u) => a + keep(`<a href="${E(u)}">${E(u)}</a>`));
    s = s.replace(/(\*\*\*|___)(?=\S)([\s\S]*?\S)\1/g, "<strong><em>$2</em></strong>").replace(/\*\*(?=\S)([\s\S]*?\S)\*\*/g, "<strong>$1</strong>").replace(/(^|[^\w_])__(?=\S)([\s\S]*?\S)__(?![\w_])/g, "$1<strong>$2</strong>").replace(/\*(?=[^\s*])([^*]*?[^\s*])\*/g, "<em>$1</em>").replace(/(^|[^\w_])_(?=[^\s_])([^_]*?[^\s_])_(?![\w_])/g, "$1<em>$2</em>").replace(/~~(?=\S)([\s\S]*?\S)~~/g, "<del>$1</del>").replace(/==(?=\S)([\s\S]*?\S)==/g, "<mark>$1</mark>").replace(/\^([^\s^]+)\^/g, "<sup>$1</sup>").replace(/(^|[^~])~([^\s~]+)~(?!~)/g, "$1<sub>$2</sub>");
    return s.replace(/( {2,}|\\)\n/g, "<br>").replace(/:([a-z_]+):/g, (m, k) => ({ smile: "😄", rocket: "🚀", tada: "🎉", warning: "⚠️", white_check_mark: "✅", x: "❌", bulb: "💡", fire: "🔥", star: "⭐", heart: "❤️", thumbsup: "👍", eyes: "👀", memo: "📝", bug: "🐛", sparkles: "✨" } as Record<string, string>)[k] || m);
  }
  const LI = /^( *)([-*+]|\d{1,9}[.)])( +|$)(.*)$/, CALL: Record<string, string> = { note: "Note", tip: "Tip", important: "Important", warning: "Warning", caution: "Careful" };
  function blocks(L: any[], tight?: boolean): any {
    const out = []; let i = 0, para: string[] = []; const flush = () => { if (para.length) { const h = inl(para.join("\n")); out.push(tight ? h : `<p>${h}</p>`); para = []; } };
    while (i < L.length) {
      const ln = L[i], t = ln.trim(); let m; if (!t) { flush(); i++; continue; }
      if ((m = /^( {0,3})(`{3,}|~{3,})\s*([^\s`{]*)?.*$/.exec(ln))) { flush(); const f = m[2], c = []; i++; while (i < L.length && !(L[i].trim().startsWith(f) && /^[`~]+\s*$/.test(L[i].trim()))) c.push(L[i++].replace(new RegExp("^ {0," + m[1].length + "}"), "")); i++; const s = c.join("\n"), l = (m[3] || "").toLowerCase(); out.push(l === "mermaid" ? `<div class="dg" data-src="${E(s)}"></div>` : /^(math|latex-math)$/.test(l) ? `<p class="mb">${math(s, true)}</p>` : `<pre data-lang="${E(l)}"><code>${colour(langId(l), s)}</code></pre>`); continue; }
      if (/^\s*\$\$/.test(ln)) { flush(); let s = t.slice(2); i++; if (!/\$\$\s*$/.test(s)) { while (i < L.length && !/\$\$\s*$/.test(L[i])) s += "\n" + L[i++]; if (i < L.length) s += "\n" + L[i++]; } out.push(`<p class="mb">${math(s.replace(/\$\$\s*$/, ""), true)}</p>`); continue; }
      if (/^\s*\\\[/.test(ln)) { flush(); let s = t.slice(2); i++; while (!/\\\]\s*$/.test(s) && i < L.length) s += "\n" + L[i++]; out.push(`<p class="mb">${math(s.replace(/\\\]\s*$/, ""), true)}</p>`); continue; }
      if ((m = /^ {0,3}(#{1,6})\s+(.*?)\s*#*\s*$/.exec(ln)) || (para.length === 0 && i + 1 < L.length && /^ {0,3}(=+|-{2,})\s*$/.test(L[i + 1]) && !LI.test(ln) && !/^[>|]/.test(t) && (m = [0, L[i + 1].trim()[0] === "=" ? "#" : "##", t]) && ++i)) { flush(); const h = inl(m[2]), n = m[1].length, tx = m[2].replace(/[*_`~]|\[([^\]]*)\]\([^)]*\)/g, "$1").trim(), id = slug(tx); heads.push({ n, t: tx, id }); if (n === 1 && !title) title = tx; out.push(`<h${n} id="${id}">${h}</h${n}>`); i++; continue; }
      if (/^ {0,3}([-*_])(\s*\1){2,}\s*$/.test(ln)) { flush(); out.push("<hr>"); i++; continue; }
      if (/^\s*>/.test(ln)) { flush(); const q = []; while (i < L.length && (/^\s*>/.test(L[i]) || (L[i].trim() && q.length && q[q.length - 1].trim() && !/^\s*([-*+#`]|\d+\.)/.test(L[i])))) q.push(L[i++].replace(/^\s*>\s?/, "")); const c = /^\[!(\w+)\]\s*(.*)$/.exec(q[0].trim()); if (c && CALL[c[1].toLowerCase()]) { const k = c[1].toLowerCase(); out.push(`<div class="call c-${k}"><b>${E(c[2] || (CALL as Record<string, string>)[k])}</b>${blocks(q.slice(1))}</div>`); } else out.push(`<blockquote>${blocks(q)}</blockquote>`); continue; }
      if (/\|/.test(ln) && i + 1 < L.length && /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/.test(L[i + 1]) && /-/.test(L[i + 1]) && /\|/.test(L[i + 1] + ln)) { flush(); const cells = (r: string) => r.trim().replace(/^\||\|$/g, "").replace(/\\\|/g, "\u0004").split("|").map((c) => inl(c.trim().replace(/\u0004/g, "|"))), al = L[i + 1].trim().replace(/^\||\|$/g, "").split("|").map((c: string) => (/^\s*:-+:\s*$/.test(c) ? "center" : /-:\s*$/.test(c) ? "right" : "")), hd = cells(ln), td = (c: string, k: string, j: number) => `<${k}${al[j] ? ` style="text-align:${al[j]}"` : ""}>${c || ""}</${k}>`; i += 2; let b = ""; while (i < L.length && L[i].trim() && /\|/.test(L[i])) { const r = cells(L[i++]); b += "<tr>" + hd.map((_, j) => td(r[j], "td", j)).join("") + "</tr>"; } out.push(`<table><thead><tr>${hd.map((c, j) => td(c, "th", j)).join("")}</tr></thead><tbody>${b}</tbody></table>`); continue; }
      if ((m = LI.exec(ln)) && (!para.length || !/\d/.test(m[2]) || /^1[.)]/.test(m[2]))) { flush(); const ord = /\d/.test(m[2]), ind = m[1].length, items = []; let loose = false; while (i < L.length) { const q = LI.exec(L[i]); if (q && q[1].length <= ind + 1 && q[1].length >= ind && /\d/.test(q[2]) === ord) { const pad = q[1].length + q[2].length + Math.max(1, Math.min(4, q[3].length)); items.push({ pad, l: [q[4]] }); i++; continue; } const it = items[items.length - 1]; if (!L[i].trim()) { let j = i; while (j < L.length && !L[j].trim()) j++; const nx = L[j]; if (nx === undefined) break; const w = /^ */.exec(nx)![0].length, nq = LI.exec(nx); if (w >= Math.min(it.pad, ind + 2)) { it.l.push(""); if (!nq || w < it.pad) loose = true; i = j; continue; } if (nq && nq[1].length === ind && /\d/.test(nq[2]) === ord) { loose = true; i = j; continue; } break; } const w = /^ */.exec(L[i])![0].length; if (w >= Math.min(it.pad, ind + 2)) { it.l.push(L[i].slice(Math.min(w, it.pad))); i++; continue; } if (LI.test(L[i]) || /^\s*(#{1,6}\s|>|```)/.test(L[i])) break; it.l.push(L[i].trim()); i++; }
        let task = false; const h: string = items.map((it) => { const c = /^\[([ xX])\]\s+(.*)$/.exec(it.l[0]); if (c) { task = true; it.l[0] = c[2]; } return `<li${c ? ' class="task"' : ""}>${c ? `<input type="checkbox" disabled${c[1] === " " ? "" : " checked"}>` : ""}${blocks(it.l, !loose)}</li>`; }).join(""), st = ord ? parseInt(m[2], 10) : 1; out.push(ord ? `<ol${st !== 1 ? ` start="${st}"` : ""}>${h}</ol>` : `<ul${task ? ' class="tasks"' : ""}>${h}</ul>`); continue; }
      if (/^ {4}|^\t/.test(ln) && !para.length) { const c = []; while (i < L.length && (/^( {4}|\t)/.test(L[i]) || !L[i].trim())) c.push(L[i++].replace(/^( {4}|\t)/, "")); out.push(`<pre><code>${E(c.join("\n").replace(/\n+$/, ""))}</code></pre>`); continue; }
      if (/^\s*<(\/?(div|p|table|details|summary|section|center|img|h[1-6]|ul|ol|br|hr|picture|figure|video|audio|a|sub|sup|kbd)\b|!--)/i.test(ln) && !para.length) { const c = []; while (i < L.length && L[i].trim()) c.push(L[i++]); const raw = c.join("\n").replace(/<!--[\s\S]*?-->/g, ""); out.push(/^\s*<(div|details|section|center|p)\b[^>]*>\s*$/i.test(c[0]) ? keep(raw) : keep(raw)); continue; }
      para.push(ln.replace(/^ +/, "")); i++;
    } flush(); return out.join(tight ? "" : "\n");
  }
  /* footnotes and link addresses are found first, but not in code */
  const L = [], src = md.split("\n"); let fence = ""; for (let i = 0; i < src.length; i++) { const l = src[i], f = /^ {0,3}(`{3,}|~{3,})/.exec(l); if (f) fence = fence ? (l.trim().startsWith(fence) ? "" : fence) : f[1]; let m; if (!fence && !f) { if ((m = /^\[\^([^\]]+)\]:\s*(.*)$/.exec(l))) { let t = m[2]; while (i + 1 < src.length && /^( {2,}|\t)\S/.test(src[i + 1])) t += "\n" + src[++i].trim(); notes[m[1]] = t; continue; } if ((m = /^ {0,3}\[([^\]^]+)\]:\s*(\S+)/.exec(l))) { refs[m[1].toLowerCase()] = m[2]; continue; } } L.push(l); }
  let h = blocks(L); if (order.length) { const f = order.map((k, j) => `<li id="fn-${j + 1}">${inl(notes[k])} <a href="#fr-${j + 1}">↩</a></li>`).join(""); h += `<section class="fns"><ol>${f}</ol></section>`; }
  for (let k = 0; k < 6 && /\u0002/.test(h); k++) h = h.replace(/\u0002(\d+)\u0003/g, (_: any, n: number) => hold[n]); return { html: safe(h), title: meta.title || title, heads, meta };
}
/** draws maths and diagrams and finds pictures that are files of the project. file(name) -> url or nothing */
export async function fill(root: HTMLElement, o: { dark?: boolean; file?: (n: any) => Promise<string> } = {}) {
  const M = [...root.querySelectorAll(".math")]; if (M.length) { const k = await import("./katex.js"); for (const m of M) m.innerHTML = k.mathml(m.getAttribute("data-tex")!, m.hasAttribute("data-block")); }
  const D = [...root.querySelectorAll(".dg[data-src]")]; if (D.length) { const v = await import("./mermaid.js"); for (const d of D) try { d.innerHTML = await v.svg(d.dataset.src, !!o.dark); } catch { d.innerHTML = `<pre>${E(d.dataset.src)}</pre>`; } }
  if (o.file) for (const i of root.querySelectorAll<HTMLInputElement>("img")) { const s = i.getAttribute("src") || ""; if (!/^(https?:|data:|blob:)/.test(s)) { const u = await o.file(decodeURIComponent(s.split(/[?#]/)[0]).split("/").pop()); if (u) i.src = u; } }
}
