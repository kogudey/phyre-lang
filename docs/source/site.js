// The search: every rule's section and every name of the library, loaded when it is needed.
(() => {
    const me = document.currentScript, up = me.dataset.up, form = document.querySelector(".find");
    if (!form) return;
    const input = form.querySelector("input"), list = form.querySelector("ol");
    let at = -1, asked = false;
    const load = () => {
        if (asked) return;
        asked = true;
        const s = document.createElement("script");
        s.src = up + "reference/names.js";
        s.onload = show;
        document.head.append(s);
    };
    const score = (n, words) => {
        const title = n[0].toLowerCase(), where = n[1].toLowerCase(), more = n[3].toLowerCase(), last = title.split(".").pop();
        let sum = 0;
        for (const w of words) {
            if (title === w || last === w) sum += 100;
            else if (more.split(" ").includes(w)) sum += 90;
            else if (last.startsWith(w)) sum += 60;
            else if (title.includes(w)) sum += 40;
            else if (where.includes(w)) sum += 20;
            else if (more.includes(w)) sum += 10;
            else return 0;
        }
        return sum - title.length / 100 - (where.startsWith("std.ui") ? 5 : 0);
    };
    const show = () => {
        const words = input.value.toLowerCase().split(/\s+/).filter(Boolean);
        at = -1;
        list.textContent = "";
        if (!words.length || !window.NAMES) { list.hidden = true; return; }
        const all = window.NAMES.map(n => [score(n, words), n]).filter(x => x[0] > 0).sort((a, b) => b[0] - a[0]).slice(0, 30);
        for (const [, n] of all) {
            const li = document.createElement("li"), a = document.createElement("a"), where = document.createElement("span");
            a.href = up + "reference/" + n[2];
            a.append(n[0], where);
            where.textContent = n[1];
            li.append(a);
            list.append(li);
        }
        if (!all.length) list.append(Object.assign(document.createElement("li"), { textContent: "Nothing has this name." }));
        list.hidden = false;
    };
    input.addEventListener("focus", load);
    input.addEventListener("input", () => { load(); show(); });
    form.addEventListener("submit", e => { e.preventDefault(); (list.querySelector("a.on") || list.querySelector("a"))?.click(); });
    input.addEventListener("keydown", e => {
        const all = [...list.querySelectorAll("a")];
        if (e.key === "Escape") { list.hidden = true; return; }
        if ((e.key !== "ArrowDown" && e.key !== "ArrowUp") || !all.length) return;
        e.preventDefault();
        all[at]?.classList.remove("on");
        at = (at + (e.key === "ArrowDown" ? 1 : all.length - 1)) % all.length;
        all[at].classList.add("on");
        all[at].scrollIntoView({ block: "nearest" });
    });
    document.addEventListener("click", e => { if (!form.contains(e.target)) list.hidden = true; });
})();
