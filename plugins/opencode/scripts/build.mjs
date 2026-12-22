import { mkdir, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { transformAsync } from "@babel/core";
import solid from "babel-preset-solid";
import typescript from "@babel/preset-typescript";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const sourceDir = join(root, "src");
const outputDir = join(root, "dist");

await rm(outputDir, { recursive: true, force: true });
await mkdir(outputDir, { recursive: true });

const entries = (await readdir(sourceDir)).filter((name) => /\.(ts|tsx)$/.test(name));
for (const name of entries) {
  const source = await readFile(join(sourceDir, name), "utf8");
  const isJsx = name.endsWith(".tsx");
  const result = await transformAsync(source, {
    filename: join(sourceDir, name),
    configFile: false,
    babelrc: false,
    sourceMaps: false,
    presets: isJsx
      ? [[solid, { moduleName: "@opentui/solid", generate: "universal" }], typescript]
      : [typescript],
  });
  if (!result?.code) {
    throw new Error(`failed to compile ${name}`);
  }
  const outputName = name.replace(/\.(ts|tsx)$/, ".js");
  await writeFile(join(outputDir, outputName), `${result.code}\n`, "utf8");
}
