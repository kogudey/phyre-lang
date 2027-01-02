// Writes crates/pplc/std/regex/tables.ppl, the Unicode tables of std.regex,
// from the tables of Go's own `unicode` package, whose `regexp` uses the same
// syntax. Run it from the repository's folder:
//
//	GO111MODULE=off go run tools/gen_regex.go > crates/pplc/std/regex/tables.ppl
package main

import (
	"fmt"
	"slices"
	"sort"
	"strings"
	"unicode"
)

// A table as text: for each range the gap from the end of the one before,
// and, where they are not 0 and 1, how far it reaches and its step.
func packed(t *unicode.RangeTable) string {
	var out []string
	end := 0
	add := func(lo, hi, step int) {
		s := fmt.Sprint(lo - end)
		if hi > lo {
			s += fmt.Sprintf(".%d", hi-lo)
			if step > 1 {
				s += fmt.Sprintf(".%d", step)
			}
		}
		out = append(out, s)
		end = hi
	}
	for _, r := range t.R16 {
		add(int(r.Lo), int(r.Hi), int(r.Stride))
	}
	for _, r := range t.R32 {
		add(int(r.Lo), int(r.Hi), int(r.Stride))
	}
	return strings.Join(out, " ")
}

func main() {
	fmt.Printf("// Unicode tables for std.regex, from Unicode %s. Made by\n", unicode.Version)
	fmt.Print("// tools/gen_regex.go; do not change them by hand.\n\n")

	tables := map[string]string{}
	for n, t := range unicode.Categories {
		tables[n] = packed(t)
	}
	for n, t := range unicode.Scripts {
		tables[n] = packed(t)
	}
	aliases := map[string][]string{}
	for a, n := range unicode.CategoryAliases {
		if _, same := tables[a]; !same {
			aliases[n] = append(aliases[n], a)
		}
	}
	var names []string
	for n := range tables {
		names = append(names, n)
	}
	sort.Strings(names)
	fmt.Print("// The characters of a category or script: for each range the gap from the\n")
	fmt.Print("// end of the one before and, where they are not 0 and 1, how far it reaches\n")
	fmt.Print("// and its step. The name is in lowercase without `_`; nothing when there is\n")
	fmt.Print("// no such name.\n")
	fmt.Print("public fn ranges(string name): ?string {\n    if (name ==) {\n")
	for _, n := range names {
		all := append([]string{n}, aliases[n]...)
		sort.Strings(all[1:])
		var keys []string
		for _, a := range all {
			k := `"` + strings.ToLower(strings.ReplaceAll(a, "_", "")) + `"`
			if !slices.Contains(keys, k) {
				keys = append(keys, k)
			}
		}
		fmt.Printf("        %s: return \"%s\";\n", strings.Join(keys, ", "), tables[n])
	}
	fmt.Print("        default: return null;\n    }\n}\n\n")

	// Runs of characters `lo` to `hi`, every `step`, whose next form is
	// `delta` away.
	type run struct{ lo, hi, step, delta int }
	var runs []run
	for c := rune(0); c <= unicode.MaxRune; c++ {
		d := int(unicode.SimpleFold(c) - c)
		if d == 0 {
			continue
		}
		if n := len(runs); n > 0 {
			l := &runs[n-1]
			gap := int(c) - l.hi
			if l.delta == d && (l.lo == l.hi && gap <= 2 || l.lo < l.hi && gap == l.step) {
				l.hi, l.step = int(c), gap
				continue
			}
			// The characters of two runs may alternate.
			if n > 1 {
				l = &runs[n-2]
				gap = int(c) - l.hi
				if l.delta == d && gap == 2 && (l.lo == l.hi || l.step == 2) {
					l.hi, l.step = int(c), 2
					continue
				}
			}
		}
		runs = append(runs, run{int(c), int(c), 1, d})
	}
	fmt.Print("// The other forms of a letter, as `k`, `K` and the Kelvin sign: four numbers\n")
	fmt.Print("// for each run, its first and last character, the step between them and how\n")
	fmt.Print("// far the next form is. From form to form one comes back to the first.\n")
	fmt.Print("public static readonly array<int> folds = [")
	for i, r := range runs {
		if i%4 == 0 {
			fmt.Print("\n   ")
		}
		fmt.Printf(" %d, %d, %d, %d,", r.lo, r.hi, r.step, r.delta)
	}
	fmt.Print("\n];\n")
}
