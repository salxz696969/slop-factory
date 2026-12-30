// Markdown as HTML. All that an agent wrote is escaped, and nothing in it loads or runs.
import { ICONS } from "./icons.js";

export const esc = (text) => String(text ?? "").replace(/[&<>"']/g, (sign) => `&#${sign.charCodeAt(0)};`);

const COPY_SVG = `<svg class="i" style="--s:14px" viewBox="0 0 24 24" aria-hidden="true">${ICONS.copy}</svg>`;
const INLINE =
  /\\([\\`*_{}[\]()#+\-.!|~<>])|(`+)([\s\S]*?[^`])\2(?!`)|(!?)\[((?:[^[\]]|\[[^[\]]*\])*)\]\(\s*(<[^>]*>|[^()\s]*(?:\([^()\s]*\)[^()\s]*)*)(?:\s+"[^"]*")?\s*\)|\*\*(?=\S)([\s\S]*?\S)\*\*|__(?=\S)([\s\S]*?\S)__(?!\w)|~~(?=\S)([\s\S]*?\S)~~|\*(?=[^\s*])([\s\S]*?[^\s*])\*(?!\*)|_(?=[^\s_])([\s\S]*?[^\s_])_(?!\w)|(https?:\/\/[^\s<>"'`]*[^\s<>"'`.,;:!?)\]}*_])/g;

function link(label, target, deep, isMedia, opts) {
  const address = target.replace(/^<|>$/g, "");
  if (isMedia && opts?.media && !/^(https?|mailto):/i.test(address)) {
    const rendered = opts.media(address, label);
    if (rendered) return rendered;
  }
  const words = inline(label, deep, opts) || esc(address);
  if (/^(https?|mailto):/i.test(address)) {
    const kind = /^mailto:/i.test(address) ? "mail" : /^https?:\/\/(localhost|127\.)/i.test(address) ? "here" : "web";
    return `<a class="${kind}" href="${esc(address)}" target="_blank" rel="noopener noreferrer">${words}</a>`;
  }
  if (address.startsWith("t3-context:")) return `<span class="thread">${words}</span>`;
  return `<button type="button" class="file file-link tap" data-open-file="${esc(address)}">${words}</button>`;
}

export function inline(text, deep = 0, opts) {
  if (deep > 6) return esc(text);
  const find = new RegExp(INLINE.source, "g");
  let [out, from] = ["", 0];
  for (let found; (found = find.exec(text)); ) {
    const [all, sign, , code, bang, label, target, bold, bold2, gone, slanted, slanted2, address] = found;
    // Underscores inside of a name are a part of it.
    if (all[0] === "_" && found.index && /\w/.test(text[found.index - 1])) {
      find.lastIndex = found.index + 1;
      continue;
    }
    out += esc(text.slice(from, found.index));
    from = find.lastIndex;
    if (sign !== undefined) out += esc(sign);
    else if (code !== undefined) out += `<code>${esc(code.trim() || code)}</code>`;
    else if (label !== undefined) out += link(label, target, deep + 1, bang === "!", opts);
    else if (bold ?? bold2) out += `<b>${inline(bold ?? bold2, deep + 1, opts)}</b>`;
    else if (gone) out += `<s>${inline(gone, deep + 1, opts)}</s>`;
    else if (slanted ?? slanted2) out += `<i>${inline(slanted ?? slanted2, deep + 1, opts)}</i>`;
    else out += link(address, address, 7, false, opts);
  }
  return out + esc(text.slice(from));
}

const MARK = /^(\s*)([-*+]|\d{1,9}[.)])(?:\s+|$)/;
const FENCE = /^\s*(`{3,}|~{3,})\s*(\S*)/;
const RULE = /^\s{0,3}([-*_])(?:\s*\1){2,}\s*$/;
const HEAD = /^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$/;
const DIVIDER = /^\s*\|?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)*\|?\s*$/;
const cells = (line) =>
  line.trim().replaceAll("\\|", "\0").replace(/^\||\|$/g, "").split("|").map((cell) => cell.trim().replaceAll("\0", "|"));
const isTable = (lines, at) =>
  lines[at].includes("|") && lines[at + 1]?.includes("-") && lines[at + 1].includes("|") && DIVIDER.test(lines[at + 1]);
const begins = (lines, at) =>
  [FENCE, RULE, HEAD, /^\s{0,3}>/, MARK].some((rule) => rule.test(lines[at])) || isTable(lines, at);

const SHELL_LANGS = new Set(["sh", "bash", "zsh", "fish", "powershell", "ps1", "pwsh", "cmd", "bat"]);
function langLabel(raw) {
  const clean = (raw ?? "").replace(/^language-/, "").split(/[{:,]/)[0].trim().toLowerCase();
  if (!clean) return "text";
  return SHELL_LANGS.has(clean) ? "shell" : clean;
}

export function markdown(text, opts) {
  return blocks((text ?? "").replaceAll("\r\n", "\n").replaceAll("\t", "    ").split("\n"), 0, opts);
}

function blocks(lines, deep, opts) {
  let out = "";
  for (let at = 0; at < lines.length; ) {
    const line = lines[at];
    if (!line.trim()) {
      at++;
      continue;
    }
    const fence = FENCE.exec(line);
    if (fence) {
      const lang = langLabel(fence[2]);
      const body = [];
      const end = new RegExp(`^\\s*${fence[1][0]}{${fence[1].length},}\\s*$`);
      const inset = /^\s*/.exec(line)[0].length;
      for (at++; at < lines.length && !end.test(lines[at]); at++)
        body.push(lines[at].slice(Math.min(inset, /^\s*/.exec(lines[at])[0].length)));
      at++;
      const count = body.length;
      const clamped = count > 18;
      const more = clamped
        ? `<button type="button" class="more tap" data-do="code-more">Show all ${count} lines</button>`
        : "";
      out += `<figure class="code${clamped ? " clamped" : ""}" data-lines="${count}"><header><span class="lang">${esc(lang)}</span><button type="button" class="copy tap" data-do="copy-code" aria-label="Copy code">${COPY_SVG}<span>Copy</span></button></header><pre><code>${esc(body.join("\n"))}</code></pre>${more}</figure>`;
      continue;
    }
    const head = HEAD.exec(line);
    if (head) {
      const level = Math.min(6, head[1].length + 2);
      out += `<h${level}>${inline(head[2], 0, opts)}</h${level}>`;
      at++;
      continue;
    }
    if (RULE.test(line)) {
      out += "<hr>";
      at++;
      continue;
    }
    if (/^\s{0,3}>/.test(line)) {
      const body = [];
      for (; at < lines.length && lines[at].trim() && (/^\s{0,3}>/.test(lines[at]) || !begins(lines, at)); at++)
        body.push(lines[at].replace(/^\s{0,3}> ?/, ""));
      out += `<blockquote>${deep < 8 ? blocks(body, deep + 1, opts) : esc(body.join("\n"))}</blockquote>`;
      continue;
    }
    if (isTable(lines, at)) {
      const row = (one, tag) => `<tr>${cells(one).map((cell) => `<${tag}>${inline(cell, 0, opts)}</${tag}>`).join("")}</tr>`;
      out += `<div class="table-wrap"><table>${row(line, "th")}`;
      for (at += 2; at < lines.length && lines[at].trim() && lines[at].includes("|"); at++) out += row(lines[at], "td");
      out += "</table></div>";
      continue;
    }
    const mark = MARK.exec(line);
    if (mark) {
      [out, at] = list(lines, at, mark, deep, out, opts);
      continue;
    }
    const body = [line.trim()];
    for (at++; at < lines.length && lines[at].trim() && !begins(lines, at); at++) body.push(lines[at].trim());
    out += `<p>${inline(body.join("\n"), 0, opts)}</p>`;
  }
  return out;
}

function list(lines, at, mark, deep, out, opts) {
  const numbered = /\d/.test(mark[2]);
  const start = numbered ? Number.parseInt(mark[2], 10) : 1;
  let items = "";
  while (at < lines.length) {
    const next = MARK.exec(lines[at]);
    if (!next || next[1].length > mark[1].length + 1 || next[1].length < mark[1].length) break;
    if (/\d/.test(next[2]) !== numbered || RULE.test(lines[at])) break;
    const inset = next[1].length + next[2].length + 1;
    const body = [lines[at].slice(next[0].length)];
    let loose = false;
    for (at++; at < lines.length; at++) {
      const blank = !lines[at].trim();
      const far = /^\s*/.exec(lines[at])[0].length;
      if (blank) {
        loose = true;
        body.push("");
      } else if (far > next[1].length + 1) body.push(lines[at].slice(Math.min(far, inset)));
      else if (!loose && !begins(lines, at)) body.push(lines[at].trim());
      else break;
    }
    const inner = deep < 8 ? blocks(body, deep + 1, opts) : esc(body.join("\n"));
    const task = /^<p>\[([ xX])\]\s/.exec(inner);
    const words = task ? inner.replace(task[0], `<p>${task[1] === " " ? "☐" : "☑"} `) : inner;
    items += `<li>${words.replace(/^<p>([\s\S]*?)<\/p>/, "$1")}</li>`;
  }
  const tag = numbered ? "ol" : "ul";
  return [`${out}<${tag}${numbered && start !== 1 ? ` start="${start}"` : ""}>${items}</${tag}>`, at];
}

/** A message of the person: plain words, in which names of files and chats are chips. */
export const plain = (text) =>
  esc(text).replace(/\[([^\n[\]]+)\]\((?:t3-context:\/\/[^\s()]+|(?![\w-]+:\/\/)[^\s()]+)\)/g, (_, label) => `<span class="chip">${label}</span>`);

/** Short plain-text preview for the collapsed Btw pill. */
export function plainSnippet(text, max = 72) {
  const cleaned = String(text ?? "")
    .replace(/```[\s\S]*?```/g, " [code] ")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/^[#>*\-\s]+/gm, "")
    .replace(/[*_~]+/g, "")
    .replace(/\s+/g, " ")
    .trim();
  if (!cleaned) return "";
  const chars = Array.from(cleaned);
  return chars.length > max ? `${chars.slice(0, max - 1).join("").trimEnd()}…` : cleaned;
}

/** Highlights a query substring safely inside plain text. */
export function highlightMatch(text, query) {
  const raw = String(text ?? "");
  const q = (query ?? "").trim();
  if (!q) return esc(raw);
  const fold = (s) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
  const hay = fold(raw);
  const needle = fold(q);
  const idx = hay.indexOf(needle);
  if (idx < 0) return esc(raw);
  // Map folded index back roughly by code units (exact for ASCII/common Latin).
  let out = "";
  let pos = 0;
  const chars = Array.from(raw);
  const foldedChars = chars.map((ch) => fold(ch));
  let fIdx = 0;
  let start = -1;
  let end = -1;
  for (let i = 0; i < chars.length; i++) {
    if (start < 0 && fIdx >= idx) start = i;
    fIdx += foldedChars[i].length;
    if (start >= 0 && fIdx >= idx + needle.length) {
      end = i + 1;
      break;
    }
  }
  if (start < 0 || end < 0) return esc(raw);
  out += esc(chars.slice(pos, start).join(""));
  out += `<mark>${esc(chars.slice(start, end).join(""))}</mark>`;
  out += esc(chars.slice(end).join(""));
  return out;
}
