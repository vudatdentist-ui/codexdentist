// Repaints the built tooth pictures in the colours of the app: the bone behind a tooth becomes gum,
// enamel is warm white, and finished crowns are blue. The library's own files stay as they were published.
import { readFile, readdir, writeFile } from "node:fs/promises";
import path from "node:path";

const paint = {
  "#fdecc5": "#ecc7be", "#f79f9a": "#d99e94", "#f99": "#d99e94",
  "#ebebeb": "#fffefb", "#c8c9c9": "#c2b2ad",
  "#feffbf": "#c9deed", "#1b3f1c": "#3c7ba8", "#b70000": "#b8432f", "#b40000": "#b8432f",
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
