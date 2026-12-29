// Runs in a world of its own beside the page, so that the page neither sees nor changes it.
(() => {
  const kept = (globalThis.slopFactory ??= { refs: new Map(), cursorTimer: null });
  const CURSOR_ID = "__slop_agent_cursor__";
  const seen = (element) => {
    const box = element.getBoundingClientRect();
    if (box.width === 0 || box.height === 0) return false;
    const style = (element.ownerDocument.defaultView ?? window).getComputedStyle(element);
    return style.visibility === "visible" && style.opacity !== "0";
  };
  const short = (text, most = 200) => (text ?? "").replace(/\s+/g, " ").trim().slice(0, most);
  const nameOf = (element) => {
    const doc = element.ownerDocument ?? document;
    const by = element.getAttribute("aria-labelledby");
    const named = by && by.split(/\s+/).map((id) => doc.getElementById(id)?.textContent).join(" ");
    const label = element.labels?.[0]?.textContent;
    const own = /^(input|textarea|select)$/i.test(element.tagName) ? "" : element.innerText;
    const button = /^(button|submit|reset)$/.test(element.type ?? "") ? element.value : "";
    const svgTitle = element.querySelector?.("svg title")?.textContent;
    const fallbackText = /^(button|a)$/i.test(element.tagName) ? element.textContent : "";
    const other = [element.placeholder, element.title, element.alt, element.querySelector?.("img[alt]")?.alt, svgTitle, fallbackText];
    return [element.getAttribute("aria-label"), named, label, own, button, ...other].map((it) => short(it)).find(Boolean) ?? "";
  };
  const roleOf = (element) => {
    const role = element.getAttribute("role");
    if (role) return role.split(" ")[0];
    if (element.isContentEditable && !element.parentElement?.isContentEditable) return "textbox";
    const tag = element.tagName.toLowerCase();
    if (tag === "a") return element.href ? "link" : "generic";
    if (tag === "input") {
      const kinds = { checkbox: "checkbox", radio: "radio", range: "slider", button: "button", submit: "button", reset: "button", file: "button", search: "searchbox", number: "spinbutton" };
      return kinds[element.type] ?? "textbox";
    }
    if (/^h[1-6]$/.test(tag)) return "heading";
    const kinds = { button: "button", textarea: "textbox", select: "combobox", summary: "button", img: "img", nav: "navigation", main: "main", option: "option" };
    return kinds[tag] ?? "generic";
  };
  const every = function* (root) {
    for (const element of root.querySelectorAll("*")) {
      if (element.id === CURSOR_ID) continue;
      yield element;
      if (element.shadowRoot) yield* every(element.shadowRoot);
      if (element.tagName === "IFRAME" || element.tagName === "FRAME") {
        try {
          if (element.contentDocument) yield* every(element.contentDocument);
        } catch {}
      }
    }
  };
  const frameOffset = (element) => {
    let x = 0;
    let y = 0;
    let win = element.ownerDocument?.defaultView;
    while (win && win !== window) {
      const frame = win.frameElement;
      if (!frame) break;
      const box = frame.getBoundingClientRect();
      x += box.left;
      y += box.top;
      win = win.parent;
    }
    return { x, y };
  };
  const allText = () => {
    const parts = [document.body?.innerText ?? ""];
    let size = parts[0].length;
    for (const element of every(document)) {
      if (size >= 20000) break;
      if (element.tagName === "IFRAME" || element.tagName === "FRAME") {
        try {
          const text = element.contentDocument?.body?.innerText ?? "";
          if (text) {
            parts.push(text);
            size += text.length;
          }
        } catch {}
      }
    }
    return parts.join("\n").slice(0, 20000);
  };
  const mark = (x, y, kind) => {
    const root = document.documentElement;
    if (!root) return false;
    let host = document.getElementById(CURSOR_ID);
    if (!host) {
      host = document.createElement("div");
      host.id = CURSOR_ID;
      host.style.cssText = "position:fixed;inset:0;pointer-events:none;z-index:2147483647;overflow:hidden;";
      const pointer = document.createElement("div");
      pointer.setAttribute("data-slop-pointer", "1");
      pointer.style.cssText = "position:fixed;left:0;top:0;width:14px;height:14px;margin:-7px 0 0 -7px;border-radius:50%;background:rgba(249,115,22,0.92);border:2px solid #fff;box-shadow:0 1px 6px rgba(0,0,0,0.45);transition:transform 90ms ease-out,opacity 220ms ease-out;opacity:0;";
      host.appendChild(pointer);
      root.appendChild(host);
    }
    const pointer = host.querySelector("[data-slop-pointer]");
    if (pointer) {
      pointer.style.transform = `translate(${x}px, ${y}px) scale(${kind === "down" ? 0.85 : 1})`;
      pointer.style.opacity = "1";
    }
    if (kind === "click" || kind === "down") {
      const ring = document.createElement("div");
      ring.style.cssText = `position:fixed;left:${x}px;top:${y}px;width:16px;height:16px;margin:-8px 0 0 -8px;border-radius:50%;border:2px solid rgba(249,115,22,0.95);transform:scale(0.6);opacity:0.95;transition:transform 320ms ease-out,opacity 320ms ease-out;`;
      host.appendChild(ring);
      requestAnimationFrame(() => {
        ring.style.transform = "scale(2.4)";
        ring.style.opacity = "0";
      });
      setTimeout(() => ring.remove(), 360);
    }
    clearTimeout(kept.cursorTimer);
    kept.cursorTimer = setTimeout(() => {
      if (pointer) pointer.style.opacity = "0";
    }, 1800);
    return true;
  };
  const matches = (locator) => {
    const [, kind, rest] = /^(aria-ref|css|text|role)=([^]*)$/.exec(locator) ?? [null, "css", locator];
    if (kind === "aria-ref") {
      const element = kept.refs.get(rest)?.deref();
      return element?.isConnected ? [element] : [];
    }
    if (kind === "css") return [...every(document)].filter((element) => element.matches(rest));
    if (kind === "text") {
      const exact = /^(["'])([^]*)\1$/.exec(rest);
      const wanted = exact ? exact[2] : rest.toLowerCase();
      const has = (element) => {
        const text = short(element.innerText ?? "", 100000);
        return exact ? text === wanted : text.toLowerCase().includes(wanted);
      };
      const all = [...every(document)].filter((element) => seen(element) && has(element));
      return all.filter((element) => !all.some((other) => other !== element && element.contains(other)));
    }
    const [, role, , name] = /^([\w-]+)(?:\[name=(["'])([^]*)\2\])?$/.exec(rest) ?? [null, rest];
    const fits = (element) => roleOf(element) === role && (name === undefined || nameOf(element).toLowerCase().includes(name.toLowerCase()));
    return [...every(document)].filter((element) => seen(element) && fits(element));
  };
  const one = (locator) => {
    const all = matches(locator);
    const found = all.filter(seen);
    if (found.length > 1) throw new Error(`${found.length} elements match "${locator}". Use a ref from preview_snapshot.`);
    const element = found[0] ?? all[0];
    if (!element) throw new Error(`Nothing matches "${locator}". Take a new preview_snapshot.`);
    return element;
  };
  const tree = () => {
    kept.refs.clear();
    const lines = [];
    let size = 0;
    for (const element of every(document)) {
      const role = roleOf(element);
      const acts = element.isContentEditable || element.tabIndex >= 0 || element.onclick !== null;
      if ((role === "generic" && !acts) || !seen(element)) continue;
      const name = nameOf(element);
      if (role !== "textbox" && !acts && !name) continue;
      const ref = `e${kept.refs.size + 1}`;
      kept.refs.set(ref, new WeakRef(element));
      const secret = element.type === "password";
      const value = "value" in element && typeof element.value === "string" && element.value && !secret ? ` value=${JSON.stringify(short(element.value, 100))}` : "";
      const states = [element.checked && "checked", element.disabled && "disabled", element === document.activeElement && "focused"];
      const line = `- ${role} ${JSON.stringify(name)}${value}${states.filter(Boolean).map((it) => ` [${it}]`).join("")} [ref=${ref}]`;
      size += line.length;
      if (size > 20000) {
        lines.push("- … more elements were left out");
        break;
      }
      lines.push(line);
    }
    return lines.join("\n");
  };
  return {
    snapshot: () => ({
      url: location.href,
      title: document.title,
      visibleText: allText(),
      accessibilityTree: tree(),
      width: innerWidth,
      height: innerHeight,
    }),
    // Where the middle of an element is, once it is on the screen.
    point: (locator) => {
      const element = one(locator);
      element.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
      const box = element.getBoundingClientRect();
      const offset = frameOffset(element);
      return { x: offset.x + box.left + box.width / 2, y: offset.y + box.top + box.height / 2 };
    },
    mark,
    fileInput: (locator) => {
      const element = one(locator);
      if (element.tagName !== "INPUT" || element.type !== "file") {
        throw new Error("This element is not an <input type=\"file\">.");
      }
      return element;
    },
    focus: (locator, clear) => {
      const element = one(locator);
      element.focus();
      if (!clear) return true;
      if ("select" in element) element.select();
      else (element.ownerDocument.defaultView ?? window).getSelection().selectAllChildren(element);
      (element.ownerDocument ?? document).execCommand("delete");
      return true;
    },
    choose: (locator, values) => {
      const element = one(locator);
      if (element.tagName !== "SELECT") throw new Error("This is no native <select>. Click it open and click the option.");
      const options = [...element.options].filter((it) => values.includes(it.value) || values.includes(short(it.label)));
      if (options.length === 0) throw new Error("No option has this value or label.");
      for (const option of element.options) option.selected = options.includes(option);
      element.dispatchEvent(new Event("input", { bubbles: true }));
      element.dispatchEvent(new Event("change", { bubbles: true }));
      return options.map((it) => it.value);
    },
    scroll: (locator, x, y) => {
      (locator ? one(locator) : (document.scrollingElement ?? document.documentElement)).scrollBy({ left: x, top: y, behavior: "instant" });
      return true;
    },
    holds: ({ locator, selector, text, urlIncludes }) =>
      (!locator || matches(locator).some(seen)) &&
      (!selector || matches(`css=${selector}`).some(seen)) &&
      (!text || allText().includes(text)) &&
      (!urlIncludes || location.href.includes(urlIncludes)),
  };
})()
