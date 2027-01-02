# Types with rules

Many numbers are not just numbers. An age is not negative, a percentage ends at 100, a name has at least one letter. In PPL you can write that down once, as a type.

```ppl
//! run
@rule.range(0, 150)
type age = int;

@rule.length(1, 40)
type first_name = string;

record guest {
    first_name name;
    age old;
}

guest g = guest(name: "Ada", old: 36);
echo g.name.upper(), " ", g.old + 1, "\n";
```

A value of such a type can be used wherever its base can: `g.old + 1` is a usual `int`. The other way round it has to pass the rule.

## What the compiler knows, it does not ask

```ppl
//! error
@rule.range(0, 150)
type age = int;

age a = 200;
age b = a + 1;
```

The first one is wrong for sure, and the second could be. What comes from outside is tested while the program runs, and you choose how:

```ppl
//! run
@rule.range(0, 150)
type age = int;

foreach (["36", "999"] as text) {
    int n = try int.parse(text);
    if (a = age.checked(n) is) {
        age: echo "an age: ", a, "\n";
        error: echo a.message, "\n";
    }
}
```

`age.checked(n)` gives an error. `age(n)` stops the program, for a number that you know to be right.

The test is done where the value comes in, and never again. Functions that take an `age` need no test of their own, and the compiler leaves out tests for a number being too large where the rule proves that it cannot be.

## Any rule at all

`@rule.check` takes functions that say what is wrong. The module `std.rule` has many, and you can write one:

```ppl
//! run
import std.rule;

fn is_even(int n): ?string {
    return n % 2 == 0 ? null : "is not even";
}

@rule.check(is_even)
type even = int;

if (e = even.checked(7) is) {
    even: echo e, "\n";
    error: echo e.message, "\n";
}
```

`std.types` has types that programs need again and again: `email`, `url`, `slug`, `country_code`, `filename` and more.

```ppl
//! run
import std.types.{email};

if (e = email.checked("ada@example") is) {
    email: echo e, "\n";
    error: echo e.message, "\n";
}
```

These rules are also used at the borders. A field of type `email` in a record is tested when the record is read from JSON, from a form or from a database, and the answer names the field.
