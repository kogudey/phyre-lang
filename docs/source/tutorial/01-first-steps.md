# First steps

PPL is one program, `pplc`. It needs a C compiler beside it, GCC or Clang.

```sh
//! as it is
pplc run hello.ppl      # builds it and runs it
pplc build hello.ppl    # makes the program hello
pplc check hello.ppl    # only says what is wrong
```

A file is a program. What stands outside of any function runs from the top, as in PHP.

```ppl
//! run
string name = "world";
echo "Hello, {name}!\n";
```

`echo` writes what you give it and nothing else, so the end of the line is yours to write.

## Functions

The type stands before the name, and the type of the result after a colon.

```ppl
//! run
fn greeting(string name, bool loud = false): string {
    string text = "Hello, {name}";
    return loud ? text.upper() + "!" : text + ".";
}

echo greeting("Ada"), "\n";
echo greeting("Ada", loud: true), "\n";
```

Arguments can have names, and then their order does not matter. `auto` takes the type from the value, where writing it would say nothing new.

## A project

Several files make a project, with a `project.ini` that says where it starts.

```sh
//! as it is
pplc new console notes
pplc run notes/main.ppl
pplc -c notes --release -o notes/notes
```

`pplc new` also takes `web`, `desktop` and `library`. Each gives you something small that runs. In a project, the file `store/cart.ppl` is the module `store.cart`, and its functions are used by that name:

```ppl
//! as it is
import store.cart;

cart.add("tea", 2);
```

The modules of the standard library begin with `std`, as `std.fs` for files.

> [!tip]
> `pplc doc` searches the library, also by the names that other languages use. `pplc doc strlen` leads to `string.length`, and `pplc doc read_file` to `std.fs.read_text`.
