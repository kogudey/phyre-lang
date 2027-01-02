# Things that close

You do not think about memory in PPL. It is given back when nothing uses it any more, and there is no collector that stops your program now and then to look.

A file is another matter. So is a connection, a lock on a printer, or a window. It has to be closed, once, at the right time. Such a thing is a **resource**, and it has one owner: the variable that holds it. When that variable ends, the resource closes.

```ppl
//! run
resource door {
    string name;

    construct(string name) {
        this.name = name;
        echo "open ", name, "\n";
    }

    fn knock() { echo "knock on ", this.name, "\n"; }

    destruct { echo "close ", this.name, "\n"; }
}

fn visit() {
    door front = new door("front");
    door back = new door("back");
    front.knock();
}

visit();
echo "done\n";
```

There is no `finally`, no `defer` and no `using` to forget. It closes on every way out of the function, also when `try` leaves it with an error. The last one that was opened closes first.

## Lending and handing over

A function that gets a resource as an argument borrows it for the call. To give it away for good, both sides say `move`:

```ppl
//! error
import std.io;

fn keep(move io.file f) {}

io.file log = try io.file.open("/tmp/log.txt", io.open_mode.write);
keep(move log);
try log.write("too late\n");
```

This is the only place in PPL where you think about owners. Texts, lists, records and objects have none of this.

## Something that is only half done

Since a resource always ends, it is good for things that must not stay half done. A transaction of a database is one. Without `commit()` it undoes what was done in it:

```ppl
//! run in shop
import std.fs;
import std.sql;
import std.sql.sqlite;

sqlite.database db = try sqlite.open(":memory:");
try db.exec(try fs.read_text("sql/shop.sql"));
//---
fn move_to(sql.connection db, string city, bool fail): !void {
    sql.transaction t = try db.begin();
    discard try t.run(<:sql insert into users (name, city) values ('Ada', :city) :>);
    if (fail) {
        return error("something else went wrong");
    }
    try t.commit();
}

discard move_to(db, "Ankara", true);
try move_to(db, "Izmir", false);
echo try db.get(<:sql select count(*) from users :>), "\n";
```

The first call leaves early and nobody has to remember to undo anything.
