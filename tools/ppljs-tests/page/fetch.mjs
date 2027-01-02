// A window that asks a server.
import { spawn } from "node:child_process";
import { dir, done, ok, page } from "./browser.mjs";
const server = spawn("node", [new URL("../fetch/server.mjs", import.meta.url).pathname]);
const base = await new Promise((r) => server.stdout.once("data", (d) => r(String(d).trim())));
const p = await page(dir + "fetch.js", { w: 500, h: 400 });
const said = () => p.doc.getElementById("said").textContent;
const field = p.q("input.ppl-field"), go = p.by("button", "Load");
const until = async (f) => { for (let i = 0; i < 100 && !f(); i++) await p.wait(20); };
const ask = async (url) => { p.click(field); p.win.HTMLInputElement.prototype.select.call(field); p.doc.dispatchEvent(new p.win.Event("selectionchange")); p.insert(url); p.click(go); };
await ask(base + "/json"); ok(said() === "Loading…", "shows that it asks: " + said());
await until(() => said() === "2 items"); ok(said() === "2 items", said());
ok(p.all("tbody tr, table > tr, tr").some((r) => r.textContent.includes("Işık")), "the rows are there");
await ask(base + "/missing"); await until(() => said() !== "Loading…"); ok(said() === "the server says 404", said());
await ask(base + "/stall");
await until(() => said() === "Loading…"); await p.wait(60);
p.click(field); p.type("!"); ok(field.value.endsWith("!"), "the field takes keys meanwhile: " + field.value.slice(-8));
await until(() => said() !== "Loading…"); ok(field.value.endsWith("!") && said() !== "Loading…", "and keeps them: " + said().slice(0, 60));
// What the browser gives for another site that does not allow it.
const real = p.win.fetch; let asked = "";
p.win.fetch = async (u) => { asked = u; throw new TypeError("Failed to fetch"); };
await ask(base + "/no-cors"); await until(() => said() !== "Loading…"); ok(said().includes("CORS"), said());
await ask("/api/items"); await until(() => asked.endsWith("/api/items")); ok(asked === "https://example.test/api/items", "an address of the page's own site: " + asked);
p.win.fetch = real;
ok(p.log.length === 0, "no errors: " + p.log.join("\n"));
server.kill();
done();
