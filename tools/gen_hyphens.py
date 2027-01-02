#!/usr/bin/env python3
"""Writes lib/std/ui/hyphens_en.ppl from hyph-en-us.tex of the hyph-utf8 package:
python3 tools/gen_hyphens.py hyph-en-us.tex > lib/std/ui/hyphens_en.ppl"""
import re, sys

text = open(sys.argv[1], encoding="utf-8").read()
text = "\n".join(re.sub(r"%.*", "", line) for line in text.split("\n"))
patterns = re.search(r"\\patterns\{(.*?)\}", text, re.S).group(1).split()
words = re.search(r"\\hyphenation\{(.*?)\}", text, re.S).group(1).split()
by = {}
for p in patterns:
    by.setdefault(re.sub(r"\d", "", p)[:2], []).append(p)

print("""// std.ui.hyphens_en: where words of American English may be cut, made by
// tools/gen_hyphens.py from hyph-en-us.tex of the hyph-utf8 package. A digit in a
// pattern says how good its place is, an odd one for a cut and an even one
// against it; the patterns stand by their first two letters, a dot is the end of
// a word.
//
// Copyright (C) 1990, 2004, 2005 Gerard D.C. Kuiken. Copying and distribution of
// this file, with or without modification, are permitted in any medium without
// royalty provided the copyright notice and this notice are preserved.

public const map<string, string> PATTERNS = [""")
line = "   "
for k in sorted(by):
    one = f' "{k}" => "{" ".join(sorted(by[k]))}",'
    if len(line) + len(one) > 160 and line.strip():
        print(line)
        line = "   "
    line += one
print(line)
print("];\n\n// Words that the patterns get wrong.")
print('public const map<string, string> WORDS = [')
line = "   "
for w in words:
    line += f' "{w.replace("-", "")}" => "{w}",'
    if len(line) > 110:
        print(line)
        line = "   "
if line.strip():
    print(line)
print("];")
