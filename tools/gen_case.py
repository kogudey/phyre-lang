#!/usr/bin/env python3
"""Writes the Unicode case tables of the C runtime
(crates/ppl_codegen_c/runtime/ppl_case.h) from Python's own Unicode data.

A one-character mapping goes into a run: every code point from `lo` to
`hi`, stepping by `step`, maps to itself plus `delta`. A mapping to more
than one character, such as ß to SS, goes into a list of its own."""
import sys
import unicodedata

def runs(fn):
    single = []
    multi = []
    for cp in range(0x110000):
        if 0xD800 <= cp <= 0xDFFF:
            continue
        c = chr(cp)
        m = fn(c)
        if m == c:
            continue
        if len(m) == 1:
            single.append((cp, ord(m) - cp))
        else:
            multi.append((cp, m.encode()))
    out = []
    i = 0
    while i < len(single):
        lo, d = single[i]
        step = 1
        if i + 1 < len(single) and single[i + 1][1] == d and single[i + 1][0] - lo in (1, 2):
            step = single[i + 1][0] - lo
        hi = lo
        j = i + 1
        while j < len(single) and single[j][1] == d and single[j][0] == hi + step:
            hi = single[j][0]
            j += 1
        out.append((lo, hi, step, d))
        i = j
    return out, multi

def emit(name, rs, ms):
    w = sys.stdout.write
    w("PPL_UNUSED static const ppl_case_run ppl_%s_runs[] = {\n" % name)
    for lo, hi, step, d in rs:
        w("    {0x%X, 0x%X, %d, %d},\n" % (lo, hi, step, d))
    w("};\n")
    w("PPL_UNUSED static const ppl_case_multi ppl_%s_multi[] = {\n" % name)
    for cp, b in ms:
        w('    {0x%X, %d, "%s"},\n' % (cp, len(b), "".join("\\x%02X" % x for x in b)))
    w("};\n\n")

sys.stdout.write("/* Unicode %s case mappings, written by tools/gen_case.py. */\n\n" % unicodedata.unidata_version)
sys.stdout.write("typedef struct { uint32_t lo, hi; int32_t step, delta; } ppl_case_run;\n")
sys.stdout.write("typedef struct { uint32_t cp; int32_t len; const char *to; } ppl_case_multi;\n\n")
lr, lm = runs(str.lower)
ur, um = runs(str.upper)
emit("lower", lr, lm)
emit("upper", ur, um)
