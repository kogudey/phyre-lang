// What `fill` of a table, a tree and a form puts in the page, see fill/.
import { dir, done, ok, page } from "./browser.mjs";
const p = await page(dir + "fill.js", { w: 700, h: 1200 });
const press = async (text) => { p.click(p.by("button", text)); await p.wait(30); };
const rows = (id) => [...p.doc.getElementById(id).querySelectorAll("tr")].filter((r) => r.querySelector("td")).map((r) => [...r.querySelectorAll("td")].map((d) => d.textContent).join("|"));
const heads = (id) => [...p.doc.getElementById(id).querySelectorAll("th")].map((d) => d.textContent).join("|");
const place = (id) => { const r = [...p.doc.getElementById(id).querySelectorAll("tr")].filter((x) => x.querySelector("td")).map((x) => x.getBoundingClientRect().top); return r.every((y, i) => i === 0 || y > r[i - 1]); };
const same = (got, want, what) => ok(got === want, what + ": " + got + (got === want ? "" : "   expected " + want));

await press("few");
same(heads("auto"), "id|name|active|note", "the columns come from the rows");
same(rows("auto").join(" / "), "1|Işık 1|false|note 1 / 2|Işık 2|true|note 2 / 3|Işık 3|false|", "three rows");
await press("many");
let r = rows("auto"); same(r[0], "1|Işık 1|false|note 1", "50,000 rows, the first"); ok(r.length > 3 && r.length < 40 && place("auto"), "only those in view are in the page: " + r.length);
await press("down"); r = rows("auto"); ok(r.some((x) => x.startsWith("30001|Işık 30001|")) && r.length < 40 && place("auto"), "scrolled: " + r[0] + " to " + r.at(-1));
await press("keep"); const k = rows("auto"); ok(k.some((x) => x.startsWith("31001|")) && k.length === r.length, "filled again with keep, it stays there: " + k[0]);
await press("many"); same(rows("auto")[0], "1|Işık 1|false|note 1", "without keep it starts at the top");
await press("even"); same(rows("auto").slice(0, 3).map((x) => x.split("|")[0]).join(","), "2,4,6", "a filter");
await press("keep"); same(rows("auto").slice(0, 3).map((x) => x.split("|")[0]).join(","), "1002,1004,1006", "which stays when it is filled again");
await press("all"); await press("few"); same(String(rows("auto").length), "3", "fewer rows than before");
p.click(p.doc.getElementById("auto").querySelectorAll("tr")[2]); await p.wait(20);
ok(p.doc.getElementById("auto").querySelectorAll("[aria-selected=true]").length === 1, "a click picks a row");
await press("none"); same(String(rows("auto").length), "0", "no rows"); await press("few"); same(String(rows("auto").length), "3", "and rows again");
await press("squares"); r = rows("source"); same(heads("source") + " " + r.slice(0, 3).join(" / "), "n|square 0|0 / 1|1 / 2|4", "a source of a million rows");

const lines = () => p.all("[role=treeitem]").map((e) => e.textContent.trim()).join(",");
await press("places"); same(lines(), "İstanbul,Ankara", "a tree of rows");
const box = p.all("[role=treeitem]")[0]; p.click(box); p.key("ArrowRight"); await p.wait(20); p.key("ArrowRight"); p.key("ArrowRight"); await p.wait(20);
same(lines(), "İstanbul,Kadıköy,Moda,Ankara", "opened");
await press("more places"); same(lines(), "İstanbul,Kadıköy,Moda,Beşiktaş,Ankara", "filled again, it stays open");

await press("Ada");
const f = p.all("input.ppl-field"), box2 = p.q("input[type=checkbox]"), sel = p.q("select"), area = p.q("textarea"), range = p.q("input[type=range]");
same([f[0].value, f[1].value, box2.checked, sel.selectedOptions[0]?.textContent, JSON.stringify(area.value), range.value].join(" "), 'Ada 36 true owner "one\\ntwo" 0.25', "a form");
await press("read"); same(p.doc.getElementById("said").textContent, "Ada 36 true owner 0.25", "read back");
await press("wrong"); ok(p.doc.getElementById("said").textContent.includes("role") && f[0].value === "Ada", "a value that does not fit fills nothing: " + p.doc.getElementById("said").textContent);
p.click(f[0]); p.type("x"); await press("read"); ok(/x/.test(p.doc.getElementById("said").textContent), "typed after it: " + p.doc.getElementById("said").textContent);
ok(p.log.length === 0, "no errors: " + p.log.join("\n"));
done();
