// Touch gestures: iOS standalone edge swipe-back, sheet drag physics, and row swipe/long-press actions.

const clamp = (v, min, max) => Math.min(max, Math.max(min, v));

/** True when the finger starts on something that would scroll left under a swipe to the right. */
function scrollsSideways(target, stop) {
  for (let el = target; el && el !== stop; el = el.parentElement) {
    if (el.scrollLeft > 0 && el.scrollWidth > el.clientWidth + 1) return true;
  }
  return false;
}

/**
 * Interactive swipe back from the chat to the list, started anywhere on the chat so that one thumb reaches it.
 * In Safari itself the first 24 points of the left edge stay Safari's own swipe through history.
 * `onComplete(settle)` changes the screen; it calls `settle` once the list is shown, which drops the finger's
 * inline transforms without a second slide.
 */
export function setupEdgeBack({ app, home, thread, shade, under, canStart, onComplete, canArchive, onArchive, reducedMotion }) {
  const inBrowser = matchMedia("(display-mode: browser)");
  let armed = false;
  let fromEdge = false;
  /** A swipe to the left archives the chat, with what it does shown on the ground under it. */
  let left = false;
  let locked = false;
  let startX = 0;
  let startY = 0;
  let lastX = 0;
  let lastT = 0;
  let vx = 0;
  let dx = 0;
  let raf = 0;

  const underWord = () => under?.querySelector(".swipe-under-word");

  // The word sits on the screen's right edge, so the same x keeps it there as the screen moves.
  const placeWord = (x, transition = "none") => {
    const word = underWord();
    if (!word) return;
    word.style.transition = transition;
    word.style.transform = `translateX(${x}px)`;
  };

  const clearInline = () => {
    home.style.transition = "";
    home.style.transform = "";
    home.style.willChange = "";
    thread.style.transition = "";
    thread.style.transform = "";
    thread.style.willChange = "";
    shade.style.transition = "";
    shade.style.opacity = "";
    if (under) {
      under.style.transition = "";
      under.style.opacity = "";
    }
    const word = underWord();
    if (word) {
      word.style.transition = "";
      word.style.transform = "";
    }
  };

  // The list is in place: drop the finger's transforms with transitions off, so nothing slides a second time.
  const settle = () => {
    app.classList.add("still");
    clearInline();
    requestAnimationFrame(() => requestAnimationFrame(() => app.classList.remove("still")));
  };

  const paint = () => {
    raf = 0;
    if (left) {
      thread.style.transform = `translateX(${dx}px)`;
      if (under) under.style.opacity = String(clamp(-dx / 90, 0, 1));
      placeWord(dx);
      return;
    }
    const w = Math.max(1, innerWidth);
    const p = clamp(dx / w, 0, 1);
    thread.style.transform = `translateX(${dx}px)`;
    if (!reducedMotion.matches) {
      home.style.transform = `translateX(${-25 + 25 * p}%)`;
    }
    shade.style.opacity = String(0.35 * (1 - p));
  };

  const onStart = (event) => {
    if (event.touches.length !== 1) return;
    if (!canStart()) return;
    const t = event.touches[0];
    fromEdge = t.clientX <= 24;
    if (fromEdge && inBrowser.matches) return;
    if (event.target.closest("input, textarea, [contenteditable], .grip")) return;
    if (scrollsSideways(event.target, thread)) return;
    // Dragging the handles of selected text is not a swipe.
    const selection = document.getSelection();
    if (selection && !selection.isCollapsed && thread.contains(selection.anchorNode)) return;
    armed = true;
    locked = false;
    startX = lastX = t.clientX;
    startY = t.clientY;
    lastT = event.timeStamp;
    vx = 0;
    dx = 0;
  };

  const onMove = (event) => {
    if (!armed || event.touches.length !== 1) return;
    const t = event.touches[0];
    const moveX = t.clientX - startX;
    const moveY = t.clientY - startY;
    if (!locked) {
      if (Math.abs(moveY) > 10 && Math.abs(moveY) >= Math.abs(moveX)) {
        armed = false;
        return;
      }
      // Away from the edge the swipe has to be clearly sideways, so that scrolling the chat never goes back.
      const sideways = Math.abs(moveX) > 1.8 * Math.abs(moveY);
      if (!fromEdge && moveX < -16 && sideways && canArchive?.()) {
        locked = true;
        left = true;
        thread.style.transition = "none";
        thread.style.willChange = "transform";
        if (under) under.style.transition = "none";
        placeWord(0);
      } else if (moveX > (fromEdge ? 10 : 16) && moveX > (fromEdge ? 1.2 : 1.8) * Math.abs(moveY)) {
        locked = true;
        left = false;
        home.style.transition = "none";
        thread.style.transition = "none";
        shade.style.transition = "none";
        home.style.willChange = "transform";
        thread.style.willChange = "transform";
      } else return;
    }
    event.preventDefault();
    const dt = Math.max(1, event.timeStamp - lastT);
    const inst = (t.clientX - lastX) / dt;
    vx = vx * 0.4 + inst * 0.6;
    lastX = t.clientX;
    lastT = event.timeStamp;
    dx = left ? Math.min(0, moveX) : Math.max(0, moveX);
    if (!raf) raf = requestAnimationFrame(paint);
  };

  const finish = () => {
    if (!armed) return;
    armed = false;
    if (raf) {
      cancelAnimationFrame(raf);
      raf = 0;
    }
    if (!locked) return;
    locked = false;
    const w = Math.max(1, innerWidth);
    if (left) {
      left = false;
      const p = clamp(-dx / w, 0, 1);
      const archive = (p > 0.3 || vx < -0.35) && vx <= 0.05;
      if (archive && reducedMotion.matches) return onArchive(settle);
      const ease = archive ? "220ms cubic-bezier(0.22, 1, 0.36, 1)" : "260ms cubic-bezier(0.32, 0.72, 0, 1)";
      thread.style.transition = `transform ${ease}`;
      thread.style.transform = archive ? "translateX(-100%)" : "translateX(0px)";
      if (under) {
        under.style.transition = `opacity ${ease}`;
        under.style.opacity = archive ? "1" : "0";
        placeWord(archive ? -(under.offsetWidth || w) : 0, `transform ${ease}`);
      }
      setTimeout(() => (archive ? onArchive(settle) : clearInline()), archive ? 236 : 280);
      return;
    }
    const p = clamp(dx / w, 0, 1);
    const complete = (p > 0.4 || vx > 0.35) && vx >= -0.05;
    if (reducedMotion.matches) {
      if (complete) onComplete(settle);
      else clearInline();
      return;
    }
    if (complete) {
      const ms = clamp(((1 - p) * w) / Math.max(vx, 1), 160, 320);
      const ease = `${ms}ms cubic-bezier(0.22, 1, 0.36, 1)`;
      thread.style.transition = `transform ${ease}`;
      home.style.transition = `transform ${ease}`;
      shade.style.transition = `opacity ${ease}`;
      thread.style.transform = "translateX(100%)";
      home.style.transform = "translateX(0%)";
      shade.style.opacity = "0";
      setTimeout(() => onComplete(settle), ms + 16);
    } else {
      const ease = "260ms cubic-bezier(0.32, 0.72, 0, 1)";
      thread.style.transition = `transform ${ease}`;
      home.style.transition = `transform ${ease}`;
      shade.style.transition = `opacity ${ease}`;
      thread.style.transform = "translateX(0px)";
      home.style.transform = "translateX(-25%)";
      shade.style.opacity = "0.35";
      setTimeout(clearInline, 280);
    }
  };

  thread.addEventListener("touchstart", onStart, { passive: true });
  thread.addEventListener("touchmove", onMove, { passive: false });
  thread.addEventListener("touchend", finish, { passive: true });
  thread.addEventListener("touchcancel", finish, { passive: true });
  return () => {
    thread.removeEventListener("touchstart", onStart);
    thread.removeEventListener("touchmove", onMove);
    thread.removeEventListener("touchend", finish);
    thread.removeEventListener("touchcancel", finish);
  };
}

/**
 * Drag-to-dismiss / collapse physics for bottom sheets (`#sheet` and `#btw`).
 * Supports grip/header drag + body scroll-top handoff, live scrim fade, and Btw card-stack unscaling.
 */
export function attachSheetDrag({ sheet, scrim, thread, baseScrim = 0.56, scaleThread = false, onDismiss, reducedMotion }) {
  sheet._dragCleanup?.();
  let startY = null;
  let lastY = 0;
  let lastT = 0;
  let vy = 0;
  let y = 0;
  let active = false;
  let bodyDrag = false;

  const isScrollBody = (target) => target.closest(".body, .talk");

  const start = (event) => {
    if (event.button && event.button !== 0) return;
    if (event.target.closest("input, textarea, select")) return;
    const btn = event.target.closest("button");
    const grip = event.target.closest(".grip");
    const head = event.target.closest("header, .btw-context");
    if (btn && !grip) return;
    const scroller = isScrollBody(event.target);
    if (!grip && !head) {
      if (!scroller || scroller.scrollTop > 1) return;
      bodyDrag = true;
    } else {
      bodyDrag = false;
    }
    const point = event.touches ? event.touches[0] : event;
    startY = lastY = point.clientY;
    lastT = event.timeStamp;
    vy = 0;
    y = 0;
    active = false;
  };

  const move = (event) => {
    if (startY === null) return;
    const point = event.touches ? event.touches[0] : event;
    const dy = point.clientY - startY;
    if (!active) {
      if (Math.abs(dy) < 6) return;
      if (bodyDrag && dy < 0) {
        startY = null;
        return;
      }
      active = true;
      sheet.classList.add("drag");
      sheet.style.willChange = "transform";
      scrim.style.transition = "none";
      if (scaleThread && thread && !reducedMotion.matches) {
        thread.style.transition = "none";
      }
    }
    if (event.cancelable) event.preventDefault();
    const dt = Math.max(1, event.timeStamp - lastT);
    vy = vy * 0.35 + ((point.clientY - lastY) / dt) * 0.65;
    lastY = point.clientY;
    lastT = event.timeStamp;
    const h = Math.max(200, sheet.offsetHeight || innerHeight * 0.8);
    y = dy > 0 ? dy : dy * 0.2;
    sheet.style.transform = `translateY(${y}px)`;
    const progress = clamp(Math.max(0, y) / h, 0, 1);
    scrim.style.opacity = String(baseScrim * (1 - progress));
    if (scaleThread && thread && !reducedMotion.matches) {
      const s = 0.94 + 0.06 * progress;
      const ty = 8 * (1 - progress);
      const rad = 16 * (1 - progress);
      thread.style.transform = `scale(${s}) translateY(${ty}px)`;
      thread.style.borderRadius = `${rad}px`;
    }
  };

  const end = () => {
    if (startY === null) return;
    startY = null;
    if (!active) return;
    active = false;
    sheet.classList.remove("drag");
    sheet.style.willChange = "";
    scrim.style.transition = "";
    scrim.style.opacity = "";
    if (scaleThread && thread) {
      thread.style.transition = "";
      thread.style.transform = "";
      thread.style.borderRadius = "";
    }
    const h = Math.max(200, sheet.offsetHeight || innerHeight * 0.8);
    if (y > Math.min(160, h * 0.3) || vy > 0.5) {
      sheet.dataset.dragged = "1";
      setTimeout(() => delete sheet.dataset.dragged, 80);
      onDismiss();
    } else {
      sheet.style.transform = "";
    }
  };

  const onPointerDown = (e) => e.pointerType === "mouse" && start(e);
  const onPointerMove = (e) => e.pointerType === "mouse" && move(e);
  const onPointerUp = (e) => e.pointerType === "mouse" && end(e);

  sheet.addEventListener("touchstart", start, { passive: true });
  sheet.addEventListener("touchmove", move, { passive: false });
  sheet.addEventListener("touchend", end, { passive: true });
  sheet.addEventListener("touchcancel", end, { passive: true });
  sheet.addEventListener("pointerdown", onPointerDown);
  window.addEventListener("pointermove", onPointerMove);
  window.addEventListener("pointerup", onPointerUp);

  const grip = sheet.querySelector(".grip");
  if (grip) {
    grip.onclick = () => {
      if (!sheet.dataset.dragged) onDismiss();
    };
  }

  sheet._dragCleanup = () => {
    sheet.removeEventListener("touchstart", start);
    sheet.removeEventListener("touchmove", move);
    sheet.removeEventListener("touchend", end);
    sheet.removeEventListener("touchcancel", end);
    sheet.removeEventListener("pointerdown", onPointerDown);
    window.removeEventListener("pointermove", onPointerMove);
    window.removeEventListener("pointerup", onPointerUp);
  };
}

/**
 * Delegated swipe actions + long-press on list rows (Home thread rows & Idea rows).
 */
export function setupRowGestures({
  container,
  scrollContainer,
  leftWidth = 152,
  rightWidth = 84,
  enableRight = true,
  fullSwipe = false,
  canArchive,
  onFullLeft,
  onRight,
  onLongPress,
}) {
  let openRow = null;
  let current = null;
  let face = null;
  let startX = 0;
  let startY = 0;
  let baseOffset = 0;
  let dx = 0;
  let locked = false;
  let holdTimer = null;
  let lastX = 0;
  let lastT = 0;
  let vx = 0;

  const closeOpen = (except = null) => {
    if (openRow && openRow !== except) {
      const f = openRow.querySelector(".swipe-face");
      if (f) f.style.transform = "";
      openRow.classList.remove("swiped-left", "swiped-right", "swiping");
      openRow = null;
    }
  };

  const cancelHold = () => {
    if (holdTimer) {
      clearTimeout(holdTimer);
      holdTimer = null;
    }
    current?.classList.remove("holding");
  };

  container.addEventListener(
    "touchstart",
    (event) => {
      if (event.touches.length !== 1) return;
      const row = event.target.closest(".swipe-row");
      if (!row) return void closeOpen();
      if (event.target.closest(".swipe-act")) return;
      closeOpen(row);
      current = row;
      face = row.querySelector(".swipe-face");
      if (!face) return;
      const t = event.touches[0];
      startX = lastX = t.clientX;
      startY = t.clientY;
      lastT = event.timeStamp;
      vx = 0;
      baseOffset = row.classList.contains("swiped-left") ? -leftWidth : 0;
      dx = baseOffset;
      locked = false;
      if (onLongPress) {
        holdTimer = setTimeout(() => {
          holdTimer = null;
          if (!current || locked) return;
          current.classList.add("holding");
          const target = current;
          current = null;
          setTimeout(() => target.classList.remove("holding"), 180);
          onLongPress(target);
        }, 450);
      }
    },
    { passive: true },
  );

  container.addEventListener(
    "touchmove",
    (event) => {
      if (!current || !face || event.touches.length !== 1) return;
      const t = event.touches[0];
      const moveX = t.clientX - startX;
      const moveY = t.clientY - startY;
      if (Math.hypot(moveX, moveY) > 8) cancelHold();
      if (!locked) {
        if (Math.abs(moveY) > 10 && Math.abs(moveY) >= Math.abs(moveX)) {
          current = null;
          return;
        }
        if (Math.abs(moveX) > 10 && Math.abs(moveX) > 1.3 * Math.abs(moveY)) {
          locked = true;
          current.classList.add("swiping");
          face.style.transition = "none";
        } else return;
      }
      event.preventDefault();
      const dt = Math.max(1, event.timeStamp - lastT);
      vx = vx * 0.4 + ((t.clientX - lastX) / dt) * 0.6;
      lastX = t.clientX;
      lastT = event.timeStamp;
      if (fullSwipe && moveX <= 0) {
        // The row follows the finger one to one; past the line the sign grows to say that letting go archives.
        dx = moveX;
        face.style.transform = `translateX(${dx}px)`;
        const w = current.offsetWidth || 360;
        const ready = -dx > w * 0.35;
        if (ready !== current.classList.contains("full-left")) current.classList.toggle("full-left", ready);
        current.style.setProperty("--pull", String(clamp(-dx / (w * 0.35), 0, 1)));
        current.style.setProperty("--drag-l", `${-dx}px`);
        current.style.setProperty("--drag-r", "0px");
        return;
      }
      if (fullSwipe && enableRight && moveX > 0) {
        // To the right as well: the action grows with the finger and rides at the row's edge.
        dx = moveX > 120 ? 120 + (moveX - 120) * 0.4 : moveX;
        face.style.transform = `translateX(${dx}px)`;
        current.classList.toggle("full-right", dx > 84);
        current.style.setProperty("--drag-r", `${dx}px`);
        current.style.setProperty("--drag-l", "0px");
        return;
      }
      let raw = baseOffset + moveX;
      if (!enableRight && raw > 0) raw = raw * 0.15;
      if (raw < -leftWidth) {
        const extra = raw + leftWidth;
        raw = -leftWidth + extra * 0.45;
      } else if (raw > rightWidth) {
        raw = rightWidth + (raw - rightWidth) * 0.25;
      }
      dx = raw;
      face.style.transform = `translateX(${dx}px)`;
      const w = current.offsetWidth || 360;
      current.classList.toggle("full-left", -dx > w * 0.55);
      current.classList.toggle("full-right", enableRight && dx > 72);
    },
    { passive: false },
  );

  const finish = () => {
    cancelHold();
    if (!current || !face) return;
    const row = current;
    const rowFace = face;
    current = null;
    face = null;
    if (!locked) return;
    locked = false;
    row.classList.remove("swiping", "full-left", "full-right");
    rowFace.style.transition = "";
    const w = row.offsetWidth || 360;
    if (fullSwipe && dx > 0 && enableRight) {
      rowFace.style.transform = "";
      row.style.setProperty("--drag-r", "0px");
      if (dx > 84) onRight?.(row);
      row.dataset.swiped = "1";
      setTimeout(() => delete row.dataset.swiped, 120);
      return;
    }
    if (fullSwipe && dx < 0) {
      row.style.removeProperty("--pull");
      const archive = (-dx > w * 0.35 || vx < -0.6) && vx < 0.1 && (canArchive?.(row) ?? true);
      if (!archive) {
        rowFace.style.transform = "";
        row.style.setProperty("--drag-l", "0px");
      } else {
        row.style.setProperty("--drag-l", `${w}px`);
        // Off to the left, then the row closes up, then the list changes.
        rowFace.style.transition = "transform 200ms cubic-bezier(0.22, 1, 0.36, 1)";
        rowFace.style.transform = "translateX(-100%)";
        row.classList.add("leaving");
        const height = row.offsetHeight;
        row.style.height = `${height}px`;
        setTimeout(() => {
          row.style.transition = "height 180ms cubic-bezier(0.4, 0, 0.2, 1), opacity 180ms";
          row.style.height = "0px";
          row.style.opacity = "0";
        }, 190);
        setTimeout(() => onFullLeft?.(row), 380);
        // Should the list not take the row away (the move failed), it comes back.
        setTimeout(() => {
          if (!row.isConnected) return;
          row.classList.remove("leaving");
          for (const name of ["height", "opacity", "transition"]) row.style.removeProperty(name);
          rowFace.style.transition = "";
          rowFace.style.transform = "";
          row.style.setProperty("--drag-l", "0px");
        }, 2000);
      }
      row.dataset.swiped = "1";
      setTimeout(() => delete row.dataset.swiped, 120);
      return;
    }
    if (-dx > w * 0.55 && onFullLeft) {
      rowFace.style.transform = "";
      row.classList.remove("swiped-left");
      openRow = null;
      onFullLeft(row);
    } else if (enableRight && dx > 72 && onRight) {
      rowFace.style.transform = "";
      row.classList.remove("swiped-left");
      openRow = null;
      onRight(row);
    } else if (-dx > leftWidth * 0.45) {
      rowFace.style.transform = `translateX(${-leftWidth}px)`;
      row.classList.add("swiped-left");
      openRow = row;
    } else {
      rowFace.style.transform = "";
      row.classList.remove("swiped-left");
      if (openRow === row) openRow = null;
    }
    row.dataset.swiped = "1";
    setTimeout(() => delete row.dataset.swiped, 120);
  };

  container.addEventListener("touchend", finish, { passive: true });
  container.addEventListener("touchcancel", finish, { passive: true });
  scrollContainer?.addEventListener("scroll", () => closeOpen(), { passive: true });

  return { closeOpen };
}
