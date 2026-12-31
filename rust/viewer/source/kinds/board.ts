/* A canvas to move and zoom in, for maps, drawings and sky pictures.
   board(host, { draw(g, v), box: [x0, y0, x1, y1], flip, tap(x, y, e), over(x, y), max, sharp }) -> { v, fit, redraw, at(e), to, el, snap(w), destroy }. v = { k scale, x, y } with screen = world * k + x */

export interface BoardOptions {
  draw: (g: CanvasRenderingContext2D, v: { k: number; x: number; y: number; w: number; h: number }) => void;
  box: (string | number | boolean)[];
  flip?: boolean;
  compact: boolean;
  wheel: boolean;
  over?: (x: number, y: number) => void;
  tap?: (x: number, y: number, a2?: unknown) => void;
  max?: number;
  min?: number;
}

export function board(host: ChildNode | null, o: BoardOptions) {
  const c = document.createElement("canvas"), g = c.getContext("2d"), v = { k: 1, x: 0, y: 0, w: 1, h: 1, dpr: 1 }, P = new Map(); let raf = 0, moved = 0, pinch = 0, own = false; c.className = "bd"; c.tabIndex = 0; host!.appendChild(c);
  const S = o.flip ? -1 : 1, redraw = () => { if (!raf) raf = requestAnimationFrame(() => { raf = 0; paint(g, v); }); }; function paint(q: CanvasRenderingContext2D | null, w: { k: number; x: number; y: number; w: number; h: number; dpr: number }) { q!.setTransform(w.dpr, 0, 0, w.dpr, 0, 0); q!.clearRect(0, 0, w.w, w.h); o.draw(q!, w); }
  const fit = (B = o.box, pad = 28) => { const w = Math.max(1e-9, (B[2] as number) - (B[0] as number)), h = Math.max(1e-9, (B[3] as number) - (B[1] as number)); v.k = Math.min((v.w - 2 * pad) / w, (v.h - 2 * pad) / h, o.max || 1e9); if (!(v.k > 0)) v.k = 1; v.x = v.w / 2 - ((B[0] as any) + B[2]) / 2 * v.k; v.y = v.h / 2 - S * ((B[1] as any) + B[3]) / 2 * v.k; own = false; redraw(); };
  const size = () => { const r = (host as HTMLElement).getBoundingClientRect(); if (!r.width || !r.height) return; const cx = (v.w / 2 - v.x) / v.k, cy = (v.h / 2 - v.y) / v.k; v.w = r.width; v.h = r.height; v.dpr = Math.min(2, devicePixelRatio || 1); c.width = Math.round(v.w * v.dpr); c.height = Math.round(v.h * v.dpr); if (own) { v.x = v.w / 2 - cx * v.k; v.y = v.h / 2 - cy * v.k; redraw(); } else fit(); };
  const zoom = (f: number, x = v.w / 2, y = v.h / 2) => { const k = Math.min(o.max || 1e9, Math.max(o.min || 1e-9, v.k * f)); f = k / v.k; v.x = x - (x - v.x) * f; v.y = y - (y - v.y) * f; v.k = k; own = true; redraw(); }, at = (e: MouseEvent) => { const r = c.getBoundingClientRect(), x = e.clientX - r.left, y = e.clientY - r.top; return [(x - v.x) / v.k, S * (y - v.y) / v.k, x, y]; };
  c.addEventListener("wheel", (e) => { if (o.compact && !e.ctrlKey && !e.metaKey) return; e.preventDefault(); const r = c.getBoundingClientRect(); if (e.ctrlKey || e.metaKey || Math.abs(e.deltaY) > 40 || o.wheel) zoom(Math.exp(-e.deltaY * (e.ctrlKey ? .012 : .0022)), e.clientX - r.left, e.clientY - r.top); else { v.x -= e.deltaX; v.y -= e.deltaY; own = true; redraw(); } }, { passive: false });
  c.addEventListener("pointerdown", (e) => { c.setPointerCapture(e.pointerId); P.set(e.pointerId, e); moved = P.size > 1 ? 99 : 0; pinch = 0; }); c.addEventListener("pointermove", (e) => { const p = P.get(e.pointerId); if (!p) { if (o.over) o.over(...(at(e) as [number, number])); return; } if (P.size === 2) { P.set(e.pointerId, e); const [a, b] = [...P.values()], d = Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY), r = c.getBoundingClientRect(); if (pinch) zoom(d / pinch, (a.clientX + b.clientX) / 2 - r.left, (a.clientY + b.clientY) / 2 - r.top); pinch = d; return; } const dx = e.clientX - p.clientX, dy = e.clientY - p.clientY; moved += Math.abs(dx) + Math.abs(dy); if (moved > 5) { v.x += dx; v.y += dy; own = true; redraw(); P.set(e.pointerId, e); c.classList.add("mv"); } });
  const up = (e: PointerEvent) => { if (!P.delete(e.pointerId)) return; c.classList.remove("mv"); if (e.type === "pointerup" && moved <= 5 && o.tap) o.tap(...(at(e) as [number, number]), e); }; c.addEventListener("pointerup", up); c.addEventListener("pointercancel", up); c.addEventListener("dblclick", (e) => { const q = at(e); zoom(2, q[2], q[3]); });
  c.addEventListener("keydown", (e) => { const K = { "+": () => zoom(1.4), "=": () => zoom(1.4), "-": () => zoom(1 / 1.4), 0: () => fit(), ArrowLeft: () => { v.x += 60; }, ArrowRight: () => { v.x -= 60; }, ArrowUp: () => { v.y += 60; }, ArrowDown: () => { v.y -= 60; } }[e.key]; if (!K || e.metaKey || e.ctrlKey) return; e.preventDefault(); e.stopPropagation(); K(); if (e.key !== "0") own = true; redraw(); });
  const b = document.createElement("div"); b.className = "bd-z"; b.innerHTML = '<button type="button" data-z="1.5" aria-label="Zoom in"><svg viewBox="0 0 24 24"><path d="M12 5v14M5 12h14"/></svg></button><button type="button" data-z="0.667" aria-label="Zoom out"><svg viewBox="0 0 24 24"><path d="M5 12h14"/></svg></button><button type="button" data-z="0" aria-label="Show all"><svg viewBox="0 0 24 24"><path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"/></svg></button>'; b.addEventListener("click", (e) => { const z = (e.target as HTMLElement).closest("[data-z]"); if (z) +z.dataset.z! ? zoom(+z.dataset.z!) : fit(); }); host!.appendChild(b);
  const ro = new ResizeObserver(size); ro.observe(host as Element); size(); const mo = new MutationObserver(redraw); mo.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "data-look"] });
  return { v, el: c, fit, zoom, redraw, at, snap(w = 2400) { const q = document.createElement("canvas"), f = w / Math.max(v.w, v.h); q.width = Math.round(v.w * f); q.height = Math.round(v.h * f); paint(q.getContext("2d"), { ...v, dpr: f }); return q; }, destroy() { ro.disconnect(); mo.disconnect(); cancelAnimationFrame(raf); c.remove(); b.remove(); } };
}
export const css = (el: ChildNode | null, n: string, d: string) => getComputedStyle(el as Element).getPropertyValue(n).trim() || d;
export const SERIES = ["#2f80ed", "#f2994a", "#27ae60", "#eb5757", "#9b51e0", "#00a3a3", "#d4a017", "#e056a0", "#6b7280", "#8d6e63"];
