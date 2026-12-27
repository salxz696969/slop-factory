// node rust-ui/tools/file-icons.mjs <installed Material Icon Theme extension folder>
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const [extension] = process.argv.slice(2);
if (!extension) throw new Error("Pass the installed Material Icon Theme extension folder");
const read = (path) => readFileSync(resolve(extension, path), "utf8");
const theme = JSON.parse(read("dist/material-icons.json"));
const rows = [];
const used = new Set();

function rule(table, name, icon) {
  rows.push([table, name.toLowerCase(), icon]);
  used.add(icon);
}

rule("default", "file", theme.file);
rule("default", "folder", theme.folder);
rule("default", "folder-open", theme.folderExpanded);
for (const [table, entries] of [
  ["name", theme.fileNames],
  ["end", theme.fileExtensions],
  ["folder", theme.folderNames],
  ["folder-open", theme.folderNamesExpanded],
]) {
  for (const [name, icon] of Object.entries(entries)) rule(table, name, icon);
}

for (const icon of [...used].sort()) {
  const path = theme.iconDefinitions[icon].iconPath;
  const svg = read(resolve(extension, "dist", path))
    .trim()
    .replace(/[\r\n\t]+/g, " ")
    .replace(/<svg\b([^>]*)>/, (_, attributes) => {
      const size = /\s+(?:width|height)=(?:"[^"]*"|'[^']*')/g;
      return `<svg width="16" height="16"${attributes.replace(size, "")}>`;
    });
  rows.push(["drawing", icon, svg]);
}

writeFileSync(new URL("../assets/file-icons.txt", import.meta.url), rows.map((row) => row.join("\t")).join("\n") + "\n");
writeFileSync(new URL("../assets/file-icons-LICENSE.txt", import.meta.url), read("LICENSE.txt"));
