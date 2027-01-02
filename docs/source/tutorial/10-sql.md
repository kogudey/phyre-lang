# SQL

Most programs that keep anything keep it in a database, so PPL gives SQL more care than any other block. You write SQL as it is. The compiler knows your tables, and finds out the rest.

## The tables

The tables of a project are in `.sql` files, which you have anyway to make the database. `project.ini` says where:

```ini
//! as it is
[sql]
dialect = sqlite     ; or mysql, or postgres
db = sql             ; the folder with the .sql files
```

The examples of this chapter use these two:

```sql
//! as it is
create table users (
    id integer primary key,
    name text not null,
    email text,
    city text not null default 'Izmir'
);

create table orders (
    id integer primary key,
    user_id integer not null references users (id),
    total decimal(10,2) not null,
    placed date not null
);
```

No database has to run while you build. The compiler reads only the files.

## A query and its rows

```ppl
//! run in shop
import std.fs;
import std.sql;
import std.sql.sqlite;

sqlite.database db = try sqlite.open(":memory:");
try db.exec(try fs.read_text("sql/shop.sql"));
try db.exec("insert into users (name, email) values ('Ada', 'ada@example.org'), ('Bora', null)");
try db.exec("insert into orders (user_id, total, placed) values (1, 12.50, '2026-12-24'), (1, 7.50, '2026-12-30')");
//---
auto q = <:sql
    select u.name, u.email, count(o.id) as orders, sum(o.total) as spent
    from users u left join orders o on o.user_id = u.id
    group by u.id order by u.name
:>;

foreach (try db.fetch_all(q) as r) {
    echo r.name, ", ", r.email ?? "no mail", ": ", r.orders, " orders, ", r.spent ?? 0.0, "\n";
}
```

Nobody wrote a class for these rows. `r.name` is a `string`, because the table says `not null`. `r.email` is a `?string`, because it does not. `r.orders` is an `int`, and `r.spent` may be `null`, as the sum of no orders is. Leave out a `??`, and the compiler says so.

What does not fit is found where it stands:

```ppl
//! error in shop
import std.sql;

fn without_mail(sql.connection db): !int {
    return try db.get(<:sql select count(nam) from users where emial is null :>);
}
```

## Values

`:name` puts in a variable. It goes to the database as a value, and never as a part of the SQL. Its type has to fit the place where it stands:

```ppl
//! error in shop
import std.sql;

fn of_user(sql.connection db, string id): !int {
    return try db.get(<:sql select count(*) from orders where user_id = :id :>);
}
```

`...:name` puts in a list, and an empty list is no special case:

```ppl
//! run in shop
import std.fs;
import std.sql;
import std.sql.sqlite;

sqlite.database db = try sqlite.open(":memory:");
try db.exec(try fs.read_text("sql/shop.sql"));
try db.exec("insert into users (name, city) values ('Ada', 'Izmir'), ('Bora', 'Ankara'), ('Cem', 'Bursa')");
//---
array<array<string>> both = [["Izmir", "Bursa"], []];
foreach (both as cities) {
    echo try db.get(<:sql select count(*) from users where city in (...:cities) :>), "\n";
}
```

## Queries with parts that come and go

Every program has that one search page: some fields are filled in, others are not. Usually this is where SQL is glued together from pieces. Here the conditions stand in the query:

```ppl
//! run in shop
import std.fs;
import std.sql;
import std.sql.sqlite;

sqlite.database db = try sqlite.open(":memory:");
try db.exec(try fs.read_text("sql/shop.sql"));
try db.exec("insert into users (name, city) values ('Ada', 'Izmir'), ('Bora', 'Ankara'), ('Cem', 'Izmir')");
try db.exec("insert into orders (user_id, total, placed) values (1, 80, '2026-12-24'), (2, 20, '2026-12-30')");
//---
fn search(sql.connection db, ?string city, ?decimal at_least): !array<string> {
    auto q = <:sql
        select u.name
        from users u
        %if (at_least is decimal) { join orders o on o.user_id = u.id }
        where 1 = 1
        %if (city is string) { and u.city = :city }
        %if (at_least is decimal) { and o.total >= :at_least }
        order by u.name
    :>;
    array<string> names = [];
    foreach (try db.fetch_all(q) as r) {
        names.push(r.name);
    }
    return names;
}

echo (try search(db, null, null)).join(", "), "\n";
echo (try search(db, "Izmir", null)).join(", "), "\n";
echo (try search(db, "Izmir", 50d)).join(", "), "\n";
```

Two conditions make four different queries, and the compiler has checked **all four**. Forget the condition at the `join`, and it tells you which of them has no `o`:

```ppl
//! error in shop
import std.sql;

fn search(sql.connection db, ?string city, ?decimal at_least): !void {
    discard try db.fetch_all(<:sql
        select u.name from users u
        %if (city is string) { join orders o on o.user_id = u.id }
        where 1 = 1
        %if (at_least is decimal) { and o.total >= :at_least }
    :>);
}
```

When `and` and `or` stand side by side without parentheses, you get a warning, also when only one of the forms has both. SQL takes `and` first, and that is not always what was meant:

```ppl
//! warning in shop
import std.sql;

fn some(sql.connection db): !void {
    discard try db.fetch_all(<:sql select name from users where city = 'Izmir' or city = 'Bursa' and email is null :>);
}
```

## Writing rows

For a single row you need no SQL at all. The compiler makes a record for each table, and a description of it:

```ppl
//! run in shop
import std.fs;
import std.sql;
import std.sql.sqlite;
//---
import shop.ddl;
import shop.rows;

sqlite.database db = try sqlite.open(":memory:");
try db.exec(try fs.read_text("sql/shop.sql"));

sql.done d = try db.insert(ddl.users, rows.users(name: "Ada"));
discard try db.update(ddl.users, rows.users(id: d.last_id ?? 0, email: "ada@example.org"));
auto u = try db.fetch_one(<:sql select name, email, city from users :>);
echo u?.name ?? "", " ", u?.email ?? "", " ", u?.city ?? "", "\n";
```

The second call changes the address and nothing else. Columns that you do not mention are `undefined`, which here means: leave them alone. That is the third kind of nothing from [chapter 4](04-nothing.html) at work.

## With a real database

The same code works with SQLite, MySQL, MariaDB and PostgreSQL; `dialect` says whose rules the compiler should check. Two programs help when a database is there already:

```sh
//! as it is
ppl-pgsql from-db db.ini shop    # writes the .sql file from the tables
ppl-pgsql check db.ini shop      # asks the database about every query, in each of its forms
```

There are `ppl-mysql` and `ppl-sqlite` too. The check runs nothing and changes nothing, so it can be a part of your tests.
