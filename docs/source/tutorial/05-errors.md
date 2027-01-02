# Errors

PPL has no exceptions. A function that can fail says so in its type, and gives back an error like any other value. `!string` is a text or an error.

## Passing it on

Most of the time a function cannot do anything about an error but pass it on. That is `try`: take the value, or leave the function with the error.

```ppl
//! run
import std.fs;

fn first_line(string file): !string {
    string text = try fs.read_text(file);
    return text.split("\n").first() ?? "";
}

if (line = first_line("/etc/nothing") is) {
    string: echo line, "\n";
    error: echo "failed: ", line.message, "\n";
}
```

You can see at each call whether it may leave the function. With exceptions you would have to know it.

## It cannot be forgotten

```ppl
//! error
import std.fs;

fs.write_text("/tmp/a.txt", "hello");
```

Use the value, `try` it, look at it with `if`, or say with `discard` that you do not care.

## Saying what you were doing

"No such file" helps little, when it comes from deep inside. `wrap` adds what the function was about to do:

```ppl
//! run
import std.fs;

fn settings(): !string {
    return try fs.read_text("/etc/shop.ini") wrap "cannot start without settings";
}

if (s = settings() is) {
    string: echo s;
    error: echo s.message, "\n";
}
```

An error that nobody handles ends the program, and prints the whole chain with the lines where each part was made.

## Errors of your own

An error is a record. Its type tells callers what can happen, and its fields what they need to know.

```ppl
//! run
error record too_little {
    decimal missing;
}

fn pay(decimal balance, decimal price): decimal|too_little {
    if (balance < price) {
        return too_little(missing: price - balance, message: "there is not enough money");
    }
    return balance - price;
}

foreach ([20.00d, 5.00d] as balance) {
    if (rest = pay(balance, 12.50d) is) {
        decimal: echo "paid, ", rest, " left\n";
        too_little: echo rest.message, ", ", rest.missing, " is missing\n";
    }
}
```

`pay` does not say `!decimal`, where any error can come. It says `decimal|too_little`, so this is the only thing that can go wrong, and the `if` covers it all.

## What is a mistake in the program

A missing file is not a mistake of the programmer. Dividing by zero is, and so is a number that becomes too large, or an `assert` that does not hold. These stop the whole program, with the line:

```ppl
//! panic
fn average(array<int> all): int {
    return all.sum() / all.length;
}

echo average([]), "\n";
```

This is a *panic*. Nothing catches it. A program that has seen that it is wrong should not go on writing to your database.
