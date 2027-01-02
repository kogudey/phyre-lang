// The server that the fetch tests ask; it writes its address.
import { createServer } from "node:http";
const s = createServer((q, r) => {
  const to = new URL(q.url, "http://x"), all = [];
  if (to.pathname !== "/no-cors") r.setHeader("access-control-allow-origin", "*");
  q.on("data", (d) => all.push(d)).on("end", () => {
    const text = Buffer.concat(all).toString();
    switch (to.pathname) {
      case "/json": r.setHeader("content-type", "application/json"); return r.end(JSON.stringify({ items: [{ id: 1, name: "Işık" }, { id: 2, name: "Can" }] }));
      case "/echo": return r.end([q.method, to.search, q.headers["x-test"] ?? "-", q.headers["content-type"] ?? "-", q.headers.host.startsWith("127.") ? "own host" : q.headers.host, text].join("|"));
      case "/bytes": return r.end(Buffer.from([0, 255, 1]));
      case "/chunked": for (let i = 0; i < 20; i++) r.write("x".repeat(1000)); return r.end();
      case "/slow": return setTimeout(() => r.end("late"), 1000);
      case "/stall": r.write("a part"); return setTimeout(() => r.end("late"), 1000);
      case "/users/1": r.setHeader("content-type", "application/json; charset=utf-8"); return setTimeout(() => r.end(JSON.stringify({ id: 1, name: "Ayşe Demir", username: "ayse", email: "ayse@example.com", address: { street: "Gül Sokak", suite: "No. 3", city: "İzmir", zipcode: "35000", geo: { lat: "38.4", lng: "27.1" } }, phone: "555-0100", website: "example.com", company: { name: "Demir Yazılım", catchPhrase: "-", bs: "-" } })), 200);
      case "/users/2": r.setHeader("content-type", "application/json; charset=utf-8"); return r.end(JSON.stringify({ id: 2, name: "Can Yılmaz", email: "can@example.com", address: { street: "Çınar Caddesi", city: "Ankara", zipcode: "06000" }, phone: "555-0101", company: { name: "Yılmaz Kitap" } }));
      default: r.statusCode = 404; return r.end("not here");
    }
  });
});
s.listen(0, "127.0.0.1", () => console.log("http://127.0.0.1:" + s.address().port));
