// The phone uses the pace and fade of rust-ui/src/writing.rs. Markdown is laid
// out on receipt, and a frame only changes the opacity and height of the reply.
const clamp = (value, min, max) => Math.min(max, Math.max(min, value));
/** Letters in a second for a short reply. */
const PACE = 1800;
/** How long a usual reply that comes as a whole takes, and how much longer a very long one. */
const USUAL = 0.16;
const LONGER = 0.06;
/** How long a word fades in. */
const FADE = 0.045;
/** Pieces that come closer together than this are one. */
const BURST = 0.1;
/** How long this many letters take. */
const takes = (letters) => Math.min(letters / PACE, USUAL) + LONGER * clamp((letters - 4000) / 16000, 0, 1);

export class Writing {
  constructor(solid, now) {
    this.solid = this.from = this.total = solid;
    this.start = this.came = now;
    this.gap = Infinity;
    this.speed = 0;
  }

  get edge() {
    return clamp(this.speed * FADE, 0.5, 1200);
  }

  at(now) {
    return Math.min(this.from + this.speed * Math.max(0, now - this.start), this.total + this.edge);
  }

  grow(total, now) {
    let at = this.at(now);
    if (at >= this.total + this.edge) at = this.solid = this.total;
    else this.solid = Math.max(this.solid, Math.floor(at - this.edge));
    if (now - this.came > BURST) {
      this.gap = now - this.came;
      this.came = now;
    }
    this.total = total;
    this.solid = Math.min(this.solid, total);
    this.from = Math.min(at, total);
    this.start = now;
    const waits = total - this.from;
    if (waits > 0) {
      this.speed = waits / Math.max(0.05, Math.min(takes(waits), Math.max(this.gap * 1.3, 0.2)));
    }
  }
}

/** Skip UI chrome and embedded media so headers, buttons, and media appear immediately. */
function isChrome(textNode) {
  const el = textNode.parentElement;
  return !!el?.closest(".code > header, .code > .more, .reply-actions, .ai-media, .ai-img-box, .me-file");
}

function collectTextNodes(node) {
  const walker = document.createTreeWalker(node, NodeFilter.SHOW_TEXT);
  const texts = [];
  while (walker.nextNode()) {
    if (!isChrome(walker.currentNode)) texts.push(walker.currentNode);
  }
  return texts;
}

export function visibleProse(node) {
  return collectTextNodes(node).map((t) => t.data).join("");
}

/** Splits text into reveal units: lines for code blocks, words (grouped up to `size`) for prose. */
function splitUnits(text, inCode, size) {
  if (inCode) {
    return text.match(/[^\n]*\n|[^\n]+$/g) ?? [text];
  }
  const words = text.match(/\S+\s*|\s+/g) ?? [text];
  if (size <= 1) return words;
  const grouped = [];
  let buf = "";
  let len = 0;
  for (const word of words) {
    const wLen = Array.from(word).length;
    if (len > 0 && len + wLen > size) {
      grouped.push(buf);
      buf = word;
      len = wLen;
    } else {
      buf += word;
      len += wLen;
    }
  }
  if (buf) grouped.push(buf);
  return grouped;
}

export class ReplyReveal {
  constructor(node, before, now) {
    this.node = node;
    const texts = collectTextNodes(node);
    this.text = texts.map((t) => t.data).join("");
    const oldText = before?.text ?? "";
    const old = Array.from(oldText);
    const letters = Array.from(this.text);
    let common = 0;
    while (common < old.length && old[common] === letters[common]) common++;
    this.writing = common === old.length && before?.writing
      ? before.writing
      : new Writing(common, now);
    this.height = before?.height ?? 0;
    this.measured = now;
    this.parts = [];
    this.rows = [];
    this.first = 0;
    this.firstRow = 0;
    const stillWriting =
      common === old.length && before?.writing && before.writing.at(now) < letters.length + before.writing.edge;
    if (common === letters.length && !stillWriting) return;

    const writing = this.writing;
    if (common < letters.length) writing.grow(letters.length, now);
    // Word-by-word for prose, line-by-line for code, row-by-row for tables (matching rust-ui/src/markdown.rs).
    const size = Math.max(1, Math.ceil(writing.speed / 60), Math.ceil((letters.length - writing.solid) / 180));
    const seenRows = new Set();
    let from = 0;
    for (const text of texts) {
      const chars = Array.from(text.data);
      const start = clamp(writing.solid - from, 0, chars.length);
      const tr = text.parentElement?.closest("tr");
      if (tr) {
        if (start < chars.length && !seenRows.has(tr)) {
          seenRows.add(tr);
          tr.style.opacity = "0";
          this.rows.push({ el: tr, at: from + start });
        }
        from += chars.length;
        continue;
      }
      if (start < chars.length) {
        const inCode = !!text.parentElement?.closest("pre");
        const pieces = document.createDocumentFragment();
        if (start > 0) pieces.append(chars.slice(0, start).join(""));
        const units = splitUnits(chars.slice(start).join(""), inCode, size);
        let offset = start;
        for (const unit of units) {
          const span = document.createElement("span");
          span.textContent = unit;
          span.style.opacity = "0";
          this.parts.push({ span, at: from + offset });
          pieces.append(span);
          offset += Array.from(unit).length;
        }
        text.replaceWith(pieces);
      }
      from += chars.length;
    }
    if (this.parts.length || this.rows.length) {
      this.full = node.getBoundingClientRect().height;
      this.frame(now);
    }
  }

  get active() {
    return this.parts.length > 0 || this.rows.length > 0;
  }

  frame(now) {
    if (!this.active) return false;
    const { node, parts, rows, writing } = this;
    const at = writing.at(now);
    if (at >= writing.total + writing.edge && this.full - this.height < 0.2) {
      this.finish();
      return false;
    }

    for (let i = this.first; i < parts.length; i++) {
      const part = parts[i];
      if (part.at >= at) break;
      const opacity = clamp((at - part.at) / writing.edge, 0, 1);
      part.span.style.opacity = opacity;
      if (opacity === 1) this.first = i + 1;
      this.last = part.span;
    }
    for (let i = this.firstRow; i < rows.length; i++) {
      const row = rows[i];
      if (row.at >= at) break;
      const opacity = clamp((at - row.at) / writing.edge, 0, 1);
      row.el.style.opacity = opacity;
      if (opacity === 1) this.firstRow = i + 1;
      this.last = row.el;
    }
    const top = node.getBoundingClientRect().top;
    const goal = at >= writing.total + writing.edge
      ? this.full
      : Math.min(this.full, this.last ? this.last.getBoundingClientRect().bottom - top + 5 : this.height);
    const step = Math.max(0, now - this.measured);
    this.measured = now;
    if (!this.height || goal < this.height) this.height = goal;
    this.height = Math.max(goal - 26, this.height + (goal - this.height) * (1 - Math.exp(-step / 0.04)));
    node.style.height = `${this.height}px`;
    node.style.overflow = "clip";
    return true;
  }

  finish() {
    for (const { span } of this.parts) {
      if (span.isConnected && span.firstChild) span.replaceWith(span.firstChild);
    }
    for (const { el } of this.rows) {
      if (el.isConnected) el.style.removeProperty("opacity");
    }
    if (this.node.isConnected) {
      this.node.normalize();
      this.node.style.removeProperty("height");
      this.node.style.removeProperty("overflow");
    }
    this.parts = [];
    this.rows = [];
  }
}

/**
 * The part of a growing text that can be shown as what it is (settled in rust-ui/src/writing.rs): no signs of
 * Markdown whose other end is not there yet, no line of code and no row of a table before its end.
 */
export function settled(text) {
  let fence = null;
  // Where the paragraph begins that is not over yet.
  let open = 0;
  let start = 0;
  for (const line of text.match(/[^\n]*\n|[^\n]+$/g) ?? []) {
    const whole = line.endsWith("\n");
    const bare = line.trim();
    const sign = /^[`~]/.test(bare) ? bare[0] : null;
    const length = sign ? bare.length - bare.replace(new RegExp(`^\\${sign}+`), "").length : 0;
    const end = start + line.length;
    if (fence) {
      if (!whole) return text.slice(0, start);
      if (sign === fence[0] && length >= fence[1] && bare.length === length) {
        fence = null;
        open = end;
      }
    } else if (sign && length >= 3 && !bare.slice(length).includes("`")) {
      if (!whole) return text.slice(0, start);
      fence = [sign, length];
    } else if (!bare) open = end;
    start = end;
  }
  if (fence) return text;
  const part = text.slice(open);
  const last = part.lastIndexOf("\n") + 1;
  return text.slice(0, open + (table(part, last) ?? marks(part, last) ?? spans(part) ?? part.length));
}

/** Where a table begins that has no second line yet, or its row that is not over. */
function table(part, last) {
  const lines = part.match(/[^\n]*\n|[^\n]+$/g) ?? [];
  let rows = 0;
  for (let i = lines.length - 1; i >= 0 && lines[i].trimStart().startsWith("|"); i--) rows++;
  const begin = lines.slice(0, lines.length - rows).reduce((sum, line) => sum + line.length, 0);
  if (rows === 0) return undefined;
  if (rows === 1) return begin;
  if (rows === 2 && last < part.length) return begin;
  return last < part.length ? last : undefined;
}

/** The last line when it has nothing yet but the signs of a heading, a list or a quote. */
function marks(part, last) {
  const line = part.slice(last).trim();
  const number = line.replace(/^\d+/, "");
  const isNumber = number.length < line.length && ["", ".", ")"].includes(number);
  return line && (isNumber || [...line].every((sign) => "-*+>#=_~`".includes(sign))) ? last : undefined;
}

/** Where bold words, code or a link begin that have no end yet. */
function spans(part) {
  // Signs that stay alone for longer than this are just signs.
  const MOST = 400;
  let at = 0;
  let before = " ";
  while (at < part.length) {
    const sign = part[at];
    const rest = part.slice(at);
    let run = 0;
    while (rest[run] === sign) run++;
    const after = rest.slice(run);
    let waits = false;
    if (sign === "\\") {
      at += 1 + (after.length ? 1 : 0);
      before = "a";
      continue;
    } else if (sign === "`") {
      const end = after.indexOf(rest.slice(0, run));
      if (end >= 0) {
        at += run * 2 + end;
        before = "a";
        continue;
      }
      waits = true;
    } else if ("*_~".includes(sign) && run <= 3 && (sign !== "~" || run === 2)) {
      const opens = !/[\p{L}\p{N}]/u.test(before) && !/^\s/.test(after);
      waits = opens && !after.includes(rest.slice(0, run));
    } else if (sign === "[") {
      const end = after.indexOf("]");
      waits =
        end < 0 || end + 1 === after.length || (after.slice(end + 1).startsWith("(") && !after.slice(end + 1).includes(")"));
    } else if (sign === "!") waits = !after.length;
    else if (sign === "<") waits = /^[A-Za-z/!]/.test(after) && !after.includes(">");
    if (waits && rest.length <= MOST) return sign === "[" && before === "!" ? at - 1 : at;
    before = sign;
    at += run;
  }
  return undefined;
}
