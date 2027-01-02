"""Writes lib/runtime/ppl_zones.c: the time zone database for Windows, which
has none (spec 19.5). Needs the Python packages `tzdata` (the database) and
`tzlocal` (the names that Windows gives its zones, from the CLDR):

    pip install --upgrade tzdata tzlocal
    python3 tools/gen_zones.py
"""
import importlib.resources as res
import os

import tzdata
from tzlocal.windows_tz import win_tz

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
base = res.files("tzdata")
names = [n for n in base.joinpath("zones").read_text().split("\n") if n]
data, places, seen = b"", [], {}
for n in sorted(names, key=lambda x: x.encode()):
    b = base.joinpath("zoneinfo", *n.split("/")).read_bytes()
    if b not in seen:
        seen[b] = len(data)
        data += b
    places.append((n, seen[b], len(b)))


def c_text(b):
    out, line = [], ""
    for i, c in enumerate(b):
        ch = chr(c)
        if ch in '"\\':
            t = "\\" + ch
        elif ch == "\n":
            t = "\\n"
        elif 32 <= c < 127 and ch != "?":
            t = ch
        else:
            # Three digits, so that the next character is no part of it.
            follows = i + 1 < len(b) and chr(b[i + 1]) in "01234567"
            t = "\\%03o" % c if follows else "\\%o" % c
        line += t
        if len(line) > 110:
            out.append(line)
            line = ""
    out.append(line)
    return "\n".join('    "%s"' % x for x in out)


with open(os.path.join(root, "lib/runtime/ppl_zones.c"), "w") as f:
    f.write("/* The time zone database %s, written by tools/gen_zones.py. It is in the\n * public domain. Programs for Windows have it, which has no copy of it. */\n" % tzdata.IANA_VERSION)
    f.write('#include <stddef.h>\n#include "ppl_win.h"\n\n')
    f.write("static const char all[] =\n%s;\n\n" % c_text(data))
    f.write("static const struct { const char *name; int at, n; } zones[] = {\n")
    for n, at, k in places:
        f.write('    {"%s", %d, %d},\n' % (n, at, k))
    f.write("};\n\n")
    f.write("""const char *ppl_w_zone_data(const char *name, size_t *n) {
    int lo = 0, hi = (int)(sizeof zones / sizeof *zones) - 1;
    while (lo <= hi) {
        int mid = (lo + hi) / 2, c = strcmp(name, zones[mid].name);
        if (c == 0) {
            *n = (size_t)zones[mid].n;
            return all + zones[mid].at;
        }
        if (c < 0) hi = mid - 1;
        else lo = mid + 1;
    }
    return NULL;
}

""")
    f.write("const char *const ppl_win_zones[][2] = {\n")
    for w, n in sorted(win_tz.items()):
        f.write('    {"%s", "%s"},\n' % (w, n))
    f.write("    {NULL, NULL},\n};\n")
print(tzdata.IANA_VERSION, len(places), "zones,", len(data), "bytes")
