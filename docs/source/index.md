# Phyre, a language that asks before it breaks

:::lead

PPL, the Phyre Programming Language, reads like PHP and compiles to one native program. Its compiler refuses code that forgets a missing value, drops an error, misspells a column in SQL or shares data between threads without a lock.

:::

:::first

```ppl
//! run in shop
import std.fs;
import std.sql;
import std.sql.sqlite;
import shop.ddl;
import shop.rows;

sqlite.database db = try sqlite.open(":memory:");
try db.exec(try fs.read_text("sql/shop.sql"));
discard try db.insert(ddl.users, rows.users(name: "Ada", email: "ada@example.org"));
discard try db.insert(ddl.users, rows.users(name: "Bora", city: "Ankara"));
//---
string city = "Izmir";
foreach (try db.fetch_all(<:sql select name, email from users where city = :city :>) as u) {
    echo u.name, ": ", u.email ?? "no address", "\n";
}
```

Before this ran, the compiler had read the SQL. It knew that `users` has those columns, that `email` may be missing, and that `:city` is a text. The `?? "no address"` is not good manners; without it the program does not compile.

:::

## Why another language?

Most mistakes that reach users are small. Somebody forgot that a search can find nothing. An error came back and nobody looked. A column was renamed, but not in the one query that runs at the end of the month. None of these is hard to see once you look at the right line. The trouble is that nothing makes you look.

Languages that do make you look usually ask for something in return: a new way of thinking about memory, a lot of signs, or a lot of words. PPL is an attempt to have the checks and keep the simplicity. If you know PHP, JavaScript or Java, you can read all the code on this page.

## Three ways to find a mistake

What matters about a mistake is when you hear of it.

- **Compile time error.** The program is not built. You see the mistake at your desk, with the line, before anybody has used the program.
- **Runtime error.** The program is built and runs, and stops or throws when it comes to that line with the wrong value. If your tests never do that, a user will.
- **No error.** The program goes on with a wrong result. This is the worst of the three, because you find out last.

PPL moves mistakes up this list, to compile time wherever that can be done. What follows are eight small ones, one long query, and one program without a mistake. Where two programs stand side by side, they make the same mistake, first in another language and then in PPL, and above each result it says which of the three it is. Every program here was run, and the messages are the real ones.

## Something that is not there

A search may find nothing. In Python, as in many languages, that is a runtime error: you learn of it when a search finds nothing for the first time. In PPL it is a compile time error.

:::compare

```python
users = {1: "Ada"}

def find(id):
    return users.get(id)

print(find(2).upper())
```

```out-runtime
AttributeError: 'NoneType' object has no attribute 'upper'
```

```ppl
//! error
map<int, string> users = [1 => "Ada"];

fn find(map<int, string> users, int id): ?string {
    return users.has(id) ? users[id] : null;
}

echo find(users, 2).upper(), "\n";
```

:::

`?string` means a string or nothing. Until you have said what happens when it is nothing, it is not a string.

## An error that nobody looked at

In Go an error is a value too, which is a good idea. But when you leave it lying there, there is no error at all: the file was not removed, and the program says that it was. In PPL this is a compile time error.

:::compare

```go
package main

import (
	"fmt"
	"os"
)

func main() {
	os.Remove("/no/such/file")
	fmt.Println("removed")
}
```

```out-silent
removed
```

```ppl
//! error
import std.fs;

fs.remove("/no/such/file");
echo "removed\n";
```

:::

The message names the ways out. To pass the error on takes one word, `try`. To ignore it takes one too, `discard`, and then whoever reads the code can see that it was meant.

## A misspelled column

To most languages SQL is a text like any other, so this is a runtime error, and it waits until the line runs. In PPL it is a compile time error, like a wrong name anywhere else.

:::compare

```php
$db = new PDO("sqlite::memory:");
$db->exec("create table users (id integer primary key, name text)");

$q = $db->prepare("select nmae from users where id = ?");
```

```out-runtime
PDOException: SQLSTATE[HY000]: General error: 1 no such column: nmae
```

```ppl
//! error in shop
import std.sql;

fn name_of(sql.connection db, int id): !string {
    return try db.get(<:sql select nmae from users where id = :id :>);
}
```

:::

The block `<:sql … :>` is not a string. A plugin of the compiler reads it, checks it against the tables in your `.sql` files, and gives the rows a type. (If the real database has other tables than those files, that is still a runtime error.) A value such as `:id` can never become part of the SQL, so there is no injection to think about either. The [chapter on SQL](tutorial/10-sql.html) shows conditions, lists and joins that are only there when they are needed.

## Conditions with and, or, and a part that comes and goes

Queries get long in real programs. This one finds the orders that somebody should look at: new ones that are large, **or** that come from another city without an e-mail address. And when something is in the search field, the name **or** the address has to match it.

:::first

```ppl
//! run in shop
import std.fs;
import std.sql;
import std.sql.sqlite;
import std.time;

sqlite.database db = try sqlite.open(":memory:");
try db.exec(try fs.read_text("sql/shop.sql"));
try db.exec("insert into users (name, email, city) values ('Ada', 'ada@example.org', 'Izmir'), ('Bora', null, 'Ankara'), ('Cem', null, 'Izmir'), ('Derya', 'derya@example.org', 'Bursa')");
try db.exec("insert into orders (user_id, total, placed) values (1, 900, '2026-12-20'), (2, 40, '2026-12-22'), (3, 30, '2026-12-23'), (4, 700, '2026-12-24'), (2, 25, '2025-01-05')");
//---
fn to_check(sql.connection db, time.date since, decimal large, ?string text): !void {
    auto orders = try db.fetch_all(<:sql
        select u.name, o.total
        from orders o
        join users u on u.id = o.user_id
        where o.placed >= :since
          and (o.total >= :large or (u.email is null and u.city <> 'Izmir'))
          %if (text is string) { and (u.name like :text or u.email like :text) }
        order by o.total desc
    :>);
    foreach (orders as o) {
        echo o.name, " ", o.total, "\n";
    }
}

time.date december = try time.parse_date("2026-12-01");
try to_check(db, december, 500d, null);
```

:::

For this, other languages have query builders: libraries that make the SQL out of calls. Here is the same function with four that many people use. They were all run too, and write the same three lines.

:::compare

```php
//! file others/query.php Laravel
```

```python
//! file others/query.py SQLAlchemy
```

:::

:::compare

```go
//! file others/query.go GORM
```

```rust
//! file others/query.rs Diesel
```

:::

In a builder every "or" needs a group of its own, as a function, a call in a call or a chain. In SQL it is a pair of parentheses. Apart from the `%if`, the query is the SQL that the database gets, and not calls that turn into it.

Now write `emial` for `email` in the last condition, the one that is only there when somebody searches:

| | When you hear of it | What it says |
| --- | --- | --- |
| Laravel | **Runtime error**, at the first search | `no such column: u.emial` |
| SQLAlchemy | **Runtime error**, at the first search | `AttributeError: emial` |
| GORM | **Runtime error**, at the first search | `no such column: u.emial` |
| Diesel | **Compile time error** | ``cannot find value `emial` in module `users` `` |
| `<:sql` in PPL | **Compile time error** | ``table `u` has no column `emial`; did you mean `email`?`` |

The first three work as long as nobody uses the search field, so a test without a search finds nothing. Diesel finds the mistake as PPL does. It reads Rust and not SQL, so each table is described to it in Rust as well. PPL checks the query once for each way that the conditions can go:

:::first

```ppl
//! error in shop
import std.sql;

fn search(sql.connection db, string city, ?string text): !void {
    discard try db.fetch_all(<:sql
        select name from users
        where city = :city
        %if (text is string) { and (name like :text or emial like :text) }
    :>);
}
```

:::

The other mistake is in the parentheses. Forget those around the first "or", and old orders come back too. It is right SQL, only not what was meant. With the group forgotten in the Laravel version there is **no error**, and nothing is said. PPL has a warning:

:::first

```ppl
//! warning in shop
import std.sql;
import std.time;

fn to_check(sql.connection db, time.date since, decimal large): !void {
    discard try db.fetch_all(<:sql
        select id from orders
        where placed >= :since and total >= :large or user_id = 1
    :>);
}
```

:::

With parentheses around either part the warning is gone, and whoever reads the query knows which of the two was meant.

## A list that changes behind your back

In Python, `b = a` gives the same list a second name. Nobody wanted three guests here, and there is no error. In PPL `b = a` gives you a list of your own, so the mistake cannot be made.

:::compare

```python
guests = ["Ada", "Bora"]
invited = guests
invited.append("Cem")

print(len(guests))
```

```out-silent
3
```

```ppl
//! run
array<string> guests = ["Ada", "Bora"];
array<string> invited = guests;
invited.push("Cem");

echo guests.length, "\n";
```

:::

Strings, arrays, maps and records are values, as numbers are. Nothing is copied until one of them is changed, so this costs little. Objects of classes are still shared, as you would expect.

## A number that is too large

A counter that goes past its largest number becomes negative in Go, and there is no error. C and Java do the same or worse. This one is a runtime error in PPL too: a compiler cannot know how far every number will go. But it is an error, and not a wrong number.

:::compare

```go
package main

import "fmt"

func main() {
	var seats int32 = 2147483647
	seats++
	fmt.Println(seats)
}
```

```out-silent
-2147483648
```

```ppl
//! panic
int32 seats = 2147483647;
seats++;
echo seats, "\n";
```

:::

Rust does both. In a debug build this program stops with a runtime error, as in PPL. This is what the release build writes, the one that users get:

:::first

```rust
fn next(seats: i32) -> i32 {
    seats + 1
}

fn main() {
    let seats: i32 = "2147483647".parse().unwrap();
    println!("{}", next(seats));
}
```

```out-silent
-2147483648
```

:::

PPL stops at the line in every build, also in a release. Where the numbers should wrap around, as in a checksum, you write `@wrapping`. And where the compiler can prove that nothing can go wrong, there is no test at all.

## Two threads, one variable

A thousand goroutines count to a thousand. Or not: this prints another number on most runs, and there is no error. Go has a tool that can find it, while the program runs. In PPL it is a compile time error.

:::compare

```go
package main

import (
	"fmt"
	"sync"
)

func main() {
	n := 0
	var all sync.WaitGroup
	for i := 0; i < 1000; i++ {
		all.Add(1)
		go func() {
			defer all.Done()
			n++
		}()
	}
	all.Wait()
	fmt.Println(n)
}
```

```out-silent
such as 902
```

```ppl
//! error
class counter {
    public int n = 0;
}

counter c = new counter();
thread<void> a = spawn { c.n++; } using (c);
thread<void> b = spawn { c.n++; } using (c);
wait a, b;
echo c.n, "\n";
```

:::

What threads change together is marked `shared`, and can only be touched inside a `lock`. That is a rule of the language and not a habit, so it cannot be forgotten.

:::first

```ppl
//! run
shared int n = 0;
array<thread<void>> all = [];
for (int i = 0; i < 1000; i++) {
    all.push(spawn {
        lock n { n++; }
    } using (n));
}
wait all;
lock n { echo n, "\n"; }
```

:::

## A rule that lives in a comment

"The discount is from 0 to 90" is often written in a comment, tested in two places and forgotten in a third. In the third there is no error, only a wrong price. In PPL the rule is a type, and the 120 below is a compile time error.

:::first

```ppl
//! error
@rule.range(0, 90)
type discount = int;

fn price_after(int price, discount d): int {
    return price * (100 - d) / 100;
}

echo price_after(200, 25), "\n";
echo price_after(200, 120), "\n";
```

:::

A number that only the running program knows, such as one from a form, cannot be refused at compile time. It is tested once, where it comes in: `discount.checked(n)` gives an error that you have to handle. After that every function that takes a `discount` can count on it. There are types like this for e-mail addresses, file names and much more, and [your own](tutorial/06-rules.html) take two lines.

## A value that was given away

This one is the other way round: there is no mistake in the program, and Rust has a compile time error for it.

:::compare

```rust
fn greet(name: String) {
    println!("Hello {name}");
}

fn main() {
    let name = String::from("Ada");
    greet(name);
    println!("Goodbye {name}");
}
```

```out-caught
error[E0382]: borrow of moved value: `name`
```

```ppl
//! run
fn greet(string name) {
    echo "Hello {name}\n";
}

string name = "Ada";
greet(name);
echo "Goodbye {name}\n";
```

:::

In Rust a value has one owner. `greet` took the name, so `main` has it no more, and you write `&` or `.clone()` in the right places until the compiler agrees. This is how Rust does without counting, and it is fast. In PPL who owns a text is a question of speed, which the compiler looks after, and not an error. Only things that have to be closed, such as files and connections, have one owner there too.

## A value that means "false"

Is the text `"0"` true? PHP says no, Python and JavaScript say yes. None of them has an error for it. PPL has no answer, because it does not allow the question: it is a compile time error.

:::compare

```php
$answer = "0";

if ($answer) {
    echo "you wrote something";
} else {
    echo "you wrote nothing";
}
```

```out-silent
you wrote nothing
```

```ppl
//! error
string answer = "0";

if (answer) {
    echo "you wrote something\n";
}
```

:::

## How others do it

Many of these ideas are not new, and it would be wrong to say that only PPL has them. This is when each of five languages tells you of the mistakes above, as they come, without extra tools.

| | PHP | Python | Go | Rust | PPL |
| --- | --- | --- | --- | --- | --- |
| A missing value is used | **Runtime error** | **Runtime error** | **Runtime error** | **Compile time error** | **Compile time error** |
| An error is ignored | **Runtime error**, when nothing catches the exception | **Runtime error**, when nothing catches the exception | **No error** | **No error**, but a warning at compile time | **Compile time error** |
| SQL with a wrong column | **Runtime error** | **Runtime error** | **Runtime error** | **Runtime error**, or at compile time with a library such as Diesel | **Compile time error** |
| Two names change one list | Cannot happen with arrays | **No error** | **No error** | **Compile time error** | Cannot happen |
| A whole number is too large | **No error**, it becomes a float | Cannot happen, there is no largest | **No error**, it wraps around | **Runtime error** in a debug build, no error in a release | **Runtime error**, in every build |
| Threads change the same data | Cannot happen, each has its own | **No error** | **No error** | **Compile time error** | **Compile time error** |
| A text is used as yes or no | **No error** | **No error** | **Compile time error** | **Compile time error** | **Compile time error** |

Rust is the closest relative in what it finds at compile time. It gives you more control over memory and asks you to think about owners and lifetimes in most of your code. PPL asks that only for things that have to be closed, such as files and connections, and counts the rest. Go is the closest in how little there is to learn.

## What stays a runtime error

No compiler finds everything, and PPL has runtime errors of two kinds.

- **The world outside.** A file is not there, a server does not answer, a form has nonsense in it. A function gives such an error back as a value, so the program can go on. That you deal with it is checked at compile time.
- **Mistakes that only the numbers show,** such as a division by zero or a number that is too large. The program stops and names the line. It does not go on with a wrong result.

## When not to use it

- **It is an alpha.** The language is complete and meant to stay as it is, but real mistakes in it may still be put right before version 1.0.
- **There are few libraries.** The standard library is large, with HTTP, TLS, three databases, JSON, XML, mail, zip and windows. Beyond it there is no registry of packages yet. What you need may not exist, though you can call any C library.
- **You need a C compiler.** PPL makes C, and GCC or Clang turns it into a program.
- **It is tested on Linux, and Windows programs are tested with Wine.** macOS is not tested yet.
- **When every microsecond or byte counts,** C, C++ and Rust let you decide more than PPL does.

## Where to go from here

- The [tutorial](tutorial/index.html) takes about an hour, and shows what is different from the language you know.
- [The reasons](reasons.html) say why there is another language, and what it tries to balance.
- The [reference book](reference/index.html) has every rule, and every name in the library.
