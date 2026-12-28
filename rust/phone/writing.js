// The phone uses the pace and fade of rust-ui/src/writing.rs. Markdown is laid
// out on receipt, and a frame only changes the opacity and height of the reply.
const clamp = (value, min, max) => Math.min(max, Math.max(min, value));

export class Writing {
  constructor(solid, now) {
    this.solid = this.from = this.total = solid;
    this.start = this.came = now;
    this.gap = Infinity;
    this.speed = 0;
  }

  get edge() {
    return clamp(this.speed * 0.12, 8, 1200);
  }

  at(now) {
    return Math.min(this.from + this.speed * Math.max(0, now - this.start), this.total + this.edge);
  }

  grow(total, now) {
    let at = this.at(now);
    if (at >= this.total + this.edge) at = this.solid = this.total;
    else this.solid = Math.max(this.solid, Math.floor(at - this.edge));
    if (now - this.came > 0.1) {
      this.gap = now - this.came;
      this.came = now;
    }
    this.total = total;
    this.solid = Math.min(this.solid, total);
    this.from = Math.min(at, total);
    this.start = now;
    const waits = total - this.from;
    if (waits > 0) {
      const takes = Math.min(waits / 300, 1.5) + 1.4 * clamp((waits - 4000) / 16000, 0, 1);
      this.speed = waits / Math.max(0.05, Math.min(takes, Math.max(this.gap * 1.3, 0.2)));
    }
  }
}

/** Skip UI chrome inside code blocks so headers and buttons appear immediately. */
function isChrome(textNode) {
  const el = textNode.parentElement;
  return !!el?.closest(".code > header, .code > .more, .reply-actions");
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
    this.first = 0;
    if (common === letters.length) return;

    const writing = this.writing;
    writing.grow(letters.length, now);
    // About one span per frame, with a bound on large bursts.
    const size = Math.max(1, Math.ceil(writing.speed / 60), Math.ceil((letters.length - writing.solid) / 180));
    let from = 0;
    for (const text of texts) {
      const chars = Array.from(text.data);
      const start = clamp(writing.solid - from, 0, chars.length);
      if (start < chars.length) {
        const pieces = document.createDocumentFragment();
        pieces.append(chars.slice(0, start).join(""));
        for (let at = start; at < chars.length; at += size) {
          const span = document.createElement("span");
          span.textContent = chars.slice(at, at + size).join("");
          span.style.opacity = "0";
          this.parts.push({ span, at: from + at });
          pieces.append(span);
        }
        text.replaceWith(pieces);
      }
      from += chars.length;
    }
    if (this.parts.length) {
      this.full = node.getBoundingClientRect().height;
      this.frame(now);
    }
  }

  frame(now) {
    if (!this.parts.length) return false;
    const { node, parts, writing } = this;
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
    for (const { span } of this.parts) span.replaceWith(span.firstChild);
    this.node.normalize();
    this.node.style.removeProperty("height");
    this.node.style.removeProperty("overflow");
    this.parts = [];
  }
}
