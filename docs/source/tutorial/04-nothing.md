# Nothing, and not set

## A type says everything that can come

`string` is a text, always. A variable that may also hold nothing has another type, `string|null`, which is written `?string` for short. A type can have as many members as you need:

| Short | Long | Used for |
| --- | --- | --- |
| `?T` | `T\|null` | There may be nothing |
| `!T` | `T\|error` | It may fail |
| `??T` | `T\|null\|undefined` | Nothing, or not even said |

You can store such a value and pass it on. To use it, you first have to find out what it is, with one of the forms of [`if`](03-if.html).

```ppl
//! error
fn nickname(string name): ?string {
    return name == "Alexandra" ? "Alex" : null;
}

string short = nickname("Ada");
```

```ppl
//! run
fn nickname(string name): ?string {
    return name == "Alexandra" ? "Alex" : null;
}

foreach (["Ada", "Alexandra"] as name) {
    ?string short = nickname(name);
    if (short is string) {
        echo name, " is called ", short.upper(), "\n";
    } else {
        echo name, " has no nickname\n";
    }
}
```

`a?.b` goes on only when `a` is there, and is `null` otherwise:

```ppl
//! run
record address { string city; }
record person { string name; ?address home = null; }

person ada = person(name: "Ada", home: address(city: "Izmir"));
person bora = person(name: "Bora");
echo ada.home?.city ?? "unknown", ", ", bora.home?.city ?? "unknown", "\n";
```

## Why there are two kinds of nothing

Someone edits their profile. The form can say three things about the phone number: here is a new one, take it away, or nothing at all, because that field was not touched. With `null` alone the last two are the same, and a program that gets this wrong deletes phone numbers.

`undefined` is the third answer. It means: nobody said anything.

```ppl
//! run
record change {
    ??string phone = undefined;
}

fn apply(change c): string {
    ??string phone = c.phone;
    return if (phone is) {
        string: "set it to " + phone;
        null: "remove it";
        undefined: "leave it as it is";
    };
}

echo apply(change(phone: "555 123")), "\n";
echo apply(change(phone: null)), "\n";
echo apply(change()), "\n";
```

Reading JSON keeps the difference: a field that is missing is `undefined`, and one that is `null` is `null`.

## A place in a list

An index can be wrong, so `a[i]` is a type with two members as well, unless the compiler can see that the index fits:

```ppl
//! run
array<int> points = [10, 20, 30];

// Here `i` cannot be wrong, so nothing has to be asked.
for (int i = 0; i < points.length; i++) {
    echo points[i], " ";
}

int|index_error last = points[7];
echo last is int ? "found" : last.message, "\n";
```

A loop, a comparison with the length, or a test with `is` is enough for it to see that.
