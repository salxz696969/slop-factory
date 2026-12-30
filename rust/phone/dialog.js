// Centered modal dialogs for confirmations and text prompts.
import { esc } from "./words.js";

const $ = (id) => document.getElementById(id);

let active = null;

export const isDialogOpen = () => !!active;

export function closeDialog(value = null) {
  if (!active) return;
  const { resolve, opener, cleanup } = active;
  active = null;
  cleanup();
  const dialog = $("dialog");
  const scrim = $("dialog-scrim");
  dialog.classList.add("closing");
  dialog.classList.remove("on");
  scrim.classList.remove("on");
  setTimeout(() => {
    if (active) return;
    dialog.classList.remove("closing");
    dialog.hidden = true;
    scrim.hidden = true;
    dialog.innerHTML = "";
  }, 160);
  if (opener && typeof opener.focus === "function" && opener.isConnected) {
    try {
      opener.focus({ preventScroll: true });
    } catch {
      // Ignore focus errors if element is no longer focusable.
    }
  }
  resolve(value);
}

function openBase(html, onKey, initialFocusSelector) {
  if (active) closeDialog(null);
  const opener = document.activeElement;
  const dialog = $("dialog");
  const scrim = $("dialog-scrim");
  dialog.innerHTML = html;
  dialog.classList.remove("closing");
  dialog.hidden = false;
  scrim.hidden = false;
  // Force reflow so entry animation plays.
  void dialog.offsetWidth;
  dialog.classList.add("on");
  scrim.classList.add("on");

  const trap = (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      return closeDialog(null);
    }
    if (event.key === "Tab") {
      const focusable = [...dialog.querySelectorAll("button:not(:disabled), input:not(:disabled)")];
      if (!focusable.length) return;
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    }
    onKey?.(event);
  };

  const onScrim = () => closeDialog(null);
  document.addEventListener("keydown", trap, true);
  scrim.addEventListener("click", onScrim);

  return new Promise((resolve) => {
    active = {
      resolve,
      opener,
      cleanup() {
        document.removeEventListener("keydown", trap, true);
        scrim.removeEventListener("click", onScrim);
      },
    };
    requestAnimationFrame(() => {
      const target = dialog.querySelector(initialFocusSelector);
      target?.focus?.({ preventScroll: true });
      if (target?.tagName === "INPUT") target.select();
    });
  });
}

/**
 * Shows a centered confirmation alertdialog.
 * actions: [{ label, kind: "danger"|"secondary"|"ghost"|"primary", value, disabled? }]
 */
export function confirmDialog({ iconSvg = "", tone = "danger", title, body, actions }) {
  const buttons = actions
    .map((action, idx) => {
      const cls =
        {
          danger: "btn-danger",
          primary: "btn-primary",
          secondary: "btn-2",
          ghost: "btn-ghost",
        }[action.kind] ?? "btn-2";
      return `<button type="button" class="tap ${cls}" data-dialog-idx="${idx}"${action.disabled ? " disabled" : ""}>${esc(action.label)}</button>`;
    })
    .join("");
  const html = `${iconSvg ? `<div class="icon tone-${esc(tone)}" aria-hidden="true">${iconSvg}</div>` : ""}<h2>${esc(title)}</h2>${body ? `<p>${esc(body)}</p>` : ""}<div class="act">${buttons}</div>`;
  const cancelIdx = actions.findLastIndex((a) => !a.disabled && a.kind !== "danger");
  const focusSel = cancelIdx >= 0 ? `[data-dialog-idx="${cancelIdx}"]` : "button:not(:disabled)";
  const promise = openBase(html, null, focusSel);
  $("dialog").onclick = (event) => {
    const btn = event.target.closest("[data-dialog-idx]");
    if (!btn || btn.disabled) return;
    const action = actions[Number(btn.dataset.dialogIdx)];
    closeDialog(action ? action.value : null);
  };
  return promise;
}

/**
 * Shows a centered text-input dialog (used for Rename chat).
 */
export function promptDialog({ title, value = "", placeholder = "", confirmLabel = "Save" }) {
  const html = `<h2>${esc(title)}</h2><input type="text" class="dialog-input" value="${esc(value)}" placeholder="${esc(placeholder)}" autocomplete="off" enterkeyhint="done" /><div class="act two"><button type="button" class="tap btn-2" data-prompt="cancel">Cancel</button><button type="button" class="tap btn-primary" data-prompt="save"${value.trim() ? "" : " disabled"}>${esc(confirmLabel)}</button></div>`;
  const promise = openBase(
    html,
    (event) => {
      if (event.key === "Enter") {
        event.preventDefault();
        const input = $("dialog").querySelector(".dialog-input");
        const next = input?.value.trim() ?? "";
        if (next) closeDialog(next);
      }
    },
    ".dialog-input",
  );
  const dialog = $("dialog");
  const input = dialog.querySelector(".dialog-input");
  const save = dialog.querySelector('[data-prompt="save"]');
  input.oninput = () => {
    save.disabled = !input.value.trim();
  };
  dialog.onclick = (event) => {
    const btn = event.target.closest("[data-prompt]");
    if (!btn || btn.disabled) return;
    if (btn.dataset.prompt === "cancel") closeDialog(null);
    else closeDialog(input.value.trim() || null);
  };
  return promise;
}
