# Every day

## Tests stand beside the code

```ppl
//! test
import std.test;

fn slug(string title): string {
    return title.lower().trim().replace(" ", "-");
}

test "a title becomes a part of an address" {
    test.equal(slug(" Hello World "), "hello-world");
}
```

`pplc test` runs them, and they are no part of the program that you give to others.

## Methods for types that you did not write

`extend` adds a method to any type, where you import it:

```ppl
//! run
extend string {
    fn shout(): string {
        return this.upper() + "!";
    }
}

echo "tea".shout(), "\n";
```

It cannot reach into the type or change what it did before, so an extension cannot break code that does not know about it.

## Data in and out

A record is the description of its JSON. There is nothing to keep in step:

```ppl
//! run
import std.json;

record order {
    int id;
    array<string> items;
    ?string note = null;
}

order o = try json.decode('{"id": 7, "items": ["tea", "milk"]}', order);
echo o.items.length, " ", try json.encode(o), "\n";

if (bad = json.decode('{"id": "seven", "items": []}', order) is) {
    order: echo "fine\n";
    error: echo bad.message, "\n";
}
```

`std.csv`, `std.xml`, `std.ini` and `std.options`, which reads the command line, work with records as well.

## Tools

| | |
| --- | --- |
| `pplc fmt` | Gives the files one style. There are no settings |
| `pplc test` | Runs the tests |
| `pplc doc words` | Searches the library |
| `pplc build --profile x.ppl` | Makes a program that says where its time goes |
| `pplc lsp` | Serves editors: completion, names, errors while you write |
| `pplc fix --edition 2027` | Brings a project to another edition of the language |

## When the compiler says no

It will, more often than you are used to. Three things help.

**Read the whole message.** It names the line that led there, and often the word that helps: "write `discard`", "did you mean `name`?".

**Ask what it is afraid of.** "May be null again after `trim()` in line 6" is not a complaint about style. Something in `trim` can do just that.

**Do not fight it with `discard`.** It is there for the errors that truly do not matter. When you write it often, look again at what the function gives.

And then you know the language. [The reference](../reference/index.html) has the rest.
