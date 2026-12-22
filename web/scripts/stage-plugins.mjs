import { copyFile, mkdir, readdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: { out: { type: "string", default: "dist" } },
});

const plugins = [];
for (const argument of positionals) {
  const split = argument.indexOf("=");
  const id = argument.slice(0, split);
  const source = resolve(argument.slice(split + 1));
  if (split < 1 || !/^[a-z0-9][a-z0-9_-]{0,63}$/.test(id)) {
    throw new Error(`Expected <plugin-id>=<asset-directory>, received "${argument}".`);
  }
  const files = await readdir(source);
  if (!files.includes("index.js")) throw new Error(`${source} has no index.js.`);
  const target = join(values.out, "plugins", id);
  await mkdir(target, { recursive: true });
  const assets = ["index.js", "style.css"].filter((name) => files.includes(name));
  await Promise.all(assets.map((name) => copyFile(join(source, name), join(target, name))));
  plugins.push({
    id,
    js: `plugins/${id}/index.js`,
    css: assets.includes("style.css") ? `plugins/${id}/style.css` : null,
  });
}

await mkdir(join(values.out, "plugins"), { recursive: true });
await writeFile(
  join(values.out, "plugins", "index.json"),
  `${JSON.stringify({ plugins, templates: [] }, null, 2)}\n`,
);
console.log(`Staged ${plugins.map(({ id }) => id).join(", ") || "no plugins"} in ${values.out}.`);
