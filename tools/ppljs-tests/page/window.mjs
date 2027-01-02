// The program of ../fetch/window.sh in a page: writes what it writes.
import { spawn } from "node:child_process";
import { dir, page } from "./browser.mjs";
const server = spawn("node", [new URL("../fetch/server.mjs", import.meta.url).pathname]);
const base = await new Promise((r) => server.stdout.once("data", (d) => r(String(d).trim())));
const p = await page(dir + "window.js", { w: 300, h: 200, ask: (u, o) => fetch(String(u).replace("https://example.test", base), o) });
for (let i = 0; i < 500 && !p.log.some((l) => l.includes("ended soon")); i++) await p.wait(20);
await p.wait(1200);
process.stdout.write(p.log.map((l) => l.replace(/^log /, "").trimEnd() + "\n").join(""));
server.kill();
process.exit(0);
