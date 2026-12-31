// What WebKit has no command for, done by a script in a world of its own beside the page: keys, words, the wheel, the
// other buttons of the mouse, and files. `slop` is the function to run, `it` its arguments.
const within = (element) => {
  for (;;) {
    if (element?.shadowRoot?.activeElement) element = element.shadowRoot.activeElement;
    else if (element?.tagName === "IFRAME") {
      let inner = null;
      try { inner = element.contentDocument?.activeElement; } catch {}
      if (!inner) return element;
      element = inner;
    } else return element;
  }
};
const active = () => within(document.activeElement) ?? document.body ?? document.documentElement;
const under = (x, y) => {
  let from = document;
  let element = from.elementFromPoint(x, y);
  for (;;) {
    let inner = null;
    if (element?.shadowRoot) inner = element.shadowRoot.elementFromPoint(x, y);
    else if (element?.tagName === "IFRAME") {
      const box = element.getBoundingClientRect();
      try { inner = element.contentDocument?.elementFromPoint(x - box.left - element.clientLeft, y - box.top - element.clientTop); } catch {}
      if (inner) { x -= box.left + element.clientLeft; y -= box.top + element.clientTop; }
    }
    if (!inner || inner === element) return { element: element ?? document.documentElement, x, y };
    element = inner;
  }
};
const isField = (element) => /^(input|textarea)$/i.test(element.tagName) && !/^(button|submit|reset|checkbox|radio|file|image|range|color)$/.test(element.type);
const writes = (element) => (isField(element) && !element.readOnly && !element.disabled) || element.isContentEditable;
const kindOf = (element, name) => element.ownerDocument.defaultView?.[name] ?? globalThis[name];
const tell = (element, name) => element.dispatchEvent(new (kindOf(element, "Event"))(name, { bubbles: true, composed: true }));
// A page that is not in front gives a field with rich text no caret when it gets the keyboard.
const caret = (element) => {
  const selection = element.ownerDocument.getSelection();
  if (!element.isContentEditable || element.contains(selection.anchorNode)) return;
  selection.selectAllChildren(element);
  selection.collapseToEnd();
};
const edit = (element, command, text) => {
  if (!writes(element)) return;
  caret(element);
  if (element.ownerDocument.execCommand(command, false, text) || command !== "insertText" || !isField(element)) return;
  element.setRangeText(text, element.selectionStart ?? element.value.length, element.selectionEnd ?? element.value.length, "end");
  tell(element, "input");
};
const isButton = (element) => /^(button|summary)$/i.test(element.tagName) || (element.tagName === "INPUT" && !isField(element)) || element.getAttribute?.("role") === "button" && element.tagName === "A";
const canScroll = (element, x, y) => {
  const style = element.ownerDocument.defaultView.getComputedStyle(element);
  const is = (flow) => /auto|scroll|overlay/.test(flow);
  const down = is(style.overflowY) && element.scrollHeight > element.clientHeight;
  const across = is(style.overflowX) && element.scrollWidth > element.clientWidth;
  return (y > 0 && down && element.scrollTop + element.clientHeight < element.scrollHeight - 1) || (y < 0 && down && element.scrollTop > 0)
    || (x > 0 && across && element.scrollLeft + element.clientWidth < element.scrollWidth - 1) || (x < 0 && across && element.scrollLeft > 0);
};
const scroll = (from, x, y) => {
  for (let element = from; element; element = element.parentElement ?? element.getRootNode().host ?? element.ownerDocument.defaultView?.frameElement) {
    if (canScroll(element, x, y)) return element.scrollBy({ left: x, top: y, behavior: "instant" });
  }
  window.scrollBy({ left: x, top: y, behavior: "instant" });
};
const next = (element, back) => {
  const all = [...element.ownerDocument.querySelectorAll("a[href],button,input,select,textarea,summary,[tabindex],[contenteditable]")]
    .filter((it) => (it.tabIndex >= 0 || (it.isContentEditable && !it.hasAttribute("tabindex"))) && !it.disabled && it.type !== "hidden" && it.getClientRects().length > 0);
  const at = all.indexOf(element);
  const to = all[at < 0 ? (back ? all.length - 1 : 0) : (at + (back ? -1 : 1) + all.length) % all.length];
  to?.focus();
  if (to && isField(to)) to.select();
};
const enter = (element) => {
  if (element.tagName === "TEXTAREA") return edit(element, "insertText", "\n");
  if (element.isContentEditable) return edit(element, "insertParagraph");
  if (!isField(element)) return element.click?.();
  tell(element, "change");
  const form = element.form;
  if (!form) return;
  const button = [...form.elements].find((it) => (it.type === "submit" || it.type === "image") && !it.disabled);
  if (button) button.click();
  else form.requestSubmit();
};
const choose = (element, step) => {
  if (element.tagName === "SELECT") {
    element.selectedIndex = Math.min(Math.max(element.selectedIndex + step, 0), element.options.length - 1);
  } else {
    const group = [...element.ownerDocument.getElementsByName(element.name)].filter((it) => it.type === "radio" && it.form === element.form && !it.disabled);
    const to = group[(group.indexOf(element) + step + group.length) % group.length] ?? element;
    to.focus();
    return to.click();
  }
  tell(element, "input");
  tell(element, "change");
};
const move = (element, key, shift, far) => {
  const step = { ArrowLeft: ["left", -1, 0], ArrowRight: ["right", 1, 0], ArrowUp: ["backward", 0, -1], ArrowDown: ["forward", 0, 1] }[key];
  if (step && (element.tagName === "SELECT" || element.type === "radio")) return choose(element, step[1] + step[2]);
  if (step && element.type === "range") {
    if (step[1] - step[2] > 0) element.stepUp();
    else element.stepDown();
    tell(element, "input");
    return tell(element, "change");
  }
  if (writes(element)) {
    caret(element);
    const selection = element.ownerDocument.getSelection();
    const how = shift ? "extend" : "move";
    if (key === "Home" || key === "End") selection.modify(how, key === "Home" ? "backward" : "forward", "lineboundary");
    else if (step) selection.modify(how, step[0], step[2] ? "line" : far ? "word" : "character");
    else scroll(element, 0, (key === "PageUp" ? -0.9 : 0.9) * innerHeight);
    return;
  }
  if (step) return scroll(element, step[1] * 40, step[2] * 40);
  if (key === "PageUp" || key === "PageDown") return scroll(element, 0, (key === "PageUp" ? -0.9 : 0.9) * innerHeight);
  scroll(element, 0, key === "Home" ? -1e7 : 1e7);
};
const act = {
  words({ text }) {
    edit(active(), "insertText", text);
  },
  key({ type, key, code, windowsVirtualKeyCode: number, modifiers = 0, text }) {
    const element = active();
    const home = element.ownerDocument;
    const [alt, ctrl, meta, shift] = [1, 2, 4, 8].map((bit) => (modifiers & bit) !== 0);
    // WebKit does some of what a key does by itself, also for keys that a script pressed. So the last one to hear of a
    // key keeps it from that, and what a page did not let through is looked for.
    let clicked = false;
    const hears = () => { clicked = true; };
    const say = (name, keyCode) => {
      let stopped;
      const last = (event) => {
        stopped = event.defaultPrevented;
        event.preventDefault();
      };
      const before = home.activeElement;
      for (const it of ["click", "submit"]) home.addEventListener(it, hears, { capture: true });
      home.defaultView.addEventListener(name, last);
      const passed = element.dispatchEvent(new (kindOf(element, "KeyboardEvent"))(name, {
        key, code, keyCode, which: keyCode, charCode: name === "keypress" ? keyCode : 0, altKey: alt, ctrlKey: ctrl, metaKey: meta, shiftKey: shift,
        bubbles: true, cancelable: true, composed: true, view: home.defaultView,
      }));
      home.defaultView.removeEventListener(name, last);
      for (const it of ["click", "submit"]) home.removeEventListener(it, hears, { capture: true });
      return !(stopped ?? !passed) && !clicked && home.activeElement === before;
    };
    if (type === "keyUp") {
      if (say("keyup", number) && key === " " && isButton(element) && !ctrl && !meta && !alt) element.click();
      return;
    }
    if (!say("keydown", number)) return;
    if ((ctrl || meta) && key.toLowerCase() === "a") {
      if (isField(element)) element.select();
      else home.execCommand("selectAll");
      return;
    }
    if (text !== undefined && !say("keypress", text.charCodeAt(0))) return;
    if (key === "Enter") return meta || ctrl || alt ? undefined : enter(element);
    if (key === "Backspace") return edit(element, "delete");
    if (key === "Delete") return edit(element, "forwardDelete");
    if (key === "Tab") return next(element, shift);
    if (key === "Escape") {
      const open = [...document.querySelectorAll("dialog:modal")].pop();
      if (open?.dispatchEvent(new Event("cancel", { cancelable: true }))) open.close();
      return;
    }
    if (/^(Arrow|Page|Home|End)/.test(key)) return move(element, key, shift, alt || ctrl);
    if (text === undefined || (key === " " && isButton(element))) return;
    if (writes(element)) edit(element, "insertText", text);
    else if (key === " ") scroll(element, 0, 0.9 * innerHeight);
  },
  wheel({ x, y, deltaX = 0, deltaY = 0 }) {
    const at = under(x, y);
    const wheel = new (kindOf(at.element, "WheelEvent"))("wheel", { deltaX, deltaY, clientX: at.x, clientY: at.y, bubbles: true, cancelable: true, composed: true });
    if (at.element.dispatchEvent(wheel)) scroll(at.element, deltaX, deltaY);
  },
  // The menu of a list of choices belongs to the system and would wait for a person.
  before({ x, y }) {
    const { element } = under(x, y);
    if (element.closest("select:not([multiple]):not([size])")) throw new Error("This is a list of choices. Use the action select for it.");
    globalThis.slopDrag = { from: element };
  },
  drag({ x, y }) {
    const at = under(x, y);
    const drag = (globalThis.slopDrag ??= { from: at.element });
    const { from } = drag;
    const how = { clientX: at.x, clientY: at.y, buttons: 1, bubbles: true, cancelable: true, composed: true };
    const say = (element, kind, name, more) => element.isConnected && element.dispatchEvent(new (kindOf(element, kind))(name, { ...how, ...more }));
    if (from.tagName === "INPUT" && from.type === "range") {
      const box = from.getBoundingClientRect();
      const [low, high] = [Number(from.min || 0), Number(from.max || 100)];
      from.value = low + Math.min(Math.max((x - box.left) / box.width, 0), 1) * (high - low);
      drag.slid = true;
      return tell(from, "input");
    }
    const carried = from.closest("[draggable=true],a[href],img");
    if (carried && !drag.data && !drag.kept) {
      drag.data = new DataTransfer();
      if (!say(carried, "DragEvent", "dragstart", { dataTransfer: drag.data })) [drag.data, drag.kept] = [undefined, true];
    }
    if (drag.data) {
      const load = { dataTransfer: drag.data };
      say(carried, "DragEvent", "drag", load);
      if (drag.over !== at.element) {
        say(at.element, "DragEvent", "dragenter", load);
        if (drag.over) say(drag.over, "DragEvent", "dragleave", load);
        drag.over = at.element;
      }
      drag.takes = !say(at.element, "DragEvent", "dragover", load);
      return;
    }
    const held = from.hasPointerCapture?.(1) ? from : at.element;
    say(held, "PointerEvent", "pointermove", { pointerId: 1, pointerType: "mouse", isPrimary: true, button: -1 });
    say(held, "MouseEvent", "mousemove");
  },
  // Before the button comes up.
  drop({ x, y }) {
    const drag = globalThis.slopDrag;
    globalThis.slopDrag = undefined;
    if (drag?.slid) tell(drag.from, "change");
    if (!drag?.data) return;
    const at = under(x, y);
    const how = { clientX: at.x, clientY: at.y, dataTransfer: drag.data, bubbles: true, cancelable: true, composed: true };
    if (drag.takes) at.element.dispatchEvent(new (kindOf(at.element, "DragEvent"))("drop", how));
    const carried = drag.from.closest("[draggable=true],a[href],img");
    if (carried) carried.dispatchEvent(new (kindOf(carried, "DragEvent"))("dragend", how));
  },
  button({ type, x, y, button, clickCount = 1 }) {
    const at = under(x, y);
    const number = { middle: 1, right: 2, back: 3, forward: 4 }[button] ?? 0;
    const down = type === "mousePressed";
    const how = {
      button: number, buttons: down ? { 1: 4, 2: 2, 3: 8, 4: 16 }[number] ?? 1 : 0, detail: clickCount, clientX: at.x, clientY: at.y,
      bubbles: true, cancelable: true, composed: true, view: at.element.ownerDocument.defaultView,
    };
    const say = (kind, name) => at.element.dispatchEvent(new (kindOf(at.element, kind))(name, how));
    say("PointerEvent", down ? "pointerdown" : "pointerup");
    say("MouseEvent", down ? "mousedown" : "mouseup");
    if (down && number === 2) say("PointerEvent", "contextmenu");
    if (!down) say("PointerEvent", "auxclick");
  },
  files({ files }) {
    const input = globalThis.slopChosen;
    if (!input?.isConnected) throw new Error("The field for files is gone.");
    const moved = new DataTransfer();
    for (const { name, type, data } of files) {
      const text = atob(data);
      const bytes = new Uint8Array(text.length);
      for (let at = 0; at < text.length; at++) bytes[at] = text.charCodeAt(at);
      moved.items.add(new File([bytes], name, { type }));
    }
    input.files = moved.files;
    tell(input, "input");
    tell(input, "change");
  },
};
act[slop](it);
return "{}";
