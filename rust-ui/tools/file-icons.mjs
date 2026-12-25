// Writes assets/file-icons.txt from the icons the web app uses for files: node rust-ui/tools/file-icons.mjs
import * as NodeFS from "node:fs";

const root = new URL("../../", import.meta.url);
const web = new URL("apps/web/", root);
const trees = NodeFS.realpathSync(new URL("node_modules/@pierre/trees", web));
const source = NodeFS.readFileSync(`${trees}/dist/builtInIcons.js`, "utf8");
const inside = source.replace(
  /export \{[^}]*\};/,
  "export { BUILT_IN_FILE_NAME_TOKENS as names, BUILT_IN_FILE_EXTENSION_TOKENS as ends, COMPLETE_EXTENSION_OVERRIDES as over, getBuiltInSpriteSheet };",
);
const load = (text) => import(`data:text/javascript,${encodeURIComponent(text)}`);
const { names, ends, over, getBuiltInSpriteSheet } = await load(inside);
const { T3_FILE_ICON_SPRITE, T3_PIERRE_ICONS } = await import(
  new URL("packages/shared/src/fileTreeIcons.ts", root)
);
const component = NodeFS.readFileSync(
  new URL("src/components/chat/PierreEntryIcon.tsx", web),
  "utf8",
);
const colors = Object.fromEntries(
  [...component.matchAll(/^ {2}(\w+): \["#\w+", "(#\w+)"\]/gm)].map((it) => [it[1], it[2]]),
);

const rules = [];
const used = new Set(["file-tree-builtin-default"]);
const rule = (table, key, icon, token) => {
  used.add(icon);
  rules.push([table, key.toLowerCase(), icon, colors[token] ?? colors.default].join("\t"));
};
const own = (table, map) => {
  for (const [key, icon] of Object.entries(map))
    rule(table, key, icon, icon.endsWith("builtin-image") ? "image" : "default");
};
const builtIn = (table, map) => {
  for (const [key, token] of Object.entries(map))
    rule(table, key, `file-tree-builtin-${token}`, token);
};
own("own-name", T3_PIERRE_ICONS.byFileName);
own("own-end", T3_PIERRE_ICONS.byFileExtension);
builtIn("name", names);
builtIn("end", { ...ends, ...over });

const drawings = [];
for (const [, id, box, body] of (getBuiltInSpriteSheet("complete") + T3_FILE_ICON_SPRITE).matchAll(
  /<symbol\s+id="([^"]+)"\s+viewBox="([^"]+)"[^>]*>([\s\S]*?)<\/symbol>/g,
)) {
  if (!used.delete(id)) continue;
  const dark = body
    .replace(/light-dark\([^,]+,\s*([^)]+)\)/g, "$1")
    .replace(/var\([^,]+,\s*([^)]+)\)/g, "$1")
    .replace(/<!--[\s\S]*?-->/g, "");
  drawings.push(
    ["drawing", id, box, dark.replace(/\s+/g, " ").replace(/> </g, "><").trim()].join("\t"),
  );
}
if (used.size) throw new Error(`No drawing for ${[...used].join(", ")}`);
NodeFS.writeFileSync(
  new URL("rust-ui/assets/file-icons.txt", root),
  `${[...rules, ...drawings].join("\n")}\n`,
);
