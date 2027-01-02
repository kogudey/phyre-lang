#!/usr/bin/env python3
"""Writes crates/ppl_codegen_c/runtime/ppl_sigma.h: the characters that
decide whether a Greek capital sigma ends a word, where its small form is
U+03C2 and not U+03C3 (the Final_Sigma rule of Unicode). It ends one when
the nearest character before it that is not "case ignorable" is a cased
letter, and the nearest one after it is not.

Python has no function for the two properties, but its own `lower` follows
the rule, so they are found by asking it.

Usage: python3 tools/gen_sigma.py > crates/ppl_codegen_c/runtime/ppl_sigma.h"""
import sys
import unicodedata

SIGMA, FINAL = chr(0x3A3), chr(0x3C2)


def ranges(has):
    out = []
    for cp in range(0x110000):
        if 0xD800 <= cp <= 0xDFFF or not has(chr(cp)):
            continue
        if out and out[-1][1] == cp - 1:
            out[-1][1] = cp
        else:
            out.append([cp, cp])
    return out


def cased(c):
    return (c + SIGMA).lower().endswith(FINAL)


def ignorable(c):
    return not cased(c) and ("a" + c + SIGMA).lower().endswith(FINAL)


def emit(name, rs):
    w = sys.stdout.write
    w("PPL_UNUSED static const ppl_sigma_range ppl_%s_ranges[] = {\n" % name)
    for i in range(0, len(rs), 4):
        w("    " + " ".join("{0x%X, 0x%X}," % (a, b) for a, b in rs[i : i + 4]) + "\n")
    w("};\n")


sys.stdout.write("/* Cased and case-ignorable characters of Unicode %s, written by\n * tools/gen_sigma.py. */\n\n" % unicodedata.unidata_version)
sys.stdout.write("typedef struct { uint32_t lo, hi; } ppl_sigma_range;\n\n")
emit("cased", ranges(cased))
emit("ignorable", ranges(ignorable))
