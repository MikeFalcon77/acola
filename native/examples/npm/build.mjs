// Bundles src/ into dist/index.js without dependencies.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";

const greet = readFileSync("src/greet.js", "utf8").replace(/^export /gm, "");
const main = readFileSync("src/index.js", "utf8").replace(/^import .*\n/gm, "");
mkdirSync("dist", { recursive: true });
writeFileSync("dist/index.js", `${greet}\n${main}`);
