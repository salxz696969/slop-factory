/* The editor for code is Monaco, the one of VS Code. It is loaded with the first file. */
import { register } from "./kinds/langs.js";

export interface Look { dark: boolean; page: Record<string, string>; code: Record<string, string>; editor: Record<string, string>; font: string; size: number }
export interface Edit { key: string; path: string; text: string | null; wraps: boolean; fixed: boolean; line: number | null; focus: boolean }

type Tell = (message: unknown) => void;
const wire = window as any;
let M: any, editor: any, tell: Tell, at = "", late: ReturnType<typeof setTimeout> | undefined, quiet = false;
const files = new Map<string, { model: any; state: any }>();

/** The words of languages that have no reader of their own, for completing them. */
const own = /^(typescript|javascript|css|scss|less|html|json|plaintext)$/;
const words = new Map<string, Promise<string[]>>();
const load = (name: string) => new Promise<any>((ok, no) => wire.require([name], ok, no));
function keywords(id: string) {
  if (!words.has(id)) words.set(id, load(`vs/basic-languages/${id}/${id}`).then((it) => [...new Set(["keywords", "typeKeywords", "builtins", "builtinFunctions", "operators"].flatMap((part) => it.language?.[part] ?? []).filter((word: unknown): word is string => typeof word === "string" && /^[A-Za-z_]\w+$/.test(word)))]).catch(() => []));
  return words.get(id)!;
}

export async function start(host: HTMLElement, to: Tell) {
  tell = to;
  await new Promise<void>((ok, no) => {
    const script = document.createElement("script"); script.src = "/viewer/vs/loader.js"; script.onload = () => ok(); script.onerror = no; document.head.append(script);
  });
  wire.MonacoEnvironment = { getWorkerUrl: () => "/viewer/worker.js" };
  wire.require.config({ paths: { vs: "/viewer/vs" } });
  await load("vs/editor/editor.main");
  M = wire.monaco;
  // The other libraries of this page would think that they are its modules.
  if (wire.define?.amd) wire.define.amd = undefined;
  register(M);
  const ts = M.languages.typescript, options = { target: ts.ScriptTarget.ESNext, module: ts.ModuleKind.ESNext, moduleResolution: ts.ModuleResolutionKind.NodeJs, jsx: ts.JsxEmit.Preserve, allowJs: true, allowNonTsExtensions: true, esModuleInterop: true, experimentalDecorators: true };
  for (const side of [ts.typescriptDefaults, ts.javascriptDefaults]) {
    side.setCompilerOptions(options); side.setEagerModelSync(true);
    // It sees only the files that are open, so it cannot tell whether names and imports are right.
    side.setDiagnosticsOptions({ noSemanticValidation: true, noSuggestionDiagnostics: true });
  }
  M.languages.json.jsonDefaults.setDiagnosticsOptions({ validate: true, allowComments: true, trailingCommas: "ignore", comments: "ignore", schemaValidation: "ignore", enableSchemaRequest: false });
  for (const id of new Set<string>(M.languages.getLanguages().map((it: { id: string }) => it.id))) if (!own.test(id)) M.languages.registerCompletionItemProvider(id, {
    provideCompletionItems: async (model: any, place: any) => {
      const word = model.getWordUntilPosition(place), range = new M.Range(place.lineNumber, word.startColumn, place.lineNumber, word.endColumn);
      return { suggestions: (await keywords(id)).map((label) => ({ label, insertText: label, range, kind: M.languages.CompletionItemKind.Keyword })) };
    },
  });
  editor = M.editor.create(host, {
    model: null, theme: "vs-dark", automaticLayout: true, scrollBeyondLastLine: false, smoothScrolling: true, padding: { top: 8, bottom: 24 }, minimap: { enabled: true, renderCharacters: false, maxColumn: 80 },
    wordBasedSuggestions: "allDocuments", quickSuggestions: { other: true, comments: false, strings: true }, tabCompletion: "on", bracketPairColorization: { enabled: true }, renderLineHighlight: "line", fixedOverflowWidgets: true, stickyScroll: { enabled: false }, cursorSmoothCaretAnimation: "off", cursorBlinking: "solid", unicodeHighlight: { ambiguousCharacters: false }, scrollbar: { verticalScrollbarSize: 10, horizontalScrollbarSize: 10, useShadows: false }, overviewRulerLanes: 2, linkedEditing: true, contextmenu: true, roundedSelection: true,
  });
  editor.addCommand(M.KeyMod.CtrlCmd | M.KeyCode.KeyS, () => { say(); tell({ say: "save", key: at }); });
  editor.onDidChangeModelContent(() => { if (!quiet) { clearTimeout(late); late = setTimeout(say, 120); if (editor.getModel().getValueLength() < 200_000) say(); } });
  editor.onDidBlurEditorText(say);
  void document.fonts.ready.then(() => M.editor.remeasureFonts());
}

/** Tells the app what was typed, at once. */
function say() { if (late === undefined) return; clearTimeout(late); late = undefined; const file = files.get(at); if (file) tell({ say: "text", key: at, text: file.model.getValue() }); }

export function wear(look: Look) {
  const color = (name: string) => look.code[name].slice(1), rules = [{ token: "", foreground: color("plain") }];
  const kinds: Record<string, string> = { "keyword": "keyword", "keyword.json": "number", "tag": "tag", "metatag": "tag", "type": "name", "type.identifier": "name", "namespace": "name", "string": "text", "string.key": "property", "attribute.value": "text", "regexp": "text", "number": "number", "constant": "number", "comment": "comment", "attribute.name": "property", "key": "property", "function": "function", "predefined": "function", "annotation": "import", "delimiter": "sign", "operator": "sign", "variable": "plain", "variable.predefined": "parameter", "identifier": "plain", "string.escape": "sign", "string.link": "property", "strong": "function", "emphasis": "text", "inserted": "added", "deleted": "removed", "invalid": "removed" };
  for (const [token, name] of Object.entries(kinds)) rules.push({ token, foreground: color(name) });
  M.editor.defineTheme("slop", { base: look.dark ? "vs-dark" : "vs", inherit: true, rules, colors: look.editor });
  M.editor.setTheme("slop");
  editor.updateOptions({ fontFamily: look.font, fontSize: look.size, lineHeight: Math.round(look.size * 1.55), fontLigatures: false });
  void document.fonts.load(`${look.size}px ${look.font}`).then(() => M.editor.remeasureFonts());
}

export function edit(it: Edit) {
  if (at !== it.key) { say(); const old = files.get(at); if (old) old.state = editor.saveViewState(); }
  let file = files.get(it.key);
  if (!file) {
    // The end of the name says the language. Files of the same project know each other.
    const model = M.editor.createModel(it.text ?? "", undefined, M.Uri.file(it.path)); model.updateOptions({ tabSize: 4 }); model.detectIndentation(true, 4);
    if (model.getLanguageId() === "plaintext" && /(^|\/)\.?(env|[\w-]*rc|gitconfig|editorconfig|npmrc)(\.\w+)?$/.test(it.path)) M.editor.setModelLanguage(model, "ini");
    file = { model, state: null }; files.set(it.key, file);
  } else if (it.text !== null && file.model.getValue() !== it.text && !(at === it.key && late !== undefined)) {
    quiet = true; file.model.pushEditOperations([], [{ range: file.model.getFullModelRange(), text: it.text }], () => null); quiet = false;
  }
  if (at !== it.key || editor.getModel() !== file.model) { at = it.key; editor.setModel(file.model); if (file.state) editor.restoreViewState(file.state); }
  editor.updateOptions({ readOnly: it.fixed, wordWrap: it.wraps ? "on" : "off", minimap: { enabled: file.model.getLineCount() > 60 } });
  if (it.line !== null) { editor.revealLineInCenter(it.line); editor.setPosition({ lineNumber: it.line, column: 1 }); }
  if (it.focus || it.line !== null) editor.focus();
}

export function drop(key: string) {
  const file = files.get(key); if (!file) return;
  if (at === key) { say(); editor.setModel(null); at = ""; } file.model.dispose(); files.delete(key);
}

export const focus = () => { if (!document.activeElement || document.activeElement === document.body) editor.focus(); };

export const run = (action: string) => { editor.focus(); editor.getAction(action)?.run(); };
