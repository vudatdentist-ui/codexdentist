// Repaints the built tooth pictures in the colours of the app: the bone behind a tooth becomes the gum of the page,
// enamel is warm white, and finished crowns are blue. The library's own files stay as they were published.
import { readFile, readdir, writeFile } from "node:fs/promises";
import path from "node:path";

const paint = {
  "#fdecc5": "#f4a59d", "#f79f9a": "#e87f78", "#f99": "#e87f78",
  "#ebebeb": "#fffdf8", "#c8c9c9": "#c9b3ae",
  "#feffbf": "#bcdcf3", "#1b3f1c": "#1d6fae", "#b70000": "#d3261a", "#b40000": "#d3261a",
};
const directory = path.resolve(process.argv[2] ?? "dist/odontogram-assets");
const colour = new RegExp(`(${Object.keys(paint).join("|")})(?![0-9a-fA-F])`, "g");
const files = (await readdir(directory)).filter(name => name.endsWith(".svg"));
if (!files.length) throw new Error(`No tooth pictures in ${directory}`);
await Promise.all(files.map(async name => {
  const file = path.join(directory, name);
  await writeFile(file, (await readFile(file, "utf8")).replace(colour, match => paint[match]));
}));
console.log(`Painted ${files.length} tooth pictures.`);
