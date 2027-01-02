# Values

## Nothing is converted for you

A condition is a `bool`. There are no other values that count as true or false, and `==` compares two things of one type.

```ppl
//! error
int count = 3;
if (count) {
    echo "some\n";
}
if (count == "3") {
    echo "three\n";
}
```

Write what you mean: `count > 0`. To make a number of a text, ask for it. The answer may be that it is none, which is the subject of [chapter 5](05-errors.html).

## Texts

Double quotes put in the values of names in braces. Single quotes leave everything as it is.

```ppl
//! run
record user { string name; int messages; }

user u = user(name: "Ada", messages: 3);
echo "{u.name} has {u.messages} messages\n";
echo '{u.name} has \n', "\n";
echo "one more would be " + (u.messages + 1) + "\n";
```

Only names and fields go into braces. Anything that is worked out stands outside, so a text never hides a call. A length counts characters and not bytes, and the functions for texts are methods:

```ppl
//! run
string s = "  Çay, kahve  ";
echo s.trim().length, " ", s.trim().split(", ").length, " ", s.trim().upper(), "\n";
```

## Lists and maps are values

An array given to a function, or to another variable, belongs to whoever has it. Changing it changes nothing elsewhere.

```ppl
//! run
fn without_first(array<string> names): array<string> {
    names.remove(0);
    return names;
}

array<string> all = ["Ada", "Bora", "Cem"];
echo without_first(all).join(", "), " | ", all.join(", "), "\n";

map<string, int> ages = ["Ada" => 36, "Bora" => 41];
ages["Cem"] = 29;
foreach (ages as name => age) {
    echo name, " ", age, "\n";
}
```

Nothing is copied before it has to be, so a function may take a list of a million items without a second thought.

## Records and classes

A **record** is a value too: a few fields that belong together. Two records with the same fields are equal. `with` gives a changed one.

A **class** is for things that live and change. A variable has a reference to the object, and two variables may have the same one.

```ppl
//! run
record point { int x; int y; }

class counter {
    public int n = 0;
    fn add() { this.n++; }
}

point p = point(x: 1, y: 2);
point q = p with { y: 5 };
echo p == q, " ", p.y, " ", q.y, "\n";

counter a = new counter();
counter b = a;
b.add();
echo a.n, "\n";
```

Use a record when you would be surprised to see it change, as an address, a price or a place on the screen.

## Numbers that are exact

`0.1 + 0.2` is not `0.3` for a `float`, in any language. For money there is `decimal`:

```ppl
//! run
echo 0.1 + 0.2 == 0.3, " ", 0.1d + 0.2d == 0.3d, "\n";
echo 19.90d * 3, "\n";
```

Arithmetic also works on whole arrays, one item beside the other:

```ppl
//! run
array<float> prices = [10.0, 20.0, 30.0];
echo (prices * 1.2).sum(), "\n";
```
