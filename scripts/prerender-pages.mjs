// Runs after `vite build`: writes dist/pages/*.html for the public pages. The server
// answers those addresses with them; the app takes over once its scripts have loaded.
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { build } from "vite";

const work = path.resolve("node_modules/.cache/codexdentist-prerender");
await build({
  logLevel: "error",
  publicDir: false,
  ssr: { noExternal: true, external: ["react", "react-dom"] },
  build: { ssr: "src/spa/prerender.tsx", outDir: work, emptyOutDir: true, rollupOptions: { input: "src/spa/prerender.tsx", output: { entryFileNames: "prerender.mjs" } } },
});
const { pages } = await import(pathToFileURL(path.join(work, "prerender.mjs")).href);

const escape = (text) => text.replaceAll("&", "&amp;").replaceAll('"', "&quot;").replaceAll("<", "&lt;");
const replaceOnce = (html, pattern, value) => {
  if (!pattern.test(html)) throw new Error(`The app shell has no ${pattern}.`);
  return html.replace(pattern, () => value);
};

const shell = await readFile("dist/index.html", "utf8");
await mkdir("dist/pages", { recursive: true });
for (const page of pages) {
  let html = replaceOnce(shell, /<title>[^<]*<\/title>/, `<title>${escape(page.title)}</title>`);
  html = replaceOnce(html, /<meta\s+name="description"\s+content="[^"]*"\s*\/?>/, `<meta name="description" content="${escape(page.description)}" />`);
  html = replaceOnce(html, /<div id="root"><\/div>/, `<div id="root">${page.html()}</div>`);
  await writeFile(`dist/pages/${page.file}.html`, html);
}
await rm(work, { recursive: true, force: true });
console.log(`Wrote ${pages.length} public pages.`);
