# Idea: formulas in the code

An idea. It would be the last DSL plugin
that is built, if it is built. Nothing here is decided for the language, and
nothing is built.

## What it is

```
int a = 0;
int b = 10;
float area = try <:math:latex \int_a^b x^2 \, dx:>;
```

- An engineer draws the equation and does not write it as program code. The
  names in it are the local variables of the program.
- **It calculates.** The plugin turns the formula into PPL code, which calls
  libraries that exist for the hard parts. So the compiler checks it like other
  code, and a wrong name is an error at its place in the block.
- **The file holds plain text,** the `<:math:latex …:>` block. Only pide shows
  the formula in its place in the line, so git, searching and other editors
  work as before.
- Two clicks on the formula open an equation editor.

Mathcad calculates drawn equations, and JetBrains MPS can show such notation
in code. The new part would be all of it in a compiled language for general
use, with plain text files and the program's own variables.

## Questions

1. **LaTeX says how a formula looks, not what it means.** `ab` may be one name
   or a product, and `f(x)` a call or a product. It needs strict rules, and a
   formula that is not clear is an error, not a guess. The equation editor can
   always write the clear form.
2. **Which names are variables of the program:** in the example `a` and `b`
   are, and `x` belongs to the integral.
3. **Calculations fail,** as an integral that does not converge. Such a formula
   would give `!float`, and a simple one plain `float`. How exact a result is,
   and who says so, is open.
4. **Licenses of libraries,** since a library becomes part of the user's
   program: GSL is under the GPL. QUADPACK (integrals), LAPACK (matrices) and
   SUNDIALS (differential equations) have freer terms. To be checked again
   when it is time.

## Steps, each of use alone

1. Fractions, powers, roots and sums, as PPL code without a library.
2. A panel beside the code with the formula, and then with an editor for it.
   The interface for that is there (`spec/ppl.md` section 14.20).
3. Integrals, matrices and equations, with the libraries.
4. The formula in the line.

## The formula in the line

pide and the interface have what this needs: a view of the kind `preview` (`spec/ppl.md`
section 14.20) gives a picture with its size and its baseline, `code_editor` has lines of different heights, and the
arrow keys and Backspace take the picture as one sign. What is left is the plugin.
