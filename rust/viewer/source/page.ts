/* The page that shows files in the window: code in an editor, and what the window cannot draw itself. The app calls
   `slop(message)`, and the page answers with `tell(message)`. rust-ui/src/files_page.rs is the other end. */
import { mount as player } from "./kinds/player.js";
import type { ToolApp } from "./kinds/views.js";
import type { Edit, Look } from "./editor.js";

interface View { do: "view"; key: string; name: string; kind: string; ext: string; url: string; stamp: string; plays?: boolean }
type Message = View | (Edit & { do: "edit" }) | { do: "look"; look: Look } | { do: "rest" } | { do: "run"; action: string } | { do: "drop"; key: string };

const host = document.getElementById("view")!, code = document.getElementById("code")!;
const wire = window as any;
const tell = (message: unknown) => {
  const words = JSON.stringify(message);
  if (wire.webkit?.messageHandlers?.slop) wire.webkit.messageHandlers.slop.postMessage(words);
  else wire.chrome?.webview?.postMessage(words);
};

let look: Look | undefined, shown = "", turn = 0, ends: (() => void)[] = [];
let editor: Promise<typeof import("./editor.js")> | undefined;
const withEditor = () => (editor ??= import("./editor.js").then(async (it) => { await it.start(code, tell); if (look) it.wear(look); return it; }));

/** Nothing in a document may run or load anything by itself. */
function clean(html: string) {
  const page = new DOMParser().parseFromString(html, "text/html");
  page.querySelectorAll("script,style,iframe,object,embed,form,link,meta,base,template").forEach((it) => it.remove());
  page.querySelectorAll("*").forEach((it) => {
    for (const { name, value } of [...it.attributes])
      if (/^on|^style$|^srcdoc$/i.test(name) || (/^(href|src|xlink:href|action|formaction)$/i.test(name) && /^\s*(javascript|vbscript|data:text)/i.test(value))) it.removeAttribute(name);
  });
  return page.body.innerHTML;
}

const extOf = (name: string) => /\.([a-z0-9]+)$/i.exec(name)?.[1].toLowerCase() ?? "";
const made = (tag: string, cls: string, words = "") => { const it = document.createElement(tag); it.className = cls; it.textContent = words; return it; };
const card = (box: HTMLElement, title: string, words: string) => { const it = made("div", "say"); it.append(made("b", "", title), made("p", "", words)); box.replaceChildren(it); };

const app: ToolApp = {
  toast: () => {}, clean, download: () => {},
  renderBlob: (box, blob, name) => { const url = URL.createObjectURL(blob), kills = [() => URL.revokeObjectURL(url)]; const kind = KINDS.find(([, ends]) => ends.test(extOf(name)))?.[0] ?? "text"; void draw(box as HTMLElement, { kind, name, ext: extOf(name), url }, kills, () => true); return () => kills.forEach((it) => it()); },
};
/* Only for files within archives. The app says the kind of all others. */
const KINDS: [string, RegExp][] = [
  ["image", /^(png|jpe?g|gif|webp|avif|bmp|ico|svg|apng|jfif|tiff?|tga|exr|hdr|psd|hei[cf])$/], ["video", /^(mp4|webm|mov|m4v|ogv)$/], ["audio", /^(mp3|wav|og[ga]|m4a|aac|flac|opus|weba)$/],
  ["model", /^(glb|gltf|obj|stl|ply|fbx|3mf|dae|usd[zac]?|3ds|amf|wrl|vrml|vox|pcd|xyz|vt[kp]|lwo|md2|bvh|gcode|nc)$/], ["word", /^(docx|odt|rtf)$/], ["sheet", /^(xls[xmb]?|ods|numbers)$/], ["slides", /^pptx$/], ["table", /^[ct]sv$/],
  ["zip", /^(zip|tar|t?gz|jar|cbz|apk)$/], ["draw", /^dxf$/], ["map", /^(geojson|topojson|km[lz]|gpx|tcx|shp)$/], ["sky", /^(fits?|fts)$/], ["font", /^([to]tf|woff2?)$/], ["book", /^epub$/], ["mail", /^(eml|ics|ical|vcf|mbox)$/], ["nb", /^ipynb$/], ["diagram", /^(mmd|mermaid)$/],
];

async function draw(box: HTMLElement, it: { kind: string; name: string; ext: string; url: string }, kills: (() => void)[], still: () => boolean) {
  const { kind, name, ext, url } = it;
  const blob = async () => { const got = await fetch(url); if (!got.ok) throw new Error("gone"); return got.blob(); };
  const fail = () => { if (still()) card(box, "This file couldn’t be shown", kind === "video" || kind === "audio" ? "It is in a format that can’t be played here. An app on your computer may play it." : "It may be damaged, or made in a way that can’t be read here."); };
  try {
    if (kind === "video" || kind === "audio") return void kills.push(player(box, { url: kind === "video" ? url + "#t=0.01" : url, kind, title: name, onError: fail }));
    if (kind === "image") {
      let from = url;
      // The server gives it without its type.
      if (ext === "svg" || ext === "avif") { from = URL.createObjectURL(new Blob([await blob()], { type: ext === "svg" ? "image/svg+xml" : "image/avif" })); kills.push(() => URL.revokeObjectURL(from)); }
      if (/^(tiff?|tga|exr|hdr|psd|hei[cf])$/.test(ext)) { from = URL.createObjectURL((await (await import("./kinds/pics.js")).png((await blob()) as File, ext)) as Blob); kills.push(() => URL.revokeObjectURL(from)); }
      const picture = made("img", "pic") as HTMLImageElement; picture.alt = name; picture.src = from; await picture.decode(); if (still()) box.replaceChildren(picture); return;
    }
    const data = await blob(); if (!still()) return;
    if (kind === "model") {
      const [three, bytes] = await Promise.all([import("./kinds/model.js"), data.arrayBuffer()]); if (!still()) return;
      const stage = made("div", "stage"); box.replaceChildren(stage); const it = await three.mount(stage, bytes, ext, { wheel: true });
      if (still()) kills.push(() => it.destroy()); else it.destroy(); return;
    }
    if (kind === "word") { const html = await (await import("./kinds/words.js")).toHtml(data as File, ext); if (still()) { const page = made("div", "doc paper"); page.innerHTML = clean(html); box.replaceChildren(page); } return; }
    if (kind === "sheet") {
      const sheets = (await import("./kinds/office.js")).sheets(await data.arrayBuffer()) as { name: string; html: string }[]; if (!still()) return;
      const names = made("nav", "sheets"), body = made("div", "vw-t"), show = (at: number) => { body.innerHTML = clean(sheets[at].html); body.scrollTo(0, 0); [...names.children].forEach((it, n) => it.classList.toggle("on", n === at)); };
      sheets.forEach((sheet, at) => { const button = made("button", "", sheet.name); button.addEventListener("click", () => show(at)); names.append(button); });
      box.replaceChildren(...(sheets.length > 1 ? [names] : []), body); show(0); return;
    }
    if (kind === "slides") {
      const slides = (await (await import("./kinds/office.js")).slides(await data.arrayBuffer())) as { texts: string[]; images: string[] }[]; if (!still()) return;
      const page = made("div", "slides"); slides.forEach((slide, at) => { const one = made("section", ""); one.append(made("small", "", `Slide ${at + 1}`), ...slide.texts.map((words) => made("p", "", words)), ...slide.images.map((from) => { kills.push(() => URL.revokeObjectURL(from)); const it = made("img", "") as HTMLImageElement; it.src = from; it.alt = ""; return it; })); page.append(one); });
      box.replaceChildren(page); return;
    }
    const views = await import("./kinds/views.js"); if (!still()) return;
    if (/^(table|diagram|page|json)$/.test(kind)) return await views.text(box, await data.text(), { ext, dark: !!look?.dark });
    if (kind === "text") {
      const bytes = new Uint8Array(await data.slice(0, 4096).arrayBuffer()); if (bytes.includes(0)) return card(box, "No preview", "This kind of file can’t be shown here.");
      return box.replaceChildren(made("pre", "plain", await data.slice(0, 2e6).text()));
    }
    box.replaceChildren(); const view = await views.open(box, data as File, { kind, ext, name, compact: false, app });
    if (view?.destroy) { if (still()) kills.push(() => view.destroy()); else view.destroy(); }
  } catch (error) { console.warn(error); fail(); }
}

async function show(it: View) {
  const name = `${it.key}\n${it.stamp}`;
  document.body.dataset.shows = "view";
  if (shown === name) return;
  leave(); shown = name; const mine = ++turn;
  host.replaceChildren(made("div", "wait")); await draw(host, it, ends, () => mine === turn);
  if (it.plays && mine === turn) void host.querySelector<HTMLMediaElement>("video,audio")?.play().catch(() => {});
}

function leave() { turn++; ends.forEach((it) => { try { it(); } catch { /* It is gone already. */ } }); ends = []; shown = ""; host.replaceChildren(); }

wire.slop = (message: Message) => {
  if (message.do === "look") {
    look = message.look; const root = document.documentElement; root.dataset.theme = look.dark ? "dark" : "light";
    for (const [name, value] of Object.entries(look.page)) root.style.setProperty("--" + name, value);
    root.dataset.look = String(Date.now()); void editor?.then((it) => it.wear(look!));
  } else if (message.do === "view") void show(message);
  else if (message.do === "edit") { leave(); document.body.dataset.shows = "code"; withEditor().then((it) => it.edit(message)).catch(() => tell({ say: "broken" })); }
  else if (message.do === "drop") { if (shown.startsWith(message.key + "\n")) leave(); void editor?.then((it) => it.drop(message.key)); }
  else if (message.do === "run") void editor?.then((it) => it.run(message.action));
  else if (message.do === "rest") document.querySelectorAll<HTMLMediaElement>("video,audio").forEach((it) => it.pause());
};
window.addEventListener("focus", () => { if (document.body.dataset.shows === "code") void editor?.then((it) => it.focus()); });
tell({ say: "ready" });
