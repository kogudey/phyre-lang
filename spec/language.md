# PPL: the language

The language itself: what a program means and which programs are refused. This is the part that version 1.0 freezes (section 1.4).

## 1. Introduction

This is the reference specification of PPL, the Phyre Programming Language, edition 2027. PPL is a statically typed language that reads like PHP, compiles the whole program to C, and manages memory without a tracing garbage collector.

### 1.1 Design goals

- As easy to write as PHP, with PHP syntax wherever this specification says nothing else.
- Type safe: union types must be checked before use, there is no truthiness and no loose equality.
- No exceptions: errors are values; bugs stop the program with a panic.
- Automatic, predictable memory management with no tracing garbage collector and no ownership annotations in ordinary code.
- Good performance for about 95% of applications, with whole-program analysis and C as the first backend.
- Features from Rust and Java are taken only where they need no cryptic syntax.

### 1.2 Conventions

- **Compile error** means the program is rejected and nothing runs.
- **Panic** means the running program stops with a message and the place in the source where it happened (section 8.5).
- Grammar fragments use EBNF: `[ x ]` is optional, `{ x }` repeats zero or more times, `|` separates choices, and quoted text is literal.
- Code examples are normative unless marked as an illustration.
- Every rule has a number at its end, as ‹5.4-2› for the second one of section 5.4. The tests of the language name the rules they are for (`language-tests`). A number stays with its rule: a new rule gets the next free one of its section, wherever it stands.

### 1.3 Names

| Item | Name |
| --- | --- |
| Language | PPL, the Phyre Programming Language |
| Source file extension | `.ppl` |
| Compiler | `pplc` |
| Script runner | `pplc run` |
| Project file | `project.ini` |
| Edition | A year, such as `2027`, named by `language` in `project.ini` (section 1.4) |

### 1.4 Editions

A project names the edition of PPL it is written in, with `language = 2027` in `project.ini` (section 15.5). Editions let a later version of PPL fix a mistake without breaking code written before.

- The first edition is `2027`: the language as this document gives it.
- **What an edition may change:** syntax, keywords, defaults and rules whose change would break code. A new edition never changes what a program of an older edition means: the compiler keeps the rules of every edition it knows and applies the one each project names.
- **What needs no edition:** what breaks nothing, such as new standard modules and functions, new methods, new warnings that are not errors, and faster code.
- **Several editions in one program:** each project, and each library it depends on, is checked with its own `language`. Code of different editions links together, since the C and the library format are the same for every edition.
- **Upgrading:** `pplc fix --edition <year>` rewrites a project for that edition where the change is mechanical, such as a renamed keyword or a changed default written out, and then changes `language`. What it cannot change it lists as errors.
- **In this specification,** every rule that differs between editions is marked with the edition that brought it. Until there is a second edition there are no such marks.

### 1.5 What stays

- **Before 1.0,** in the alpha versions, the language is complete and meant to stay. A real mistake in it may still be put right, and the notes of that version say what a program has to change.
- **From 1.0 on,** a program of an edition keeps its meaning. What would break it comes only with a new edition (section 1.4).
- **The language** is all of this document. The everyday library (`library.md`), the blocks `regex`, `shell`, `sql` and `html`, `project.ini` and the rules for C are kept in the same way; new modules, functions and methods may come.
- **May still change after 1.0:** `std.ui` and the blocks `ui` and `css`, the protocol for plugins, and `std.os`. Their documents say so.
- **No promise** covers the options and messages of the compiler, the C that it makes, and speed.

## 2. Lexical structure

Source text is UTF-8, case-sensitive, and free-form: whitespace and newlines separate tokens and are otherwise ignored, except inside string literals and DSL blocks. ‹2-1›

### 2.1 Comments

- `// …` runs to the end of the line. ‹2.1-1›
- `/* … */` is a block comment. Block comments do not nest. ‹2.1-2›
- `/// …` is a documentation comment attached to the declaration that follows; `pplc doc` reads it, and a `//` comment above a declaration too. ‹2.1-3›

### 2.2 Identifiers

- An identifier is a letter or `_` followed by letters, digits or `_`. ‹2.2-1›
- Letters are ASCII `a`–`z` and `A`–`Z` only. ‹2.2-2›
- Identifiers are case-sensitive: `user` and `User` are different names. ‹2.2-3›
- There is no `$` sigil. ‹2.2-4›
- **Naming style:** every name is written in snake\_case, with lower-case letters and digits and words joined by `_`. This holds for types (classes, records, resources, interfaces, enums and aliases), enum cases, functions, methods, fields, variables, constants, attributes and modules, as in `user_patch`, `fetch_all`, `to_string`, `max_users` and `http_code.not_found`. ‹2.2-5›
- The compiler warns at the declaration of a name that has an upper-case letter. It is a warning, not an error, so code ported from PHP still compiles. A constant or a `static readonly` may be written in upper case as a whole, as `MAX_USERS`, with no warning. ‹2.2-6›
- Names inside `extern c` blocks are exempt, because they must match the C library, as in `sqlite3_open` or `SDL_Init`. ‹2.2-7›
- Names that a DSL plugin declares are exempt too, because they often come from outside PPL, such as a database's column names. ‹2.2-8›
- **Near-duplicates:** two names declared in PPL code in the same scope are a compile error when they become equal once upper-case letters are made lower-case and every `_` but one at the end is removed, such as `user_name` beside `username`, or `fetch_all` beside `fetchAll`. The members of a class, record, resource, interface or enum, with the members it inherits, are one scope. A variable is held against those of the blocks around it, too, and against the parameters. Extern and plugin names are left out of this check, so a wrapper `sdl_init` can sit beside `SDL_Init`, and so is a constant in upper case, so `USAGE` can sit beside a function `usage`. ‹2.2-9›

### 2.3 Keywords

Reserved keywords cannot be used as identifiers: ‹2.3-1›

```
abstract as async auto await break class const construct continue
default destruct discard do echo else elseif enum error export extend extends
extern false final fn for foreach if implements import init interface is
lock move namespace new null private protected public readonly
record resource return select shared spawn static test this true try type
undefined unsafe use using wait weak while with yield
```

- `async` and `await` are reserved for a later version and have no meaning yet. ‹2.3-2›
- `yield` is reserved for a later version and has no meaning yet, such as generators that give the items of an `iterable` one at a time. `match` is not reserved: `if` with arms does its work (section 6.6). ‹2.3-3›
- `weak` is reserved and has no meaning: pointers back to an owner need no annotation (section 12.5). ‹2.3-4›
- `read` and `timeout` are contextual: `read` is a keyword only in the head of a `lock` (section 11.4), and `timeout` only at the start of a `select` arm (section 11.8). ‹2.3-5›
- `nowait` is contextual: it is a keyword only directly after `lock` (section 11.5), and a name everywhere else. `wait` is a keyword everywhere (section 11.2). ‹2.3-6›
- `set` is a keyword only inside the parentheses of `private(set)` and `protected(set)` (section 9.2). ‹2.3-7›
- `wrap` is contextual: it is a keyword only directly after the operand of `try` (section 8.3), so the function `wrap(e, text)` and other names `wrap` keep working. ‹2.3-8›
- Built-in type names (`int`, `string`, `bool` and the rest in section 3.1) are reserved and cannot be redeclared. ‹2.3-10›

### 2.4 Literals

| Kind | Forms | Notes |
| --- | --- | --- |
| Integer | `123`, `0xFF`, `0o17`, `0b1010`, `1_000_000` | `_` may separate digits |
| Sized integer | `123i8`, `7u16`, `5i64` | Suffixes `i8 i16 i32 i64 u8 u16 u32 u64 i128 u128` |
| Float | `1.5`, `2e10`, `1.5e-3`, `1.5f32` | Suffixes `f32 f64` |
| Duration | `500ns`, `20us`, `1000ms`, `5s`, `2m`, `1h` | Type `duration` |
| Decimal | `12.50d`, `3d`, `0.001d` | Type `decimal`, section 5.13 |
| Boolean | `true`, `false` | Type `bool` |
| Null and undefined | `null`, `undefined` | Unit types, section 3.4 |
| String, interpolating | `"Hi {name}"` | Section 3.2 |
| String, raw | `'raw {text}'` | Section 3.2 |
| Bytes | `b"\x89PNG"` | Section 3.2 |
| Array and map | `[1, 2]`, `["a" => 1]` | Section 3.7 |

- An unsuffixed integer literal takes the integer, float or decimal type its context expects; with no context it is `int`. An unsuffixed float literal is `float`, `float32` or `decimal` by context, and `float` with none. ‹2.4-1›
- A literal that becomes a `decimal` is taken digit for digit as it is written, so `decimal price = 12.50;` holds exactly 12.50 and never passes through a float. Such a literal has no exponent. ‹2.4-2›
- A literal that does not fit its type is a compile error. ‹2.4-3›
- `0o` for octal, and the duration suffixes `ns`, `us` and `h` in addition to the agreed `ms`, `s` and `m`. ‹2.4-4›

### 2.5 Operators and punctuation

```
+  -  *  /  %  **  ++  --
== != <  <= >  >= <=>
&& || !
&  |  ^  ~  << >>
=  += -= *= /= %= **= &= |= ^= <<= >>=
?  :  .  ,  ;  ( ) [ ] { }  =>  ...  @
..  ^            (slices, section 5.14)
?.               (a chain that may be absent, section 5.8)
??               (null fallback, section 5.8)
?? ! ~           (type prefixes, section 3.4)
<:  :>           (DSL blocks, section 14)
```

- **Longest match:** the lexer takes the longest operator it can, so `...` is one token and never `..` and `.`. A float literal needs a digit after its `.`, so `1..5` is `1`, `..` and `5`, and `a[x...]` is an error, not a slice. ‹2.5-1›

- `~` is bitwise NOT before a value and a type prefix before a type (section 3.4). The parser tells them apart by position, as it does for `|`, which is bitwise OR in an expression and builds a union in a type. ‹2.5-2›
- `@name` introduces a compiler annotation or a user-defined attribute (section 4.8). ‹2.5-3›

### 2.6 DSL block tokens

A DSL block is lexed as one token, with no escapes and no interpolation. It has three delimiter forms, so the text can contain `:>` or `]` when needed: ‹2.6-1›

```
<:name text :>
<:name [ text ]:>
<:name {{ text }}:>
<:name:mode text :>
<: text :>
```

The lexer reads `<:`, the plugin name, an optional `:` and mode word, then the text up to the matching closing delimiter. `<:` followed at once by a name picks that DSL; `<:` followed by a space, a tab or a newline is a `txt` block, the same as `<:txt` (section 14.6). `[` opens the second form only when a space, a tab or a newline follows it, so `<:regex [a-z]+ :>` is the first form. With the mode `src`, the text is the path of a file that holds the block's text, as in `<:html:src /assets/page.html :>`; the lexer reads it as any other text (section 14.1). Section 14 gives the full rules. ‹2.6-2›

### 2.7 Statement termination

Statements end with `;`. A block `{ … }` needs no `;` after it, except after a `lock nowait` or `lock wait` used as a value. After an `if` with arms (section 6.6) used as a value, the `;` may be left out when it would end the statement. ‹2.7-1›

## 3. Types

Every value has one static type known at compile time. Types fall into five groups: primitives, records, classes, resources and unions built from them. ‹3-1›

### 3.1 Primitive types

| Type | Meaning | Default literal type for |
| --- | --- | --- |
| `bool` | `true` or `false` | `true`, `false` |
| `int` | 64-bit signed integer | unsuffixed integers |
| `int8`, `int16`, `int32`, `int64` | Signed integers of that width | `i8` … `i64` suffixes |
| `uint8`, `uint16`, `uint32`, `uint64` | Unsigned integers of that width | `u8` … `u64` suffixes |
| `int128`, `uint128` | Signed and unsigned integers of 128 bits | `i128`, `u128` suffixes |
| `byte` | Alias of `uint8` |  |
| `float` | 64-bit IEEE 754 float, alias of `float64` | unsuffixed floats |
| `float32` | 32-bit IEEE 754 float | `f32` suffix |
| `decimal` | Exact decimal number of up to 38 digits, for money and other amounts (section 5.13) | `d` suffix |
| `complex`, `complex32` | A complex number of two `float`, or of two `float32` (section 5.16) |  |
| `string` | Immutable UTF-8 text with value semantics | string literals |
| `bytes` | Immutable byte sequence with value semantics, for binary data | `b"…"` literals |
| `duration` | Time span with nanosecond precision | duration literals |
| `void` | No value; only as a return type or in `!void` |  |

- Primitives are values: assignment copies them. ‹3.1-1›
- `duration` is stored as a signed 64-bit count of nanoseconds. ‹3.1-2›
- `decimal` is stored as a signed 128-bit whole number and a scale, the count of its digits after the point, from 0 to 38. ‹3.1-3›
- **128-bit integers:** `int128` holds -2^127 to 2^127 - 1, and `uint128` 0 to 2^128 - 1, which is up to 39 digits. They are integers like the others: the same operators, the overflow rule of section 5.4, the methods of section 19.3 and `int128.parse`. They are keys of maps and members of sets, and sort. Every smaller integer widens to them as section 3.11 says, so `int128 n = count;` needs no conversion. ‹3.1-4›
  - **Literals:** an integer literal has up to 128 bits. One that an `int128` or `uint128` is expected for takes that type, as in `uint128 top = 340282366920938463463374607431768211455;`, and `1i128` and `1u128` name the type. As for every integer, a literal inside an expression does not take the type the whole expression is expected to have: `int128 n = 1 << 100;` shifts an `int` and panics, and `1i128 << 100` is what is meant. ‹3.1-5›
  - A 128-bit integer is aligned as an `int` is, to 8 bytes, in records, arrays and unions. ‹3.1-6›
  - `atomic<T>` (section 11.6) holds an integer of up to 64 bits; a 128-bit one is a compile error there, and is kept in a `shared` value. ‹3.1-7›
  - In an `extern c` or `export c` function, they are C's `__int128` and `unsigned __int128`. ‹3.1-8›
  - **JSON:** they are written as numbers with all their digits and read from a number of any length (section 19.6). A reader in another language that holds numbers as floats loses digits, as it does for a large `int`. ‹3.1-9›
  - `std.reflect` gives one that an `int` holds as an `int`, and `other` beyond that. They are not values of `std.data` or `std.sql`. ‹3.1-10›

### 3.2 Strings

- Double-quoted strings interpolate names and dotted paths in braces: `"Hello {user.name}, you have {count} messages"`. A path starts with a variable, `this`, a constant, a class, an enum or a module, and each `.` step reads a field, a property, a static property, an enum case or a constant. The value must have a primitive type or a `to_string()` method (below), and a union anywhere along the path must be narrowed first. ‹3.2-1›

  Calls, operators, indexing and literals are not allowed in braces, so `{count + 1}`, `{u.name()}` and `{items[0]}` are compile errors; write `"you have " + (count + 1) + " messages"` or put the value in a local variable first. A `{` that does not start a path closed by `}` is an error too, and `\{` writes a literal brace. No spaces inside the braces, so `{ name }` is an error.
- Escapes in double-quoted strings: `\n \t \r \0 \\ \" \{ \u{1F600}`. This escape list. ‹3.2-2›
- Single-quoted strings are raw. Only `\'` and `\\` are escapes inside them, as in PHP. ‹3.2-3›
- There is no heredoc or nowdoc. Long text uses the built-in `txt` DSL block (section 14.6). ‹3.2-4›
- `+` joins strings. When one operand of `+` is a string and the other is a primitive number, a `bool`, or a value with a `to_string()` method, the other is converted to its text form. ‹3.2-5›
- String functions are methods, such as `s.lower()` and `s.split(",")`. Lengths and positions count characters: `s.length` is the number of characters, and `s.chars()` gives them as an `array<string>`. `s.bytes().length` gives the size in bytes. Section 19.1 lists every method. ‹3.2-6›
- A character is one Unicode code point, so an emoji with a skin tone counts as two. `s[i]` returns the character at index `i` as a one-character string and panics when out of range; `s.get(i)` returns `?string`. Finding a position walks the UTF-8 text, and an implementation may remember that a string is all ASCII so that indexing it is direct. ‹3.2-7›

`bytes` holds binary data, such as a file's contents or a network packet, and is never treated as text. A literal is written `b"…"`: it takes the double-quoted escapes plus `\xNN` for any byte, and has no interpolation. `b[i]` returns a `byte` and panics when out of range, `b.get(i)` returns `?byte`, `b.length` is the number of bytes, `+` joins two `bytes` values, and `==` compares contents. `bytes` has the same search and slicing methods as `string`, counting bytes and taking `bytes` arguments (section 19.1). `s.bytes()` gives a string's UTF-8 bytes, and `string.from_utf8(b)` returns `!string`, an error when `b` is not valid UTF-8. `bytes.of(a)` makes `bytes` from an `array<byte>`, and `string.from_code_point(n)` makes a one-character string (section 19.1). ‹3.2-8›

The `b"…"` literal, the `\xNN` escape and these method names. `bytes` and `string` never convert implicitly, so `+` between them is a compile error. ‹3.2-9›

A file of the project can become a `bytes` or `string` constant at build time with `@embed` (section 13.1). ‹3.2-10›

A class or record with a public method `fn to_string(): string` can be used as text. In interpolation, in `echo`, and on either side of `+` with a string, the compiler calls `to_string()` for it. This is the only implicit conversion from a user type; everywhere else, such as `string s = u;`, the call is written out. The method may come from the type itself, a parent class, or an extension in scope (section 10.8). ‹3.2-11›

The name `to_string`; the method takes no parameters and returns `string`. ‹3.2-12›

### 3.3 Records, classes and resources

| Kind | Semantics | May contain | Destructor | Section |
| --- | --- | --- | --- | --- |
| `record` | Value, copied on assignment | Primitives, other records and collections of these | No | 9.1 |
| `error record` | A record that is an error | Primitives, other records and collections of these | No | 8.1 |
| `class` | Reference | Anything; a resource only as a `readonly` parameter of `construct`, of any visibility | Not allowed | 9.2 |
| `resource` | Single owner, moved, never copied | Anything | Required | 9.6 |

### 3.4 Null, undefined and unions

- `null` and `undefined` are unit types: each has exactly one value, written the same way. `undefined` means “not set at all” and `null` means “explicitly set to nothing”; this distinction exists for PATCH-style updates. ‹3.4-1›
- A union type `A|B|…` holds a value of exactly one of its members. Unions are flat and unordered: `int|(string|null)` is `int|string|null`, and repeated members collapse. ‹3.4-2›
- `error` is the type of every error record (section 8). An error record type such as `not_found` is a member of `error`. ‹3.4-3›

Prefix shorthands: ‹3.4-4›

| Shorthand | Means |
| --- | --- |
| `?T` | `T\|null` |
| `??T` | `T\|null\|undefined` |
| `!T` | `T\|error` |
| `~T` | `T\|null\|undefined\|error` |

- A prefix applies to the type directly after it. Parentheses group: `?(int|string)` is `int|string|null`. ‹3.4-5›
- A value of a union type must be narrowed before any use other than assignment, passing it on as the same union, or returning it (section 7). ‹3.4-6›
- `T|void` is allowed only as `void|error` (written `!void`) and its subsets. ‹3.4-7›

### 3.5 Type aliases and enums

```
type shape = circle|rect;                          // alias, no new type
enum status { active; banned; }                    // pure enum
enum http_code: int { ok = 200; not_found = 404; }  // backed enum
```

A type alias is another name for its type everywhere: for `is`, in a declaration, for creating a record, for an alias of a class, after `new`, and, for one of an enum, before a case or `from`. A `type` that carries `@rule.range`, `@rule.length` or `@rule.resource_only` is not an alias but a type of its own (section 3.12). ‹3.5-1›

- Enum cases are reached with `.`: `status.active`. Enums compare with `==` and work in `if (x ==)` (section 6.6). ‹3.5-2›
- A backed enum converts with `code.value` and `http_code.from(404)`, which returns `?http_code`. These two names. ‹3.5-3›
- `lockresult` is a built-in enum with `acquired`, `busy` and `timed_out` (section 11.5). ‹3.5-4›
- An enum, pure or backed, may be marked `@exhaustive` (section 4.8). Then an `if (x ==)` over it must name every case and may not have a `default:` arm (section 6.6), so a case added later makes every match that lacks it a compile error. Enums without the mark keep `default:`. `lockresult` and the other built-in enums are not marked. ‹3.5-5›

```
@exhaustive
enum order_state { new; paid; shipped; cancelled; }

string label = if (s ==) {
    order_state.new:       "new";
    order_state.paid:      "paid";
    order_state.shipped:   "shipped";
    order_state.cancelled: "cancelled";
}
```

### 3.6 Function interface types

`interface name(params): return_type;` declares a function type (section 10.5). Any function or closure whose parameter and return types match can be assigned to it. ‹3.6-1›

### 3.7 Collections

PHP's single array is split into typed collections with PHP's literals and value semantics (copy on write). ‹3.7-1›

| Type | Literal | Notes |
| --- | --- | --- |
| `array<T>` | `[1, 2, 3]` | Ordered, indexed from 0 |
| `map<K, V>` | `["ada" => 36]` | Keeps insertion order |
| `set<T>` | `set("new", "sale")` | Keeps insertion order |
| `T[N]` | none | Fixed-size array stored inline: in records when `T` is a primitive or a record (section 9.1), and in resources and `unsafe` code for any `T` |

- `[]` is an empty array or map, decided by context. ‹3.7-2›
- `a[2..5]` and `a[2..^1]` take a slice of an array, a string or `bytes` (section 5.14). ‹3.7-3›
- `a[i]` gives `T|index_error` unless the compiler can prove that `i` is in range, and a write that may miss needs `try` (section 7.8); `a.get(i)` returns `?T`. ‹3.7-4›
- `m[k]` gives `V|key_error` unless `k` is proven present (section 7.8); `m.get(k, fallback)` returns `V`; `m[k] = v` inserts or replaces. ‹3.7-5›
- Assigning a collection copies it lazily, so two variables never share a mutable collection. ‹3.7-6›
- Methods that change a collection, such as `push`, `pop`, `remove`, `sort` and `reverse`, change it in place. They need a place that may change: calling one on a constant, a `readonly` field or a temporary such as a call's result is a compile error. `sort` and `reverse` have twins that return a changed copy and leave the original alone, `sorted()` and `reversed()`; for any other change, copy the variable first, which is cheap because collections copy lazily (section 19.2). ‹3.7-7›
- A record may hold collections of primitives and records (section 9.1); it stays a value, because its collections copy lazily too. ‹3.7-8›
- Map keys and set elements must be primitives, enums or records. ‹3.7-9›
- **No resources:** an array, a map or a set holds no resource. `resource_list<T>` and `resource_map<K, T>` do (section 9.8). ‹3.7-10›
- `matrix<T>` holds numbers in rows and columns (section 5.17). ‹3.7-11›

### 3.8 Generic types

Classes, records, interfaces and functions may take type parameters in angle brackets, with an optional constraint written with `is`: `class cache<K, V>`, `fn largest<T is comparable>(array<T> items): ?T`. Section 10.6 has the rules. ‹3.8-1›

### 3.9 Class values

A type written where a value is expected has type `type<T>`: the name of a class or a record, a built-in type, an alias, or a type with arguments. So code can pass a record type as a value, as in `json.decode(text, user_row)`. `fn create(type<model> cls): model { return new cls(); }` is called as `create(user)`. This replaces PHP's `'user'` strings and `user::class`. ‹3.9-1›

```
array<user> all = try json.decode(text, array<user>);
int n = try db.get(sql.raw(int, "select count(*) from user"));
```

- After the type stands `)`, `,` or `;`, so `f(array<user>)` names a type and `f(a < b)` compares. `?T`, `!T` and a union need a name of their own there: `type maybe_user = ?user;`. ‹3.9-2›
- `new cls(…)` works through a `type<T>` value of a class only (section 9.4). ‹3.9-3›

### 3.10 Type inference

`auto x = expr;` gives `x` the static type of `expr`. Inference is local to the declaration; function parameters and return types are always written, except that a function with no return type returns `void`. ‹3.10-1›

### 3.11 Conversions

- Implicit conversions are only the lossless widenings within one family: a smaller signed integer to a larger signed one, a smaller unsigned integer to a larger unsigned or signed one, `float32` to `float`, and any type to a union that contains it. ‹3.11-1›
- Everything else is explicit, with conversion functions named after the target type: `float(n)`, `int32(x)`, `string(n)`. ‹3.11-2›
- A conversion that can fail returns an error union: `int("12")` has type `!int`. ‹3.11-3›
- **Decimals:** nothing converts to or from `decimal` without being asked. `decimal(n)` of an integer is exact; a 128-bit integer of 39 digits has one more than a `decimal` holds, and that conversion follows the overflow rule. `decimal(x)` of a float takes the digits that the float is written with (section 19.3), and panics for an infinity or a NaN. `float(d)` gives the nearest float. `int(d)` drops the digits after the point and follows the overflow rule when the rest does not fit. `string(d)` writes every digit that `d` has, and `decimal.parse(s)` reads them back (section 5.13). ‹3.11-4›
- A class has no conversions to primitives: its objects never become one on assignment, and it cannot define what `int(x)`, `float(x)`, `string(x)` or `bool(x)` do for it. It offers ordinary methods instead, such as `fn to_int(): !int`, used as in `int id = try row.id.to_int();`. ‹3.11-5›
- A type with a rule (section 3.12) widens to its base with no conversion. The base converts with the type's name, as in `salary(n)`, and the conversion panics when the rule does not hold; `salary.checked(n)` gives an error instead. ‹3.11-6›
- An integer conversion that loses range is an overflow and panics, also under `@wrapping` (section 5.4); `float` to integer truncates toward zero and panics on NaN or out-of-range values. ‹3.11-7›

### 3.12 Types with rules

```
@rule.range(1000, 100000)   type salary = int;
@rule.range(12000, 1200000) type yearly_salary = int;
@rule.length(2, 20)         type human_name = string;

salary a = 10000;                   // a literal in range
salary b = 99999999;                // compile error: out of range for `salary`
int c = a * 100;                    // an `int`, with no overflow test: at most 10 000 000
salary d = salary(read_number());   // tested here; panics when out of range
salary e = try salary.checked(n);   // an error instead of a panic
salary f = a + 1;                   // compile error: may be 100001; write `salary(a + 1)`
yearly_salary y = a * 12;           // proven in range, so nothing is written
```

A `type` declaration that carries `@rule.range`, `@rule.length`, `@rule.check` or `@rule.resource_only` (section 4.8) declares a type of its own, not an alias (section 3.5). The type on its right is its **base**. The rule is written once, on the type, and tested where a value enters the type and never again. The compiler then knows it wherever the type is used, across calls and fields, and leaves out the tests that the rule makes needless. ‹3.12-1›

- The annotation stands before the declaration. A `type` without one of the four stays an alias. An annotation `@rule.` with any other name is a compile error. ‹3.12-2›
- Two such types are different types, even with the same base and the same rule, so a `salary` and a `wage` do not mix without a conversion. ‹3.12-3›
- **A rule always belongs to a type with a name.** It does not stand before a parameter, a variable or a field, nor inside another type. ‹3.12-4›
- A declaration carries at most one of `@rule.range`, `@rule.length` and `@rule.resource_only`, and any number of `@rule.check`, which `@rule.resource_only` does not go with. Its base is a built-in type, or for `@rule.check` alone a record; it is not another type with a rule. ‹3.12-5›
- **To the base:** a value widens to its base with no conversion, and from there as the base does (section 3.11). In arithmetic, in comparisons, for methods and in `age ?? 0` it counts as its base, so a `human_name` has every method of `string`. ‹3.12-6›
- A type marked `@rule.range` or `@rule.length` may stand wherever its base may: as a variable, a field, a parameter, an element, a map key or a constant. Section 9.6 says where a type marked `@rule.resource_only` may stand. ‹3.12-7›

#### `@rule.range`

- **Which types:** `@rule.range(min, max)` on an integer type, `float`, `float32` or `decimal`, as in `@rule.range(0.0, 1.0) type ratio = float;`. Both ends are included. They are constant expressions (section 13.1), `min` is at most `max`, and both fit the base. ‹3.12-8›
- **128 bits:** the ends may be those of an `int128` or a `uint128`, with all their digits. The compiler proves no ranges of these types (section 3.1), so every conversion that is not of a constant is tested. ‹3.12-9›
- **Literals and constants:** a literal takes the type its context expects (section 2.4), so `salary a = 10000;` needs no conversion. A literal or constant expression out of range is a compile error. ‹3.12-10›
- **From the base:** the conversion is written out, as `salary(n)`, like every conversion that can lose something (section 3.11). ‹3.12-11›
- **Out of range is a panic**, with the value, the range and the type in the message, like ``value 99999999 out of range 1000..100000 for `salary` ``. ‹3.12-12›
- **Three cases:** where the compiler proves the value in range (section 5.4), the conversion has no test. Where it proves it out of range, it is a compile error. Otherwise it is tested when the program runs. ‹3.12-13›
- **A proven expression needs no conversion.** An expression of the base type whose range the compiler proves inside the type's range takes the type with nothing written, as a proven index gives `T` in section 7.8. So `array<yearly_salary> y = monthly * 12;` passes for an `array<salary>`: 1000 × 12 and 100 000 × 12 are the ends of `yearly_salary`. A whole array needs this rule, since arrays have no conversion form. An expression that is not proven is a compile error until the conversion is written. ‹3.12-14›
- **`checked`:** `salary.checked(n)` gives `salary|range_error` and never panics, for a number that came from outside the program, as the checked methods of section 5.4 do. `range_error` is a built-in error record with the fields `value`, `min` and `max`, each a `string` that holds the number as its type writes it, so one record serves integers and floats. ‹3.12-15›
- **Wrapping:** under `@wrapping` a value out of range still panics. It never wraps into the range. ‹3.12-16›
- **Arithmetic gives the base type.** `a * 100` is an `int`, never a `salary`: the range is not closed under arithmetic. The compiler knows the result lies between 100 000 and 10 000 000, and leaves out the overflow test (section 5.4). ‹3.12-17›
- `+=`, `-=`, `++` and the other compound forms on a variable or field of the type need no written conversion; `++` and `--` do not work where the rule is a function. The result is tested, and panics when it leaves the range. ‹3.12-18›
- **No starting value:** a field or an element of a fixed-size array starts at 0 only when 0 is in the range. Otherwise it needs an initializer, as an enum does. ‹3.12-19›
- **Floats:** the ends are finite numbers, so NaN and the infinities are in no range: converting one panics, and `checked` gives the error. A value of such a type is therefore always a finite number. Float arithmetic has no overflow test to leave out (section 5.3); what the compiler leaves out is the test of a conversion to an integer (section 3.11) where the range fits it. ‹3.12-20›
- Between two range types the conversion is written out, as in `yearly_salary(s)`. Where the first range lies inside the second, it has no test. ‹3.12-21›
- **C:** a C function takes such a value as its base: a number is passed by value like any other. It gives none back: a type with a rule cannot be the result of an `extern c` function, nor an `out` or `mutates` parameter, nor in a record or array that C fills. Such a function gives the base, and a function around it converts: ‹3.12-22›

  ```
  extern c { fn abs(cint n): cint; }
  fn part(int32 n): percent|range_error { return percent.checked(abs(n)); }
  ```

#### `@rule.length`

- **Which types:** `@rule.length(min, max)` on `string`, `bytes` and `array<T>` for any `T`, as in `@rule.length(1, 12) type months = array<int>;`, with `min` at least 0 and at most `max`. A `T[N]` already has one length, and `cstring` is a C-only type (section 15.6) that takes no rule. ‹3.12-23›
- The length of a `string` counts characters, as `s.length` does (section 3.2). `bytes` counts bytes, and an array counts elements. ‹3.12-24›
- **The rules of `@rule.range` apply:** a literal or constant expression is checked at compile time, so `"123456"` is a compile error for a type with `@rule.length(7, 20)`. From the base the conversion is written out, as `human_name(s)`, and panics when the length does not fit. `human_name.checked(s)` gives `human_name|length_error`. `length_error` is a built-in error record with the fields `length`, `min` and `max`. ‹3.12-25›
- **Text does not change in place,** so the test at the conversion is the only one. A join such as `name + email` is a plain `string`. ‹3.12-26›
- **What the compiler may use:** the length of a join lies between the sums of the ends, so the memory can be taken once, and `s[i]` with a constant `i` below `min` needs no test. ‹3.12-27›
- **Arrays:** an array literal is checked at compile time by its number of elements, so `[]` is a compile error where `min` is above 0, and a field of such a type then needs an initializer. From the base the conversion is written out, as `months(a)`; it copies nothing, since arrays copy lazily (section 3.7). ‹3.12-28›
- **Arrays change in place,** unlike text. A method that changes the length of a variable or field of the type, such as `push`, `pop`, `insert`, `remove` or `clear`, is tested before it changes anything, and panics when the new length would leave the range, as the compound forms of a range type do. Writing an element keeps the length and has no test. ‹3.12-29›
- **What gives a plain array:** a slice, `sorted()`, `map`, `filter` and every other method that returns an array, and arithmetic on arrays (section 5.15), give the base type. ‹3.12-30›
- **What the compiler may use for arrays:** an index below `min` is in range, so with `min` at least 1, `a[0]` has type `T` and needs no `try` (section 7.8), and `min()` and `max()` cannot panic. ‹3.12-31›

#### `@rule.check`

```
fn email_problem(string s): ?string {
    return s.contains("@") ? null : "is no e-mail address";
}

@rule.length(5, 240)
@rule.check(email_problem)
type email = string;

@rule.check(matches, '^[A-Z]{3}-[0-9]+$')      // matches(pattern, value), of std.rule
type ticket = string;

email a = "ada@example.net";                    // compile error: it is not tested
email b = email("ada@example.net");             // tested here; panics when it is wrong
auto c = email.checked(text);                   // email|length_error|check_error
if (c is email) { send(c); } else { echo c.message; }
```

A rule that is a function of the program. ‹3.12-32›

- **The function** takes the value to test last, and gives a `?string`: what is wrong with it, or `null`; or a `bool`, `true` when it is right, where there is no more to say. What stands after its name in the annotation is given to it first; these are constant expressions. It is an ordinary function, of the same file or an imported module, and not a generic one. Its text says what is wrong without a subject, as "is no e-mail address", so that a form can put it beside the field. ‹3.12-33›
- **Which types:** `string`, an integer type, `float`, `float32` and `decimal`: values that do not change in place; and a record (below). ‹3.12-34›
- **Never proven:** the compiler asks no function while it builds, so also a literal is converted in writing, `email("a@b.de")`. What it knows of the ends of `@rule.range` and `@rule.length` still tells at once that a conversion can never pass. ‹3.12-35›
- **Order:** the ends are tested first, and then the functions as they are written. The first rule that is broken is told. ‹3.12-36›
- **`checked`** gives `email|check_error`, with `length_error` or `range_error` when the type has ends too. `check_error` is a built-in error record: its `message` is what the function said, and `type_name` the name of the type. ‹3.12-37›
- **A default** of a field or a parameter may be such a value, as in `country_code country = country_code("TR");`. It is tested where the default is used. A `const` and an attribute cannot hold one, because a constant expression calls no function. ‹3.12-38›
- **Values from outside:** `json.decode`, the parameters of a controller and the queries of `std.sql` give a type with any of these rules, tested. A value that breaks one is an error that names its place (sections 19.6, 19.9 and 19.12). ‹3.12-39›
- **`std.types`** has types for what programs often take, such as `email`, `url`, `iban` and `country_code`, and `std.rule` functions such as `matches` (sections 19.24 and 19.25). ‹3.12-40›

**A rule for a whole record.** `@rule.check` may stand on a type whose base is a record, for a rule between its fields or for one that a record of the library has to keep. ‹3.12-41›

```
record trip_form { time.date start; time.date end; }

fn in_order(trip_form t): bool { return t.start <= t.end; }
@rule.check(in_order) type trip = trip_form;

fn is_picture(http.upload u): bool { return u.content_type.starts_with("image/"); }
@rule.check(is_picture) type picture = http.upload;

trip t = try trip.checked(trip_form(start: a, end: b));
t.end = c;                      // compile error: a single field could break the rule
trip_form f = t;                // the plain record, which may change
```

- A value of the type is made by a conversion, `trip(f)` or `trip.checked(f)`, by `json.decode`, by a query, or as the parameter of a controller (section 19.12). ‹3.12-42›
- Its fields and methods are read as those of the record. A field cannot be set, and `with` gives the plain record. ‹3.12-43›

## 4. Declarations

Every name is declared before use with a type or `auto`, and every declaration is block scoped. ‹4-1›

### 4.1 Variables

```
int count;
int limit = 123;
int8 small = 123i8;
string email = "abc@xyz.com";
auto price = 123.45;          // float
?user found = null;
??string patch_email;         // starts as undefined
```

- Syntax: `type name [= expr];` or `auto name = expr;`. ‹4.1-1›
- **Definite assignment:** reading a variable before it has been assigned on every path is a compile error, as in Java. ‹4.1-2›
- A variable whose type contains `undefined` starts as `undefined` when it has no initializer. ‹4.1-3›
- A variable lives until the end of its block. Shadowing a name from an enclosing block in the same function is a compile error. No shadowing. ‹4.1-4›
- Several variables per declaration (`int a, b;`) are not allowed. ‹4.1-5›

### 4.2 Constants

`const int max_users = 100;` declares a constant. Its initializer must be a constant expression (section 13.1) and may be any primitive or record value. Constants may appear at top level or as class members, and are reached as `max_users` or `limits.max_users`. ‹4.2-1›

### 4.3 Functions

```
fn greet(string name, string greeting = "Hello"): string {
    return "{greeting}, {name}";
}
```

Functions are declared with `fn`, at top level or as class members. Section 10 has the full rules. ‹4.3-1›

### 4.4 Records, classes, resources and interfaces

```
record latlng { float lat; float lng; }
error record not_found { int id; }
class user extends person implements printable { … }
resource file { … destruct { … } }
interface printable { fn describe(): string; }   // class interface
interface comparator(int a, int b): int;          // function interface
```

Section 9 defines records, classes and resources, section 8 error records, and section 10.5 function interfaces. ‹4.4-1›

### 4.5 Static members

- `static` marks a class member that belongs to the class, not an instance. Static members are reached with `.` on the class name: `user.count`. ‹4.5-1›
- A class may not declare a static member and an instance member with the same name, so `.` is never ambiguous. ‹4.5-2›
- A static property initializer may be any expression, including record values, `new` objects and calls that use resources. It runs once at program start (section 13.2). `static readonly` makes the result read-only. ‹4.5-3›
- `static { … }` blocks inside a class run once, as part of that class's static initialization (section 13.2). ‹4.5-4›

### 4.6 Modifiers

| Modifier | Applies to | Meaning |
| --- | --- | --- |
| `public`, `protected`, `private` | Class members | PHP visibility; members are public by default |
| `private(set)`, `protected(set)` | Class properties | Who may set the property, after who may read it: `private(set) float total` is read everywhere and set only inside the class (section 9.2). |
| `public` | Top-level declarations | Exported from the project (section 15.2) |
| `static` | Class members | Belongs to the class |
| `readonly` | Properties, fields | Assigned once, in its initializer, an `init` block or `construct` |
| `abstract`, `final` | Classes, methods | As in PHP |
| `shared` | Variables, parameters, fields | Mutable data reachable by several threads; locks required (section 11.4) |

### 4.7 Scope and name lookup

- Names are looked up from the innermost block outwards, then the enclosing class, then the module, then imports. ‹4.7-1›
- Inside a method, instance members are always written `this.x`; a bare `x` never means a member. `this` is required, as in PHP. ‹4.7-2›
- Top-level declarations may appear in any order in a module; they do not need to be declared before use. ‹4.7-3›

### 4.8 Annotations

Annotations start with `@` and stand before a declaration; `@wrapping` stands before a statement. There are two kinds: the compiler annotations in this table, and user-defined attributes, described after it. ‹4.8-1›

| Annotation | On | Effect |
| --- | --- | --- |
| `@wrapping` | A statement or a block | Integer operators written in it wrap around in place of a panic (section 5.4) |
| `@warn.unset`, `@warn.unused` | Fields of classes and resources | A warning when nothing in the program sets the field, or reads it (section 4.9) |
| `@holds(p, …)` | Functions, methods | The result holds the resource argument `p`, or the named methods of it, until the result is closed (section 9.6) |
| `@embed(path)`, `@embed(path, max: bytes)` | Constants | The constant holds a file of the project, read at build time (section 13.1) |
| `@exhaustive` | Enums | An `if (x ==)` over the enum must name every case; a `default:` arm is a compile error (sections 3.5 and 6.6). |
| `@rule.range(min, max)` | `type` declarations | A type of its own that holds only the numbers from `min` to `max`, on an integer or float type (section 3.12). |
| `@rule.length(min, max)` | `type` declarations | A type of its own that holds only a `string`, `bytes` or `array<T>` of such a length (section 3.12). |
| `@rule.check(function, …)` | `type` declarations | A type of its own that holds only values in which the function finds nothing wrong; it may stand several times, and beside one of the two above (section 3.12). |
| `@rule.resource_only` | `type` declarations | A type of its own, on a primitive, that only a resource may hold (section 9.6). |

User-defined attributes attach plain data to a declaration. An attribute is a record marked `attribute`, and code reads it while the program runs, through reflection (section 13.3). Attributes do nothing by themselves. ‹4.8-2›

```
attribute record route { string path; string method = "GET"; }

class users extends controller {
    @route(path: '/users/{id}')
    fn show(int id): response { … }

    @route(path: "/users", method: "POST")
    fn create(user_form user): response { … }
}
```

- An attribute record follows the record rules of section 9.1, takes no type parameters, and it can also be used as an ordinary record value. ‹4.8-3›
- Arguments use the record creation form with named fields and must be constant expressions, as `const` initializers are (section 13.1). `@name` with no parentheses is allowed when every field has an initializer or may be left out. ‹4.8-4›
- Attributes may stand before classes, records, interfaces, enums, functions, methods, fields of classes and records, and static properties. Every attribute may go on every one of these. ‹4.8-5›
- A declaration may carry the same attribute more than once; reflection returns them in source order. ‹4.8-6›
- Attribute records are imported and named like other records. `rule`, `warn`, `wrapping`, `holds`, `embed` and `exhaustive` are compiler names, so no attribute may use them, and every annotation that starts with `@rule.` or `@warn.` is the compiler's. The words after `rule.` and `warn.` stay free for attributes. ‹4.8-7›
- `attribute` is a keyword only directly before `record`. ‹4.8-8›

### 4.9 Names that nothing uses

The compiler warns, and still makes the program: ‹4.9-1›

- **A local variable** that nothing reads: ``` `x` is declared but never used ```, or ``` `x` is set but never read ``` when it only gets values. `discard x;` says that it is meant. ‹4.9-2›
- **A `private` field, method or static** that nothing in its class uses. ‹4.9-3›
- **An import** that the file does not need. An editor offers to take it out. ‹4.9-4›
- **No warning** is given for a parameter, for the key or the value of a `foreach`, for the variable of an arm, for anything `public` or `protected`, and for a resource, a thread or an object whose life is what matters. ‹4.9-5›

A field may ask for a warning of its own, since only its author knows what has to happen with it: ‹4.9-6›

```
class some_form {
    @warn.unset  public string title = "";   // warns when nothing in the program sets it
    @warn.unused public string email = "";   // warns when nothing in the program reads it
}
```

- Setting is an assignment, in any form, or a value for it in the constructor. The initializer does not count. ‹4.9-7›
- The whole program is looked at. The warning stands at the field, or at the block that made it: the html plugin marks the field of a `{name}` for which there is no variable with `@warn.unset`, so a typing mistake in a page is told (section 14.17). ‹4.9-8›

## 5. Expressions

Operators are strict: they accept only the types listed for them, there is no truthiness, and `==` never converts. Operands are evaluated left to right. ‹5-1›

### 5.1 Operator precedence

From tightest to loosest binding. The bitwise operators bind tighter than comparisons, unlike PHP and C, so `x & mask == 0` means `(x & mask) == 0`. ‹5.1-1›

| Level | Operators | Associativity | Notes |
| --- | --- | --- | --- |
| 1 | `.` `?.` `()` `[]` `with` postfix `++` `--` | Left | Member access, call, index and slice, record copy |
| 2 | `**` | Right | `-2 ** 2` is `-4` |
| 3 | `!` `~` unary `-` `+` prefix `++` `--` `try` `wait` `spawn` `new` | Right | Prefix operators |
| 4 | `*` `/` `%` | Left |  |
| 5 | `+` `-` | Left | `+` also joins strings |
| 6 | `<<` `>>` | Left |  |
| 7 | `&` | Left |  |
| 8 | `^` | Left |  |
| 9 | `\|` | Left | Bitwise OR; in type positions `\|` builds unions |
| 10 | `<` `<=` `>` `>=` `is` | None | `a < b < c` is a compile error |
| 11 | `==` `!=` `<=>` | None |  |
| 12 | `&&` | Left | Short-circuit |
| 13 | `\|\|` | Left | Short-circuit |
| 14 | `??` | Right | Left operand must be `?T`; short-circuit (section 5.8) |
| 15 | `? :` | Right | Condition must be `bool` |

The forms of `if` with arms (section 6.6), DSL blocks and closures are primary expressions. `lock nowait` and `lock wait` are expressions only on the right of a declaration or assignment (section 11.5). ‹5.1-2›

### 5.2 Assignment

- `=` and the compound forms `+= -= *= /= %= **= &= |= ^= <<= >>=` are statements, not expressions. This rules out `if (x = 1)`. ‹5.2-1›
- `++` and `--` work on integer variables and fields, as statements or expressions, with PHP meaning. ‹5.2-2›

### 5.3 Arithmetic

- `+ - * / % **` apply to two operands of the same numeric type, after implicit widening (section 3.11). ‹5.3-1›
- `/` on integers truncates toward zero. Integer `/` or `%` by zero panics. ‹5.3-2›
- `**` with an integer base needs a non-negative integer exponent. ‹5.3-3›
- Float operations follow IEEE 754 and never panic. ‹5.3-4›
- `+ - * / %` and unary `-` apply to two `decimal` operands and are exact where section 5.13 does not say that they round; `**` does not apply. ‹5.3-5›
- The same operators apply to `complex` numbers (section 5.16), to arrays of numbers element by element (section 5.15) and to matrices (section 5.17). ‹5.3-6›
- **A program defines no operators.** `+` and the others work on the built-in number types, and `+` on strings and bytes, so `a + b` never runs code of the program. A type of the program has methods, such as `price.add(shipping)`. ‹5.3-7›

### 5.4 Integer overflow

Integer overflow panics, in every build and in every program. No option changes that. Code that means the numbers to wrap around, as in a hash, a checksum or a random generator, says so where it happens: ‹5.4-1›

```
@wrapping hash = hash * 31 + c;

@wrapping {
    foreach (data as b) { sum = sum * 33 + b; }
}
```

- `@wrapping` stands before one statement, or before a block for all statements in it. ‹5.4-2›
- It covers the operators written there on integers: `+`, `-`, `*`, `**`, unary `-`, their compound forms, `++` and `--`. The result is taken modulo 2 to the power of the type's width. A function called from there, and the body of a closure written there, keep the rule of their own code. ‹5.4-3›
- All else still panics: division by zero, a conversion that does not fit, and a value that leaves the range of a type with a rule. ‹5.4-4›
- An index that has wrapped is tested like any other (section 7.8), and nothing is proven from it. ‹5.4-5›

**Checked methods.** Every integer type has methods that give an error instead of a panic, for numbers that came from outside the program, such as a length read from the network: ‹5.4-6›

```
int n = try a.checked_add(b);      // also checked_sub and checked_mul
int m = try a.checked_div(b);      // and checked_rem; division by zero is an error too
int k = try a.checked_neg();
```

- Each returns `T|overflow_error`, where `T` is the type of `a`; the argument must have that type too. They never wrap and never panic, also under `@wrapping`. ‹5.4-7›
- `checked_div` and `checked_rem` give the error when the divisor is 0, and when the result does not fit, as for the lowest value of a signed type divided by `-1`. `checked_neg` of an unsigned value gives the error for everything but 0. ‹5.4-8›
- `overflow_error` is a built-in error record with no fields of its own. Its message names the operation and the type, like ``add: the result does not fit in `int8` ``, or `div: division by zero`. ‹5.4-9›
- Parsing text into a number is `int.parse(s)` (section 19.1), which already gives an error. ‹5.4-10›

**Proven ranges.** The compiler works out the range of values that each integer expression in a function body can have. Where the range of a result fits its type, the overflow test is left out; nothing else about the program changes. The rules below say what a program can count on, for a conversion that need not be written (section 3.12); a compiler may leave out more tests. ‹5.4-11›

- **Where a range starts:** a literal or a constant; the range of a type marked `@rule.range` (section 3.12); the width of a narrower type that was widened, such as an `int32` in an `int`; `.length`, which is at least 0, exactly N for a `T[N]`, and within the ends of a type marked `@rule.length`; a variable under a condition with a number, as in `if (k >= 0 && k <= 9)`; the counter of a loop; and a variable whose type has no rule, which has the range of the value that it got last. A variable of a type marked `@rule.range` is known by its type and by conditions only. What is assigned in a loop is not known at its start, but for a number that only goes up, whose least value stays, or only down, whose greatest does. ‹5.4-12›
- **Operators:** `+`, `-`, `*` and unary `-` give a range from the ranges of their operands, and `/` and `%` by a constant above 0 do too. So does `&` when one of its operands is at least 0: the result is from 0 to that one, as `h & 32767`. `>>` moves both ends of the range, so `h >> 17` of a `uint32` is below 32768. `%` and `>>` by constants also give one for a `uint64`. A conversion between integers, as `int(h % 100u32)`, has the range of what it converts. Every other expression, such as the result of a call, has the whole range of its type. ‹5.4-13›
- **Floats:** the range of a `float` or `float32` expression is worked out too, for conversions to a type marked `@rule.range` and from a float to an integer. It starts from literals, constants and types marked `@rule.range`, and follows `+`, `-`, `*` and unary `-`, with each end worked out in the type's own arithmetic; rounding keeps the order of numbers, so the ends hold. An end that becomes an infinity proves nothing. `/`, `%`, `**` and the functions of `std.math` give the whole range. ‹5.4-14›
- **Inside one function:** a proof does not cross a call or a field. There a value is known by its type alone, which is what `@rule.range` is for. ‹5.4-15›
- **Arrays:** in arithmetic on arrays (section 5.15) each element has the range of the element type, so `monthly * 12` on an `array<salary>` has no test in its loop, and vector instructions apply. ‹5.4-16›
- **Conversions:** a conversion to a type marked `@rule.range` has no test where the value's range lies inside the type's, and such an expression takes the type with no conversion written (section 3.12). ‹5.4-17›
- **The same in every compiler:** whether an expression takes a range type without a conversion depends on these rules alone, so every compiler accepts the same programs. For leaving out a test, a compiler may prove more. ‹5.4-18›
- **When a proof fails,** the message gives the range the compiler found, such as `the value may be 1001..100001, outside 1000..100000`. ‹5.4-19›

### 5.5 Comparison and equality

- `==` and `!=` are strict, like PHP's `===`. Both operands must have the same type after widening; comparing different types is a compile error. There is no loose `==`. ‹5.5-1›
- Primitives and strings compare by value; records compare field by field; enums by case; classes and resources by identity. ‹5.5-2›
- A union value cannot be compared with `==`; narrow it first with `is` or `if (x is)`. ‹5.5-3›
- `< <= > >=` apply to numbers, strings (byte order), `duration` and backed enums. `<=>` returns `-1`, `0` or `1` as an `int`. ‹5.5-4›
- Two `decimal` values compare as numbers, whatever their scales: `1.5d == 1.50d` is true, and the two are one key of a map. ‹5.5-5›

### 5.6 Logic and conditions

`&& || !` take `bool` operands only. Every condition (`if`, `while`, `for`, `? :`, the arms of `if { … }`) must be `bool`. ‹5.6-1›

### 5.7 Bitwise

`& | ^ << >>` and the prefix `~` work on integers of one type; `~x` flips every bit of `x` and has the type of `x`. Shifting by a negative amount or by the bit width or more panics. ‹5.7-1›

### 5.8 Ternary

`cond ? a : b` takes a `bool` condition only, and both branches must have one common type. It is never a null check. ‹5.8-1›

`a ?? b` gives a fallback for null. The type of `a` must be exactly `T|null` (written `?T`), where `T` is one type that is not itself a union, for example `user|null`, `?int` or `string|null`. If `a` holds a `T`, the result is that value; if it holds `null`, the result is `b`, which is evaluated only then. `b` must have type `T` (after lossless widening, section 3.11), and the result has type `T`. A type that can also hold `undefined` or an error, such as `??T`, `!T` or `int|string|null`, cannot use `??`; narrow it with `is` or `if (x is)` (section 7). ‹5.8-2›

`??` is right-associative, so `a ?? b ?? c` means `a ?? (b ?? c)`, and it does not narrow `a` itself; to use `a` as `T` afterwards, test it with `is`. `??=` does not exist. ‹5.8-3›

**`?.`, a chain that may be absent,** as PHP's `?->`. ‹5.8-4›

```
echo user?.address?.city ?? "-";
echo (try find_user(id))?.address?.city ?? "-";
```

- `a?.b` and `a?.m(…)` read the member as `.` does when `a` holds a value. When `a` is `null` or `undefined`, the rest of the chain is skipped, call arguments included, and the whole chain gives `null`. ‹5.8-5›
- The result has the type `?R`, where `R` is the type of the last member without `null` and `undefined`, so `??` applies to it. ‹5.8-6›
- The type of the left side may hold one type `T` besides `null` and `undefined`, nothing else. A left side whose type can hold an error is a compile error: `try` the part that can fail first, as in the second line above, since a `try` before the whole chain would come too late. A union of other types, such as `user|admin`, needs `is` first. A left side that can never be `null` or `undefined` is allowed: the chain then always runs, and its type is still `?R`. ‹5.8-7›
- Nothing can be assigned through it: `a?.b = x` is a compile error. ‹5.8-8›
- A chain whose last call gives nothing, as in `logger?.log("x");`, stands as a statement, and the call runs only when `logger` holds a value. ‹5.8-9›

### 5.9 Member access, calls and indexing

- `.` reaches instance members (`u.email`), static members (`user.count`), enum cases (`status.active`), module members (`db.open`) and methods on primitives (`s.lower()`). ‹5.9-1›
- Calls take positional arguments, then named ones: `greet("Ada", greeting: "Hi")`. A named argument may not be followed by a positional one. ‹5.9-2›
- `a[i]` indexes arrays, strings and maps (sections 3.7 and 7.8). ‹5.9-3›

### 5.10 Object and record creation

- `new user(…)` creates a class instance; `new cls(…)` does the same through a `type<T>` value. ‹5.10-1›
- A record is created by calling its name: `latlng(lat: 41.0, lng: 29.0)`. ‹5.10-2›
- `p with { name: null }` copies a record and changes the listed fields. ‹5.10-3›

### 5.11 Type test

`x is T` is `true` when the current value of `x` has type `T`, where `T` is a type, a union, `null`, `undefined`, `error` or an error record type. It narrows `x` as section 7 describes. ‹5.11-1›

### 5.12 Other expression forms

| Form | Section |
| --- | --- |
| `if { … }` | 6.6 |
| `if (x ==) { … }` | 6.6 |
| `if (x is) { … }` | 7.4 |
| `try expr` | 8.3 |
| `spawn f(…)`, `wait t` | 11 |
| `fn(…) …` closures | 10.4 |
| `<:name … :>` | 14 |

### 5.13 Decimal arithmetic

`decimal` is for amounts that must come out as people work them out on paper: money, quantities, rates. A value is a whole number of up to 38 digits and a scale, the count of those digits that stand after the point: `12.50d` is 1250 with scale 2. ‹5.13-1›

```
decimal price = 12.50;                 // the literal is taken as written
decimal total = price * 3 + 0.99d;     // 38.49
decimal each = (total / 4).round(2);   // 9.62
decimal vat = total * 0.20d;           // 7.6980: the scales add up
echo total, " ", vat.round(2);         // 38.49 7.70
decimal n = decimal(count);            // an int, exactly
decimal read = try decimal.parse("1234.5");
```

- **Scale:** a value keeps its scale, so `1.50d` prints as `1.50` and `1.5d` as `1.5`, though the two are equal (section 5.5). `d.scale()` gives it. ‹5.13-2›
- **`+`, `-` and `%`:** the result has the larger of the two scales and is exact. `%` gives the remainder of a division whose quotient is cut to a whole number, with the sign of the left operand, as for integers. ‹5.13-3›
- **`*`:** the result has the sum of the two scales and is exact. ‹5.13-4›
- **`/`:** the result has six digits more after the point than the operand with the larger scale, and is rounded to that. Division by zero panics. ‹5.13-5›
- **When the digits do not fit:** a result that needs a scale above 38, or more than 38 digits in all, loses digits after the point, as few as make it fit, by rounding. When it does not fit with none left after the point, that is an overflow, which panics as for integers (section 5.4). `checked_add`, `checked_sub`, `checked_mul` and `checked_div` give `decimal|overflow_error` instead. ‹5.13-6›
- **Rounding:** half away from zero, as taught at school: 2.5 becomes 3, and -2.5 becomes -3. `d.round(int digits = 0)` rounds to `digits` after the point. The other ways to round are methods that take `digits` in the same way: `round_even` (a half goes to the even digit: 2.5 becomes 2, 3.5 becomes 4), `trunc` (toward zero), `round_up` (away from zero), `floor` and `ceil`. A negative `digits` rounds before the point, and the result then has scale 0. Rounding to more digits than the value has adds zeros: `1.5d.round(2)` is `1.50`. ‹5.13-7›
- **Other numbers:** an integer or float literal beside a decimal becomes one (section 2.4), so `price * 3` and `price + 0.5` need nothing more. A variable of another number type is converted first, as in `price * decimal(count)`; a float never becomes a decimal without `decimal(…)`, since its digits are not what was written (section 3.11). ‹5.13-8›
- **As text:** `string(d)` and `echo d` write the digits with a `-` before a negative value, a `0` before a bare point, and no exponent, grouping or spaces: `-0.050`. `decimal.parse(string s): !decimal` reads the same form, with an optional `+` or `-`; anything else, more than 38 digits, and surrounding whitespace are errors. ‹5.13-9›
- **Methods:** the six that round; `abs()`, `min(x)`, `max(x)` and `clamp(lo, hi)`; `scale()`; and `is_zero()`. `min` and `max` give the operand itself, with its scale. An array of decimals has `sum()`, `product()`, `min()` and `max()`, and sorts. ‹5.13-10›
- **Constants:** a `const decimal` is a number or arithmetic on constants, such as `const decimal vat = 0.20d;` and `const decimal with_vat = 1 + vat;`. The arithmetic runs once, when the program starts. ‹5.13-11›
- **JSON:** a `decimal` field is written as text, `"12.50"`, and read from text, so no digit is lost to a reader that holds numbers as floats (section 19.6). ‹5.13-12›
- **Zero:** a `decimal` that is not initialized is `0`, with scale 0. There is no negative zero, no infinity and no NaN. ‹5.13-13›
- A type cannot fix the number of digits, as a column `decimal(10, 2)` of a database does. `@rule.range` over `decimal` limits the value (section 3.12). ‹5.13-14›
- Decimals work in arithmetic on whole arrays (section 5.15), in `std.format` (section 19.19) and in the number inputs of `std.ui`. ‹5.13-15›

### 5.14 Slices

```
auto s1 = a[1..5];     // from 1 to 5, without 5
auto s2 = a[2..];      // from 2 to the end
auto s3 = a[..3];      // from 0 to 3
auto s4 = a[2..^1];    // from 2 to one before the end
auto s5 = a[^3..];     // the last three
```

- `a[start..end]` works on `array<T>`, `string` and `bytes`, and either bound may be left out. The end is not included, as in `slice`. ‹5.14-1›
- `^n` counts `n` from the end: `^0` is the end itself, `^1` one before it. `^` takes the whole bound after it, so `a[..^k + 1]` ends `k + 1` before the end. ‹5.14-2›
- **A plain negative number is not counted from the end.** A position below 0 becomes 0, and one past the end becomes the end, so a slice never fails: `a[0..-1]` is empty. The method `a.slice(start, end)` follows the same rule (section 19.1). ‹5.14-3›
- A slice is a value of its own: it shares the memory until one side changes. A slice cannot be assigned to, as in `a[1..5] = b`. ‹5.14-4›
- **`^` and xor:** in a bound, `^` stands only first, where nothing can come before it, and xor always stands between two operands, so `a[^1..]` is from the end and `a[x ^ y..]` is xor. `..` is no operator outside the brackets of a slice, and `a[^1]` without `..` is a compile error. ‹5.14-5›

### 5.15 Arithmetic on arrays

```
array<float> prices = [10.0, 20.0, 30.0];
array<float> qty = [1.0, 2.0, 3.0];
array<float> totals = prices * qty;          // [10.0, 40.0, 90.0]
array<float> with_tax = prices * 1.2;        // a number applies to every element
array<float> net = -prices + totals / qty;
float sum = totals.sum();
float dot = prices.dot(qty);
```

- **Which arrays:** `array<T>` and `T[N]` where `T` is a number type: an integer, `float`, `float32`, `decimal`, `complex`, `complex32`, or a type marked `@rule.range`, which counts as its base. `bytes` is not an array and gets none of this. ‹5.15-1›
- **Operators:** `+ - * / % **`, unary `-`, and the compound forms such as `+=`, as far as the element type has them. They work element by element: `*` too. The dot product, the sum, the product, the smallest and the largest element are methods: `a.dot(b)`, `a.sum()`, `a.product()`, `a.min()` and `a.max()`. ‹5.15-2›
- **Comparisons are not element by element.** `==` compares two whole arrays, and `<` and the rest are undefined on arrays. ‹5.15-3›
- **Lengths:** both arrays must have the same length. For two `array<T>` a mismatch panics with both lengths in the message; for `T[N]` with `T[M]` it is a compile error. `T[N]` with `array<T>` is a compile error. ‹5.15-4›
- **Types** follow section 3.11: the same element type, or a widening that loses nothing, so `array<int32> + array<int64>` gives `array<int64>`. `array<int> + array<float>` is a compile error, as `int + float` is; convert the array first. ‹5.15-5›
- **A single number** on either side applies to every element: `prices * 1.2`, `a + 1`, `2.0 * v`. A literal takes the element type: `a + 1` on an `array<int32>` stays an `array<int32>`. ‹5.15-6›
- **Overflow and division by zero** in one element follow sections 5.3 and 5.4. ‹5.15-7›
- **The result is a new value.** The operands never change; `a += b` gives `a` a new value, as for numbers. ‹5.15-8›
- **Compound forms** work on a variable or a field, such as `a += b` or `this.total *= 2`; on an element of an array of arrays, write `m[i] = m[i] + b`. The result must keep the place's type. ‹5.15-9›
- **In the order written:** `sum()`, `product()` and `dot()` go from the first item to the last, so they give what a loop gives, to the last digit, on every computer. ‹5.15-11›
- **Speed:** with `--release` the work is done on several items at once where the processor can. Overflow is looked for in all of them, and only when there is one does the program go over them again to stop at it. ‹5.15-12›
- **`min()` and `max()` of an empty array** panic; `sum()` of an empty array is 0 and `product()` is 1. ‹5.15-10›

### 5.16 Complex numbers

```
complex z = complex(3.0, 4.0);
complex w = z * 2.0 + complex(0.0, 1.0);
echo z.abs();                                // 5.0
echo z.re, " ", z.im;                        // 3.0 4.0
```

- `complex` holds two `float` and `complex32` two `float32`. `complex(re, im)` and `complex32(re, im)` make one; there is no literal for the imaginary part. ‹5.16-1›
- `+ - * /`, unary `-`, `==` and `!=` apply to two of them. A `float` widens to `complex` and a `float32` to `complex32`, and `complex32` to `complex` (section 3.11). `<` and the others are compile errors, since complex numbers have no order; so are `%` and `**`. A whole number is written with a point or converted, except as a literal: `z - 1` works. ‹5.16-2›
- They follow the arithmetic of floats and never panic. ‹5.16-3›
- `z.re` and `z.im` are its parts, which are read and not set. The methods are `abs`, `arg`, `conj`, `exp`, `log`, `sqrt`, `pow`, `sin` and `cos` (section 19.3). ‹5.16-4›
- They are values: they may be fields of records and items of arrays, and are equal when both parts are. They are no map keys, and neither are records that have one. ‹5.16-5›
- **As text** one is `3.0+4.0i`, in `echo` and wherever a number becomes text. `complex(x)` with one number has the imaginary part 0, and `complex32(z)` rounds the parts of a `complex`. There is no JSON form. ‹5.16-6›

### 5.17 Matrices

```
matrix<float> m = matrix(3, 4);              // 3 rows, 4 columns, all 0
m[0, 1] = 2.5;
for (int i = 0; i < m.rows; i++) {
    for (int j = 0; j < m.cols; j++) { sum += m[i, j]; }
}
matrix<float> b = m * 2.0 + m;               // element by element
matrix<float> p = m.dot(b.transposed());     // the matrix product
```

- `matrix<T>` holds numbers of one type in one block of memory, a row after the other. `T` is a number type that section 5.15 names. It has two dimensions. The name is there without an import, and a type of the program with the name `matrix` goes before it. ‹5.17-1›
- `matrix(rows, cols)` makes one of zeros where the type is known from its place, and `matrix<float>(rows, cols)` names it. `matrix.of([[1.0, 2.0], [3.0, 4.0]])` takes rows of one length; others panic. A number of rows or columns below 0 panics too; 0 is allowed. ‹5.17-2›
- **An index out of range panics**, and gives no `index_error`, since a formula cannot handle an error at every element. Rows and columns count from 0. `m[i, j]` can be assigned and changed in place, as in `m[i, j] += x`. A row alone, `m[i]`, is a compile error: that is `m.row(i)`. With `--release` the C compiler leaves out the tests that a loop over `m.rows` and `m.cols` makes needless. ‹5.17-3›
- **It is a value,** as an array is: assigning copies lazily, and `==` compares the size and all elements. ‹5.17-4›
- **Operators** are those of section 5.15, element by element, `*` too. Both sides must have the same number of rows and of columns; a mismatch panics. A single number on either side applies to every element. A matrix and an array do not go together: a column of numbers is a matrix with `cols` 1. ‹5.17-5›
- **Methods:** `rows`, `cols` as fields, which are read and not set; `dot(b)` for the matrix product, whose inner sizes must fit, else it panics; `transposed()`; `row(i)` and `column(j)`, each a new `array<T>`; `set_row(i, values)` and `set_column(j, values)`; `sum()`, `product()`, `min()` and `max()`; `map(f)`, a new matrix of what `f` gives. A row or column out of range panics, and so do values of another length. Each number of `dot` adds up its products from the first to the last, as `dot` of arrays does. ‹5.17-6›
- **No JSON form,** as `complex` has none; make an array of its rows. `echo` does not print one either. ‹5.17-7›

## 6. Statements

Statements follow PHP, with `switch` replaced by `if (x ==)` (section 6.6) and every condition required to be `bool`. ‹6-1›

### 6.1 Blocks

`{ … }` opens a new scope. When a block ends, its resources are closed in reverse declaration order (section 9.6) and the compiler may free memory (section 12). ‹6.1-1›

### 6.2 Conditionals

```
if (n < 10) { … } elseif (n < 100) { … } else { … }
```

- The condition must be `bool`. ‹6.2-1›
- `else if` is accepted as a spelling of `elseif`. ‹6.2-2›
- Braces are required around every branch. This avoids PHP's dangling-else and one-line pitfalls. ‹6.2-3›

### 6.3 Loops

```
while (cond) { … }
do { … } while (cond);
for (int i = 0; i < n; i++) { … }
foreach (items as item) { … }
foreach (ages as name => age) { … }     // map: key and value
foreach (ids as i => id) { … }          // array: index and value
foreach (range(0, 10) as i) { … }       // 0 to 10 inclusive, as in PHP
foreach (data as i => x) { … }          // bytes: place and byte
```

- `foreach` iterates arrays, maps, sets, strings (by character, section 3.2), `bytes` and `range(a, b)`, which gives the whole numbers from `a` to `b`, both included. Over a string, the value is a one-character string and the optional key is its index in characters; `s.bytes()` gives the bytes. Over `bytes`, the value is a `byte` and the optional key is its index from 0. It iterates over a snapshot, so changing the collection in the body does not change the loop. ‹6.3-1›

**A program's own types in `foreach`.** A class implements `iter.iterable<T>`, and a resource may implement `iter.iterable<T>` and `iter.iterator<T>` too; of the interfaces with type parameters, these are the only ones for a resource. ‹6.3-2›

```
interface iterable<T> { fn iterate(): iterator<T>; }
interface iterator<T> { fn next(): T|iter.end; }

foreach (tree as node) { … }      // tree implements iterable<node>
```

- `foreach` takes any value whose type implements `iterable<T>`, and the loop variable has the type `T`. The loop calls `iterate()` once, and then `next()` until it gives `iter.end`. ‹6.3-3›
- `iterable`, `iterator` and `end` are in `std.iter`, which the compiler knows. `iter.end` is a record with no fields and not an error, so an `iterable<?int>` can give `null` items and still say clearly that it has ended. ‹6.3-4›
- Each `foreach` gets an iterator of its own, so two loops over one object do not disturb each other. ‹6.3-5›
- **No snapshot,** unlike the built-in collections: the loop sees what changes in the object while it runs. ‹6.3-6›
- An iterator may be a resource, such as a database cursor. It is closed when the loop ends, by any path, `break` and `return` included. ‹6.3-7›
- Only the form without a key, `foreach (x as v)`, works with `iterable`. ‹6.3-8›
- **Who closes it:** a resource is given as an `iterator<T>` only by a function that returns one, such as `iterate()`. What such a call gives may stand in a `foreach`, which closes it, or be returned again; keeping it in a variable is a compile error, and so is any other use of a resource as an `iterable<T>` or `iterator<T>`, since values of these types are counted. ‹6.3-10›
- **A resource that is an iterator itself** may stand in `foreach` too. The loop is lent it, goes on where it is, and leaves the closing to its owner. A resource that is made in the `foreach` itself, as in `foreach (try db.stream(q) as row)`, belongs to the loop, which closes it at its end. ‹6.3-11›
- `yield` (section 2.3) is meant to make generators that give an `iterable<T>` later. ‹6.3-9›
- `break`, `continue`, `break 2` and `continue 2` work as in PHP. ‹6.3-10›

### 6.4 Return

`return expr;` or `return;`. A function with a non-void return type must return on every path. At top level of the start file, `return n;` with an `int` ends the program with exit code `n` (section 15.3). ‹6.4-1›

### 6.5 Output

`echo expr, expr;` writes each value to standard output with no separator and no newline. Each value must be a primitive or have a `to_string()` method (section 3.2); unions must be narrowed first. `print` is not a keyword. ‹6.5-1›

### 6.6 if with arms

Besides the plain `if (c) { … }`, `if` has three forms that choose one of several arms. Each is a statement, or an expression that gives a value. ‹6.6-1›

| Form | Chooses by |
| --- | --- |
| `if { … }` | The first condition that is true |
| `if (x ==) { … }` | The first value equal to `x` |
| `if (x is) { … }` | The type of the union value `x` (section 7.4) |

```
string size = if {
    n < 10:  "small";
    n < 100: "medium";
    default: "large";
}

string label = if (code ==) {
    200, 201: "ok";
    404:      "missing";
    default:  "other";
}

if (cmd ==) {
    "start": start();
    "stop":  { stop(); log("stopped"); }
    default: {}
}
```

- **`if { … }`:** each arm has one or more conditions separated by `,`, each a `bool` expression, and runs when one of them is true. Arms are tried in order. ‹6.6-2›
- **`if (x ==) { … }`:** `x` is worked out once and compared with each arm's values using `==`; the first arm with an equal value runs. `x` may not be a union; use `if (x is)` for that. ‹6.6-3›
- **As a value:** each arm gives one value, and all arms yield one common type. A value ends with `;`, which may be left out after the last arm. It may stand in braces, as in `404: {"missing"};`, which means the same. ‹6.6-4›
- **As a statement:** each arm is one statement ending in `;` or a `{ }` block. A `;` after the block, and a missing `;` after the last statement in the block or the last arm, are accepted, so `200: {echo "ok"};` is correct. An arm that is only a value, as in `default: "other";`, is a compile error in a statement (section 6.9). ‹6.6-5›
- Every case must be covered, or there must be a `default`. `if { … }` always needs `default`. In `if (x ==)`, enums and `bool` can be covered exhaustively; other types need `default`. A missing case is a compile error naming the cases left. ‹6.6-6›
- **`@exhaustive` enums:** in an `if (x ==)` over an enum marked `@exhaustive` (section 3.5), a `default:` arm is a compile error. Its message suggests naming the cases that are left, and names the enum's declaration as the reason. The rule covers `if (x ==)` only: a plain `if (s == order_state.paid) { … } else { … }` is not affected. ‹6.6-7›
- **After the closing brace:** an `if` used as a value goes on like any other value, with no parentheses around it: ‹6.6-8›

  ```
  int width = if (u = find_user(id) is) {
      user:  u.name;
      null:  "not found";
      error: "<error>";
  }.length;
  ```

  This holds for `.`, `with`, `is` and the binary operators other than `+`, `-` and `??`, because nothing else can start with them. The `;` after the closing brace may be left out, so what follows may be a new statement or arm. For that reason `(`, `[`, `+`, `-`, `++` and `--` start a new one, and the whole `if` goes in parentheses to use them on its value: `(if { a: 1; default: 2 }) + 1`. The same parentheses are needed before `?` and `??`, which also start types such as `?user`.
- An `if` with arms that starts a statement gives no value, so there an operator after its closing brace is a compile error; parentheses around the whole `if` make it a value. ‹6.6-9›
- What stands before `==` or `is` binds more tightly than `==`, as on the left side of an ordinary comparison; put anything looser, such as `a ? b : c`, in parentheses. ‹6.6-10›
- A plain `if (c) { … } else { … }` is only a statement; `c ? a : b` is its form for values. ‹6.6-11›

### 6.7 if over the type of a union

`if (x is) { … }` branches on the type of a union value. It is defined in section 7.4, and follows the arm rules of section 6.6. ‹6.7-1›

### 6.8 discard

`discard expr;` evaluates an expression and drops a result that would otherwise be a compile error to ignore, such as an error union (section 8.2) or a `lockresult`. ‹6.8-1›

### 6.9 Expression statements

Only calls, `++`/`--`, `try` expressions and `wait` may stand alone as statements. A bare `spawn f();` is a compile error, because its thread could never be joined. A bare expression such as `a + 1;` is a compile error. ‹6.9-1›

### 6.10 Other statements

| Statement | Section |
| --- | --- |
| `lock … { }` | 11.4 |
| `wait t1, t2;` | 11.2 |
| `close f;` | 9.6 |
| `test "name" { … }` (top level) | 15.7 |

## 7. Union types and narrowing

A value of a union type can only be used after the compiler can see which member it holds. Narrowing is done only with `is`, `if (x is)` and `try`; using a union value any other way is a compile error. ‹7-1›

### 7.1 What needs narrowing

Without narrowing, a union value may only be: ‹7.1-1›

- assigned to a variable, field or parameter whose type contains all of its members; ‹7.1-2›
- returned from a function whose return type contains all of its members; ‹7.1-3›
- used as the left operand of `??` when its type is `?T` (section 5.8); ‹7.1-4›
- tested with `is`, branched with `if (x is)`, or passed through `try`. ‹7.1-5›

Reading a member, calling a method, using it in arithmetic, interpolation, `echo` or `==`, and indexing all need a narrowed value. ‹7.1-6›

### 7.2 Narrowable places

Narrowing applies to “stable places”: local variables, parameters, `readonly` fields, and record fields reached from one of these (such as `p.email` where `p` is a local record). A mutable class field narrows too, until something may change it; the end of this section says what does. ‹7.2-1›

```
fn greet(user u) {                     // user is a record
    if (u.email is string) {
        echo u.email.upper();
    }
}
```

- What is known of a field ends when the field, a record that it is in, or the variable at its start is assigned. The field then has the type of what was assigned, as a variable does. ‹7.2-2›
- Inside `construct`, the object's own `readonly` fields may still change, so they count as mutable fields there. ‹7.2-3›

**Mutable class fields.** A test with `is` of a field of an object, such as `a.next is node`, narrows it as it narrows a variable, and so does an assignment: ‹7.2-4›

```
a.next = new node(2);
a.next.name = "two";                   // no test: it was just set

if (b.next is node) {
    b.next.name = "three";
    trim(b);                           // may set `next`
    echo b.next.name;                  // compile error, which names `trim`
}
```

- **What it covers:** a field of an object that a variable, a parameter or `this` holds, at any depth, as `a.next.next`, and a field of a record in such a field; a static property, as `app.current`, or a variable of a module, and what is reached from one; and an element of a collection in any of these, as `this.items[i]` or `this.names["a"]`, where the index or key is a variable, a parameter or a constant. Assigning such a field to another one, or to a new variable, passes on what is known of it: after `b.next = a.next`, `b.next` is known as well as `a.next` was. ‹7.2-5›
- **What ends it,** when it may take the value away: ‹7.2-6›
  - an assignment to the same field of any object of the class, since two names may stand for one object, or to a field or a variable on the way to it. An assignment of a value that has the narrowed type itself, such as `c.next = new node(3)`, does not end it; ‹7.2-7›
  - a call of a function, a method, a constructor or a function value that may make such an assignment, itself or through what it calls. The compiler looks into every body for this. A call through an interface or of a method that subclasses override counts for each class that it may reach, and a function value for every function of its type that is used as a value (section 11.1). One that is written in a call of `map`, `filter`, `sort` or another method that only calls it runs in that call and nowhere else; ‹7.2-8›
  - the end of a resource whose `destruct` may do so; ‹7.2-9›
  - the start and the end of a `lock` block; ‹7.2-10›
  - for an element, also an assignment to the variable that is its index, an assignment to any element of that field, where the new value does not have the narrowed type, and a method that moves or removes elements, on any object of the class: `insert`, `reverse` and `sort` end what is known of a value, and `pop`, `remove`, `clear` and `truncate` also that the element is there. `push` and `add` end nothing. ‹7.2-11›
- **In a loop,** what comes later in the body counts too, since it ran in the turn before. ‹7.2-12›
- **In a closure,** nothing is known of the fields that the code around it tested: it can run later. ‹7.2-13›
- **The error** at a use where the test no longer holds names the line that ended it: "`b.next` may be `null` again after `trim()` in line 6, which may set `next`". ‹7.2-14›
- **Other threads** cannot change any of this: a thread reaches `shared` values only (section 11), and those only in a `lock`, which ends what is known. ‹7.2-15›
- **A collection in a union,** such as `?array<int>`, is changed in place where it is narrowed to that collection: `this.list.push(x)`, `this.list[0] = x` and the like work after `this.list is array<int>` or `this.list = []`. This holds for local variables too. Where it is not narrowed, the compiler asks for a test. One case is refused: `sort` with a function on a fixed-size array that is in a union or in an element of a field, since the function could take the array away while it is sorted. ‹7.2-16›
- **Not narrowed:** fields that hold a resource, and an element whose index is itself a field or a sum, as `this.items[this.i]`. Copy these into a local first. `++` and `--` need a field whose own type is a number, as for variables; `+= 1` works on a narrowed one. ‹7.2-17›

### 7.3 is

`x is T` tests the value and narrows `x`: ‹7.3-1›

```
?int userid = getuser();
if (userid is null) {
    echo "user not found";
} else {
    echo "userid: {userid}";     // userid is int here
}
```

- In the branch where `x is T` is true, `x` has type `T` (or the members of its union that are in `T`). Where it is false, `x` has the remaining members. ‹7.3-2›
- `!(x is T)` swaps the two branches. ‹7.3-3›
- `a && b`: narrowings from `a` hold inside `b` and in the true branch. `a || b`: narrowings from `!a` hold inside `b`, and the false branch gets the narrowings of both being false. ‹7.3-4›
- After `if (x is null) { return; }`, or any branch that always leaves the block (`return`, `break`, `continue`, a panic), `x` stays narrowed for the rest of the block. ‹7.3-5›
- Assigning to `x` ends its narrowing; it then has the narrowed type of the new value. ‹7.3-6›
- `x is T` where `T` is not a member of `x`'s type is a compile error, because the test is always false. ‹7.3-7›

### 7.4 if (x is)

`if (x is) { … }` branches on each member type of a union, and is exhaustive. ‹7.4-1›

```
fn patch_email(int id, ??string email): !void {
    if (email is) {
        string:    try query("update users set email=? where id=?", email, id);
        null:      try query("update users set email=null where id=?", id);
        undefined: {}
    }
}

string shown = if (email is) {
    string:    email;
    null:      "";
    undefined: "<undefined>";
}

if (u = find_user(id) is) {        // ?user find_user(int id)
    user: echo "{u.name}\n";
    null: echo "no such user\n";
}
```

- The subject must be a place that narrows (section 7.2), a call, or a binding `name = expr`. Inside each arm, a stable-place subject has that arm's type. ‹7.4-2›
- A binding, as in `if (u = get_user(id) is)`, declares a new local `u` that exists only inside the `if`, and each arm sees `u` with that arm's type. The `=` binds; it is not an assignment. The name must be new in its scope, so a binding never hides another variable. ‹7.4-3›
- A call without a binding is allowed, but its result is bound to a hidden variable that the arms cannot use. ‹7.4-4›
- Each arm names one type, a `|`-separated list of types, an error record type, or `error`. `default:` covers every member not named in an earlier arm. ‹7.4-5›
- Arms are tried in order, so a specific error record (`not_found:`) must come before `error:`. An arm that can never run is a compile error. ‹7.4-6›
- Every member must be covered. Arms follow the statement and value rules of section 6.6. ‹7.4-7›

### 7.5 try

`try expr` removes `error` from the type of `expr`: if the value is an error, the enclosing function returns it at once; otherwise the result has the remaining type. ‹7.5-1›

```
fn getuser(): user|error { … }
user a = try getuser();    // returns the error to the caller
echo a.id;                 // a is user, no check needed
```

Section 8.3 has the full rules. ‹7.5-2›

### 7.6 Assignability between unions

- A value of type `A` may go where `A|B` is expected. ‹7.6-1›
- A union `A|B` may go where `A|B|C` is expected, but not where `A` is expected. ‹7.6-2›
- `null` may only go where the target type contains `null`, and `undefined` where it contains `undefined`. ‹7.6-3›
- A class-typed variable never holds `null` unless its type is `?T` or wider. ‹7.6-4›

### 7.7 Representation

A union is stored inline as a small type tag plus the largest member, with no heap allocation for primitive and record members. `null` and `undefined` are tag values only. ‹7.7-1›

### 7.8 Indexing arrays and maps

An index can miss, so the compiler treats `a[i]` like a call that can fail. It makes you handle the miss unless it can see that the index is in range. ‹7.8-1›

```
array<int> scores = load_scores();

int|index_error s = scores[5];      // not proven: the result may be an error
int t = try scores[5];              // passes the index_error up
try scores[5] = 100;                // a write that may miss needs try

for (int i = 0; i < scores.length; i++) {
    echo scores[i];                 // proven: i starts at 0, only goes up and stays below the length
    scores[i] = scores[i] + 1;      // proven too
}

if (scores[10] is int) {
    echo scores[10];                // proven until scores changes length or is reassigned
}
```

- **Reads:** `a[i]` on `array<T>` or `T[N]` has type `T|index_error`. When the compiler can prove that `i` is in range, it has type `T`. ‹7.8-2›
- **Writes:** a write `a[i] = v` that is not proven in range may fail, so it follows the rule against silent drops (section 8.2): write `try a[i] = v;`, or `discard a[i] = v;` to skip a missed write on purpose. A proven write needs neither. ‹7.8-3›
- **Proof by a loop:** in `for (int i = S; i < a.length; i++)`, where `S` is a constant of at least 0 or is proven to be at least 0, `i` is in range inside the body. `i <= a.length - 1` and `i += 1` work the same, and so does a step of any constant above 0. ‹7.8-4›
- **Counting down:** in `for (int i = a.length - 1; i >= 0; i--)`, `i` is in range inside the body, and in `foreach (range(0, a.length - 1) as i)` too. ‹7.8-5›
- **More than one item at a time:** in a loop or a condition with `i + n < a.length`, where `n` is a constant above 0 and `i` is at least 0, `a[i]` up to `a[i + n]` are in range. So is `a[i - n]` where `i` is at least `n` and below the length, and `a[a.length - n]` where the length is known to be at least `n`, as after `if (a.length >= 2)`. ‹7.8-6›
- In `foreach (a as i => x)`, `i` is in range inside the body. ‹7.8-7›
- **Proof by a condition:** in the true branch of `if (i >= 0 && i < a.length)`, `i` is in range. An unsigned `i`, or a constant of at least 0, needs only `i < a.length`. A branch that always leaves counts as in section 7.3, so after `if (i < 0 || i >= a.length) { return; }` the index is proven for the rest of the block. ‹7.8-8›
- **Proof by a type test:** `a[i] is T` narrows the element place `a[i]` (section 7.3). In the true branch, reading `a[i]` gives `T` and writing `a[i] = v` needs no `try`. `!(a[i] is index_error)` and the arms of `if (a[i] is)` work the same way. `a` must be a stable place (section 7.2), and `i` a stable place or a constant. ‹7.8-9›
- **An unneeded `try`, `discard` or `is` on an index that is proven** is a warning and no error. So a later compiler may prove more, and programs written before still compile. ‹7.8-10›
- **What ends a proof:** assigning `i` or `a`, or calling a method that changes the length of `a`, such as `push`, `pop`, `insert`, `remove` or `clear`. Writing an element with `a[j] = v` keeps the length, so it keeps the proof. ‹7.8-11›
- **A collection in a field or a static property,** as `this.items`, takes the same proofs: by a loop, by a condition, by a type test, and for maps by `has` and `foreach`. There, calls count too, since they may change the field, and `push` keeps the proof; section 7.2 says what ends one. ‹7.8-12›
- The same proofs by a loop and by a condition give the ranges of integers that section 5.4 uses to leave out overflow tests. ‹7.8-13›
- **Proof by a type:** with an array whose type is marked `@rule.length(min, max)` (section 3.12), an index that is a constant from 0 to `min - 1`, or that is proven to be at least 0 and below `min`, is in range. The range of the index expression proves that too (section 5.4), so with 32768 as `min`, `t[h % 32768u32]`, `t[h & 32767u32]` and `t[int(h >> 17)]` are in range. Such a proof does not end when the array changes, since its length never goes below `min`. ‹7.8-14›
- A negative index is never in range, so a signed index needs `i >= 0` as well. A loop that starts at 0 and only goes up proves it. ‹7.8-15›
- A constant index into a fixed-size array `T[N]` is checked at compile time: in range it needs no proof, and out of range it is a compile error. ‹7.8-16›
- With `array<?T>`, `a[i] is T` means that the index is in range and the element is not `null`. ‹7.8-17›
- `a.get(i)` stays as the short form for when a miss is not an error: it returns `?T`. With `array<?T>` it cannot tell a missing item from a `null` one, so use `a[i]` there. ‹7.8-18›
- `index_error` is a built-in error record with the fields `index` and `length`. Its message reads like `index 10 out of range for length 3`. ‹7.8-19›
- **Maps:** `m[k]` on `map<K, V>` has type `V|key_error`. `if (m.has(k))`, `m[k] is V` and `foreach (m as k => v)` prove that `k` is present, until `m` is reassigned or `remove` or `clear` is called on it. `m[k] = v` always succeeds, because it inserts or replaces. `m.get(k, fallback)` returns `V`. ‹7.8-20›
- `key_error` is a built-in error record whose message names the missing key, like `key "ada" not found`. ‹7.8-21›
- Strings and bytes keep their own rules: `s[i]` and `b[i]` panic when out of range, and `s.get(i)` and `b.get(i)` are the safe forms (section 3.2). ‹7.8-22›

## 8. Errors

PPL has no exceptions. Errors are records marked `error`, carried in unions and handled with `is`, `if (x is)` and `try`; bugs that no caller can handle stop the program with a panic. ‹8-1›

### 8.1 Error records

```
error record not_found { int id; }
error record db_error  { string sql; }

fn get_user(int id): user|not_found|db_error { … }   // precise
fn load(int id): !user { … }                          // any error

return not_found(id: id, message: "no user {id}");
```

An `error record` follows every record rule (section 9.1) and also gets these fields from the compiler: ‹8.1-1›

| Field | Type | Set by |
| --- | --- | --- |
| `message` | `string` | The code that creates the error; required at creation |
| `cause` | `string`, or a record type the error declares | `wrap()` for a string; the creating code for a record |
| `file`, `line`, `function` | `string`, `int`, `string` | The compiler, at the creation site |

- Every error record type is a member of the type `error`. `!T` is `T|error`. ‹8.1-2›
- `error("text")` creates a plain error with that message. This built-in constructor name. ‹8.1-3›
- A record `cause`: `error record db_error { timeout_info cause; }`. The cause may be another error record type, as long as no error ends up containing itself, which the record rules already forbid. ‹8.1-4›
- A string `cause` starts as `""`. ‹8.1-5›
- On the general type `error`, the fields `message`, `file`, `line` and `function` can be read without narrowing. `cause` can be read only after narrowing to a concrete error record type, since its type differs from one error record to the next. ‹8.1-6›
- **Several kinds:** `message`, `file`, `line` and `function` can also be read of a value that is one of several error records, or `error`, with no test which one it is, since every error has them. ‹8.1-7›

### 8.2 No silent drops

Calling a function whose result type contains `error` and ignoring the result is a compile error. Use the value, `try` it, branch on it, or write `discard f();`. ‹8.2-1›

### 8.3 try

```
user u = try getuser();
try patch_user(conn, 42, p);                                   // !void
user v = try get_user(id) wrap "loading user {id}";            // adds context
string raw = try read_cache(id) as db_error(sql: "cache", message: "cache read failed");
```

- `try expr` evaluates `expr`. If the value is an error, the enclosing function returns that error at once; otherwise the expression has the type of `expr` without `error`. ‹8.3-1›
- `try` only returns. To handle an error in place, use `is` or `if (x is)`. ‹8.3-2›
- Plain `try` is only allowed in a function whose return type can hold every error member of `expr`. In the start file's top-level code, an error passed up by `try` prints its message, with its whole chain of causes, and ends the program with exit code `1`: ‹8.3-3›

  ```
  error: cannot read the settings
    at settings.ppl:6
  caused by: cannot open `/etc/app.ini`: no such file
    at std/fs.ppl:120
  ```
- `try` has this one meaning. `lock` says how long it waits with `nowait` and `wait` (section 11.5). ‹8.3-4›

**`wrap`.** `try expr wrap text` returns `wrap(e, text)` (section 8.4) instead of the error `e` itself. On success it is the same as `try expr`. ‹8.3-5›

- `text` is a `string` expression, usually an interpolated literal. It is evaluated only when `expr` gave an error, so the success path costs nothing. ‹8.3-6›
- The returned error keeps its record type and its other fields, as `wrap()` does, so the arms of `if (x is)` in the callers still see `not_found`, `db_error` and the rest. ‹8.3-7›
- As with `wrap()`, the error's `cause` must be a `string`: a `try … wrap` on a call that can give an error record with a typed `cause` is a compile error that names that record. Use `as` or `if (x is)` for those. ‹8.3-8›
- The rule of plain `try` holds: the return type must hold every error member of `expr`. ‹8.3-9›

**`as`.** `try expr as R(fields)` returns a new error record of type `R`, built from the field list, when `expr` gives an error. It lets a function with a precise return type use `try` on a call that can give errors the return type does not hold: ‹8.3-10›

```
fn load(int id): user|not_found|db_error {
    string raw = try read_cache(id) as db_error(sql: "cache", message: "cache read failed");
    user u = try parse_user(raw);          // may give not_found, which load returns
    return u;
}
```

- **Every error member of `expr` is converted:** whatever error it gives, the function returns an `R`. To let one kind pass through unchanged, handle it with `if (x is)` instead. ‹8.3-11›
- `R` must be an error record type that the return type holds. `message` is required, as for any error record. The field values are evaluated only when `expr` gave an error. ‹8.3-12›
- The original error goes into the new record's `cause`. When `R` has a `string` cause, the default, it holds the original's message, file and line as text, as `wrap()` writes it. When `R` declares a typed `cause`, every error member of `expr` must be assignable to that type, which the compiler checks. ‹8.3-13›
- When `expr` cannot give an error, `as` is a compile error ("nothing to convert"). ‹8.3-14›

**Both forms:** ‹8.3-15›

- `wrap` and `as` belong to the nearest `try` and cover its whole operand, method chains included: `try f().g() wrap "…"` wraps the error of `f().g()`. ‹8.3-16›
- `wrap` and `as` cannot both follow one `try`, since `as` already takes a message. ‹8.3-17›
- The text after `wrap` and the record after `as` are a unary expression and a postfix expression (section 16), so a text made with `+` needs parentheses: `try f() wrap ("a" + b)`. ‹8.3-18›
- `as` starts a record only when a name and `(` follow it, so in `foreach (try load() as item)` the `as` is still the loop's. ‹8.3-19›

### 8.4 Adding context

```
user u = try getuser() wrap "loading user {id}";

user|error v = getuser();
if (v is not_found) {
    return wrap(v, "user {id} is gone");
}
```

- `try … wrap` (section 8.3) is the short form for passing an error up with a note. `wrap(e, text)` is the function under it, for code that handles the error in place. ‹8.4-1›
- `wrap(e, text)` returns a new error whose `message` is `text` and whose `cause` holds the original's message, file and line as text. Wrapping again appends to the cause, so the whole chain prints. ‹8.4-2›
- `wrap` returns the same error record type as `e`, with its other fields copied, so the arms of `if (x is)` still see the original kind. `wrap` is allowed only on errors whose `cause` is a string. ‹8.4-3›
- The arms of `if (x is)` may name `not_found`, `db_error` or plain `error` for the rest. ‹8.4-4›

### 8.5 Panics

A panic stops the whole program with a message, and the file and line where it happened. These panic: ‹8.5-1›

- an out-of-range index into a string or bytes, such as `s[i]`, or a position out of range passed to a method such as `a.remove(i)`; ‹8.5-2›
- integer division or remainder by zero; ‹8.5-3›
- a failed `assert(cond)` or `assert(cond, "message")`; ‹8.5-4›
- `panic("message")`; ‹8.5-5›
- integer overflow outside of `@wrapping` (section 5.4); ‹8.5-6›
- the use of a resource through an object or a closure when it is closed, or held by something that is still open (sections 9.2 and 9.6); ‹8.5-7›
- an index out of range in a matrix, and arrays or matrices of unlike sizes in one operator (sections 5.15 and 5.17); ‹8.5-8›
- calls nested so deeply that the stack of their thread is full, as in a function that never stops calling itself. This message names no line. A thread's stack has the size the system gives it, usually 8 MB. ‹8.5-9›

Rules: ‹8.5-10›

- Panics cannot be caught, so they never replace error handling. Indexing an array or map never panics: a miss is an error the compiler makes you handle (section 7.8). Accessors that may panic have a safe twin: `s[i]` panics, `s.get(i)` returns `?string`. ‹8.5-11›
- A panic in any thread stops the whole program, so data a thread left half-written under a lock is never used. ‹8.5-12›
- Resource destructors do not run after a panic; the operating system reclaims files, sockets and memory. Exit code `101`. ‹8.5-13›
- A C library can ask for a panic to end only the call from C that it happens in, for a host such as a web server whose other threads go on (section 15.6, `<name>_set_panic_hook`). ‹8.5-14›
- `assert` checks are in every build, `--release` too. ‹8.5-15›

## 9. Records, classes and resources

The three kinds differ in how they are copied and freed: records are values, classes are shared references with no destructor, and resources have one owner and a destructor that runs at a known point. ‹9-1›

### 9.1 Records

```
record latlng { float lat; float lng; }

record address {
    latlng ll;
    string street;
    string postcode;
}

record user_patch {
    ??string email;      // starts as undefined
    ??string name;
    int version = 1;
}

user_patch p = user_patch(email: "a@b.c");   // name stays undefined
user_patch q = p with { name: null };          // copy with changes
```

- Fields may be primitives, enums, unions of these, other records, fixed-size arrays of primitives or records, such as `string[10]` or `point[3]`, and arrays, maps and sets whose items are again any of these, such as `array<string>` or `map<string, point>`. Classes, resources and functions are not allowed, directly or inside a collection. ‹9.1-1›
- **Collections in records:** a record's collections are part of its value. Copying the record copies them lazily, so `r.items.push(x)` changes only that variable's copy, like any field. `==` compares their contents, with maps and sets compared without regard to order, and such a record may be a map key or set element. A field's initializer is a constant expression, so a collection field starts empty: `array<string> parts = [];`. A record that holds a collection has no C form (section 15.6). ‹9.1-2›
- **Fixed-size arrays:** `T[N]` holds exactly N elements of a primitive type or a record `T` (not an error record), stored inside the record, so the record stays one flat value that copies and compares as a whole. N is an integer literal or a `const`, at least 1. `.length` is N, and `foreach` works on it. Example: `record inbox { int count; string[10] messages; }`. ‹9.1-3›
- A fixed-size array field with no initializer starts with every element at `0`, `0.0`, `false` or `""` for its type. An initializer is an array literal with exactly N elements. ‹9.1-4›
- Indexing follows section 7.8: an index the compiler cannot prove in range gives `T|index_error`, and a constant index out of range is a compile error. ‹9.1-5›
- `box.messages[2] = "hi";` changes only that variable's copy, like any record field; `with { messages: … }` replaces the whole array. ‹9.1-6›
- A record may not contain itself, directly or through other records. ‹9.1-7›
- Records are values: assignment, argument passing and returning copy them, and `==` compares every field. ‹9.1-8›
- **Passing without a copy:** a record argument is passed by value. As an optimization, the compiler may pass a reference to the caller's record instead when the function only reads the parameter and the record is not `shared`. It works this out itself, so nothing is written for it, and a program cannot tell the difference. It does so for records of more than 32 bytes. ‹9.1-9›
- Creation names fields: `latlng(lat: 41.0, lng: 29.0)`. Fields of a type containing `undefined` may be left out and start as `undefined`; fields with an initializer may be left out; every other field is required. ‹9.1-10›
- **No constructor:** a record declares no `construct`. A static method makes one in another way, as `span.of(9, 2)`, and `@rule.check` on a type gives a rule that its fields have to keep together (section 3.12). ‹9.1-11›
- Records may declare methods. Inside a method, `this` is read-only; a method returns a changed copy with `with` instead of mutating. ‹9.1-12›
- A record field can be assigned through a variable (`p.version = 2;`), which changes only that variable's copy. `readonly` fields cannot. ‹9.1-13›
- A record may contain `use <:dsl … :>;` blocks that generate primitive and record fields (section 14.5). ‹9.1-14›
- Records may be generic, with type parameters written as in section 10.6: `record pair<A, B> { A first; B second; }`. Type arguments are inferred at creation when they are not written, so `pair(first: 1, second: "one")` is a `pair<int, string>`. Each type argument must be a type a record field may hold, which is checked where the record type is used, so `pair<int, user>` with a class `user` is a compile error. Generic records are expanded per concrete type, like generic functions. ‹9.1-15›

  Generic record types are invariant, as generic classes are (section 10.6).

### 9.2 Classes

```
class user extends person implements printable {
    public static int count = 0;
    private ?string nickname = null;

    construct(public int id, private string email) {   // constructor promotion, PHP 8
        user.count += 1;
    }

    fn describe(): string { return "user {this.id}"; }
}

user u = new user(id: 1, email: "ada@example.com");
```

- Classes are reference types: assignment copies the reference, as in PHP. ‹9.2-1›
- Members are `public` by default. `extends` gives single inheritance; `implements` lists class interfaces; `abstract` and `final` work as in PHP. ‹9.2-2›
- **No destructor:** a class cannot declare `destruct`. Freeing a class instance never runs user code, so the compiler is free to choose when it happens. ‹9.2-3›
- **Resource fields:** a class may have a resource field only as a `readonly` parameter of its `construct`: `public readonly`, `protected readonly` or `private readonly`. Its visibility works as for any member, so a `private` one is used only inside the class and a `protected` one also in subclasses. It must be `readonly`, so it is never replaced, and `private(set)` or `protected(set)` cannot stand in its place. Any other class field, or anything a class field can contain, may not be a resource type. A method may still take a resource parameter and use it during the call. ‹9.2-4›

```
resource db {
    array<db_row> cache = [];
    fn fetch_all(string query): array<product_row> { … }
    destruct { … }
}
class db_row {
    construct(protected readonly db db) { }   // used by subclasses only
}
class product_row extends db_row {
    public int user_id;
    construct(db d, int user_id) { parent.construct(d); this.user_id = user_id; }
    fn get_user(): ?user_row { return this.db.find_user(this.user_id); }
}
```

- **An object refers to its resource and does not own it.** The resource still has its one owner, which closes it; many objects may refer to the same one, and freeing an object never closes it. Through the field, the resource's fields and methods can be used and it can be passed to a function, but it cannot be moved, closed or replaced. ‹9.2-5›
- **A closed resource:** an object may outlive the resource it refers to. Using the resource through the object after that is a panic that names the field; it never reads freed memory. Closing a resource while a statement is using it through an object is a panic too. ‹9.2-6›
- The field's type is one resource or an interface that resources implement. A union such as `?db` and a collection of resources are not allowed. ‹9.2-7›
- A resource that some class refers to stays in the thread that made it, and so does every value that can lead to it, such as an object of that class; giving one to another thread is a compile error. Make the resource inside the thread instead. ‹9.2-8›
- **A resource that something holds** (`@holds`, section 9.6) is tested when it is used through such a field, since a hold cannot be followed through an object: while the holder is open, the use is a panic that names both. The methods that the hold leaves usable work. The code of the holder itself is not tested, nor that of the resources inside it: a transaction holds its connection to use it. ‹9.2-9›
- A class-typed variable or field is never `null` unless its type contains `null`. ‹9.2-10›
- `this` is the current instance. `parent.construct(…)` and `parent.method(…)` call the parent's versions. ‹9.2-11›
- An overriding method must keep the parent's parameter types and may narrow the return type. There is no method overloading. ‹9.2-12›
- A class declares at most one `construct`. Without one, it has that of its parent, with the same parameters, or one with no parameters when it has no parent. ‹9.2-13›
- A class body may contain `use <:dsl … :>;` blocks (section 14.5). ‹9.2-14›

#### Asymmetric visibility

```
record item { float price; int qty; }

class order {
    private(set) array<item> items = [];
    private(set) float total = 0;

    fn add_item(item i) {
        this.items.push(i);
        this.total = this.items.map(fn(item x) => x.price * float(x.qty)).sum();
    }
}

order o = new order();
echo o.total;        // reading is public
o.total = 5;         // compile error: `total` can be set only inside `order`
o.items.push(x);     // compile error: changing the array counts as setting it
```

A class property may say who may set it, apart from who may read it, as in PHP 8.4. ‹9.2-15›

- `private(set)` or `protected(set)` stands after the read visibility, which is `public` when it is left out (section 4.6). So `private(set) float total` is read everywhere and set only inside the class. `public private(set)` and `protected private(set)` are accepted too. ‹9.2-16›
- The write visibility must be the read visibility or narrower: `private public(set)` is a compile error, and so is `public(set)` alone, which says nothing. ‹9.2-17›
- `private(set)`: set only in the class's own methods, `construct` and `init`. `protected(set)`: also in the methods of its subclasses. ‹9.2-18›
- **What counts as setting:** an assignment, with `=`, a compound form such as `+=`, `++` or `--`; a write to an index or a key, such as `o.items[0] = x` or `o.m["k"] = v`; a method that changes a collection in place, such as `push`, `pop`, `remove`, `sort` or `reverse` (section 19.2); and an assignment to a field of a record held in the property, such as `o.point.x = 1`. Each of these outside the allowed places is a compile error that names the property and where it may be set. Otherwise `private(set)` on an array would protect nothing. ‹9.2-19›
- **Classes only.** Not on record fields, which are values copied on assignment; not on `static` properties; and not with `readonly`, which already forbids every write after construction. ‹9.2-20›
- **Constructor promotion** takes it too: `construct(private(set) int count)`. ‹9.2-21›
- **Narrowing is unchanged.** The property is still a field that can change, so what a test says of it ends as for every mutable field (section 7.2), also in code outside the class, which cannot set it itself but may call what does. ‹9.2-22›
- **Reflection** gives each field's write visibility beside its read visibility (section 13.3): `private(set)` or `protected(set)` is in the field's modifiers, and `set_visibility()` gives `private`, `protected` or the read visibility. ‹9.2-23›

### 9.3 Initialization order

A class may have any number of `init { … }` blocks. They take no arguments and run in the order written, mixed with field initializers. Creating an instance runs: ‹9.3-1›

1. The parent's constructor, with its own steps 1 to 3. ‹9.3-2›
2. Field initializers and `init` blocks, top to bottom, in the order they are written. ‹9.3-3›
3. The class's own `construct`, which can see every member. ‹9.3-4›

`init` exists mainly so DSL blocks can add setup code without touching `construct`. Anything that needs constructor arguments goes in `construct`. ‹9.3-5›

- A field without an initializer must be assigned by the end of `construct`, or creating the class is a compile error. ‹9.3-6›
- A child with a `construct` of its own calls a parent constructor that has required parameters with `parent.construct(…)`, as the first statement, and step 1 runs at that point. ‹9.3-7›
- No field is read before it is set. A read in `construct`, and a call there of a function or method that may read such a field, is a compile error. A parent's `construct` runs before any field of the child is set, so a method it calls may not be overridden by one that reads a field of the child. ‹9.3-8›

### 9.4 Class values and generic construction

A bare class name is a value of type `type<T>`. `new cls(…)` through a `type<T>` value checks the arguments against `T`'s constructor. Every subclass of `T` must accept those same arguments; the whole-program compiler checks this. ‹9.4-1›

### 9.5 Class interfaces

```
interface printable { fn describe(): string; }
```

A class interface lists method signatures only. A class that `implements` it must define each method. Braces mean a class interface; parentheses mean a function interface (section 10.5). ‹9.5-1›

### 9.6 Resources

```
resource file {
    private cpointer handle;
    static fn open(string path): !file { … }
    fn read_all(): !string { … }
    destruct { c.fclose(this.handle); }
}
```

- A resource must declare `destruct { … }`, which takes no parameters and cannot fail. It may hold fields of any type. One that extends another need not (below). ‹9.6-1›
- **A constructor that may fail:** `construct(…): !void { … }`, for a resource only. `new file(path)` then gives `!file`, and is handled as any such call. When the constructor returns an error, `destruct` does not run, and the resource fields that have their value by then are closed. A parent that was made by then closes as always, with its `destruct`. On every way that does not return an error, all fields must have a value (section 9.3). ‹9.6-2›
- **Extending:** a resource may extend one that is marked `abstract`, with one parent, and take its fields and methods as a class does. An `abstract resource` cannot be made with `new`, and no variable, field or collection owns a value of that type; a parameter may be lent one, and then takes every resource that extends it. A resource that is not abstract cannot be extended. The parent's constructor runs first, through `parent.construct(…)` or by itself when it takes no arguments, and may fail. At the end the child's `destruct` runs, then its resource fields close, then the parent's. While the parent's `destruct` runs, the object is one of the parent: a method that the child replaced is the parent's own there, and calling an abstract one is a panic. When the constructor of the parent may fail, that of the child may too. ‹9.6-3›
- **The end of one that extends another:** it needs a `destruct` of its own only when it has a field that nobody else can release: one of a type marked `@rule.resource_only`, or a `cpointer`. What the parent has is released by the parent, and resource fields close by themselves. ‹9.6-36›
- An empty `destruct {}` that is not needed is a warning. One with a comment in it is not. ‹9.6-37›
- **One owner:** a resource variable owns its value. Plain assignment of a resource to another variable is a compile error; write `file g = move f;`. After a move, using `f` is a compile error. ‹9.6-4›
- **Lending:** passing a resource as an argument lends it for the call. The callee cannot store it or move it. A parameter declared `move file f` takes ownership instead, and the call site must write `move`. ‹9.6-5›
- Returning a resource moves it to the caller. ‹9.6-6›
- **Closing:** a resource is closed when its owner's scope ends, or when it is moved into a resource field that is closed. `close f;` runs the destructor early; using `f` afterwards is a compile error. ‹9.6-7›
- **Order:** locals close in reverse declaration order. A resource's own `destruct` runs first, then its resource fields close in reverse declaration order. ‹9.6-8›
- Resource fields own what they hold, so resources form a tree and cannot form cycles. ‹9.6-9›
- Static resources close at program exit, in reverse order of creation. Those of a C library close when the C program ends the library (section 15.6). ‹9.6-10›
- Resources are never reference counted. ‹9.6-11›
- **Referring to a resource:** an object may refer to a resource it does not own (section 9.2). ‹9.6-12›
- **Collections and closures:** an array, a map or a set holds no resource; `resource_list<T>` and `resource_map<K, T>` do (section 9.8). A closure may refer to a resource and does not own it (section 10.4). ‹9.6-13›

#### Holding a resource: `@holds`

```
resource mysql {
    private fn exec(string sql): !cpointer { … }
    @holds(this, exec) fn fetch_use_result(string sql): !use_result { … }
    fn fetch_store_result(string sql): !store_result { … }
    fn escape(string s): string { … }
    string host;
}

@holds(conn) fn stream_rows(mysql conn, string sql): !use_result {
    return conn.fetch_use_result(sql);
}

mysql db = try mysql.connect(…);
use_result users = try db.fetch_use_result("select id from users");
while (users.next()) {
    echo db.escape(users.name), db.host;          // fine: no `exec`
    db.fetch_use_result("…");   // error: `db.fetch_use_result` is held: `users` holds it from line 2 …
}
close users;                    // the hold ends here
```

- `@holds(p)` on a function or method says that its result holds the resource argument `p` until the result is closed. `this` names the method's own resource. While the hold lasts, any use of `p` is a compile error that names the holder and the line where the hold began. ‹9.6-14›
- **Partial holds:** `@holds(p, m1, m2)` holds only the methods `m1`, `m2` of `p` and every method of `p` that reaches them. The fields of `p`, and its methods that do not reach `m1` or `m2`, stay usable. Using `p` as a whole, such as passing it to a function, is still an error. ‹9.6-15›
- **Reaching:** a method reaches the methods it calls on `this`, and what they reach. A method that uses `this` in any other way, such as passing it to a function, counts as reaching every method. A closure that captures `this` counts as such a use. ‹9.6-16›
- **The hold ends** when the holder is closed (`close`, or its scope ends), is moved into a call whose parameter takes ownership, or is assigned a new value. The binding of an `if (x is)` holds only inside that `if`, and only in the arms whose type contains a resource. ‹9.6-17›
- **What may be held:** `p` must be a resource parameter that is lent, not a `move` parameter, and the result type must contain a resource, so it can be closed. The argument must be a local variable, a parameter or `this`, or a resource field of one of them (`app.db`); using a field path such as `app` as a whole while `app.db` is held is an error. ‹9.6-18›
- **Limits:** ‹9.6-19›
  - A value that holds something can be kept only in a local variable or returned. Storing it in a field is a compile error, and so is moving it to another thread with `spawn`. Moving it into a function whose `move` parameter is moved on or returned, or into a call through an interface or a function value, is a compile error, because the hold could not be followed; close it instead. ‹9.6-20›
  - A holder must be declared after what it holds, so that it is closed first. ‹9.6-21›
  - A function that returns a value holding one of its parameters must declare `@holds` for that parameter, covering at least what the value holds. A value holding a local variable cannot be returned. ‹9.6-22›
  - `@holds` stands on functions, on methods of classes and resources, and on extension methods, generic ones too. It does not stand on methods of interfaces, static methods and methods of records. Where the parameter is an interface, all of it is held, since only a resource's methods can be named. ‹9.6-23›
- To read while doing other work on the same connection, use a second connection, or a call that reads all rows first, such as `fetch_store_result`. ‹9.6-24›

#### Handles: `@rule.resource_only`

```
@rule.resource_only type file_descriptor = int;

resource file {
    private file_descriptor fd;                   // fine
    static fn open(string path): !file { … }
    fn close_now(): bool { … }
    destruct { discard this.close_now(); }
}

class abc {
    file_descriptor fd;                           // compile error: only a resource may hold it
}
```

`@rule.resource_only` on a `type` declaration whose base is a primitive makes a type of its own (section 3.12) that only a resource may hold. Two values of one such type compare with `==` and `!=`; every other operator needs the conversion to the base. ‹9.6-25›

- **Why:** a `cpointer` stays inside `unsafe` modules (section 15.6), but a handle that is a plain number, such as a file descriptor or a socket, could go anywhere. In a class it would still be there after the resource closed, with nothing to stop its use; through a resource field, the same use is a panic (section 9.2). ‹9.6-26›
- **Where it may stand:** as a field of a resource, and as a local variable, a parameter or a result in the methods and the `destruct` of a resource. ‹9.6-27›
- **Where it may not:** as a field of a class or a record, as a static property outside a resource, in a function outside a resource, in a closure, in a channel, or in a collection anywhere but a resource field. ‹9.6-28›
- **Private methods only:** a method that has the type in its parameters or its result is `private`, so code outside the resource never gets a value of it. ‹9.6-29›
- **Conversions:** `file_descriptor(n)` and `int(fd)` are written out, with no test, and only where the type may stand. That is where the value comes from C and goes back to it. ‹9.6-30›
- **What it does not give:** the value is still a number that copies. Two resources can hold the same descriptor and close it twice. The rule keeps a handle inside resources; it does not give it one owner. ‹9.6-31›
- A function of an `unsafe` module that is no resource method may take and return the type, for helpers shared by several resources, since such a module already handles raw pointers. ‹9.6-32›
- `@rule.resource_only` may stand on a `cpointer`, so that in an `unsafe` module a class cannot hold that pointer either. ‹9.6-33›
- The modules of the standard library count as `unsafe` modules for this rule: their functions hand a resource's number to each other, as std.net takes a file's number from std.io to send the file. A class or a record there still cannot hold one. ‹9.6-34›
- **In the standard library:** `net.socket_handle` is such a type, public, for the sockets of a program's C code (section 19.11). `io.file`, `process.child` and `shm.block` hold the runtime's number for what they own in such a type (`io_handle`, `child_handle`, `block_handle`), so a program can read `f.handle` but cannot convert it, put it in a variable or keep it in an object. The numbers of std.net are shared with std.http and std.shm on purpose, and a `shm.link` and a `shm.channel` give out their descriptor with `fd()`; those stay plain numbers. ‹9.6-35›

### 9.7 Summary of what may contain what

| Container | Primitives, enums | Records | Collections | Classes | Resources |
| --- | --- | --- | --- | --- | --- |
| Record field | Yes | Yes | Yes, of primitives and records | No | No |
| Class field | Yes | Yes | Yes | Yes | Only a `readonly` parameter of `construct`, of any visibility, which it does not own (section 9.2) |
| Field of a `shared class` | Yes | Yes | Yes, of these | Only objects of a `shared class` | No |
| Resource field | Yes | Yes | Yes | Yes | Yes |
| Static property | Yes | Yes | Yes | Yes | Yes |

A primitive type marked `@rule.resource_only` is held by a resource field only (section 9.6): not by a record or a class, not even as a `readonly` parameter of `construct`, and by a static property only inside a resource. ‹9.7-1›

### 9.8 Lists and maps of resources

`resource_list<T>` and `resource_map<K, T>` own any number of resources of one type. They are resources themselves, built into the language, because only the compiler can lend an item without giving it away. ‹9.8-1›

```
resource_list<db> all = new resource_list<db>();
all.add(new db("a"));               // the list owns it now
try all[0].connect();               // lent for this call
foreach (all as d) { d.connect(); }
all.remove(0);                      // taken out and closed
db mine = try all.take(0);          // taken out, and owned by `mine`

resource_map<int, net.connection> clients = new resource_map<int, net.connection>();
clients.set(id, move c);
try clients[id].write(hello);
```

| `resource_list<T>` | `resource_map<K, T>` | |
| --- | --- | --- |
| `add(move T item)` | `set(K key, move T item)` | Takes the item over. `set` closes the one that the key had |
| `list[i]` | `map[key]` | Lends the item: `T\|index_error`, or `T\|key_error`, with the proofs of section 7.8 |
| `take(int i)` | `take(K key)` | Takes it out and gives it away, or gives that error |
| `remove(int i): bool` | `remove(K key): bool` | Takes it out and closes it; `false` when there is none |
| `length`, `is_empty()`, `clear()` | the same, and `has(key)`, `keys()` | `clear` closes all |

- `foreach` lends each item in turn. A map goes in the order in which its keys came. ‹9.8-2›
- **While an item is lent,** in a statement or in the body of a `foreach`, a call on the list that takes one out or puts one in is a compile error, and so is closing or moving the list. A function that is called meanwhile may read it. When it takes out an item that is in use, or changes a list that a `foreach` goes over, that is a panic. ‹9.8-3›
- At its end the list closes what is still in it, the last one first. ‹9.8-4›
- They are not copied, and have no `sort`, `map`, `filter` or `slice`. What is lent cannot be kept in a variable, or given to a thread; only the binding of an `if (d = all[i] is)` has it, as long as the `if` lasts. ‹9.8-5›

## 10. Functions and function interfaces

Functions are declared with `fn`, take typed parameters, and are values that can be stored in variables of a function interface type, which replaces C function pointers. ‹10-1›

### 10.1 Declaration

```
fn greet(string name, string greeting = "Hello"): string {
    return "{greeting}, {name}";
}

fn sum(int ...nums): int { … }           // variadic: nums is array<int>
fn log_line(string text) { … }           // no return type: void
```

- Syntax: `fn name [<type params>] (params) [: return_type] { body }`. ‹10.1-1›
- Parameters are `type name [= default]`. Defaults must be constant expressions (section 13.1). ‹10.1-2›
- A parameter whose type contains `undefined` and has no default may be left out by the caller, and is then `undefined`. This carries the PATCH pattern into function calls. ‹10.1-3›
- A variadic parameter `T ...name` comes last and is an `array<T>`. A function or method has at most one, and it has no default. ‹10.1-4›

**Variadic parameters.** ‹10.1-5›

```
fn sum(int ...values): int { return values.sum(); }

sum(1, 2, 3);
sum();                          // values is []
array<int> xs = [4, 5];
sum(...xs);                     // the elements of xs
sum(1, ...xs, 9);

type value = int|float|string|bytes|null;
fn bind_stmt(stmt s, value ...values): !void { … }   // mixed values, each with its own type

fn largest<T is comparable>(T first, T ...rest): T { … }   // at least one value
```

- **The type is required.** Values of several kinds use a union, or a `type` alias of one, and each element is narrowed with `is` or `if (x is)` like any union value. There is no untyped variadic parameter. A union in place of a format string, such as `"isib"`, lets the compiler check each value at the call. ‹10.1-6›
- **Parameters with defaults** come before the variadic parameter; none may follow it. ‹10.1-7›
- **Generic functions and methods** may have one, as `largest` above. ‹10.1-8›
- **No resources:** a variadic parameter cannot hold resources, since an array cannot. ‹10.1-9›
- **Cost:** the call builds the array. Where a call gives a fixed number of values, the compiler may leave the array out, as an optimization only. ‹10.1-10›
- **`extern c`:** a C function with a variable number of arguments, such as `printf`, cannot be declared; declare it with fixed parameters. A PPL function with a variadic parameter cannot be exported to C either (section 15.6). ‹10.1-11›
- There is no overloading; each name in a scope has one function. ‹10.1-12›

### 10.2 Parameter passing

| Argument kind | Passing |
| --- | --- |
| Primitives, records, strings, collections | By value (collections copy on write, and so do large records in fields of objects; a large record that is only read goes by reference, section 9.1) |
| Classes | Reference to the same object, as in PHP |
| Resources | Lent for the call, or moved with `move` (section 9.6) |
| `shared` data | Reference; the callee must lock it (section 11.4) |

A parameter is the function's own copy, so the function may assign it or change it in place, as in `n += 1;` or `items.push(x);`, and the caller does not see the change. For a class, the copy is the reference: assigning the parameter makes it name another object, while changing a field changes the caller's object too. A parameter that holds a resource is lent for the call and cannot be assigned, and neither can `this`. ‹10.2-1›

### 10.3 Calls

- Positional arguments come first, then named ones: `greet("Ada", greeting: "Hi")`. ‹10.3-1›
- **Variadic values:** a call gives a variadic parameter zero or more values, each assignable to its element type `T` (with lossless widening, section 3.11). `...xs` gives it every element of an `array<U>` whose `U` is assignable to `T`, and spreads and single values may be mixed and repeated: `f(1, ...xs, 9, ...ys)`. `...` is allowed only there and in an array's `push` (section 19.2). A named argument cannot fill the variadic part, so `sum(values: xs)` is a compile error; write `sum(...xs)`. ‹10.3-2›
- Every required parameter must be given exactly once. ‹10.3-3›
- A call whose result contains `error` must use the result (section 8.2). ‹10.3-4›

### 10.4 Closures

```
auto double = fn(int x): int => x * 2;                       // short closure
auto add = fn(int x): int { return x + base; } using (base); // block closure
auto sink = fn(string line) { discard out.write(line); } using (out);   // refers to the file `out`
```

- A closure is written `fn(params): return_type => expr` or `fn(params): return_type { body } using (captures)`. ‹10.4-1›
- A short `=>` closure captures what it uses automatically, by value, like PHP's arrow functions. A block closure must list its captures in `using (…)`; using an unlisted outer variable is a compile error. ‹10.4-2›
- Captures follow the same rules as parameters: values are copied and class references are shared. A closure cannot assign to a captured variable. ‹10.4-3›
- **A resource** that a closure captures keeps its owner, as when an object refers to it (section 9.2). The closure uses it, and cannot close, move or replace it. The closure itself stays an ordinary value, which may be kept and called many times. Using the resource in it after that was closed is a panic that names the variable, and so is a use that something holds (section 9.6). A resource that some closure refers to stays in the thread that made it. The variable must be one resource, not a union with one, and no channel, which only a `spawn` block captures. ‹10.4-4›
- A value whose type is marked `@rule.resource_only` cannot be captured; a closure in a method of the resource captures `this` and reads the field (section 9.6). ‹10.4-5›

### 10.5 Function interfaces

```
interface measure(shape s): float;
interface comparator(int a, int b): int;

fn area(shape s): float { … }
measure m = area;
float a = m(circle(r: 2));
```

- `interface name(params): return_type;` declares a function type. The return value has no name. ‹10.5-1›
- Any function, static method or closure whose parameter types and return type match exactly is assignable to it. Parameter names do not matter. ‹10.5-2›
- An instance method is assignable when bound to an object, written `u.describe` without parentheses. ‹10.5-3›
- A value of a function interface type is called like a function. ‹10.5-4›
- A function interface value that captures nothing can be passed to C as a function pointer (section 15.6). ‹10.5-5›
- An inline form `fn(int, int): int` may be used as a type anywhere a named interface may. ‹10.5-6›
- A function interface may have a variadic parameter, written the same way, as in `interface logger(string ...parts);`. A function matches it only with the same element type, and only when its own last parameter is variadic. ‹10.5-7›

### 10.6 Generics

```
fn largest<T is comparable>(array<T> items): ?T { … }
class cache<K, V> { private map<K, V> data = []; }
fn create<T is model>(): T { return new T(); }
```

- Type parameters are written in angle brackets after the name. A constraint `T is X` requires `T` to be, extend or implement `X`. ‹10.6-1›
- There are no wildcards and no variance annotations. A generic class type is never assignable to the same class with different type arguments. ‹10.6-2›
- Type arguments are inferred from the arguments when they are not written. ‹10.6-3›
- Generic code is expanded per concrete type when generating C, so it has no runtime cost. ‹10.6-4›

### 10.7 Methods on built-in types

Primitives, strings and collections have methods reached with `.`: `s.lower()`, `ids.push(4)`, `ids.filter(fn(int x): bool => x > 1)`. The standard library defines them; user code adds methods to built-in types only through extensions (section 10.8). ‹10.7-1›

### 10.8 Extensions

`extend` adds methods to an existing type without changing or subclassing it. An extension method is a plain function that receives the value as `this`, and a call to it compiles to a direct function call. ‹10.8-1›

```
extend mysql {
    fn fetch_all(string query): array<row> { … }   // uses this.query(…)
}

extend string {
    fn slug(): string { return this.lower().replace(" ", "-"); }
}

mysql db = new mysql(…);
auto rows = db.fetch_all("select …");
echo "Hello World".slug();
```

- Any class, record, resource, enum or built-in type may be extended, and an interface: its extension methods are for every value whose declared type is the interface or a type that implements it, and they may be generic, since the compiler and not the object picks them. An extension of a class that the value has goes before one of its interfaces. ‹10.8-2›
- Through `this`, an extension reaches only the public members of the type. `this` is read-only in extensions of records, primitives and strings, as in record methods, and borrowed in extensions of resources. ‹10.8-3›
- An extension applies in the module that declares it and in files that import that module. A call of a method that only another module of the program gives is an error that names that module. If two extensions in scope give the same type a method with the same name, calling it is a compile error. ‹10.8-4›
- A method the type declares or inherits wins over an extension of the same name, and the compiler warns that the extension is hidden, so a library update never changes silently which code runs. ‹10.8-5›
- Calls are resolved by the declared type of the value, not by its runtime class. An extension of a parent class applies to its subclasses. ‹10.8-6›
- An extension never makes a type implement an interface. ‹10.8-7›
- Extensions add instance methods only: no fields, static members or constructors. ‹10.8-8›
- A generic extension declares its type parameters after `extend`: `extend<T> array<T> { … }`. ‹10.8-9›
- Reflection (section 13.3) lists only a type's own methods, not its extensions. ‹10.8-10›

### 10.9 The caller's place

A function may ask from where it was called, for a log or an audit: ‹10.9-1›

```
fn log_insert(string table, int id, code_place at = caller_place()) {
    log.info("{table} {id} made at {at.file}:{at.line} in {at.function}");
}

log_insert("user", 42);        // logs this line
```

- `caller_place()` stands only as the default of a parameter of type `code_place`, a built-in record with `string file`, `int line` and `string function`. At each call that leaves the argument out, the compiler puts in the place of the call, as a constant. ‹10.9-2›
- A function that passes the call on takes such a parameter too and hands it over, `log_insert(table, id, at)`, and then the log has the place of its caller. ‹10.9-3›
- Through a function value or a method of an interface the place is that of the call. ‹10.9-4›

## 11. Threads and locks

Threads are structured: every thread is created with `spawn` and is either waited for before its creating function returns or returned to the caller. Data that several threads change must be declared `shared` and is only reachable inside `lock` blocks. ‹11-1›

### 11.1 spawn

```
thread<!int> t1 = spawn count_words(path);              // call form
thread<void> t2 = spawn { log.write("tick"); } using (log); // block form
thread<void> t3 = spawn work(move buffer);              // ownership handed over
```

- `spawn f(args)` runs a call on a new thread. `spawn { body } using (captures)` runs a block, with captures listed as for closures (section 10.4). ‹11.1-1›
- The result is a `thread<T>`, where `T` is the call's return type or, for the block form, `void`. ‹11.1-2›
- What crosses into the thread: ‹11.1-3›

| Value | Crosses as |
| --- | --- |
| Primitives, records, strings, collections | Copied |
| Class objects | Borrowed read-only until the thread is waited for; neither side may change them meanwhile |
| `move x` | Owned by the thread; the creator cannot use `x` again |
| `shared` data | Shared; every access is inside `lock` |
| `shared` resources | Borrowed by every thread that uses them; every use is inside `lock` (section 11.4) |
| Resources | Lent until the wait, or handed over with `move` |

- Changing borrowed class data from either side before the wait is a compile error. The compiler checks this with the same per-parameter effect data it uses for memory (section 12.4). ‹11.1-4›
- **Function values:** a call of a function value may run every function of exactly its type that is used as a value, so a thread that makes one must not reach what any of these changes. A function type fits only itself (section 10.5), so those of other types do not count. A call of C may run what the program gave to C or exports, and nothing else. A function that is written in a call of `map`, `filter`, `find`, `any`, `all`, `reduce`, `sorted` or `sort` runs in that call and counts there alone. One that a method keeps or gives back, as `push` does, is a value. ‹11.1-5›

### 11.2 wait

```
int|error n = wait t1;           // wait returns the thread's result
wait t2, t3;                     // void threads
array<!int> all = wait jobs;     // wait on an array of threads
wait workers;                    // array<thread<void>>
```

- `wait t` blocks until `t` finishes and returns its result. A thread handle is used exactly once: waiting twice, or using it after it has been returned, is a compile error. ‹11.2-1›
- `wait a, b;` as a statement is allowed only for threads whose result is `void`; a result containing `error` must be used or `discard`ed. `wait workers;` also works as a statement on an `array<thread<void>>`, waiting for every thread in it. ‹11.2-2›
- Waiting on an `array<thread<T>>` waits for all of them and returns `array<T>` in the same order. ‹11.2-3›

### 11.3 The joining rule

- A `thread<T>` that is neither waited for nor returned by the end of its scope is a compile error. ‹11.3-1›
- Returning a thread passes the duty to wait, and the lifetime of everything it borrowed, to the caller. A function may return a thread only if the thread uses no resource and no `shared` value that the function owns. An object that the function made may go with the thread; where it can be reached elsewhere too, as through a static property or an argument, the caller may not change it before the wait. ‹11.3-2›
- Threads stored in an array count as joined once the array is waited on. ‹11.3-3›
- When a function leaves early through `try` or `return` while a thread is still running, the compiler waits for that thread at the exit and drops its result. Normal paths must still wait or return it explicitly. ‹11.3-4›
- A panic in any thread stops the whole program. ‹11.3-5›

### 11.4 shared and lock

```
shared map<string, int> hits = [];

lock hits { hits["home"] = hits.get("home", 0) + 1; }   // waits until free
lock (hits, totals) { … }        // several at once; the compiler sorts them
lock read config { … }           // many readers, one writer

shared file log = try file.open("app.log");
thread<void> a = spawn { lock log { discard log.write("a"); } } using (log);
thread<void> b = spawn { lock log { discard log.write("b"); } } using (log);
wait a, b;                       // log closes when this scope ends
```

- `shared` marks a variable or parameter whose data several threads may change. Any type may be `shared`, resources included. A field is not `shared`; a class that several threads use is a `shared class` (section 11.11). Use `atomic<T>` (section 11.6) for a single counter. ‹11.4-1›
- A `shared` resource is borrowed by the threads that use it, as a channel is. Every use, method calls included, is inside a `lock` block that names it. It cannot be moved while any of those threads runs, and it closes when its owner's scope ends, which the joining rule (section 11.3) puts after every one of those threads has been waited for. The owning scope plays the part of a thread group, so no group object is needed. ‹11.4-2›
- Reading or writing a `shared` value outside a `lock` block that names it is a compile error. ‹11.4-3›
- `lock (a, b, c)` takes several locks at once in a fixed order chosen by the compiler, so the order written never matters and these cannot deadlock each other. ‹11.4-4›
- `lock read x` allows many readers at once; writing to `x` inside it is a compile error. ‹11.4-5›
- Leaving the block by any path, including `return`, `break` and `try`, releases the lock. ‹11.4-6›
- A `lock` block inside another `lock` block is a compile error; take every lock needed with one `lock (…)`. Locks are not re-entrant. A function called from a `lock` block that locks the same value again panics, whether either lock is `read` or not; `lock nowait` and `lock wait` give `busy` or `timed_out` there at once. ‹11.4-7›

- **Statics:** `static shared` makes a static property or a module variable (section 15.3) that several threads may change, as in `private static shared map<string, string> pages = [];`. It is used as any `shared` variable, inside a `lock` that names it: `lock cache.pages { … }`. Every thread reaches it, so it is not passed to them. A static without `shared` that a thread may change stays a compile error. ‹11.4-8›

### 11.5 lock nowait and lock wait

```
lockresult r1 = lock nowait hits { … };          // body runs only if the lock is free now
lockresult r2 = lock wait 100ms hits { … };      // waits up to 100 ms, then gives up
lockresult r3 = lock wait 10s read config { … };
if (r2 != lockresult.acquired) { echo "busy"; }
```

- `lock` alone waits until the lock is free (section 11.4). `nowait` and `wait d` after it say how long it may wait: not at all, or for the duration `d`. ‹11.5-1›
- The result is `lockresult.acquired` when the body ran, `busy` when `nowait` found the lock taken, and `timed_out` when `d` passed. ‹11.5-2›
- Ignoring a `lockresult` is a compile error, so a skipped body is never silent. ‹11.5-3›
- The full form is `lock [nowait | wait duration] [read] (target | (targets))`. ‹11.5-4›

### 11.6 Atomics

`atomic<int> counter;` with `counter.add(1)`, `counter.load()`, `counter.store(v)` and `counter.compare_exchange(old, new)` covers simple counters and flags without a lock. `T` may be any integer type or `bool`. These method names. An `atomic<T>` is always passed by reference, to functions and to threads, so every holder sees the same value, and its methods need no `lock`. Assigning it to another variable is a compile error. ‹11.6-1›

- **Statics:** `static atomic<int> hits;` is one for the whole program, and needs no `shared` and no `lock`. It starts at 0 or `false`, and has no initializer. ‹11.6-2›

### 11.7 Channels

```
channel<job> queue = channel<job>(capacity: 100);   // a resource, closed at scope end
queue.send(j);
?job next = queue.receive();                       // null once closed and empty
```

- A channel is a resource. Spawned threads borrow it until they are waited for. ‹11.7-1›
- `send` blocks while the channel is full; `receive` blocks while it is empty and returns `null` once it is closed and empty. ‹11.7-2›
- `queue.close()` closes it for sending; `send` on a closed channel panics. ‹11.7-3›

### 11.8 select

`select` waits on several channels at once and runs the arm of the first one that can go ahead. ‹11.8-1›

```
while (running) {
    select {
        ?job j = jobs.receive(): {
            if (j is null) { running = false; } else { handle(j); }
        }
        results.send(r):  sent++;
        timeout 5s:       echo "idle";
    }
}
```

- A receive arm, `T name = ch.receive():`, is ready when the channel holds a value, or when it is closed and empty, in which case `name` is `null`. `T` is the channel's receive type `?V`, or `auto`, and `name` exists only inside the arm. ‹11.8-2›
- A send arm, `ch.send(value):`, is ready when the channel has room. Sending on a closed channel panics, as `send` does. ‹11.8-3›
- `timeout d:` runs when the duration `d` passes with no arm ready. `default:` runs at once when no arm is ready. A `select` may have one of them, not both. ‹11.8-4›
- A receive or send arm may start with a guard, `if (cond) ch.send(value):`. When `cond` is false, the arm is left out of this `select` and its channel and value are not evaluated. A `select` whose arms are all left out, with no `timeout` or `default`, panics, because it could never finish. ‹11.8-5›
- The guards, channel expressions and values to send are evaluated once, top to bottom, before `select` waits. ‹11.8-6›
- When several arms are ready, one is picked at random, so a busy channel cannot starve the others. ‹11.8-7›
- `select` is a statement only. Each arm is one statement or a `{ }` block, as in an `if` with arms (section 6.6), and `break` and `continue` inside an arm refer to the enclosing loop. ‹11.8-8›

### 11.9 async

There is no async I/O. `async` and `await` are reserved so they can be added later without breaking code. ‹11.9-1›

### 11.10 Light threads

On Linux for x86-64 and arm64, `spawn` starts a light thread: a stack of its own that runs on one of a few OS threads, the carriers. The program is written as before; a thread that would wait is parked, and its carrier runs another one. Ten thousand threads that wait for a socket then cost ten thousand small stacks and no OS thread. More is in `ocak.md`, Light threads. ‹11.10-1›

- **Carriers.** One for each processor the program may run on, started at the first `spawn`. ‹11.10-2›
- **What parks.** Reading, writing, accepting and connecting in `std.net` and what is built on it, `time.sleep`, `lock`, channels, `select` and `wait`. A carrier waits for all of its light threads in one `epoll` set. ‹11.10-3›
- **Other calls that wait** (files, name lookups, child processes, a pipe) are made on a helper OS thread while the light thread's carrier goes on with the others. A helper is started when none is free, up to 512, and ends after ten seconds without work. ‹11.10-4›
- **Safe points.** In a program with threads the compiler puts a check of one flag at every turn of a loop, and at the start of every function that calls a function of the program (one that calls none is bounded by its own loops and its callers'; a closure always has the check). A watchdog marks a carrier whose light thread has run for a slice (10 ms) without parking, and at its next safe point that light thread lets the others of its carrier run first. So a thread that computes for long, or without end, does not stop the others. ‹11.10-5›
- **`extern c`.** A C function that the program declares itself runs on the carrier and has no safe points: one that waits for long holds its carrier, and the light threads on it, until it returns. `std.tls` still waits this way. ‹11.10-6›
- **Stacks.** Each light thread has 1 MB of address space with a guard page under it, of which the system uses only the pages that are touched; calls nested deeper than that end the program with the stack overflow message, where an OS thread has 8 MB. ‹11.10-7›
- **The environment** can change this for a program: `PPL_LIGHT=0` gives every `spawn` an OS thread as before, `PPL_CARRIERS` sets the number of carriers and `PPL_LIGHT_STACK` the stack in bytes. ‹11.10-8›
- **Other systems and processors** start an OS thread for each `spawn`, as before. ‹11.10-9›
- **A C library** (section 15.6) starts an OS thread for each `spawn` too. The carriers never end, and a C program may take the library away with `dlclose`, with the code that they run. A site library, which ocak keeps, has light threads. ‹11.10-10›
- **Moving between carriers.** A light thread that has not run yet is taken by a carrier without work from one that has a line. Once it has started it stays on its carrier, so two threads that compute for long on one carrier share it while another may be idle. ‹11.10-11›
- **Not built:** stacks that grow. ‹11.10-12›

### 11.11 Shared classes

An object of a `shared class` may be used by several threads, and does its own locking. ‹11.11-1›

```
shared class stats {
    private map<string, int> hits = [];
    fn add(string k) { this.hits[k] = this.hits.get(k, 0) + 1; }
    fn count(string k): int { return this.hits.get(k, 0); }
}

fn work(shared stats s) { s.add("x"); }

shared stats s = new stats();
thread<void> a = spawn work(s);
thread<void> b = spawn work(s);
wait a, b;
echo s.count("x");                  // 2
```

- **Each call from outside runs with the object's lock held,** from its first statement to its last. No `lock` is written, and a method that the object calls on itself takes no lock again. ‹11.11-2›
- **Fields are reached through methods only,** also when they are public to subclasses. ‹11.11-3›
- **What fields may hold:** primitives, enums, records, collections of these, and objects of shared classes. No other objects, no resources, no functions, and no atomics or channels, which are for data without a lock. So what a method gives out is a copy, and never something that is used without the lock. ‹11.11-4›
- **`shared` is written wherever such an object has a place:** a variable, a parameter, a field or a result, as in `shared stats s`. Inside a type it stands before the class: `array<shared stats>`, `?shared stats`; and `shared auto s = make();` takes the type from the value. Without it the declaration is a compile error, so a reader sees that several threads may be at work. `new`, `is`, `extends` and `extend` only name the class. ‹11.11-5›
- **Several calls as one step:** `lock (s) { if (s.count("x") == 0) { s.add("x"); } }`. Inside, the calls use the lock that is held, and `s` cannot get another object. `lock nowait` and `lock wait` work as well (section 11.5); `lock read` does not, since a method may change the object. ‹11.11-6›
- **It extends** only a shared class, and implements interfaces. Through an interface its methods lock too, and the value cannot go to another thread. ‹11.11-7›
- **No lock inside a lock:** a method of a shared class cannot call a method of another shared object, nor use `lock`; that is a compile error, as for `lock` (section 11.4). Where it happens through other functions, it is a panic, so two objects never wait for each other for ever. ‹11.11-8›
- **The constructor** takes no lock, since no other thread has the object yet. So it cannot give out `this`: it uses only its fields and methods, and hands `this` to nothing. ‹11.11-10›
- **A closure** in a method that uses a field takes the lock when it is called, unless the thread holds it. So one that a method gives out is as safe as a method. ‹11.11-11›
- **No way around the methods:** `json.encode` and `json.decode` refuse such an object, and reflection (section 13.3) lists no fields of a shared class. ‹11.11-12›
- **Cycles** of shared objects are found as those of other objects are (section 12.3). ‹11.11-13›

- **Statics:** an object of a shared class may be a static, `static shared stats all = new stats();`, and locks itself as any other. A static property in a shared class follows section 11.4: it is written `static shared` and used inside a `lock`, or is an atomic or `readonly`. A method of an object holds that object's lock, so of these it can use only atomics and `readonly` ones; a static method uses all. ‹11.11-9›

## 12. Memory model

PPL has no tracing garbage collector. The compiler frees memory at a point known at compile time wherever whole-program analysis can prove it safe, and falls back to counting where it cannot; resources are closed at known points, and counting never decides when. Only the memory of a closed resource waits for the last object that refers to it (section 9.2). The programmer never writes ownership or weak-reference annotations. ‹12-1›

### 12.1 Guarantees

| Kind | When it is freed or closed |
| --- | --- |
| Resources | At the end of the owning scope, at `close`, or when moved into something that is closed. Always predictable. |
| Records, primitives, strings, collections | Values: freed when their owner is freed; copies never alias. |
| Classes | No later than the end of the scope that drops the last reference. Objects in an arena go with their group (section 12.2), and dead cycles outside one in a later cycle pass (section 12.3). |
| Static data | Never freed while the program runs; statics are permanent roots. Static resources close at program exit in reverse order of creation. In a C library, both happen when the C program ends the library (section 15.6). |

Because classes have no destructors, when a class instance is freed is invisible to the program. Only memory use changes, never behavior. ‹12.1-1›

### 12.2 Tiers

The compiler looks at the whole program and gives each allocation site the first tier that applies: ‹12.2-1›

| Tier | When it applies | What it costs at run time |
| --- | --- | --- |
| 1. **Stack** | The object never leaves its function, is small, and is not made again in a loop while an earlier one is still used | No allocation, no counting |
| 2. **Arena** | The object belongs to a group of linked objects that never leaves its function | One free for the group; no counting |
| 3. **Freed at a known point** | The object has exactly one owner at any time | An allocation and a free, no counting |
| 4. **Counted** | The object may have several owners and cannot be part of a cycle | A count |
| 5. **Counted and checked for cycles** | The object may have several owners and can be part of a cycle | A count and the cycle check in section 12.3 |

- **No counting** means that nothing raises, lowers or reads the count while the object lives. The object still has the field for it, so code that does not know the object's tier can count it and stay correct. In tier 3 the owner lowers the count once, from 1 to 0, and that frees the object. ‹12.2-2›
- An object goes on the stack when it takes at most 256 bytes, and all such objects of one function at most 1024 bytes. A larger one, or one too many, goes in the arena of its group. ‹12.2-3›
- **In doubt, count.** When the compiler cannot prove that an object belongs in one of tiers 1 to 3, it is counted. A wrong proof would free memory that is still used; a missed one only costs time. ‹12.2-4›
- **Same behavior.** A tier never changes what a program does, only when its memory comes back. ‹12.2-5›
- **No annotations.** The programmer writes nothing for this and cannot force a tier, and no tier leads to a compile error. The compiler reports which tier each allocation got (section 15.5). ‹12.2-6›
- **When tier 3 frees:** when the owner lets go of the object. For a variable that is at the latest the end of its block; the compiler frees earlier only where it can prove that nothing uses the object any more. A large object may therefore stay a little longer than its last use. ‹12.2-7›
- **Fewer count changes:** in tiers 4 and 5, when the last use of a variable hands its value on, the count moves with it and is not raised and then lowered again. ‹12.2-8›
- **Objects that share a place:** when objects from several allocation sites can be in the same variable, field or collection, they get the same way of being freed. If one of them must be counted, all are. The exception is an object on the stack or in an arena: it may share a place with a counted one, because its group frees it in any case. ‹12.2-9›
- **Strings, arrays, maps and sets** share their block until one of them changes, so they need an analysis of their own. Until the compiler has it, they are counted. ‹12.2-10›

```
fn fff(int n) {
    contact c = new contact(n);
    printcontacts(c);   // behavior data: reads c, keeps no copy
    dosomethingelse();
}                       // c has one owner: no count, gone here at the latest
```

#### One owner

Tiers 1 and 3 need an object with one owner. The idea is that of Rust, but here it only serves to save work: code that breaks these rules compiles and runs the same, and its object is counted. ‹12.2-11›

- **One owner** means that one variable, field or collection at a time is responsible for the object. Storing it in a second place while the first still has it makes it counted. ‹12.2-12›
- **Moving keeps one owner.** Returning an object hands it over, and so does storing it when the variable it came from is not used again. ‹12.2-13›
- **Looking adds no owner.** A function that reads or changes an object it is given, but does not keep it, only looks at it. So does a variable that is used while the owner still has the object. ‹12.2-14›
- **Looking ends before the owner lets go.** When something may still use the object after that, the object is counted. Rust reports an error here. ‹12.2-15›
- **Always counted:** an object that a function value captures, that another thread can reach other than as a loan that ends with the `wait` (section 12.6), or that may end up inside itself. An arena may still hold an object of the last kind (see below). ‹12.2-16›
- **Exception for function values:** one that never leaves the function that makes it, such as one written in a call of `filter` or `sort`, only looks at what it captures. Passing it to a function that only calls it does not count as leaving. ‹12.2-17›

#### Arenas

An arena is a larger block that holds a group of objects linked to each other, such as a graph that a function builds, uses and drops. The objects have no counts, and the arena is freed as a whole, with any cycles in it, without a cycle check. ‹12.2-18›

- The compiler uses an arena only when it can prove that nothing outside the group refers into it when it is freed. ‹12.2-19›
- Objects in an arena may refer to things outside it. Those references, and the strings, arrays, maps and sets the objects hold, are let go of when the arena is freed. Only a group that holds nothing of the kind is freed in one step. ‹12.2-20›
- There is no arena when the program can drop objects of the group in a loop while the group lives on, because their memory would not come back until the end. Those objects get another tier. ‹12.2-21›
- An object made in a turn of a loop and gone by the end of that turn does not go into an arena that lives longer than the turn. ‹12.2-22›
- An arena is freed when the function can no longer reach the group, at the latest at the end of the block whose variables hold it. ‹12.2-23›
- **Not in this version:** an arena for a group that leaves its function, such as a tree that a parser returns. Its objects get another tier. ‹12.2-24›

#### Changes the compiler makes by itself

To give more objects one owner, the compiler may change the program it compiles in four ways: ‹12.2-25›

- **Last use as a move:** when a variable is stored or returned and not used again, the object moves. ‹12.2-26›
- **No needless second name:** in `node b = a;`, when both are only used to look at the object, `b` adds no owner. ‹12.2-27›
- **Small functions built into their caller:** an object that such a function makes and returns may then never leave the caller. ‹12.2-28›
- **Reused variables split:** when a variable gets a new object, each object it held is judged on its own. ‹12.2-29›

It does so only when the program behaves exactly the same: ‹12.2-30›

- It never copies an object, never changes a data structure, such as an index in place of a reference, and never changes the order of actions that can be seen: output, writes, locks, calls that can fail. ‹12.2-31›
- Source files stay as they are; the changes exist only inside the compiler. ‹12.2-32›
- Error messages, panics and the memory report give the lines of the source file. ‹12.2-33›

### 12.3 Cycles

Objects that only point at each other never reach a count of zero. Such a dead cycle is freed by a **cycle pass**. ‹12.3-1›

- The compiler uses the class graph to mark cycle-capable types: classes that can reach themselves through fields. Only their objects are ever checked for cycles. A field that holds a function value leads to what the closures of exactly that function type captured, but for those that never leave the function that makes them, as one written in a call of `map` (section 12.2, One owner). With `rc` (section 12.7), which looks at no whole program, it leads to every class. ‹12.3-2›
- A cycle in an arena (section 12.2) is freed with the arena and needs no check. ‹12.3-3›
- An object of a cycle-capable type becomes a candidate when one of its references is dropped and its count stays above zero. The end of its `construct` alone does not make it one. ‹12.3-4›
- The pass starts from the candidates and uses trial deletion, as in Bacon–Rajan and Nim's ORC. It finds every dead cycle that a candidate belongs to or leads to, also one whose objects share an array, a map, a set or a function value. ‹12.3-5›
- It runs when the memory of the waiting candidates passes a limit, not when a number of candidates is reached, because a few large candidates can hold more than many small ones. It also runs when the program has asked for much memory since the last pass, because a small object may hold a large string or array. The thread that passes the limit does the work. ‹12.3-6›
- There is no check at the end of a scope. Between two passes dead cycles take memory, but a program cannot notice them in any other way. ‹12.3-7›
- The pass runs when waiting candidates take 16 MB, or when the program has asked for 64 MB since the last one. After a pass that followed many references the second limit is 512 bytes for each of them, and the first 128 bytes for each of those between objects that are still in use, when that is more, so that passes stay a small part of the work. `--cycle-pass` sets the first limit, which then stays (section 15.4). ‹12.3-8›
- **Threads:** a pass stops the other threads for a moment, so counts and fields stay as they are while it looks. A thread that waits counts as stopped; one that works stops at the start of a function or of a turn of a loop. When a thread does not stop within 20 milliseconds, as in a long call of a C function, the pass is given up and tried again later. ‹12.3-9›

### 12.4 Function behavior data

Each function carries one effect summary per parameter, saying what it may do with that argument. A parameter may have several effects at once. ‹12.4-1›

| Effect | Meaning for the caller |
| --- | --- |
| Read-only | Unchanged; the caller may free it after the call |
| Mutable | May be changed but not kept |
| Kept | May be stored in a field, a collection, static data or a function value |
| Moved to a thread | Ownership passes to another thread |
| Returned | It, or something reachable from it, may come back in the result |

- The analysis records “may” wherever it cannot prove “never”; “may” only sends the object to a later tier (section 12.2), so it is always safe. ‹12.4-2›
- Everything is compiled from source, so the data is always worked out and never read from a file: libraries of compiled PPL code, which would have carried it, were left out (section 15.10). ‹12.4-3›
- C functions must declare their effects (section 15.6). ‹12.4-4›

### 12.5 Back pointers

A pointer back to an owner, such as `?node parent;` in a tree, is an ordinary field and needs no annotation. It is a second reference to the owner, so such a structure goes in an arena when it stays in one function (section 12.2). Otherwise the owner is counted, and a cycle pass frees the structure (section 12.3). ‹12.5-1›

### 12.6 Threads

- `move` and `shared` tell the analysis exactly which data crosses threads. ‹12.6-1›
- Data borrowed by a thread is not counted, because the thread is waited for before the data can die; it can be freed right after the wait. ‹12.6-2›
- Only data that another thread can reach uses atomic counts: what a `shared` value, a channel, a thread's arguments or result, or static data in a program with threads can lead to. All other counts are plain, also in a program with threads. When the compiler cannot prove that no other thread reaches the data, its count is atomic. This needs the whole-program analysis, so with `rc` (section 12.7) every count is atomic in a program with threads. ‹12.6-3›

### 12.7 Memory managers

`--memory=<name>` picks how a program manages its memory. Every manager closes resources at the same points. A tracing collector is not offered. ‹12.7-1›

| Manager | What it does | Used for |
| --- | --- | --- |
| `rc` | Counts every object and runs the cycle pass; no whole-program analysis, so it compiles fastest | **Default** for normal and `--debug` builds |
| `tiered` | Uses the tiers of section 12.2 | **Default** for `--release` builds |
| `check` | Makes the decisions of `tiered`, and tests them while the program runs | Tests, as in `pplc test --memory=check` |

- With `check`, a freed object is marked and its memory is kept for a while instead of being used again. When the program uses a marked object, or when something outside a group still counts one of its objects as the group is freed, the program panics and names the line. Such a panic means a mistake in the compiler, not in the program. Programs run slower this way and take more memory. ‹12.7-2›
- `check` keeps the last 65,536 freed objects. A use of an object freed before those is not noticed. ‹12.7-3›
- `--memory-report` shows the tiers that `tiered` gives, whichever manager is chosen. ‹12.7-4›
- The choice of `rc` or `tiered` never changes what a program does, only when memory comes back. `check` changes nothing either, except for that panic. ‹12.7-5›

### 12.8 Where memory comes from

- Memory comes from `malloc`, or, in a C library, from the allocator that the C program gives it (section 15.6). ‹12.8-1›
- All values of a program get their memory through one place in the runtime, so where it comes from can change without a change to the compiler. Arenas take their large blocks from the same place. ‹12.8-2›
- PPL has no allocator of its own and does not ask the system for memory directly. `malloc` already does that, in large pieces. A program that wants another allocator can link or preload one that replaces `malloc`, with no change to its code. ‹12.8-3›

## 13. Static initialization and reflection

PPL runs no user code while compiling. The compiler folds constants, static initializers and static blocks run once when the program starts, and reflection works while the program runs, as in PHP. Startup takes a little longer in exchange for a simpler compiler, and setup code may use files, databases and the clock like any other code. ‹13-1›

### 13.1 Constants

- A `const` initializer must be a constant expression: literals, other constants, enum cases, operators applied to constant values, and record creation whose fields are all constant values. ‹13.1-1›
- A constant expression may not call a function or method, not even one that changes nothing, so the compiler needs no interpreter. That is also so for `__()`, whose text depends on the user's language (section 19.26); `static readonly` takes it. ‹13.1-2›
- Parameter default values (section 10.1), except `caller_place()` (section 10.9), and attribute arguments (section 4.8) follow the same rule. ‹13.1-3›
- Constants are placed in read-only memory. Writing to one is a compile error. ‹13.1-4›
- An array or map literal whose elements are all constant values is a constant expression too, so `const array<string> admins = ["ada", "bob"];` is allowed. ‹13.1-5›

#### Embedded files

```
@embed("/assets/icons/app.ico")      // `/` is the project directory
const bytes app_ico;

@embed("mail/welcome.txt")           // relative to this source file
const string welcome_text;

record site_config { string name; int max_upload_mb = 10; array<string> admins; }

@embed("/config/site.json")
const site_config config;            // decoded at build time

@embed("/assets/big.bin", max: 200 * 1024 * 1024)
const bytes big;
```

`@embed(path)` makes a constant of one file of the project, read when the program is built. ‹13.1-6›

- **Only on `const`,** and on a `const` with no initializer. On any other declaration it is a compile error. ‹13.1-7›
- **One file for each declaration.** There are no folders, globs or patterns, and a path that names a folder is a compile error. Folders of static files belong to the web server, such as Ocak's `static_root`. ‹13.1-8›
- **Paths.** A relative path starts from the folder of the source file that holds the declaration. A path that starts with `/` starts from the project directory, the folder of `project.ini`, and never from the system's root. `/` separates folders on every system. The path is a string literal, with no interpolation. ‹13.1-9›
- **Inside the project.** The file must lie inside the project directory: a `..` that leaves it, or a link whose target is outside it, is a compile error. ‹13.1-10›
- **The type decides how the file is read:** ‹13.1-11›
  - `bytes`: the file's bytes as they are. ‹13.1-12›
  - `string`: the file must be UTF-8; otherwise it is a compile error that names the file and the offset of the first bad byte. ‹13.1-13›
  - Any other type, such as a record, or an array or map of constant values: the file must end in `.json`, and it is decoded at build time by the typed JSON rules of `json.decode` (section 19). A missing field, a value of the wrong type or a bad value is a compile error that names the file, its line and the field. Field initializers give defaults, as at runtime. Another extension with such a type is a compile error, so no format is ever guessed. The decoded value must be one that a `const` may hold. ‹13.1-14›
- **A missing or unreadable file** is a compile error. ‹13.1-15›
- **Size.** A file over 64 MB is a compile error that names it and its size, and `max:`, a constant `int` of bytes, raises the limit for one declaration. For browser builds (ppl.js and `--target browser`) the limit is 2 MB, since every visitor downloads the data, and the error suggests fetching the file at runtime. `embed_max` in `project.ini` caps the total of a project's embedded files (section 15.5). ‹13.1-16›
- **Storage.** The data is in read-only memory, as any constant is. A file of 64 KB or more is linked in as it is, with `.incbin`, and once however many constants hold it; a smaller one is a literal in the generated C. A C compiler that is neither GCC nor Clang gets literals only. The compiler in Rust always writes literals. ‹13.1-17›
- **Rebuilds.** An embedded file is an input of the build, so changing it rebuilds what uses it. ‹13.1-18›
- **No secrets.** An embedded file is part of the compiled program or site library, and anyone who has that file can read it. Passwords and keys belong in the environment or in a file read at runtime. ‹13.1-19›

### 13.2 Static initialization

- Static property initializers, module variable initializers (section 15.3) and `static { … }` blocks are ordinary code. They run once at program start, before the start file's top-level statements, and may call any function, use resources and read the clock. ‹13.2-1›
- They run in dependency order: if one reads a static that another writes, directly or through a function it calls, the writer runs first. The compiler finds this with the same whole-program analysis it uses for memory (section 12.4). ‹13.2-2›
- A static initializer or block that calls into `std.reflect` runs after every one that does not, because reflection can reach any class. Within one class, initializers run in source order. ‹13.2-3›
- A dependency cycle between static initializers is a compile error that lists the cycle. Import cycles between modules are allowed. ‹13.2-4›
- An error inside a static initializer must be handled there, with `is`, `if (x is)` or `??`; `try` is a compile error in that position. A panic during static initialization exits with `101` before the start file runs (section 8.5). ‹13.2-5›
- Static initialization runs on the main thread. A thread spawned there follows the joining rule (section 11.3) inside its block. ‹13.2-6›
- Data held by a `static readonly` property may not be changed after initialization; writing to it is a compile error. Static resources close at program exit in reverse order of creation (section 9.6), and those of a C library when the C program ends it (section 15.6). ‹13.2-7›

### 13.3 Reflection

Code can list classes, records, functions and their members at run time, read their attributes and turn a matching function into a typed function value, so a framework can scan the program when it starts. ‹13.3-1›

```
attribute record route { string path; string method = "GET"; }
interface handler(request req, connection db): response;

class route_entry {
    construct(public readonly route where, public readonly handler run) {}
}

abstract class controller {
    static readonly array<route_entry> routes = controller.collect();

    static fn collect(): array<route_entry> {
        array<route_entry> found = [];
        foreach (reflect.subclasses(controller) as cls) {
            foreach (cls.methods() as m) {
                ?route r = m.attribute(route);
                if (r is null) { continue; }
                ?handler run = m.function<handler>();
                if (run is null) { continue; }     // signature does not match handler
                found.push(new route_entry(r, run));
            }
        }
        return found;
    }
}
```

Reflection lives in the `std.reflect` module, with these entries: ‹13.3-2›

| Call | Returns |
| --- | --- |
| `reflect.classes()`, `reflect.records()` | Every class or record in the program, as `array<type_info>` |
| `reflect.subclasses(type<T>)` | Classes that extend `T`, directly or not |
| `reflect.implementors(type<I>)` | Classes that implement interface `I` |
| `reflect.of(type<T>)` | The `type_info` of one class or record |
| `info.name`, `info.kind`, `info.parent`, `info.interfaces` | Name, `class` or `record`, parent and interfaces |
| `info.fields()`, `info.static_fields()`, `info.methods()` | Member lists, each entry with `name`, `type` and modifiers; a method's `params` say which one is variadic, each a `param_info` with `name`, `type_name` and `variadic`; a field's entry also gives its write visibility, which is its read visibility when it has no `private(set)` or `protected(set)` (section 9.2) |
| `field.get(obj)`, `field.get_static()` | A field's current value, as a union of its possible types |
| `info.type` | The `type<T>` value, usable with `new` for a class |
| `reflect.functions()` | Every top-level function, as `array<fn_info>` |
| `reflect.edition()` | The edition the program's start project names, such as `2027` (section 1.4) |
| `m.function<I>()` | For a static method or top-level function, a value of function interface `I` if its signature matches `I`, otherwise `null`, as `?I` |
| `x.attributes(type<A>)` | Every `A` attribute on a type, function or member, in source order, as `array<A>` |
| `x.attribute(type<A>)` | The first `A` attribute, or `null`, as `?A` |

- Reflection never calls code with unchecked arguments. `function<I>()` is the only way to get something callable, and it checks the signature against `I` first, so every call through the result is type-checked. ‹13.3-3›
- Attribute values are constants (section 13.1), stored in read-only memory and returned without being rebuilt. ‹13.3-4›
- Members that DSL blocks generate (section 14.5) are listed like written members. Extensions are not (section 10.8). ‹13.3-5›
- A program has reflection data only when it uses `std.reflect`. Then it has that of its classes, records, functions and attributes. ‹13.3-6›
- The lists that `reflect.classes()`, `reflect.subclasses()` and the other calls return are built on first use and kept, so a program that never reflects pays nothing at startup. ‹13.3-7›

## 14. DSL blocks and the plugin protocol

A DSL block reaches its plugin exactly as written, with no interpolation and no escaping. The plugin is an executable that turns the block into ordinary PPL code, which the compiler then type-checks like any other code.

PPL comes with seven DSLs: `txt` (built into the compiler, section 14.6), `regex`, `shell`, `sql`, `html`, `ui` and `css`, each described in its own section from 14.13 to 14.19 (`dsl.md` and `ui.md`). The sections here say how a block is written and what it is in a program; the protocol for plugins starts at section 14.7.

### 14.1 Syntax

```
auto query = <:sql select * from users where status='active' :>;

string status = "active";
auto s1 = <:sql:prep select * from users where status=:status :>;
```

| Form | Text passed to the plugin |
| --- | --- |
| `<:name text :>` | Everything up to the first `:>` |
| `<:name [ text ]:>` | Everything between `[` and the first `]:>` |
| `<:name {{ text }}:>` | Everything between `{{` and the first `}}:>` |

- `name` picks the plugin. With no name, as in `<: text :>`, the block is a `txt` block (section 14.6). Modes follow the name, each written `:mode`, as in `<:sql:prep` or `<:sql:prep:reporting`, and are passed to the plugin in the order written. ‹14.1-1›
- Names and modes are lowercase letters, digits and `_`, starting with a letter. One whitespace character after the name or the last mode separates it from the text and is not passed. ‹14.1-2›
- **Several modes:** each mode may appear once on a block, in any order. The plugin says in `hello` which modes combine with others and which one sets the block's type (sections 14.8 and 14.9). ‹14.1-3›
- The text is never changed: no interpolation, no escapes, no trimming except the separator above. ‹14.1-4›
- A block may span lines. ‹14.1-5›

**Text from a file: `src`.** ‹14.1-6›

```
auto page  = <:html:src /assets/xyz.html :>;            // `/` is the project directory
auto card  = <:html:src xyz.html :>;                    // next to this source file
string s   = <:html:string:src /mail/welcome.html :>;   // beside the plugin's own modes
auto query = <:sql:prep:src /queries/report.sql :>;     // in every DSL
```

- `src` is a mode that the compiler handles itself, for every DSL. With it, the block's text is the path of a file, and the file's contents are the block's text. The lexer is unchanged: the path is the text after the separating whitespace, and for `src` only, the spaces around it are trimmed. The path is used as written, with no interpolation. ‹14.1-7›
- **Paths** follow the rules of `@embed` (section 13.1): a relative path starts from the folder of the source file that holds the block, and a path that starts with `/` from the project directory. The file must lie inside the project, with no `..` or link that leads out of it. A folder is an error, and `/` separates folders on every system. ‹14.1-8›
- **The compiler reads the file,** checks that it is UTF-8, and gives its contents to the plugin's `expand` exactly as if they were written in the block, with the block's other modes in the order written; `src` itself is not passed (section 14.8). Plugins need no change and never read the file themselves. ‹14.1-9›
- **A missing or unreadable file** is a compile error that names the path. The size limits of `@embed` apply, 64 MB and 2 MB in browser builds. ‹14.1-10›
- The block's text is only the path: `src` does not mix with text written in the block. ‹14.1-11›
- `src` is reserved: a plugin may not list a mode of that name in `hello` (section 14.8). ‹14.1-12›

### 14.2 Value position

A block used as an expression is in value position. The plugin returns one PPL expression, and the block has the type its mode declares (section 14.9). ‹14.2-1›

### 14.3 Variables inside blocks

A block refers to program variables in its own way, such as `:status` in SQL. The plugin writes PPL code that uses them, so the compiler still checks that `status` exists and has a usable type. ‹14.3-1›

The text of a `src` block (section 14.1) refers to them the same way, and the names resolve where the block stands, not in the file. ‹14.3-2›

### 14.4 Setting plugins up

```
pplc -dsl:sql /path/sqltranspiler -dsl:html /path/htmltranspiler sample.ppl
```

```
[dsl]
sql = tools/sqltranspiler
html = tools/htmltranspiler

[sql]                             ; settings for the plugin `sql`
dialect = mysql
db = sql
```

- A plugin is named on the command line or in the `[dsl]` section of `project.ini`, or it is installed. No others ever run, and an installed one runs only when a file has a block of its DSL. ‹14.4-1›
- **Installed plugins** need no line in `project.ini`. The plugin of a DSL is the program with its name in `<prefix>/libexec/pplc/dsl`, where `pplc` is `<prefix>/bin/pplc`, with links followed; or else in `~/.local/libexec/pplc/dsl`, for the user's own. So with `/usr/local/bin/pplc`, the plugin of `<:css` blocks is `/usr/local/libexec/pplc/dsl/css`. They stand in `libexec` because `pplc` starts them and people do not. ‹14.4-2›
- **Order:** the command line, `project.ini`, beside `pplc`, the user's folder. A named plugin that is not there is an error; the installed one does not take its place. An installed plugin takes its settings from `project.ini` and `--dsl-set` like any other. ‹14.4-3›
- A `pplc` that is not in a folder named `bin` has no plugins beside it. One in, say, `/tmp/x` would otherwise take programs from `/tmp/libexec`, where anyone can put them. A restricted build (section 15.11) takes no installed plugin; the host names each one. ‹14.4-4›
- `pplc plugins [<project>]` lists the plugins that a project names and the installed ones, with where each is. It runs none of them. ‹14.4-5›
- **Plugins that come with pplc** are `css`, `html`, `regex`, `shell`, `sql` and `ui`; `tools/install.sh` builds and installs them together with `pplc`. It puts `ppl-sqlite`, `ppl-mysql` and `ppl-pgsql` (section 14.16) beside `pplc` too. They belong to the `pplc` they were built with, because they know its library. Every program that `pplc` makes for an ELF system holds the build number of that `pplc`, in the section `.comment`, and `pplc --version` shows its own. When one of these five has another number, the first block it answers gets a warning that says to build it again. ‹14.4-6›
- **Files that a plugin reads:** the plugin says which they are when it answers `hello` (section 14.8), mostly by its settings. The compiler reads no setting for that, and the language server asks the plugin again when one of the files changes. ‹14.4-7›
- `generate` in the section of a plugin picks its generate parameter when it has several (section 14.12). ‹14.4-8›
- **Settings:** a section with the name of a plugin, such as `[sql]`, holds its settings, for an installed plugin too. The compiler passes them on in `hello` and does not know what they mean, so one plugin can serve projects that differ, such as a MySQL project and a PostgreSQL one. `[dsl]` has only the paths of plugins. The compiler's own sections, `project`, `build`, `dsl` and `dependencies`, cannot be names of plugins, and settings for a plugin that is not there are an error. `--dsl-set name.key=value` on the command line sets one or overrides it. A plugin never gets command-line arguments. ‹14.4-9›
- Setting values are passed as strings, and the option is spelled `--dsl-set`. ‹14.4-10›
- A plugin's path in `project.ini` is relative to the project directory, and one on the command line to the current directory. The command line wins over `project.ini`, for each plugin and each setting on its own. The options stand before or after the command; with `pplc run` they stand before the file, because what comes after it belongs to the program. ‹14.4-11›
- In `project.ini` a `;` with a space or tab before it starts a comment, as in the example above. ‹14.4-12›

### 14.5 Members from a DSL block

A block can stand inside a class or record body after `use`, as PHP uses `use` to pull in a trait's members. The plugin then returns members, and your own members sit beside them. Of the plugins that come with PPL, `ui` and `html` make members. ‹14.5-1›

```
class userform extends form {
    use <:html
        <form>
        <input type=text name=aaa>
        <input type=text name=bbb>
        </form>
    :>;
    // the plugin generates:
    //   public input aaa = new input();
    //   public input bbb = new input();
    //   init { this.nodes.append(this.aaa); this.nodes.append(this.bbb); }

    construct(string action) { this.action = action; }
    fn validate(): !void { … }
}
```

- **What the class has:** the request also has `has`, the fields, the parameters of the constructor that are fields, and the methods that are written in the class, each with its `name` and its `type` as written (`fn` for a method, and for `construct`). So a plugin makes only what is missing. ‹14.5-2›
- **Position:** the `expand` request says `members` for a block after `use` and `value` for a block used as an expression, so one plugin can return either form. A plugin lists the positions it supports in `hello` (section 14.8). ‹14.5-3›
- The plugin returns members only: fields, methods and `init` blocks. The class name and `extends` stay in the source, so go to definition and rename keep working. ‹14.5-4›
- A generated member with the same name as a written one is a compile error that points at both. ‹14.5-5›
- A class or record may `use` several blocks. In a record, a plugin may only generate primitive and record fields. ‹14.5-6›
- Generated `init` blocks run in their place in the body (section 9.3). ‹14.5-7›
- When the plugin fails, only its own errors are shown: a member that the class does not have is no error then, since it may be one of the missing ones. ‹14.5-8›

### 14.6 The built-in txt block

```
string note = <:txt
long text "hello world!' 'nice'
:>;
```

- `txt` is handled by the compiler itself, with no executable, and becomes a plain `string` with quotes kept as written. It replaces heredoc and nowdoc. ‹14.6-1›
- The newline right after `<:txt` and the one right before `:>` are dropped, so the string holds only the lines between them. With the `[ … ]:>` and `{{ … }}:>` forms, a newline right after `[` or `{{` is dropped the same way. ‹14.6-2›
- **Indentation:** when the closing `:>` stands on a line of its own, the spaces before it are taken off the start of every line, so a block can be indented with the code around it. A line that does not start with those spaces is a compile error, unless it holds only spaces. When `:>` follows text on the same line, nothing is taken off. A block without lines, whose `:>` comes on the line after `<:txt`, is `""`. ‹14.6-3›
- `<:txt:src path :>` (section 14.1) is the file's text as it is: no newline is dropped and no indentation is taken off. `src` is the only mode a `txt` block takes. ‹14.6-4›

```
fn schema(): string {
    return <:txt
        create table users (
            id integer primary key
        )
        :>;                          // "create table users (\n    id integer primary key\n)"
}
```

- **Short form:** `<: … :>` is the same block as `<:txt … :>`, and so are `<: [ … ]:>` and `<: {{ … }}:>`. `<:` must be followed by a space, a tab or a newline; `pplc fmt` keeps whichever form was written. ‹14.6-5›

```
string greeting = <: hello :>;        // "hello "
string body = <:
    two lines
    of text
    :>;                              // "two lines\nof text"
```

- **One line:** `<:txt hello :>` holds `hello ` with its last space, since block text is never trimmed (section 14.1). ‹14.6-6›
- **Formatting:** `pplc fmt` writes a block whose `:>` stands alone with its lines and `:>` one level in from the code around it. Its value does not change. ‹14.6-7›
- `txt` takes no mode but `src` and is valid only in value position. ‹14.6-8›

## 15. Program structure and toolchain

A file is a module, a folder is a namespace, and a project is a folder with a `project.ini`. One compiler binary, `pplc`, builds, runs, tests, formats, documents and serves the language server; `pplc run` runs a start file like a script.

### 15.1 Modules and imports

```
namespace app.models;              // optional; defaults to the folder path

import std.json;
import app.db.{connection, query};
import vendor.mail.smtp as smtp;
```

- A module's namespace is its folder path from the project root, unless it declares `namespace`. ‹15.1-1›
- `import a.b;` makes module `b` reachable as `b`. `import a.b.{x, y};` brings in names directly, and `import a.b.{x as z};` brings in `x` under the name `z`, for a name that is already taken in this file. `import a.b as c;` renames the module. ‹15.1-2›
- Imports come before all other declarations in a file. ‹15.1-3›
- Import cycles between modules are allowed; static initializer cycles are not (section 13.2). ‹15.1-4›

### 15.2 Visibility

- Top-level declarations are visible everywhere in their project. `public` exports them to other projects. ‹15.2-1›
- Class members use `public`, `protected` and `private`, and are public by default. ‹15.2-2›
- **A library** (section 15.13) has names of its own: its files name its modules without its name, a program names them behind it, as `mail.smtp`, and what is not `public` cannot be named from outside. Two modules of one name in a program and a library are two modules. ‹15.2-3›

### 15.3 The start file

- Only the start file may contain top-level statements; every other file holds declarations only. Top-level statements run in order. ‹15.3-1›
- The start file is given on the command line or in `project.ini`. ‹15.3-2›
- `std.process.args()` returns the command-line arguments as `array<string>`, with the program's name first, as in PHP's `argv`. ‹15.3-3›
- `return n;` at top level ends the program with exit code `n`. An error passed up by a top-level `try` prints its message and exits with `1`. Reaching the end exits with `0`. A panic exits with `101` (section 8.5). ‹15.3-4›
- The system keeps only the low 8 bits of `n`, so an `n` such as 256, which would look like success, exits with `1`. The same holds for `process.exit`. ‹15.3-5›
- When what `echo` wrote could not all be written, for example because the disk is full, the program says so on standard error as it ends, and an exit code of `0` becomes `1`. When the reader of a pipe is gone, the program ends at its next write, as the system's own programs do, unless it was started with SIGPIPE ignored. ‹15.3-6›
- Top-level variables are local to the start file's top-level scope; they are not globals. ‹15.3-7›
- **Module variables:** any file may declare `static T name = init;` at top level, as in `static int requests = 0;`. It is one variable for the whole program, like a static class property: its initializer runs once at program start with the other static initializers (section 13.2), and within one file module variables are set in source order. `static readonly` makes it read-only after its initializer, as for static properties. Its own file uses the bare name; other files write `counter.requests` or import it with `import util.counter.{requests};`, and both can read and assign it. It is a declaration, so it is allowed outside the start file, and it follows the visibility of section 15.2. ‹15.3-8›

  ```
  // util/counter.ppl
  static int requests = 0;
  static readonly set<string> methods = set("GET", "POST");

  fn bump() { requests += 1; }
  ```

- A module variable needs an initializer unless its type holds `null` or `undefined`, or is an atomic (section 11.6), it cannot be used in a constant expression, and there is no top-level `static { … }` block. ‹15.3-9›

## 16. Grammar summary

This summary uses EBNF (section 1.2). It covers the structure of the language; the sections above give the rules a parser alone cannot check. `IDENT`, `INT`, `FLOAT`, `STRING`, `BYTES`, `DURATION` and `DSL_BLOCK` are tokens from section 2.

```
(* Files *)
file          = [ namespace_decl ] [ "unsafe" ";" ] { import_decl } { top_item } ;
namespace_decl= "namespace" qualified ";" ;
import_decl   = "import" qualified [ "." "{" import_name { "," import_name } "}" ] [ "as" IDENT ] ";" ;
import_name   = IDENT [ "as" IDENT ] ;
top_item      = { annotation } [ "public" ] declaration
              | test_decl
              | statement ;                    (* statements: start file only *)
qualified     = IDENT { "." IDENT } ;
wrapping      = "@" "wrapping" ( block | statement ) ;
annotation    = "@" qualified [ "(" [ field_inits ] ")"
                              | "(" STRING [ "," field_inits ] ")"             (* @embed only *)
                              | "(" ( "this" | IDENT ) { "," IDENT } ")"       (* @holds only *)
                              | "(" expr { "," expr } ")" ] ;                  (* @rule.range, @rule.length and @rule.check only *)

(* Declarations *)
declaration   = var_decl | module_var | const_decl | [ "export" "c" ] fn_decl | record_decl | class_decl
              | resource_decl | interface_decl | fn_interface | enum_decl
              | type_alias | extern_block | extend_decl ;
extend_decl   = "extend" [ type_params ] type "{" { method } "}" ;
var_decl      = [ "shared" ] ( type | "auto" ) IDENT [ "=" expr ] ";" ;
module_var    = "static" [ "readonly" ] type IDENT [ "=" expr ] ";" ;
const_decl    = "const" type IDENT [ "=" expr ] ";" ;   (* no value only after @embed *)
fn_decl       = "fn" IDENT [ type_params ] "(" [ params ] ")" [ ":" type ] block ;
params        = param { "," param } ;
param         = { modifier } type [ "..." ] IDENT [ "=" expr ] ;   (* "..." on the last one only, never with "=" *)
type_params   = "<" type_param { "," type_param } ">" ;
type_param    = IDENT [ "is" type ] ;
record_decl   = [ "error" | "attribute" ] "record" IDENT [ type_params ] "{" { record_member } "}" ;
record_member = { annotation } ( field | method ) | use_block ;
class_decl    = { "abstract" | "final" | "shared" } "class" IDENT [ type_params ]
                [ "extends" type ] [ "implements" type { "," type } ]
                "{" { class_member } "}" ;
class_member  = { annotation } { modifier }
                ( field | construct | method | init_block | static_block | const_decl )
              | use_block ;
resource_decl = [ "abstract" ] "resource" IDENT [ "extends" type ] [ "implements" type { "," type } ]
                "{" { class_member | destructor } "}" ;
field         = type IDENT [ "=" expr ] ";" ;
construct     = "construct" "(" [ ctor_params ] ")" [ ":" type ] block ;   (* ": !void", resources only *)
ctor_params   = ctor_param { "," ctor_param } ;
ctor_param    = [ visibility ] [ set_visibility ] [ "readonly" ] param ;   (* constructor promotion *)
method        = fn_decl | "fn" IDENT "(" [ params ] ")" [ ":" type ] ";" ;
init_block    = "init" block ;
static_block  = "static" block ;
destructor    = "destruct" block ;
use_block     = "use" DSL_BLOCK ";" ;
interface_decl= "interface" IDENT [ type_params ] "{" { method } "}" ;
fn_interface  = "interface" IDENT "(" [ params ] ")" [ ":" type ] ";" ;
enum_decl     = "enum" IDENT [ ":" type ] "{" enum_case { enum_case } "}" ;
enum_case     = IDENT [ "=" expr ] ";" ;
type_alias    = "type" IDENT "=" type ";" ;
extern_block  = "extern" "c" [ "library" STRING ] [ "header" STRING ]
                "{" { [ "noresource" ] "fn" IDENT "(" [ params ] ")" [ ":" type ] ";" } "}" ;
test_decl     = "test" STRING block ;
modifier      = visibility | set_visibility | "static" | "readonly" | "abstract" | "final"
              | "shared" | "move" | "mutates" | "out" | "keeps" ;
visibility    = "public" | "protected" | "private" ;
set_visibility= ( "private" | "protected" ) "(" "set" ")" ;   (* class properties only *)

(* Types *)
type          = union_type ;
union_type    = prefixed_type { "|" prefixed_type } ;
prefixed_type = [ "?" | "??" | "!" | "~" ] base_type ;
base_type     = qualified [ "<" type { "," type } ">" ] [ "[" ( INT | qualified ) "]" ]
              | "(" type ")"
              | "fn" "(" [ type { "," type } ] ")" ":" type
              | "null" | "undefined" | "error" | "void" ;

(* Statements *)
block         = "{" { statement } "}" ;
statement     = var_decl | const_decl | block | wrapping | if_stmt | while_stmt | do_stmt
              | for_stmt | foreach_stmt | arms_expr | lock_stmt | select_stmt
              | "return" [ expr ] ";" | "break" [ INT ] ";" | "continue" [ INT ] ";"
              | "echo" expr { "," expr } ";" | "discard" expr ";"
              | "wait" expr { "," expr } ";" | "close" IDENT ";"
              | assignment ";" | expr ";" ;
assignment    = place assign_op expr ;
assign_op     = "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "**="
              | "&=" | "|=" | "^=" | "<<=" | ">>=" ;
if_stmt       = arms_expr | "if" "(" expr ")" block
                { ( "elseif" | "else" "if" ) "(" expr ")" block } [ "else" block ] ;
while_stmt    = "while" "(" expr ")" block ;
do_stmt       = "do" block "while" "(" expr ")" ";" ;
for_stmt      = "for" "(" [ for_init ] ";" [ expr ] ";" [ assignment | expr ] ")" block ;
for_init      = ( type | "auto" ) IDENT "=" expr | assignment ;
foreach_stmt  = "foreach" "(" expr "as" IDENT [ "=>" IDENT ] ")" block ;
lock_stmt     = lock_head block ;
lock_head     = "lock" [ "nowait" | "wait" unary ] [ "read" ]
                ( place | "(" place { "," place } ")" ) ;
select_stmt   = "select" "{" { select_arm } "}" ;
select_arm    = ( [ "if" "(" expr ")" ] ( ( type | "auto" ) IDENT "=" postfix | postfix )
                | "timeout" expr | "default" ) ":" statement ;

(* Expressions, loosest first; see the table in section 5.1 *)
expr          = ternary ;
ternary       = coalesce [ "?" expr ":" expr ] ;
coalesce      = or_expr [ "??" coalesce ] ;
or_expr       = and_expr { "||" and_expr } ;
and_expr      = eq_expr { "&&" eq_expr } ;
eq_expr       = rel_expr [ ( "==" | "!=" | "<=>" ) rel_expr ] ;
rel_expr      = bor_expr [ ( "<" | "<=" | ">" | ">=" ) bor_expr | "is" type ] ;
bor_expr      = bxor_expr { "|" bxor_expr } ;
bxor_expr     = band_expr { "^" band_expr } ;
band_expr     = shift_expr { "&" shift_expr } ;
shift_expr    = add_expr { ( "<<" | ">>" ) add_expr } ;
add_expr      = mul_expr { ( "+" | "-" ) mul_expr } ;
mul_expr      = unary { ( "*" | "/" | "%" ) unary } ;
unary         = ( "!" | "~" | "-" | "+" | "++" | "--" | "wait" ) unary
              | "try" unary [ "wrap" unary | "as" postfix ]
              | "spawn" ( postfix | block [ "using" captures ] )
              | power ;
power         = postfix [ "**" unary ] ;
bound         = [ "^" ] expr ;                 (* a slice's position; ^ counts from the end *)
postfix       = primary { "." IDENT | "?." IDENT | "(" [ args ] ")" | "[" expr [ "," expr ] "]"
                        | "[" [ bound ] ".." [ bound ] "]"
                        | "with" "{" field_inits "}" | "++" | "--" } ;
primary       = literal | IDENT | "this" | "parent" | "(" expr ")"
              | "new" postfix
              | array_lit | map_lit | closure | arms_expr
              | lock_head block                (* lock nowait or lock wait, as a value *)
              | DSL_BLOCK ;
args          = arg { "," arg } ;
arg           = [ IDENT ":" ] ( [ "move" ] expr | base_type )   (* a type as a value, section 3.9 *)
              | "..." expr ;                   (* spread into a variadic parameter *)
field_inits   = IDENT ":" expr { "," IDENT ":" expr } ;
captures      = "(" IDENT { "," IDENT } ")" ;
closure       = "fn" "(" [ params ] ")" [ ":" type ]
                ( "=>" expr | block [ "using" captures ] ) ;
arms_expr     = "if" [ "(" rel_operand "==" ")"
                     | "(" [ IDENT "=" ] rel_operand "is" ")" ] "{" { arm } "}" ;
rel_operand   = bor_expr ;
arm           = ( "default" | arm_label { "," arm_label } ) ":" ( arm_value | arm_stmt ) ;
arm_label     = type | expr ;                  (* types after "is", else values *)
arm_value     = ( expr | "{" expr "}" ) [ ";" ] ;  (* ";" optional in the last arm *)
arm_stmt      = statement [ ";" ] ;
array_lit     = "[" [ expr { "," expr } [ "," ] ] "]" ;
map_lit       = "[" expr "=>" expr { "," expr "=>" expr } [ "," ] "]" ;
literal       = INT | FLOAT | STRING | BYTES | DURATION | "true" | "false" | "null" | "undefined" ;
place         = IDENT { "." IDENT | "[" expr [ "," expr ] "]" } | "this" { "." IDENT | "[" expr [ "," expr ] "]" } ;
```

Where the grammar alone is ambiguous, these rules decide. An `arm` is an `arm_value` when the `if` is used as a value, and an `arm_stmt` otherwise. The `;` after the last statement of an arm's block may be left out. A statement that ends with an `if` used as a value needs no `;`. A `<` after a name starts type arguments only in a type position or directly before `(` in a call such as `channel<job>(…)`.
