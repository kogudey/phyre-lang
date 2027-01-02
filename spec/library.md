# PPL: the standard library

The modules under `std.`, without `std.ui` (ui.md). What is here at 1.0 stays; new modules, functions and methods may come.

## 19. Standard library

The standard library lives under `std` and comes with the compiler. Each module is imported like any other (section 15), and the language's own types carry their methods without an import. Each module is marked **portable**, for both the C and the PHP output, or **C only** (section 15.6); every module in this section so far is portable except `std.sql.sqlite`, `std.shm`, `std.net`, `std.tls`, `std.http` with its modules, `std.terminal` and `std.ui` with its modules, which are C only, and `process.on_stop` (section 19.7). This section is being written one module at a time.

### 19.1 Strings and bytes

`string` counts characters and `bytes` counts bytes. The two have the same method names where both make sense, but a `string` method takes and returns strings and a `bytes` method takes and returns `bytes`, so passing one where the other is expected is a compile error.

```
string name = "Gülşen Yılmaz";
echo name.length;                     // 13 characters
echo name.bytes().length;             // 16 bytes
?int at = name.find("Yıl");          // 7
echo name.slice(0, 6).upper();        // GÜLŞEN

bytes packet = b"\x01\x02ping";
?int p = packet.find(b"ping");       // 2
bytes body = packet.slice(2);
```

| Method | `string` | `bytes` | Notes |
| --- | --- | --- | --- |
| `length`, `is_empty()` | yes | yes | Characters or bytes |
| `contains(x)`, `starts_with(x)`, `ends_with(x)` | yes | yes |  |
| `find(x, int from = 0): ?int` | yes | yes | First position at or after `from`; `null` when absent, or when `from` is past the end |
| `find_last(x): ?int` | yes | yes |  |
| `slice(int start, ?int end = null)` | yes | yes | `end` is not included; a position below 0 becomes 0 and one past the end becomes the end, so a slice never fails, as `s[start..end]` does (section 5.14) |
| `replace(x, y)` | yes | yes | Replaces every match |
| `split(x): array<…>` | yes | yes | `x` must not be empty |
| `repeat(int n)` | yes | yes |  |
| `lower()`, `upper()` | yes | no | Unicode case mapping, not locale-aware (`collation.turkish.lower(s)` of section 19.17 is); a capital sigma at the end of a word becomes `ς` |
| `trim()`, `trim_start()`, `trim_end()` | yes | no | Unicode whitespace |
| `pad_start(int length, string with = " ")`, `pad_end(…)` | yes | no | Pads to `length` characters |
| `lines(): array<string>` | yes | no | Splits on `\n` and `\r\n` |
| `chars(): array<string>` | yes | no | One string per character |
| `is_letter(): bool` | yes | no | `true` when not empty and every character is a letter: Unicode's Alphabetic property, which also counts letter numbers such as `Ⅻ` |
| `bytes(): bytes` | yes | no | UTF-8 bytes |

- **Joining:** an array of strings or of `bytes` joins with `parts.join(", ")` (section 19.2).
- **Parsing:** `int.parse(s)` returns `!int` and `float.parse(s)` returns `!float`, an error when the text is not a number, so bad input is handled with `try` or `if (x is)`. Surrounding whitespace is an error, so input is trimmed first.
- **Building bytes:** `bytes.of(array<byte> a): bytes` copies the items of `a`, so an `array<byte>` filled with `push` builds `bytes` without copying the whole value on each step: `bytes.of([byte(n)])` is the single byte `n`. For a value outside 0 to 255, `byte(n)` panics in every build, like any narrowing conversion (sections 3.11 and 5.4).
- **Code points:** `string.from_code_point(int n): !string` gives the one-character string of the Unicode code point `n`, or an error when `n` is negative, above `0x10FFFF` or a surrogate (`0xD800` to `0xDFFF`), so `string.from_code_point(0x20AC)` is `"€"`.
- **Hex and base64** for `bytes` are in `std.encoding` (section 19.14).

### 19.2 Arrays, maps and sets

```
array<int> nums = [5, 3, 8, 1];
array<int> doubled = nums.map(fn(int n) => n * 2);         // [10, 6, 16, 2]
array<int> big = nums.filter(fn(int n) => n > 4);         // [5, 8]
int total = nums.reduce(0, fn(int sum, int n) => sum + n); // 17
nums.sort();                                                // [1, 3, 5, 8]

array<user> people = try load_users();
people.sort(fn(user a, user b) => a.name <=> b.name);
?user ada = people.find(fn(user u) => u.name == "Ada");
echo people.map(fn(user u) => u.name).join(", ");

map<string, int> ages = ["ada" => 36, "alan" => 41];
if (ages.has("ada")) { … }
?int gone = ages.remove("alan");

set<string> tags = set("new", "sale");
set<string> both = tags.intersect(set("sale", "gift"));   // set("sale")
```

| `array<T>` | Result | Notes |
| --- | --- | --- |
| `length`, `is_empty()` | `int`, `bool` |  |
| `first()`, `last()` | `?T` | `null` when empty |
| `push(T… items)` | `void` | Adds one item or more at the end. `...b` adds every element of an array, as for a variadic parameter (section 10.3), so `a.push(1, ...b)` and `a.push(...a)` work, and an empty `b` adds nothing |
| `pop()` | `?T` | Removes and returns the last item |
| `insert(int i, T item)` | `void` | Panics when `i` is past the end |
| `remove(int i)` | `T` | Panics when out of range |
| `clear()` | `void` |  |
| `truncate(int n)` | `void` | Keeps the first `n` items; does nothing when there are `n` or fewer; panics when `n` is below 0 |
| `contains(T)`, `index_of(T)` | `bool`, `?int` | Compare with `==` |
| `slice(int start, ?int end = null)` | `array<T>` | Same rules as `string.slice` |
| `sort(?fn(T, T): int by = null)`, `sorted(…)` | `void`, `array<T>` | Without `by`, `T` must be comparable with `<=>`; `by` returns below, at or above 0. The sort is stable |
| `sort_by(fn(T): K key, bool descending = false)`, `sorted_by(…)` | `void`, `array<T>` | By what `key` gives for each item, which must be comparable with `<=>`: `people.sort_by(fn(user u) => u.name)`. Items with the same key stay in their order |
| `reverse()`, `reversed()` | `void`, `array<T>` |  |
| `unique()`, `unique_by(fn(T): K key)` | `array<T>` | Without the items that were there before; the first of each is kept. `T` or `K` must be able to be a map's key |
| `group_by(fn(T): K key)` | `map<K, array<T>>` | The keys are in the order in which they came first |
| `chunk(int size)` | `array<array<T>>` | `size` items each, and in the last what is left; panics when `size` is below 1 |
| `zip(array<U> other, fn(T, U): V join)` | `array<V>` | What `join` gives for the first two items, the second two and so on; panics when the lengths differ |
| `map(fn(T): U)` | `array<U>` |  |
| `sum()`, `product()`, `min()`, `max()` | `T` | `T` a number type only; `min()` and `max()` panic on an empty array (section 5.15) |
| `dot(array<U> b)` | the wider of `T` and `U` | Numbers only; panics when the lengths differ (section 5.15) |
| `filter(fn(T): bool)` | `array<T>` |  |
| `reduce(A start, fn(A, T): A)` | `A` |  |
| `find(fn(T): bool)` | `?T` | First match |
| `any(fn(T): bool)`, `all(fn(T): bool)` | `bool` | `all` is `true` for an empty array |
| `join(string sep)` | `string` | `array<string>` only; `array<bytes>` takes a `bytes` separator |

| `map<K, V>` | Result | Notes |
| --- | --- | --- |
| `length`, `is_empty()` | `int`, `bool` |  |
| `has(K)` | `bool` |  |
| `get(K, V fallback)` | `V` | `m[k]` gives `V\|key_error` (section 7.8) |
| `remove(K)` | `?V` | The removed value, or `null` |
| `clear()` | `void` |  |
| `keys()`, `values()` | `array<K>`, `array<V>` | In insertion order |
| `filter(fn(K, V): bool)` | `map<K, V>` |  |

| `set<T>` | Result | Notes |
| --- | --- | --- |
| `length`, `is_empty()` | `int`, `bool` |  |
| `has(T)` | `bool` |  |
| `add(T)` | `bool` | `true` when it was not there yet |
| `remove(T)` | `bool` | `true` when it was there |
| `clear()` | `void` |  |
| `union(set<T>)`, `intersect(set<T>)`, `difference(set<T>)` | `set<T>` | New sets; the original is unchanged |
| `to_array()` | `array<T>` | In insertion order |

- **Written in PPL:** `sort_by`, `sorted_by`, `unique`, `unique_by`, `group_by`, `chunk` and `zip` are extensions (section 10.8) in `std.arrays`, which needs no import. An extension of the program's own with such a name goes before them.
- **Loops:** `foreach (m as k => v)` walks a map in insertion order, and `foreach (s as item)` a set.
- **Changing while walking:** changing a collection inside `foreach` over it changes a copy; the loop walks the collection as it was when the loop began.

### 19.3 Numbers, math and random

```
import std.math;
import std.random;

int gap = (a - b).abs();
int level = score.clamp(0, 100);
float r = math.sqrt(x * x + y * y);
float price = (net * 1.2).round(2);
int dice = random.between(1, 6);
```

- **Methods on every number type:** `abs()`, `min(x)`, `max(x)` and `clamp(lo, hi)`, each returning the same type. The argument must have that type too.
- **Integers:** `pow(int exp)`, which follows the overflow rules of section 5.4, and `to_base(int base): string`.
- **Floats as text:** the shortest digits that give the same number back, with `.0` after a whole number that is written without an exponent. Infinity is `INF` or `-INF`, and a value that is not a number is `NaN`.
- **Floats:** `round(int digits = 0)`, `floor()`, `ceil()` and `trunc()` return the same float type; `is_nan()` and `is_finite()` return `bool`. Converting to an integer is written out (section 3.11).
- **Decimals:** section 5.13 has their methods.
- **std.math:** `sqrt`, `pow`, `exp`, `log`, `log10`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, and the constants `pi` and `e`, all on `float`.
- **std.random:** `between(int min, int max): int`, both ends included; `fraction(): float`, from 0 up to but not including 1; `pick(array<T>): ?T`; and `shuffled(array<T>): array<T>`. `random.seeded(int seed)` gives a generator with the same methods, for repeatable results. None of these is safe for passwords, tokens or keys. `random.token(int count = 16): string` is: it asks the system for `count` bytes that cannot be guessed and writes them as twice as many hex digits, and the program stops if the system gives none. `random.secret(int count): bytes` gives the bytes themselves, for a key or a salt.
- Each thread has its own generator, seeded from the system (`getrandom`, else `/dev/urandom`); the program stops with a panic when the system gives no random bytes, rather than use a seed that could be guessed. These numbers are not safe for passwords, tokens or keys; `random.token` is, and `std.crypto` is left for later.

### 19.4 Files, paths and streams

Three portable modules: `std.fs` for whole files and folders, `std.path` for building paths, and `std.io` for streams that are read or written a piece at a time.

```
import std.fs;
import std.path;
import std.io;

// whole files: the common case
string config = try fs.read_text("config.ini");
try fs.write_text(path.join(out_dir, "report.txt"), report);

// a stream, read line by line
file log = try file.open("access.log");
while (true) {
    ?string line = try log.read_line();
    if (line is null) { break; }
    …                                   // line is string here
}

// errors are records, so their types tell them apart
if (text = fs.read_text("notes.txt") is) {
    string:       echo text;
    fs.not_found: echo "no notes yet";
    default:      echo "could not read the notes";
}

discard io.stderr.write("done\n");
```

**std.fs**

| Function | Result | Notes |
| --- | --- | --- |
| `read_text(string path)` | `!string` | An error when the file is not valid UTF-8 |
| `read_bytes(string path)` | `!bytes` |  |
| `write_text(string path, string text)`, `write_bytes(…, bytes data)` | `!void` | Replaces the file whole |
| `append_text(string path, string text)`, `append_bytes(…)` | `!void` | Creates the file when missing |
| `exists(string path)` | `bool` |  |
| `info(string path, bool follow = true)` | `!file_info` | `size`, `modified`, `is_dir`, `is_file`, `is_link`, `is_socket`, `mode` (the permission bits), `owner`, `group`, `device`, `inode`; `follow: false` gives a link's own details, as `lstat` does |
| `set_umask(int mask)` | `int` | Sets this process's file mode creation mask for every thread and gives the old one; `0o077` leaves new files to their owner |
| `list(string dir)` | `!array<string>` | Names only, sorted |
| `make_dir(string path)` | `!void` | Makes missing parents too; no error when it exists |
| `remove(string path)` | `!void` | A file or an empty folder |
| `remove_all(string path)` | `!void` | A folder and everything in it |
| `rename(string from, string to)`, `copy(string from, string to)` | `!void` |  |
| `temp_dir()` | `string` | The system's folder for files that are needed only for a while |
| `walk(string dir, array<string> skip = [])` | `!array<entry>` | All that is in a folder and below it, sorted, a folder before what is in it: `entry { string path; bool is_dir; bool is_link; }`. What has a name in `skip` is left out and not opened. Links are not followed |
| `glob(string pattern)` | `!array<string>` | The files and folders that a pattern means, sorted: `src/**/*.ppl` (`path.matches`). It opens only folders that can lead to one; one that is missing or may not be read has nothing in it |

- **Safe writes:** `write_text` and `write_bytes` write to a temporary file beside the target and then rename it, so a crash never leaves half a file. They write through a link to the file it names, and write straight to something that is not a file, such as `/dev/stdout`.
- **Permissions:** a file that is replaced keeps its permissions, and a new file made by `copy` gets those of the file copied, less the umask.
- **Only for a while:** `temp_folder t = try new fs.temp_folder("report");` makes a folder with a name of its own in `temp_dir()`, and `try new fs.temp_file("report", ".pdf")` an empty file. Only this user can use them, nobody can know the name before, and `t.path` has it. Both are resources: the file, or the folder with all that is in it, is removed at the end of the variable, unless `keep()` was called.
- **Errors:** `std.fs` declares the error records `not_found`, `permission_denied`, `already_exists` and `io_error`, each with the `path` it was about and a `message`.

**std.fs.notify**

```
import std.fs.notify;

notify.watcher w = try notify.watch("src", skip: [".git", "node_modules"]);
while (true) {
    foreach (try w.next() as e) {
        echo e.kind.value, " ", e.path, "\n";       // changed src/main.ppl
    }
}
```

Tells which files changed in a folder and in all folders below it.

| `watcher` | Result | Notes |
| --- | --- | --- |
| `new notify.watcher(array<string> skip = [], duration settle = 50ms, duration poll = 1s, bool always_poll = false)` | `watcher` | Watches nothing yet. `skip` has names of files and folders to leave out, wherever they are |
| `add(string place, bool recursive = true)` | `!void` | Watches a folder, or one file, too. Without `recursive`, only what is in the folder itself. What is there now gives no events |
| `remove(string place)` | `void` | Ends the watch of a path that `add` got |
| `next(?duration timeout = null)` | `!array<event>` | Waits for changes and gives them; an empty list when `timeout` ran out, `time.cancelled` at the thread's deadline (section 19.5) |
| `fd()`, `due()` | `int`, `?duration` | For a program that waits for other things too: the descriptor for `io.wait_any`, or -1 where there is none, as on Windows, and how long until `next(0s)` can have something, `null` when only the descriptor can say |
| `is_native()` | `bool` | Whether the system reports the changes of every path |

- `notify.watch(place, …)` makes a watcher and adds one path; it takes the parameters of both.
- **Events:** `event { change kind; string path; bool is_dir; }`, where `kind` is `created`, `changed` or `removed` and `path` begins as the path given to `add` does. A path has one event at most in a list. What is gone comes first, a folder after what was in it; then what is new or changed, a folder before what is in it. A folder that comes or goes has an event for each path in it. A new name is `removed` and `created`.
- **Differences, not reports:** the watcher knows the size, time and number of each file. A report of the system only makes it look at the path again, and an event is the difference that it finds. So saving through a temporary file, as `fs.write_text` does, is one `changed`; a file that came and went meanwhile gives nothing; and when the system drops reports, the watcher compares everything and misses nothing.
- Changes are given when nothing came for `settle`, and after one second at the latest when it never gets quiet.
- **What reports:** `inotify` on Linux and `ReadDirectoryChangesW` on Windows. Where nothing does, the watcher compares every `poll`: on other systems, on network drives and file systems that a program serves (NFS, SMB, FUSE and the like), whose changes are not all reported, and when the system has no room for more watches. A change that comes and goes between two looks is not seen then.
- **Links:** a path given to `add` is followed when it is a link. Links in a folder are not, and count as files.
- A path that was removed is watched still, and its events go on when it is made again. A change of permissions alone is no event.

**std.path**

- `matches(string p, string pattern)`: whether a path is one that a pattern means. `*` stands for any part of a name, `?` for one letter, `[a-z]` for one of these and `[!a-z]` for one that is none of them, `{a,b}` for either, and `**` for any folders or none, or at the end for all that is in them. A name that starts with a dot has to be asked for with one: `*` and `**` pass over `.git`. Write a pattern with `{` in single quotes, since a string in double quotes puts values there.
- `join(string… parts)`, `dir_name(p)`, `base_name(p)`, `extension(p)`, `normalize(p)`, `absolute(p)` and `is_absolute(p)`, all on plain strings.
- Paths use `/`. On Windows both `/` and `\` are read, and `/` is written. There a path from the root begins with a drive, as `C:/`, or with a server and a share, as `//server/share/`; `/x` is on the drive of the current folder.

**std.io and file**

| `file` method | Result | Notes |
| --- | --- | --- |
| `file.open(string path, open_mode mode = open_mode.read)` | `!file` | `open_mode` is `read`, `write`, `append`, `read_write` or `create_new` |
| `read(int max)` | `!bytes` | Empty at the end of the file |
| `read_line()` | `!?string` | Without its `\n` or `\r\n`; `null` at the end |
| `read_all()`, `read_all_bytes()` | `!string`, `!bytes` | The rest of the file |
| `write(string text)`, `write_bytes(bytes data)` | `!void` | Buffered |
| `flush()` | `!void` |  |
| `seek(int position)`, `position()` | `!void`, `!int` | In bytes |
| `read_some(int max)` | `!bytes` | What has come, up to `max`: unlike `read`, it waits only while nothing has come, so a pipe gives what it has; empty at the end. Also on the standard streams |
| `fd()` | `int` | The descriptor, for `io.wait_any`; -1 once closed |
| `file.open_beneath(string root, string path, open_mode mode = open_mode.read)` | `!file` | `path` inside the folder `root`, where no part may be a link or leave `root`; such a path is `fs.not_found`, as a missing file is (`openat2` with `RESOLVE_BENEATH`, Linux 5.6 or later) |

- **Resources:** `file` is a resource (section 9.6), so it has one owner and closes when that owner's scope ends; sharing one between threads goes through `shared` and `lock` (section 11). Closing flushes, but an error there is lost, so code that must know calls `flush()` first.
- **Interfaces:** `io.reader` has `read(int max): !bytes` and `io.writer` has `write_bytes(bytes data): !void`. `file` implements both, as do sockets (section 19.11), and so will request bodies, so code can take any stream.
- **Standard streams:** `io.stdin`, `io.stdout` and `io.stderr` have the same methods as `file`. `echo` writes to `io.stdout`.
- **Waiting for several:** `io.wait_any(array<int> read_fds, array<int> write_fds = [], ?duration timeout = null): !array<io.ready>` waits until one of the descriptors can be read or written and gives those that can, each as `ready { int index; bool readable; bool writable; bool closed; }`, where `index` is the place in `read_fds`, or `read_fds.length` plus the place in `write_fds`. It gives an empty list when `timeout` runs out, and `time.cancelled` at the thread's deadline (section 19.5). For programs such as a supervisor; a web site's code has the server's own loop.
- `open_beneath` is in `std.io` and not in `std.fs`, because it gives a `file` and `std.io` already imports `std.fs`.
- **Text:** text is UTF-8 only, and reading text that is not valid UTF-8 is an `io_error`. File names, arguments, environment variables and other short texts that come from the system have each byte that is not valid UTF-8 replaced by U+FFFD, so such a name can be shown, but not used to open the file.

### 19.5 Time

`std.time` is portable. It has four record types for points in time and a class for time zones. Durations use the built-in `duration` type (section 3).

```
import std.time;
import std.time.{instant, datetime, date, zone};

duration started = time.monotonic();
time.sleep(250ms);
duration took = time.monotonic() - started;      // about 250ms

instant now = time.now();
zone istanbul = try time.load_zone("Europe/Istanbul");
datetime local = now.in_zone(istanbul);
echo local.format("d.m.Y H:i");                  // 13.12.2026 15:16

date due = try time.make_date(2026, 1, 31);
echo due.add_months(1).to_string();              // 2026-02-28
date parsed = try time.parse_date("2026-12-13");
bool sunday = parsed.weekday() == time.weekday.sunday;
```

| Type | What it holds | Made by |
| --- | --- | --- |
| `instant` | One moment, as nanoseconds since 1970-01-01 UTC | `now()`, `from_unix(int seconds)`, `parse_instant(string)` |
| `datetime` | A calendar date and clock time with no zone, as read on a wall clock | `make_datetime(year, month, day, hour = 0, minute = 0, second = 0)`, `parse_datetime(string)`, `parse_format(string text, string pattern)` |
| `date` | A calendar date | `make_date(year, month, day)`, `today(zone z)`, `parse_date(string)` |
| `clock_time` | A time of day | `make_clock(hour, minute, second = 0)`, `parse_clock(string)` |
| `zone` | A time zone and its rules, as a class | `utc()`, `local_zone()`, `load_zone(string name)` |

The `make_` and `parse_` functions return `!T`, because a value like month 13 or 31 February is an error. The fields (`year`, `month`, `day`, `hour`, `minute`, `second`, `nanosecond`) can be read, and new values come from the functions and methods.

| Methods | On |
| --- | --- |
| `add(duration d)`, `since(T earlier): duration`, `is_before(T other)`, `is_after(T other)` | `instant`, `datetime` |
| `in_zone(zone z): datetime`, `unix_seconds(): int`, `unix_nanos(): int` | `instant` |
| `to_instant(zone z): instant`, `date(): date`, `clock(): clock_time` | `datetime` |
| `add_days(int n)`, `add_months(int n)`, `add_years(int n)` | `date`, `datetime` |
| `days_until(date other): int`, `weekday(): time.weekday`, `at(clock_time t): datetime` | `date` |
| `format(string pattern): string`, `to_string(): string` | all four records |

- **Text:** `to_string()` and the `parse_` functions use ISO 8601, as in `2026-12-13`, `15:16:26`, `2026-12-13T15:16:26` and, for an `instant`, `2026-12-13T12:16:26Z`. `parse_instant` needs a `Z` or an offset such as `+03:00`.
- **Format letters:** `format` and `parse_format` use PHP's letters: `Y` year, `m` month, `d` day, `H` hour, `i` minute, `s` second, `v` milliseconds, `D` and `l` short and full weekday, `M` and `F` short and full month. Names are in English. A backslash makes the next letter plain text.
- **Months:** `add_months` and `add_years` keep the day when they can and otherwise use the last day of the month, so 31 January plus one month is 28 or 29 February.
- **The parts are types with rules** (section 3.12): the fields `month`, `day`, `hour`, `minute`, `second` and `nanosecond` of a `date`, a `clock_time` and a `datetime` have the types `time.month_of_year` (1 to 12), `time.day_of_month` (1 to 31), `time.hour_of_day` (0 to 23), `time.minute_of_hour` and `time.second_of_minute` (0 to 59) and `time.nanos_of_second` (0 to 999999999); `year` is an `int`. So none of the three ever holds a month 13 or an hour 24, and `d.month - 1` is a place in a table of twelve that needs no test (section 7.8). A part read from a record is used as a number as before, as in `d.month + 1`. `make_date`, `make_clock` and `make_datetime` still take plain numbers and give an error for a date that no calendar has, such as April 31, which the types alone cannot tell. A record that a program makes itself, or changes with `with`, takes literals as they are and needs the conversion for a number, as `time.hour_of_day(h)`.
- **Zone changes:** When a `datetime` falls in a gap made by a clock change, `to_instant` moves it forward by the size of the gap; when it falls twice, it takes the earlier one.
- **Zone data:** Zones come from the operating system's time zone database. A program for Windows carries its own copy (`lib/runtime/ppl_zones.c`), and finds the computer's zone by the name that Windows gives it.
- **Durations:** `duration` values can be added to and subtracted from each other and multiplied or divided by an `int`. `d.to_seconds()` gives a `float` and `d.to_millis()` an `int`. `to_string()` gives the literal form, such as `1h30m`.
- **Clocks:** `now()` follows the system clock, which can be changed while a program runs. `monotonic()` never goes back, so it is the one to measure elapsed time with.
- **Ordering:** the four records implement `comparable`, so arrays of them sort with `sort()`.
- **Range:** an `instant` goes from the year 1677 to 2262. `parse_instant` gives `time.invalid_date` for a moment outside that and for an offset past `23:59`; `from_unix` and `to_instant` panic.

#### Deadlines

Each thread can have a deadline: a moment after which a call that waits and can fail gives up with `time.cancelled` instead of waiting on. A server gives each request one, so a request that waits on something that never answers ends, and its thread is free again.

```
public error record cancelled { instant deadline; }    // what a call past the deadline gives
public fn deadline(): ?instant                          // this thread's deadline, if any
public fn within<T>(duration limit, fn(): !T body): !T  // a shorter deadline around body, never a longer one

bytes|error reply = time.within(2s, fn(): !bytes => ask_stock_service(item));
if (reply is time.cancelled) { … }
```

- **What stops at the deadline:** reads, writes, `accept` and connecting on `std.net` connections and listeners, where the smaller of the connection's own time limit and the deadline counts; reads from pipes, terminals and sockets opened as `io.file`; `process.run`, `output` and their kin, which stop the program as a time-out does; `child.wait()`, which leaves the program running; SQLite statements, which stop at the deadline and wait for a lock no longer than it allows. `time.sleep` returns at the deadline.
- **What does not:** waits that are part of the language (`lock`, channels, `wait`, `select`) cannot give an error and are not changed; `--no-threads` refuses them in hosted sites. Reads from regular files do not wait. Looking up a host name for `connect_tcp` is not cut short.
- A call whose wait is already over when the deadline passes, such as a read with bytes waiting, still succeeds.
- `within` restores the thread's deadline when `body` returns. A `limit` of 0 or less gives a deadline that has passed already.
- `deadline` is kept on the monotonic clock; the `instant` is what the system clock shows for it now, so two readings may differ a little when the system clock moves.
- `std.http`'s own server sets the deadline from `request_time` (section 19.12) while a controller answers and the answer is sent.
- On C libraries other than glibc, pipe reads with a deadline wait without it.
- **Errors:** `time.invalid_date`, `time.parse_error` with the `text` and the `position`, and `time.unknown_zone`.

### 19.6 JSON

`std.json` is portable. The compiler generates the reading and writing code for each type at compile time, so nothing is looked up while the program runs.

```
import std.json;

record address { string city; string country = "TR"; }

@json.case(style: json.case_style.camel)
class user {
    construct(public int id, public string user_name, public ?address home,
              public array<string> tags = []) {}
}

// {"id": 7, "userName": "ayse", "home": {"city": "İzmir"}}
user u = try json.decode(text, user);
echo u.user_name;                                // ayse

string compact = try json.encode(u);
string pretty = try json.encode_pretty(u);

// no class for it: walk the document instead
json.value doc = try json.parse(text);
string city = try doc.get("home").get("city").as_string();   // İzmir
bool tagged = doc.get("tags").exists();                        // false
address home = try doc.get("home").decode(address);
```

| Function | Result |
| --- | --- |
| `encode<T>(T value)` | `!string` on one line |
| `encode_pretty<T>(T value, int indent = 2)` | `!string` |
| `decode<T>(string text, type<T> target)` | `!T` |
| `parse(string text)` | `!json.value`, for JSON whose shape is not known |

| PPL | JSON |
| --- | --- |
| `null`, `bool`, `int`, `float`, `string` | the same |
| `bytes` | a base64 string, written by `encoding.base64`; reading takes either alphabet of section 19.14, with or without padding, as it always has |
| backed enum, pure enum | its value, or its case name as a string |
| `duration`, the `std.time` records | the `to_string()` text |
| `decimal` | its digits as text, such as `"12.50"` (section 5.13) |
| `int128`, `uint128` | a number with all its digits |
| `array<T>`, `set<T>` | an array |
| `map<string, V>` | an object; a map with other keys is a compile error |
| record, class | an object of its public fields, in the order they are declared |

- **Records and classes:** both can hold collections (section 9.1), so a JSON object with a list in it can be a record or a class. `decode` builds a class through its constructor, matching keys to parameter names, and `encode` reads its public fields. A class without a constructor that `decode` can call is a compile error when it is decoded.
- **Missing keys:** a missing key takes the field's or parameter's default. Without one it is `undefined` for a `??T` field, `null` for a `?T` field, and an error otherwise. `encode` leaves out a field that holds `undefined`.
- **Unknown keys:** They are ignored. `@json.strict` on a record or class makes them an error.
- **Names:** `@json.name(value: "userName")` renames one field or parameter. `@json.case(style: json.case_style.camel)` renames them all, and `@json.skip` leaves a field out (it then needs a default to decode).
- **Numbers:** an `int` takes only a number with no fraction or exponent that fits in 64 bits. A `float` takes any number. A float that is not finite cannot be encoded.
- **Loops:** a class that refers back to itself, or a `json.value` that was put inside itself, makes `encode`, and `decode` of such a value, fail with `json.cycle` instead of running forever.
- **Output:** UTF-8, with non-ASCII characters and `/` written as they are.
- **Depth:** `decode` and `parse` refuse input nested more than 512 levels deep, and `encode` refuses a value nested deeper than that.
- **Generic JSON:** `json.value` holds any JSON, for documents with no class to match. The methods are listed below.
- **Errors:** `json.syntax_error` with the `line` and `column`, `json.type_mismatch` and `json.missing_field` with the `path` (such as `$.tags[2]`), `json.unknown_field`, `json.cycle` and `json.not_finite`. `json.broken_rule` is for a value that breaks a rule of its type (section 3.12): `path`, `type_name`, `reason`, which is what the rule says, and `min` and `max`, the ends of `@rule.range` or `@rule.length` as text, or `""`.
- **SQL:** a `json` column is read as a `string` (section 14.15), which `json.decode` turns into a type.

**json.value**

`json.value` is one class, so calls chain: `doc.get("property").get("other_property").as_int()`. A key or index that is not there gives a value of kind `missing` instead of failing, and the error comes only from the `as_` call at the end.

| Method | Result | Notes |
| --- | --- | --- |
| `get(string key)` | `json.value` | `missing` when the key is not there or this is not an object |
| `at(int i)` | `json.value` | `missing` when out of range or this is not an array |
| `as_int()`, `as_float()`, `as_string()`, `as_bool()` | `!int`, `!float`, `!string`, `!bool` | `as_float()` also takes a whole number; `as_int()` does not take a fraction |
| `decode<T>(type<T> target)` | `!T` | Turns this part into a type, as `json.decode` does |
| `kind()` | `json.kind` | `missing`, `null`, `bool`, `number`, `string`, `array` or `object` |
| `exists()`, `is_null()` | `bool` |  |
| `length` | `int` | Items in an array or keys in an object, otherwise 0 |
| `keys()`, `items()` | `array<string>`, `array<json.value>` | Empty when this is not an object or an array |
| `set(string key, T value)`, `push(T value)` | `!void` | Change an object or an array; `value` is any type `encode` takes |

- **Paths:** every value knows where it came from, so a failed `as_int()` reports `$.property.other_property` and whether the key was missing or held another kind.
- **New documents:** `json.new_object()` and `json.new_array()` give empty values to fill with `set` and `push`.
- **Mixed types:** a field or constructor parameter may have type `json.value`, so a class can decode the parts it knows and keep the rest as it came. `encode` writes a `json.value` back as it is and leaves out one of kind `missing`.

**Reading large files**

`json.decode` and `json.parse` hold the whole document in memory. For a large export, `json.reader` reads one item of an array at a time, so memory stays the size of one item however big the file is.

```
// {"exported": "2026-12-13", "rows": [{…}, {…}, … two million more]}
file input = try file.open("users_export.json");
json.reader rows = try json.read_array(move input, "$.rows");
while (true) {
    ?user_row row = try rows.next(user_row);
    if (row is null) { break; }
    try save(row);
}
```

| Function or method | Result | Notes |
| --- | --- | --- |
| `json.read_array(move io.reader source, string path = "$")` | `!json.reader` | Walks to the array at `path` and stops before its first item |
| `json.read_lines(move io.reader source)` | `!json.reader` | JSON Lines: one value on each line |
| `next<T>(type<T> target)` | `!?T` | Decodes the next item as `json.decode` does; `null` after the last |
| `next_value()` | `!?json.value` | The next item with no class to match |
| `skip()` | `!bool` | Passes over one item without decoding it; `false` after the last |
| `index` | `int` | Items read or skipped so far |

- **Ownership:** `json.reader` is a resource. It takes the stream with `move` and closes it when the reader's owner's scope ends.
- **Paths:** a path is `$` for an array at the top, or `$` followed by keys, as in `$.rows` or `$.data.users`. The reader passes over everything before the array without keeping it. A path that is not in the document, or that leads to something other than an array, is `json.missing_field` or `json.type_mismatch`.
- **Errors:** an error in one item names its `index` as well as its `line` and `column`. The items before it have already been handed over, so code that must be all or nothing wraps the loop in a database transaction.
- **Buffer:** The reader reads 64 KB of the stream at a time.
- **Limits:** the 512-level depth limit applies to each item. One item larger than memory still fails, so this is for long arrays, not for one huge object.

**Writing large files**

`json.writer` is the other half: it writes one item at a time, so an export never has to be built in memory first.

```
// turn a large export into JSON Lines, one row at a time
json.reader rows = try json.read_array(move input, "$.rows");
json.writer out = try json.write_lines(move output);
while (true) {
    ?user_row row = try rows.next(user_row);
    if (row is null) { break; }
    try out.add(row);
}
try out.finish();

// a wrapped export: {"exported": "2026-12-13", "rows": […]}
json.writer doc = try json.write(move export_file);
try doc.begin_object();
try doc.field("exported", time.today(istanbul));
try doc.key("rows");
try doc.begin_array();
…                                                 // doc.add(row) for each row
try doc.end();                                    // rows
try doc.end();                                    // the object
try doc.finish();
```

| Function or method | Result | Notes |
| --- | --- | --- |
| `json.write_array(move io.writer target)` | `!json.writer` | Writes `[` now and `]` at `finish()` |
| `json.write_lines(move io.writer target)` | `!json.writer` | JSON Lines: each `add` writes one line |
| `json.write(move io.writer target)` | `!json.writer` | Starts empty, for any shape |
| `add<T>(T value)` | `!void` | Writes one value of any type `encode` takes |
| `begin_object()`, `begin_array()`, `end()` | `!void` | `end()` closes the innermost open object or array |
| `key(string name)`, `field<T>(string name, T value)` | `!void` | Inside an object; `field` is `key` and `add` together |
| `finish()` | `!void` | Closes what `write_array` opened, flushes, and checks that nothing is left open |

- **Order:** the writer checks each call as it comes, so `add` inside an object without a `key`, or `end()` with nothing open, is `json.write_order`.
- **Unfinished files:** A writer whose owner's scope ends without `finish()` does not close the open brackets. A run that failed halfway then leaves a file that `json.read_array` rejects, instead of one that looks complete but is cut short.
- **Layout:** In an array, each item goes on its own line, so large exports can be read and compared line by line.
- **Safe replace:** `fs.write_text` replaces a file safely (section 19.4), but a stream writes as it goes. Code that must not leave a half-written export writes to a temporary path and calls `fs.rename` after `finish()`.

### 19.7 Process and environment

`std.process` covers this program and the programs it runs, and `std.env` covers environment variables and the system. Both are portable, except `process.on_stop`, which is C only.

```
import std.process;
import std.env;

string db_host = env.get("DB_HOST") ?? "localhost";
string password = try env.require("DB_PASSWORD");

// a program and its arguments, with no shell in between
string branch = try process.output(["git", "branch", "--show-current"]);

// a command line from the shell DSL (section 14.14)
process.result dump = try process.shell(<:shell mysqldump -u $user $db > ${db}.sql :>);
if (dump.exit_code != 0) {
    echo try dump.err_text();
    return 2;
}

// a long-running child, read as it writes
process.child tail = try process.start(["tail", "-f", "app.log"]);
?string line = try tail.stdout.read_line();
```

**Running programs**

| Function | Result | Notes |
| --- | --- | --- |
| `run(array<string> command, …)` | `!process.result` | Runs the program in `command[0]` and waits for it |
| `output(array<string> command, …)` | `!string` | Standard output as text, without its last newline; a nonzero exit is `process.failed` |
| `shell(string command_line, …)`, `shell_output(…)` | `!process.result`, `!string` | The same, through `sh -c`, for pipes and redirections. Windows has no `sh` of its own; where none is installed it is an error |
| `start(array<string> command, …)` | `!process.child` | Starts the program and returns at once |

- **Options:** each function also takes the named arguments `dir: ?string`, `env: ?map<string, string>` (added to this program's environment), `input: ?bytes` and `timeout: ?duration`. Past the timeout the program is killed together with the programs it started. Each program runs in a process group of its own, which is stopped whole, so this works without `/proc` too; on Linux, programs that left the group are found through `/proc` when it is there. A program in a group of its own does not get the Ctrl-C of a terminal; the program that started it stops it.
- **More options:** `clean_env: bool = false` makes `env` the whole environment of the program, with nothing of this program's; `stdin_from: ?io.file` gives a file of this program, such as a spooled body or an unnamed file (section 19.4), as its standard input in place of a pipe, and cannot be given with `input`; `session: bool = false` starts it in a session of its own (`setsid`), and `kill()` then stops its whole process group; `umask: ?int` is its file mode creation mask. **In the compiler written in PPL only.**
- **process.result:** a record with `exit_code`, `out` and `err` as `bytes`, and `out_text()` and `err_text()`, which give `!string`.
- **Exit codes:** `run` and `shell` treat any exit code as a result, because programs like `grep` use 1 for an ordinary answer. Their errors are `process.not_found`, `process.timed_out` and `process.start_failed`.
- **Quoting:** `run`, `output` and `start` pass each array element to the program as one argument, so no value is ever read by a shell. `shell` is for command lines built with the shell DSL or `std.shell.quote(string value)`.
- **process.child:** a resource with `pid`, `stdin` (an `io.writer`), `stdout` and `stderr` (each an `io.reader`), `wait(): !int`, `kill(): !void` and `is_running(): bool`. `wait` closes `stdin` and keeps what the program still writes in memory, so it can be read afterwards; a program that writes very much is better read while it runs. When its owner's scope ends while the program still runs, it is killed and waited for, so no child is left behind. Also `kill_group(): !void`, SIGKILL to its process group with no need of `/proc`; `signal(int sig): !void`, as for SIGTERM (15) before a kill; and `take_stdout(): io.file` and `take_stderr(): io.file`, which move the pipe out of the child, to be passed on, and leave the child's own stream closed.

**This program**

- `process.args()` gives the command-line arguments, with the program's name first (section 15.3). On Windows, where a console starts a program of its folder by its name alone, the first is then the program's full path, so it can start itself.
- `process.exit(int code)` ends the program at once from anywhere. It flushes `io.stdout` and `io.stderr`, but, as after a panic, destructors do not run, so open files lose what they have not flushed. Returning from the start file is the clean way out.
- `process.id(): int`, `process.current_dir(): string` and `process.set_current_dir(string path): !void`.
- **On Windows** a command is found by the endings `.exe`, `.com`, `.cmd` and `.bat`, and never in the current folder unless its path says so. An argument of a batch file cannot hold `" % ! ^ & | < > ( )` or a line end, which `cmd.exe` would read as commands. `signal` with SIGINT or SIGTERM sends Ctrl+Break to a program that shares the console, and ends any other. A program that is stopped by a time limit or `kill_group` ends with every program that it started.
- `process.on_stop(fn(): void handler)` runs `handler` on a new thread when the program is asked to stop: SIGINT or SIGTERM, or Ctrl+C on Windows. The program ends with exit code 0 when the handler returns. Without a handler, the operating system ends the program as usual. Called again, each handler runs, in the order given, on that one thread. A program that calls it is built with threads.

**std.env**

| Function | Result | Notes |
| --- | --- | --- |
| `get(string name)` | `?string` |  |
| `require(string name)` | `!string` | `env.missing` with the `name` when it is not set |
| `set(string name, string value)`, `remove(string name)` | `!void` |  |
| `all()` | `map<string, string>` |  |
| `load_file(string path = ".env")` | `!void` | Reads `NAME=value` lines; variables already set win |
| `home_dir()`, `temp_dir()` | `string` |  |
| `os()`, `arch()` | `env.os_kind`, `env.arch_kind` | `linux`, `macos`, `windows` or `other`; `x64`, `arm64` or `other` |

- **Threads:** The runtime keeps its own copy of the environment behind a lock, so `set` is safe from any thread, and programs started with `std.process` get that copy. C code called through `extern c` sees only the environment the program started with.
- **Secrets:** values from `env` are plain strings; nothing marks them secret, so code must keep them out of logs itself.

### 19.8 Testing

`test` blocks and `pplc test` are part of the language (section 15.7). `std.test` adds checks that say what went wrong, where `assert` only says that a condition was false. It is portable.

```
import std.test;

test "patch keeps undefined fields" {
    user_patch p = try json.decode("\{\"name\": \"Ali\"}", user_patch);
    test.equal(p.name, "Ali");
    assert(p.email is undefined);
}

test "a cut-off document is a syntax error" {
    !json.value v = json.parse("\{\"a\": ");
    test.is_error(v, json.syntax_error);
}
```

| Function | Fails the test when |
| --- | --- |
| `equal<T>(T actual, T expected)`, `not_equal<T>(…)` | the values differ, or are the same; the message shows both |
| `near(float actual, float expected, float within = 0.000000001)` | they are further apart than `within` |
| `is_error<T, E>(!T result, type<E> kind)` | `result` is not an error of type `E` |
| `fail(string message)` | always |
| `skip(string reason)` | never: it ends the test and reports it as skipped |
| `temp_dir()` | gives a new empty folder that is removed when the test ends |

- **Failures:** a failed check, a failed `assert`, a panic or an error passed up by `try` fails the test, with the file, the line and the message.
- **Values in messages:** the compiler writes a description of any type for `equal`, as it writes the reading and writing code for `std.json`, so failures show records, arrays and maps in full.
- **Isolation:** The tests of each file run in their own process. A panic fails the test it happened in, and the runner starts a new process for that file's remaining tests, because destructors do not run after a panic and a later test could find a lock still held.
- **Running:** `pplc test` runs every test. `--filter <text>` runs those whose names contain the text, and `-j <n>` runs files in parallel. A test that runs longer than 60 seconds fails, and `--test-timeout <s>` changes that.
- **Access:** a `test` block can use the private members of its own file, so tests can sit next to the code they check.
- **Builds:** `test` blocks and `std.test` are compiled only by `pplc test`, never into a normal build.
- **Result:** `pplc test` exits with 0 when every test passes or is skipped, and 1 otherwise.

### 19.9 SQL databases

`std.sql` holds what every database driver shares, and is portable. Each driver is a module under it that gives a connection; `std.sql.sqlite` is the first, and is C only, because it calls SQLite's own C library (section 15.6) and links `-lsqlite3`. `std.sql.mysql` and `std.sql.pgsql` need no C library of their servers.

```
import std.sql;
import std.sql.sqlite;

record product {
    int id;
    string name;
    float price;
    ?string note;
}

sqlite.database db = try sqlite.open("shop.db");          // ":memory:" for one in memory
try db.exec("create table if not exists products (id integer primary key, name text, price real, note text)");
sql.done added = try db.run(sql.raw(sql.any_row, "insert into products (name, price) values (?, ?)", ["Pen", 2.5]));
echo added.last_id ?? 0;

array<product> cheap = try db.fetch_all(sql.raw(product, "select * from products where price < ? order by price", [10]));
foreach (cheap as p) {
    echo p.name, " ", p.price;
}
?product one = try db.fetch_one(sql.raw(product, "select * from products where id = ?", [1]));
int count = try db.get(sql.raw(int, "select count(*) from products"));
```

- **Values:** `sql.value` is `std.data`'s `value` (section 19.18): `int`, `float`, `string`, `bytes`, `bool`, `null`, `decimal`, and `std.time`'s `date`, `clock_time`, `datetime` and `instant`. Values reach a statement only as `?` parameters, bound by the driver, so a value can never change the SQL. SQLite stores a `bool` as 1 or 0 and reads it back as an `int`.
- **SQLite and decimals, dates and times:** SQLite has no such values. `std.sql.sqlite` binds one as the text SQL writes for it (`sql.written`), and a query gives back the text, which a record's field of that type reads (Rows as records). A column that holds decimals is declared `text`: SQLite turns the digits into a float in a `numeric` column, and compares them as text in a `text` one, so sums and comparisons of decimals belong in the program.
- **Calls of a connection.** A query is an object: an `sql` block (section 14.16), which is checked against the tables when the program is built, or `sql.raw`, which holds SQL as text.

| Call | Returns | Notes |
| --- | --- | --- |
| `fetch_all(q)` | `!array<R>` | Every row, read before it returns |
| `fetch_one(q)` | `!?R` | The first row, or `null` |
| `get(q)`, `get(q, default)` | `!V` | The value of a query with one column. Without a row it is `default`, or an error when none is given |
| `run(q)` | `!sql.done` | For a statement that gives no rows: `affected: int` and `last_id: ?int` |
| `stream(q)` | `!sql.cursor<R>` | The rows one at a time |
| `fetch_multi(q)` | `!array<array<R>>` | Every result of a procedure that gives several |
| `insert(table, row)`, `update(table, row)`, `delete(table, key)` | section 14.15 | From the module `ddl` that the sql plugin writes |
| `begin()` | `!sql.transaction` | Starts a transaction |
| `exec(sql)` | `!void` | SQL as text with several statements, without values |

  - **SQL as text:** `sql.raw(type<T> row, string sql, array<sql.value> values = [])` gives a query for all of these calls. It is for what a block cannot say: a statement put together while the program runs, a table whose name is in a variable, `call` of a stored procedure, or something that only one database has. Values belong into the `?` and never into the text.
  - **What its rows are:** with a record, each column fills the field of the same name (Rows as records). With `int`, `string` or another simple type, the query must have one column. With `sql.any_row`, the columns are looked up by name while the program runs.
  - **How values travel** is the connection's choice, as for blocks: escaped into the text for a server, bound for SQLite. The driver finds the `?` with the rules of its dialect, so one in a text, a quoted name or a comment is no parameter.
  - **For every database:** the calls are extension methods of `sql.connection` (section 10.8), written once in `std.sql`, and a file has them with `import std.sql;`.

- **Rows one at a time:**

  ```
  sql.cursor<product> c = try db.stream(<:sql select * from product :>);
  foreach (c as row) {
      product p = try row;              // the connection may break in the middle
      try out.write(p.name);
  }
  ```

  A cursor is a resource that `foreach` goes through, and one made in the `foreach` itself closes with the loop. Each item is `!R`; after an error there are no more. The driver reads up to 100 rows at a time. Leaving the loop early and closing the cursor ends the query. While it is open it holds the connection (`@holds`, section 9.6), so another query on it is a compile error.
- **Transactions:**

  ```
  sql.transaction t = try db.begin();
  discard try t.run(<:sql insert into account … :>);
  discard try t.run(<:sql update stock … :>);
  try t.commit();
  ```

  - A transaction is a resource and a `sql.connection`: it has all the calls above, and goes to every function that takes a connection.
  - **Without `commit()` all of it is undone** when its scope ends, also when `try` or `return` leaves early. `rollback()` does it at once. After either of them the only thing left to do is to close it; any other call gives an error. So does every call after the database has ended the transaction by itself, as MySQL does at a deadlock and before a `create table`: nothing that follows is kept by accident outside of it.
  - It holds the connection while it is open, so a statement cannot go past it: `db.run(…)` is a compile error there, and a panic through an object or a closure that refers to `db` (section 9.2).
  - **One inside another:** `t.begin()` starts a part that is undone or kept by itself, with a savepoint. It holds `t`.
  - **SQLite** starts one with `begin immediate`, which waits for the lock to write at once. With a plain `begin` the first change would fail when another connection has changed something since the first read.
  - After a panic, or when the program is killed, the database undoes what was open.

- **Connections:** `sql.connection` is an interface with `dialect(): string`, `exec(string sql): !void`, `quote(sql.value v): string`, which writes a value as that database's SQL literal for logs, and what the calls above are made of: `read`, `read_all` and `open` run a `sql.command`, `writes_values()` says whether values go into the text, and `depth()` how many transactions are open. A driver's connection is a resource that implements it, so code written against `sql.connection` works with every driver. Section 14 writes this type as `connection`.
- **Plain rows:** `sql.any_row` is `data.row` and `sql.value` is `data.value` of section 19.18, under the names they had first. It has `names` and `values`, `get(name): sql.value` and `at(i): sql.value`, which give `null` for a column that is not there, `has(name)` and `text(name)`. `sql.text(v)` writes any value as text and `sql.hex(b)` writes bytes as hex digits. The name `sql.row` is kept for the base class of section 14.15.
- **Rows as records:** with `sql.raw(T, …)`, each field of the record `T` takes the column of the same name. A missing column is an error, unless the field has a default, which it then keeps. The compiler writes the reading code for each record type, as it does for `std.json`. A field's type is `int`, `float`, `string`, `bytes`, `bool`, `decimal`, `time.date`, `time.clock_time`, `time.datetime` or `time.instant`, one of these with a rule (section 3.12), or any of them with `null`; any other type, and a type that is not a record, is a compile error at the call. A value that breaks a rule is an error that names the column and says what is wrong. While the program runs, a value that does not fit its field is an error that names the column: an `int` fits a `float` field, text fits a `bytes` field, an `int` fits a `bool` field, where anything but 0 is true, and a decimal without a fraction fits an `int`, as MySQL's `sum` of whole numbers is one. A field may also be a `uint64`, an enum with texts or numbers, or a set of an enum with texts, which reads MySQL's `a,b`. A field whose name ends with `_`, as `type_`, also takes the column without it.
  - **Decimal, date and time fields:** such a field also takes the text that SQL writes for its value, so that it reads what a database without such values keeps (SQLite): `'12.50'`, `'2026-12-24'`, `'15:16:26.5'`, `'2026-12-24 15:16:26'` with a space or a `T`. A `decimal` field takes an `int` and a `float` too. A `time.instant` field takes text with `Z` or an offset, a date and time without one as UTC, and an `int` as seconds since 1970. Text that is no such value is the error above.
  - **`sql.written(v): ?string`** gives that text for a decimal, a date or a time, and `null` for any other value; a `time.instant` is written as its date and time in UTC.
- **Errors:** `sql.sql_error` carries `sql`, the statement, `code`, the driver's own error number, and `state`, the five characters of SQL's `sqlstate` that a server gives, such as `23505` from PostgreSQL for a key that is there already, beside `message`. `state` is empty with SQLite, and `code` is 0 with PostgreSQL, which has no numbers. A wrong number of parameter values and a query that holds more than one statement are errors too. So are SQL text that holds a NUL character and a text column that is not valid UTF-8; a NUL in a `?` value is fine.
- **Prepared statements:** a connection keeps the statements it has prepared and reuses them when the same SQL text runs again, as section 14.16 describes. A connection keeps up to 64, and drops the one used longest ago to make room.
- **Text order and search:** a statement for SQLite may name the collations of section 19.17, as in `order by name collate turkish`, and has their searches as functions: `contains(text, part)`, `starts_with`, `ends_with` and `like_text(text, pattern)`, each with a collation's name as an optional third argument, as in `where contains(name, ?, 'turkish')`. They give 1 or 0, and 0 for null and for bytes. SQLite's own `like` and `lower` know the case of A to Z only. Such a search reads every row, as `like '%…%'` does.
- **Conditions:** `sql.where(db, c, ?columns = null, ?order = null): !sql.clause` writes a condition of section 19.20 for after `where`, in the dialect of `db`. The clause has `text` and `params`, the values of its `?` in their order, so a statement goes on with `"… where " + c.text` and `c.params`. Names of columns are quoted and values are parameters. `columns` is a map from the names that the conditions may use to the SQL of each, as `["city" => "c.name"]`; another name is an error. Conditions from outside the program must be given with it, or they may name any column of the tables. An empty list is `1 = 1`, so a `delete` should test `is_empty()` first.
- **SQLite:** `sqlite.open(path): !sqlite.database` opens or creates a file, `db.busy_timeout(duration)` sets how long a statement waits for another connection's lock, and `sqlite.version()` gives the library's version. The database closes when its owner's scope ends (section 9.6). `sqlite.reuse(path): !sqlite.database` opens it as `open` does, but takes a connection that an earlier `reuse` of the same path gave back, and gives its own back when it closes (up to 16 a path, for any thread of the process), so a server that opens the database on every request reads the file's schema once a connection rather than once a request; a connection given back keeps its prepared statements, each reset and without the values it was given, so the next request prepares nothing again, and it keeps no open transaction. SQLite's count of its own memory is turned off before its first connection, since it takes one lock for every thread on each allocation.
  - **Stopping a statement:** `db.stop_number(): int` gives the connection a number, and `sqlite.stop(int number)` stops the statement that it runs, from any thread: a window's **Stop** button, for a statement on a thread of its own. The statement ends with the `sql.sql_error` of code 9, `interrupted`, and what it changed is undone; the next one runs as usual. `stop` does nothing when no statement runs or the connection is closed. MySQL and PostgreSQL stop one from another connection, with `kill query` and `pg_cancel_backend`.
- **MySQL and MariaDB:** `std.sql.mysql` speaks the servers' own protocol over `std.net`, so a program that imports it links no client library of MySQL; it links OpenSSL, for `std.tls`. `mysql.connect(mysql.options(user: "shop", password: p, database: "shop")): !mysql.database` signs in over TCP (`host`, `port`, by default `127.0.0.1` and 3306) or, with `socket`, over a Unix socket; `timeout` (30 seconds) is how long connecting and each answer may take. The connection closes when its owner's scope ends, and `db.server_version()` gives the server's version.
  - **Statements:** `exec` sends its SQL as text and may hold several statements. The other calls send one statement with its values written in it by the server's own rules, so nothing is prepared there for a statement that runs once. A block with `prep` is prepared on the server and gets its values apart from the SQL.
  - **Values read:** whole numbers are `int`, and an unsigned `bigint` above what an `int` holds is a `decimal`. `float` and `double` are `float`, and `bit` is an `int`. `decimal` is a `decimal`; one with more than the 38 digits that holds (MySQL's has up to 65) is a `string` with its digits. JSON is its text.
  - **Dates and times read:** `date` is a `time.date`, `datetime` a `time.datetime`, and `timestamp` a `time.instant`, to the microsecond. `time` is a `time.clock_time` when it is a time of day; MySQL's `time` is also a length of time from -838 to 838 hours, and a negative one or one of 24 hours or more is a `string` as MySQL writes it, such as `-12:00:00`. A date that no calendar has, such as the `0000-00-00` that MySQL keeps for one it could not read, is `null`.
  - **Time zone:** `connect` sets the connection's `time_zone` to UTC, so a `timestamp` is read and sent as the moment it is. `now()` and the other clock functions of SQL therefore answer in UTC on this connection.
  - **Values sent:** a `decimal` goes as its digits, exactly; a `time.date`, `time.clock_time` and `time.datetime` as MySQL's own date and time values; a `time.instant` as its date and time in UTC. `binary`, `varbinary` and the blobs are `bytes`. Texts are UTF-8 (`utf8mb4`). A `float` that is an infinity or a NaN is sent as `null`, since MySQL stores neither.
  - **Rows changed:** `affected` counts the rows a statement matched, as with SQLite, also those whose values stayed what they were.
  - **TLS:** with `tls: true` the connection is encrypted, and the server's certificate must be for `host`, a name or an address, and from an authority that the system trusts or one in the file `tls_ca` (PEM); there is no way to leave the check out. A server that does not speak TLS is an error then, with code 2026 as for a certificate that is not trusted. Over a Unix socket `tls` does nothing.
  - **Signing in:** `mysql_native_password` and `caching_sha2_password`. When the server wants the password itself, as `caching_sha2_password` does at a user's first sign-in, the driver sends it only through TLS or over a Unix socket and gives an error otherwise.
  - **Errors:** `code` is the server's error number, or the MySQL client library's number for the same trouble where the server gave none (2002 cannot connect, 2013 connection lost). After an answer that could not be read to its end the connection gives only errors. A statement still running at the thread's deadline gives `time.cancelled`.
  - **Not supported:** `load data local infile`, which is refused; compression.
- **PostgreSQL:** `std.sql.pgsql` speaks the server's own protocol over `std.net`, so a program that imports it links no `libpq`; it links OpenSSL, for `std.tls`. It is for version 10 and later. `pgsql.connect(pgsql.options(user: "shop", password: p, database: "shop")): !pgsql.database` signs in over TCP (`host`, `port`, by default `127.0.0.1` and 5432) or, with `socket`, over the Unix socket at that path or in that folder, as `/var/run/postgresql`. Without `database` it is the one with the user's name. `timeout`, `tls` and `tls_ca` are as for MySQL, and `application` is what the server's lists call the program.
  - **Statements:** `exec` may hold several. The other calls send one statement with its values written in it, and the server refuses a text with more. A block with `prep` is prepared on the server and gets its values apart from the SQL; when its table has changed since, it is prepared again. There a value has the type of its place, and one with no such place, as in `select ?`, is a text: write `cast(? as integer)`. A `?` in the SQL is always a value, so an operator of PostgreSQL with a `?` is written as its function, `jsonb_exists(a, 'b')`.
  - **`db.stream`** gets the rows from the server in parts of 1000, so a cursor that closes early costs no more than that.
  - **Keys that the database makes:** PostgreSQL gives them only with `returning`. `db.insert` asks for the primary key by itself. After any `insert … returning`, `last_id` is the first column of the last row when that is a whole number, and `null` without `returning`.
  - **Values read:** the integer types and `oid` are `int`, `real` and `double precision` are `float`, `boolean` is `bool`, `numeric` is a `decimal`, or a `string` with its digits when it has more than 38 of them or is `NaN`, and `bytea` is `bytes`. `date`, `time`, `timestamp` and `timestamptz` are a `time.date`, `time.clock_time`, `time.datetime` and `time.instant`, to the microsecond; what these cannot say, as `infinity`, `24:00:00` or a year before Christ, is a `string`. Every other type, such as `uuid`, `jsonb`, `interval`, an enum or an array, is the text that PostgreSQL writes for it.
  - **Values sent:** all kinds of `sql.value`, a float that is an infinity or a NaN too. A `time.instant` goes with its zone. A text with a NUL character is an error, since PostgreSQL has none; `bytea` takes it as `bytes`.
  - **Time zone:** the connection's is UTC. A `timestamptz` is the same moment under any other that a statement sets.
  - **Transactions:** after a statement that failed, PostgreSQL refuses all others until the transaction ends, and undoes it even at `commit`. `t.commit()` is an error then, with the state `25P02`. To go on after an error that may come, put the statement into a part of its own with `t.begin()`.
  - **Signing in:** SCRAM-SHA-256, where the server has to prove that it knows the password too, and MD5 for old servers. A server that wants the password as it is gets it only through TLS or over a Unix socket.
  - **Errors:** `message` has the server's detail and hint too. Where the server gave none, `state` is `08001` for no connection and `08006` for a lost one. A statement still running at the thread's deadline gives `time.cancelled`.
  - **`db.check(string statement): !void`** has the server read a statement without running it.
  - **Not supported:** `copy` to and from the program, `listen`, and signing in with Kerberos or a certificate.
- **One thread:** a connection stays in the thread that made it.
- **Kept connections:** `sqlite.reuse(path)`, `mysql.reuse(…)` and `pgsql.reuse(…)` take a connection to the same database that an earlier one gave back, when there is one. Closing gives it back, up to 16 for each database, and any thread may take it. It is for a server, whose controllers open the database for each request. A connection comes back without an open transaction and with the settings it was opened with.

### 19.10 Shared memory

`std.shm` gives memory that several processes see at once, and a way to hand it from one process to another. It is C only. `std.shm` has the memory itself, `shm.block`, which works on Linux and on Windows. What hands blocks, files and sockets from process to process, `link` and `channel`, is in `std.os.unix` (section 19.27). A web server uses it for counters that workers write and a router reads, and for handing a finished response from a child process to its parent without copying it through a pipe.

```
import std.os.unix;
import std.shm;

shm.block stats = try shm.create(64);      // 64 bytes, all zero
discard stats.add(0, 1);                    // slot 0, atomically
int requests = stats.load(0);

unix.pair p = try unix.link_pair();
unix.link to_router = p.take_first();
shm.block view = try stats.read_only();
try to_router.send(view);                   // the router can read, never write

shm.block body = try shm.create(page.length);
body.write(0, page);
try body.seal();                            // nobody can change it any more
try to_parent.send(body);
```

- **shm.block:** a resource over memory the operating system shares (a memfd on Linux). A child made by fork after the block was created sees the same memory. `size()` is in bytes; `read(at, count)` copies bytes out as `bytes`, and `write(at, data)` copies them in.
- **With a name:** `shm.create_named(string name, int size)` makes a block that another program opens with `shm.open_named(string name)`, for programs that are not parent and child, and the only way on Windows. Only programs of the same user can open it. A name has letters, digits, `_`, `-` and `.`, does not begin with `.` and is at most 64 long. `create_named` of a name that is taken gives `fs.already_exists`, and `open_named` of one that nobody has made `fs.not_found`. The name goes when the block that made it is closed, or when that program ends, also when it was killed; those who have it open keep the memory. A block with a name cannot be sealed, since others may open it for writing at any time.
- **On Windows** a block has no descriptor, so `fd()`, `read_only()` and `seal()` are not there: a program for Windows that calls one does not compile (section 19.27).
- **Slots:** slot `i` is the 8 bytes from `i * 8`, an `int`. `add(slot, amount)` gives the new value, `load`, `store` and `compare_exchange(slot, old_value, new_value)` work as on `atomic<int>` (section 11.6), and they are atomic across processes as well as threads. `slots()` is how many whole slots the block holds. There are no locks between processes, because a process that panicked while holding one would leave every other process waiting; counters and flags in slots never need one.
- **Panics:** a position or slot outside the block, a write, `add`, `store` or `compare_exchange` on a block that is not writable, and overflow in `add` panic, as an out-of-range index does (section 8.5).
- **Read-only:** `read_only()` gives a second view of the same memory with its own read-only descriptor, so a process it is sent to does not write to it by mistake. It is no protection from a hostile program that runs as the same user, since the system lets such a program open the descriptor again for writing; `seal` is. `is_writable()` says which a block is.
- **Sealing:** `seal()` fixes the contents and the size for every holder, in every process, so a receiver can trust that what it reads will not change. It fails while another holder can still write to the block. A sealed block is no longer writable, and `is_sealed()` tells a receiver it was sealed.
- **unix.link:** one end of a Unix stream socket that carries blocks, connections and listeners, in the order they were sent. `send(b)` gives the other end a block over the same memory, writable only when `b` is writable and not sealed; the sender keeps its own `b`. `receive()` waits for the next block and gives `unix.closed` once the other end is closed. Each thing must be received as what it is; anything else is an error, and what came is closed.
- **Handing over sockets:** `send_connection(move net.connection c)` hands a connection to the other process together with the bytes this side has read from it but not used, which the receiver's `receive_connection()` reads first, so a router can read a request's first line and pass the rest on. `send_listener(net.listener l)` shares a listening socket and keeps it here too, so a new process can take over while the old one finishes; `receive_listener()` gets it.
- **Making links:** `unix.link_pair()` gives a `unix.pair` holding both ends; `take_first()` and `take_second()` each give one end once, and an end not taken closes with the pair. After a fork, each process takes the end it uses and closes the pair, so the link sees the other side close. Programs that are not parent and child meet over a Unix socket (section 19.11) and turn the connection into a link with `unix.link_over(move net.connection c)`, which fails when bytes were read from it but not used. `unix.adopt_link(fd)` takes over a Unix socket that C code opened.
- **Numbers for C:** `block.fd()` and `link.fd()` give the operating system's descriptor, for C calls such as sendfile. The resource still owns it and closes it.
- **Hosting:** code uploaded to a shared host must not reach `std.shm` or `std.os`, since a name or a descriptor it was given could reach another site's memory; the server's list of allowed modules leaves them out.

- **Files on a link:** `link.send_file(io.file f): !void` sends an open file of any kind, a plain file, an unnamed file or a pipe, after flushing what this side wrote; both processes then share it and its position. `link.receive_file(string name): !io.file` takes it, open for what its descriptor allows; `name` is what errors about it call it.
- `block.read_only()` opens the block again through `/proc`, so it works only in a process that has `/proc`.
- **Channels:** a `unix.channel` carries messages: bytes and up to 32 descriptors of any kind (files, sockets, pipes, memory files, other channels) that travel together. `unix.channel_pair()` gives a `unix.channel_ends` with `take_first()` and `take_second()`, as for links. `send(bytes data, array<int> fds = [])` sends one message, and the descriptors stay open on this side too; `receive()` waits for the next `unix.message` (`data` and `fds`), giving `unix.closed` once the other end is closed, and `receive_within(ms)` gives null when nothing came in time. The receiver owns the descriptors that came: `unix.adopt_file(fd, name)`, `unix.adopt_connection(fd)`, `unix.adopt_listener(fd)` and `unix.adopt_channel(fd)` take them over, and `unix.close_fd(fd)` closes one that is not used.

  ```
  unix.channel_ends p = try unix.channel_pair();
  try to_worker.send(b"request 7", [client.fd(), body.fd()]);
  unix.message m = try from_router.receive();     // m.data, m.fds
  net.connection c = unix.adopt_connection(m.fds.get(0) ?? -1);
  ```

  A channel is a Unix `SOCK_SEQPACKET` socket, so each message arrives whole and two messages never mix, even when several threads send on one end at once. A message of any size may be sent: past 64 KB its bytes go in a sealed memory file that travels as one more descriptor and is read and closed by `receive`. **Numbers for event loops:** `channel.detach()` gives up the socket for a program that keeps its sockets as numbers, and `unix.send_on(socket, data, fds)` and `unix.receive_on(socket, timeout_ms)` work on such a number. **The format,** for C code that speaks to a channel: each record starts with a kind byte, `M` followed by the message's bytes, or `L` followed by the length (8 bytes, the low byte first) of bytes in the record's last descriptor, a sealed memory file; the other descriptors are the message's own.

### 19.11 Networking

`std.net` opens Unix and TCP sockets. It is C only. A `connection` is an `io.reader` and an `io.writer` (section 19.4), so code that takes any stream takes a socket too, and the links of `std.os.unix` can hand connections and listeners to another process (section 19.10).

```
import std.net;

net.listener l = try net.listen_tcp("", 8080);      // every address
while (true) {
    net.connection c = try l.accept();
    c.set_timeout(30s);
    ?string first = try c.read_line(limit: 8192);
    try c.write("HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok");
}

net.connection db = try net.connect_unix("/run/app/db.sock", timeout: 2s);
```

**Listening and connecting**

| Function | Result | Notes |
| --- | --- | --- |
| `listen_tcp(string host, net.port port, int backlog = 128)` | `!net.listener` | `host` is an address, a name, or `""` for every address; port `0` lets the system pick one, read back with `port()` |
| `listen_unix(string path, bool replace = false, int backlog = 128)` | `!net.listener` | With `replace`, an old socket file at `path` is removed first; a file that is not a socket never is |
| `connect_tcp(string host, net.port port, ?duration timeout = null)` | `!net.connection` | Tries each address the name has, within one time limit |
| `connect_unix(string path, ?duration timeout = null)` | `!net.connection` |  |
| `pair()` | `!net.connection_ends` | Two connections of this program that are connected to each other; `take_first()` and `take_second()` each give one end once, and an end not taken closes with the pair |
| `adopt_connection(net.socket_handle socket)` | `!net.connection` | Takes over a connected stream socket that the program's C code opened |
| `adopt_listener(net.socket_handle socket)` | `!net.listener` | The same for one that listens |
| `socket_of(net.connection c)`, `listener_socket_of(net.listener l)`, `udp_socket_of(net.udp_socket u)` | `net.socket_handle` | The socket, for C code; the resource still owns it |

- **listener:** a resource with `accept(?duration timeout = null): !net.connection`, `port()` and `fd()`. Closing a Unix listener removes its socket file, unless another file has taken its place, and a listener received over a link never removes one.
- **connection:** a resource. `read(int max)` gives what has come so far, up to `max` bytes, and waits only when nothing has; empty bytes mean the other side closed. A connection that broke off is `net.closed` in every read, because data may be missing. `read_exactly(int count)` waits for exactly that many. `read_line(int limit = 1048576)` gives `!?string` without its `\n` or `\r\n`, `null` at the end, and an error for a line longer than `limit` bytes, so a peer cannot fill memory with one endless line; `read_line_bytes` skips the UTF-8 check. `write(string)` and `write_bytes(bytes)` send everything before they return, so `flush()` does nothing. `send_file(io.file f, int offset = 0, ?int length = null)` sends `length` bytes of an open file from `offset`, or all that follow `offset` when `length` is `null`, without bringing them into the program; the file must be open for reading and be a regular file, and its own position does not move. When the file does not hold what was asked for, `send_file` is an error and sends nothing. `close_write()` ends this side's writing while it can still read. `peer()` is `"host:port"` for TCP and the path for a Unix connection that was opened with `connect_unix`. `fd()` gives the descriptor for C code.
- **Time limits:** `set_timeout(?duration limit)` limits each later read and write; `null` waits as long as it takes. No limit.
- **Ports:** a port is a `net.port`, a type with a rule (section 3.12): `@rule.range(0, 65535) type port = int;`. A number written in the program is taken as it is, as in `net.listen_tcp("", 8080)`, and one that is out of range is a compile error. A number from outside, such as a setting, is tested once with `net.port.checked(n)`, which gives an error, or `net.port(n)`, which panics. What `port()` of a listener or a socket and `from.port` of a datagram give is a `net.port` already, so it goes to `connect_tcp` and `send_to` as it is. 0 is no port of its own: to listen on, it stands for one that the system picks, the end of a Unix socket has it, and connecting or sending to it is an error of the system. `tls.connect`, `ssh.server`, `ssh.tcp`, the port of a tunnel and `mysql.options` have the same type.
- **Errors:** `net.refused` (nothing listens there, or no socket file at the path), `net.address_in_use`, `net.unknown_host`, `net.timed_out`, and `net.closed` (the other side closed before `read_exactly` got its bytes, or while this side was writing), each with the `address` and a `message`.
- **Signals:** writing to a socket the other side closed is `net.closed`, never a signal that ends the program.
- **Sockets of C code:** `net.socket_handle` is what the system itself calls a socket: its descriptor on Linux, its `SOCKET` on Windows, where the number that `fd()` gives is the runtime's own and of no use to C code. It is marked `@rule.resource_only` (section 9.6), so only a resource may hold one and only a function of an `unsafe` module may convert one from and to `int`; a program therefore meets it where it calls C.
  - **Adopting:** `adopt_connection` and `adopt_listener` give a resource that owns the socket and closes it. When the number is no open stream socket, or one that listens where a connection is asked for, or the other way round, they give an error and the socket stays the caller's. On Windows the program's C code starts Winsock for itself (`WSAStartup`), as each part of a program does there.
  - **A pair:** `net.pair()` is for waking a thread: C code, or another thread, writes a byte to one end, and the thread that waits in a read of the other goes on. It is a Unix socket pair on Linux. Windows has none, so there it is a TCP connection over `127.0.0.1` on a port that the system chooses, where the listener takes only the connection that it made itself and then closes. `adopt_connection` and `adopt_listener` are marked `@hosting_refused`, since a number can be any socket of the process.
- **Blocking:** every wait goes through the runtime, so a scheduler can be added later without changing PPL code.

- **Addresses:** `connection.local_address(): !net.address` and `peer_address(): !net.address` give `address { string host; net.port port; }`, the address as the system has it, also for a server that listens on every address. A Unix socket gives the path of the socket file, or `""` for the end that has none, and port 0. `peer()` stays as it was.
- **Credentials:** `connection.peer_credentials(): !net.credentials` gives `credentials { int pid; int user; int group; }` of the process at the other end of a Unix socket when it connected (`SO_PEERCRED`, Linux); a TCP connection gives an error.
- `listen_tcp` and `listen_unix` are marked `@hosting_refused`, so a restricted build refuses a call of either (section 15.11).
- **TLS (`std.tls`):** `tls.connect(string host, int port, ?duration timeout = null): !tls.connection` opens a TCP connection and speaks TLS over it, over OpenSSL. The connection is an `io.reader` and an `io.writer` with `read(int max)`, `write(string)`, `write_bytes(bytes)`, `flush()` and `peer()`; empty bytes mean the server ended the connection. The server's certificate is always checked, against the system's certificate authorities (OpenSSL's default paths, or the file `SSL_CERT_FILE` names) and against `host`, and there is no way to turn the check off; a certificate that is not trusted is `tls.failed` with the reason. TLS 1.2 is the oldest version spoken. Each wait (connecting, the handshake, each read and write) has a limit of 10 seconds without `timeout`. A program that imports `std.tls` links `-lssl -lcrypto`, so OpenSSL and its headers must be where it is built; that is why it is a module of its own. `tls.upgrade(move net.connection tcp, string host, ?duration timeout = null, string ca_file = ""): !tls.connection` speaks TLS on a connection that is already open, for a protocol that begins in the clear, as a database's does; the connection becomes the TLS connection's. With `ca_file`, a certificate may also come from an authority in that file (PEM), and is checked all the same. A `host` that is an address is looked for among the addresses that the certificate names.
- **On Windows:** what a program prints and which errors it gets are the same, with these differences.
  - **TLS** is the system's own (Schannel), so no OpenSSL is needed. The certificate is checked against the authorities that Windows knows, or those in the file that `SSL_CERT_FILE` names, and `upgrade`'s `ca_file` adds its own; the texts of some errors differ. It speaks TLS 1.2 only, also on Windows 11: a server that takes nothing but TLS 1.3 cannot be reached yet.
  - **Unix sockets** need Windows 10 of 2018 (version 1803) or later, and `peer_credentials` is an error.
  - **Listening** on a port that another program listens on is always an error, also when that program lets others in.
  - **Interfaces** have the names that Windows shows, such as `Ethernet`.

**Datagrams (UDP)**

```
import std.net;

// A server that local clients find without knowing its address.
net.udp_socket s = try net.bind_udp("", 4040, reuse: true);
while (true) {
    net.datagram d = try s.receive();
    if (d.data == b"who serves app?") {
        try s.send_to(b"app at 8080", d.from.host, d.from.port);
    }
}

// A client that asks every machine of its network.
net.udp_socket c = try net.bind_udp();
try c.set_broadcast(true);
try c.send_to(b"who serves app?", "255.255.255.255", 4040);
net.datagram answer = try c.receive(timeout: 2s);       // answer.from is the server
```

- **`net.bind_udp(string host = "", net.port port = 0, bool reuse = false): !net.udp_socket`** opens a UDP socket. `host` is an address of this machine, `""` for every IPv4 address, or `"::"` for every address, IPv6 and IPv4. Port `0` lets the system pick one, read back with `port()`. With `reuse`, other sockets may be bound to the same port, as every program that hears one broadcast port or one multicast group on a machine must be. It is marked `@hosting_refused`.
- **Sending and receiving:** `send_to(bytes data, string host, net.port port): !void` sends one datagram; a name is looked up when it differs from the last one sent to. `receive(int max = 65535, ?duration timeout = null): !net.datagram` waits for the next one and gives `datagram { bytes data; address from; }`. A datagram comes whole or not at all: nothing says whether one arrived, and two may arrive in another order than they were sent in. Of a datagram longer than `max`, the rest is dropped. A datagram of more than 65507 bytes (IPv4) is an error, and one of more than about 1200 bytes may be lost on the way, since no path promises more.
- **A socket's family** is that of the address it is bound to. An IPv4 socket sends to IPv4 addresses; a socket bound to `"::"` sends to both, and an IPv4 sender is shown by its IPv4 address. `""` is IPv4, the family that has broadcast.
- **Time limits:** `set_timeout(?duration limit)` limits each later `receive` that has no time limit of its own, and each send that has to wait; past it they give `net.timed_out`.
- **Connected sockets:** `connect(string host, int port): !void` makes the socket send to one address with `send(bytes data)` and hear datagrams from there alone; `receive` then gives `net.refused` when the system learns that nothing listens there. `disconnect()` takes it back; the socket keeps its port.
- **Broadcast:** `set_broadcast(bool on): !void` lets the socket send to a broadcast address, `"255.255.255.255"` or the `broadcast` of an interface; sending to one without it is an error that says so. IPv4 only. A router does not pass a broadcast on, so it reaches the local network alone.
- **Multicast:** `join_group(string group, string on = ""): !void` makes datagrams sent to a group, such as `"239.255.42.99"` or `"ff02::1234"`, come to the socket, and `leave_group` ends that. `on` is the name of the interface to join on, or for IPv4 an address it has; `""` lets the system choose. `set_multicast_interface(string name)` chooses the interface that datagrams to a group leave by, `set_multicast_hops(int hops)` how many routers they may pass (1, the local network), and `set_multicast_loop(bool on)` whether this machine's own sockets in the group hear them (They do).
- **Other options:** `set_hops(int hops)` for every datagram, `set_receive_buffer(int size)` and `set_send_buffer(int size)`, `local_address()`, `port()` and `fd()`.
- **`net.interfaces(): !array<net.interface_address>`** lists the addresses of this machine's network interfaces: `interface_address { string name; int index; bool ipv6; string address; string netmask; string broadcast; bool up; bool loopback; bool multicast; }`. A machine on several networks sends a broadcast to the `broadcast` of each, since `"255.255.255.255"` leaves by one interface.
- **Opening a path between two machines behind routers (hole punching):** a router lets in only answers to what its own side sent. `udp_socket.reach(string host, int port, bytes probe, duration timeout = 10s, duration every = 200ms): !net.datagram` sends `probe` to the peer's public address every `every` until a datagram comes from there, and gives that datagram; `net.timed_out` when none came. Before it returns it sends `probe` three times more, because the peer's router may have dropped the earlier ones; so probes may still come after `reach`, and a program passes over them. Both peers call it at about the same time, each with the other's public address, from the socket whose address they told. After it, the two send to each other with `send_to`, and each sends something every 15 seconds or so, because a router forgets a path that is silent. Datagrams from other addresses that come during `reach` are dropped.
- **`std.net.stun`:** `stun.public_address(net.udp_socket s, string server, net.port port = 3478, duration timeout = 1s, int tries = 3): !net.address` asks a STUN server (RFC 8489) which address and port the datagrams of `s` come from, as the internet sees them. That is the address a peer is given; how the two peers pass their addresses to each other, through a server that both reach, is the program's own. A server that answers with an error gives `stun.refused_by_server` with its `code`. Routers that give a socket a different port for every address it sends to cannot be passed this way: such a socket gets different answers from two STUN servers, and its traffic then goes through a server that relays it.
- Datagrams over Unix sockets, the address that a datagram was sent to, TURN relays and encryption (DTLS) are not part of it.

**std.net.ssh**

```
import std.net.ssh;

ssh.session s = try ssh.connect(ssh.server(host: "example.com", user: "deploy"));

ssh.tunnel db = try s.tunnel(ssh.tcp(host: "127.0.0.1", port: 3306));
net.connection c = try db.connect();                    // to MySQL on that server

process.result r = try s.run(["systemctl", "is-active", "ocak"]);
try s.upload("site.zip", "/srv/abc/deploy/site.zip");
```

One login on another computer, with tunnels, commands and files over it.

- **The system's `ssh`** and `sftp` (OpenSSH) do the work, so `~/.ssh/config`, the agent and the known hosts count as in a terminal, and `host` may be a name from that file. One `ssh` keeps the login and the others go through it, so a tunnel or a command needs no new one. Without OpenSSH, `connect` is a `process.not_found`.
- **`connect(server to, password|key|null login = null, string trust = "", duration timeout = 15s): !session`**. `server` is `{ string host; string user = ""; int port = 0; string config = ""; }`, where `config` is another file than `~/.ssh/config`. `login` is `ssh.password(text: …)`, or `ssh.key(file: …, passphrase: …)`, or nothing for the keys that `ssh` finds and the agent.
- **The server's key is always checked,** and there is no way to skip that. A server that is not known is the error `ssh.unknown_host` with its `fingerprint`; when the user agrees, `connect` takes that as `trust` and `ssh` remembers the server. One that shows another key than before is `ssh.changed_host`.
- **Other errors:** `ssh.denied` for a login that was not accepted, `net.unknown_host`, `net.refused`, `net.timed_out`, `net.closed` once the connection has ended, and `ssh.failed` with what `ssh` said.

| `session` method | Result | Notes |
| --- | --- | --- |
| `tunnel(tcp\|unix target, ?int local_port = null)` | `!tunnel` | `ssh.tcp(host: "127.0.0.1", port: …)` or `ssh.unix(path: …)`, as the server sees it |
| `run(array<string> command, ?bytes input = null, ?duration timeout = null)` | `!process.result` | Runs a program there. Its words arrive as they are, whatever a shell would make of them |
| `shell(string line, …)` | `!process.result` | The same for a line of the shell there |
| `upload(string local, string remote, ?int mode = null, ?duration timeout = null)` | `!void` | The file takes the place of `remote` only when it is whole. `mode` is its permissions there, such as `0o644`; without it, those that it has here |
| `download(string remote, string local, ?duration timeout = null)` | `!void` | The other way, whole or not at all too |
| `list(string dir, ?duration timeout = null)` | `!array<string>` | The names in a folder, without `.` and `..` |
| `remove(string remote, ?duration timeout = null)` | `!void` | Removes a file |
| `is_open()` | `bool` | Whether the login is still there |

- **A tunnel** gives any number of connections: `t.connect(?duration timeout = null): !net.connection`. `t.path()` is a socket file at this end for a program that takes one; only this user can open it. With `local_port` the tunnel also listens on that port of 127.0.0.1, or for 0 on a free one, and `t.port` is its number: every user of this computer can then use it. Closing a tunnel leaves the open connections.
- **Nothing at the other end** shows only when a connection is made: it closes at once.
- **Files** go over SFTP, so an account that may do nothing else is enough, and `run` and `shell` are errors there. A path without `/` in front starts at the home folder of the login.
- **Passwords** are never on a command line. `ssh` reads one from a file in a folder that only this user can enter (`XDG_RUNTIME_DIR` when there is one), and the file goes as soon as the login is decided.
- **The end:** closing the session ends `ssh` and removes the folder. The same happens when the program is killed.
- The path of a socket at the other end has no `:`, which `ssh` cannot write. A login with a password tries no keys, and one with a key tries no other.
- **Not yet:** the size and date of files there, folders, and a command whose output is read while it runs.

### 19.12 HTTP

`std.http` reads and answers HTTP/1.1. A program answers requests with controllers, and `http.listen` opens a server that calls them. It is C only. The web server it belongs to is described in `ocak.md`.

```
import std.http;

record item { int id; string name; }

resource product implements http.controller {
    const string route = '/products/{id}';      // single quotes: `{id}` is text here

    fn get(int id): !http.response {
        return http.response.json(item(id: id, name: "pen"));
    }

    fn put(int id, http.request req): !http.response {
        item sent = try req.json(item);         // a body that does not fit answers 400
        return http.response.text("saved", status: 201);
    }

    destruct {}
}

http.server s = try http.listen("0.0.0.0:8080", threads: 32);
try s.serve();                                  // until the process is told to stop
```

**Controllers**

- A controller is a resource that implements `http.controller`, itself or through the abstract resource that it extends (A base for controllers below); a class cannot implement it. Its `destruct` runs when the request has been answered. The compiler finds every one in the program and writes a table of them into the program, so a server matches a request without looking a class up by name. An `abstract resource` is in no table.
- A new controller is made for each request. Its constructor takes nothing or the request, `construct(http.request req)`, and may fail, `construct(http.request req): !void` (section 9.6). Its fields belong to that request; a static is shared by every request.
- Its public methods are named after the verbs they answer: `get`, `query`, `head`, `post`, `put`, `patch`, `delete` and `options`. Any other public method is a compile error; a helper is `private`. A method returns `http.response` or `!http.response`.
- `query` also answers GET when the controller has no `get`. HEAD is answered by `get` or `query` with the body left out. OPTIONS is answered with the verbs the controller has, unless it has `options`. A verb it does not have is `405` with an `allow` header.
- An error a method returns is `500`, and its message goes to standard error, never to the client. An error that is an `http.refusal` answers with its `status` instead.
- **Error pages:** a class that implements `http.error_handler` makes the answers for errors of the whole program: those that controllers give, and 404 and 405 where none answers. `const int status = 404;` says for which, or 0 for every one that no other handler has, and `fn handle(http.request req, error e): http.response` makes the answer. Two for one status are a compile error. An answer that a controller makes itself, as `http.response.not_found()`, is no error and goes out as it is.
- A WebSocket has controllers of its own, which implement `http.wscontroller` (WebSocket controllers below).

**A base for controllers**

What all controllers of a site need stands in an abstract resource that they extend:

```
abstract resource shop_controller implements http.controller {
    protected sqlite.database db;
    protected ?user visitor;

    construct(http.request req): !void {
        this.db = try sqlite.reuse("shop.db");
        this.visitor = try find_visitor(this.db, req);
    }
    destruct {}

    fn has_role(string role): bool { … }
}
```

- A controller without a constructor has that of the base (section 9.2), so the request reaches it.
- It needs no `destruct` either: that of the base runs at its end (section 9.6).
- When the constructor returns an error, no method runs, and the error is the answer, as one that a method returns.
- A public method of the base is no verb of the controller, except one that has the name of a verb.

**Before and after a method**

An attribute with a method `before` or `after` runs around the methods it stands at. It is for what is not about one value: who may call, a scan for viruses, a log.

```
attribute record needs {
    string role;
    fn before(shop_controller c, http.request req): !void {
        if (!c.has_role(this.role)) {
            return http.refusal(status: 403, message: "not allowed");
        }
    }
}

resource product_controller extends shop_controller {
    const string route = '/products/{id}';

    @needs(role: "editor")
    @virus_scan
    fn post(int id, picture photo): !http.response { … }
}
```

- `fn before(C controller, http.request req): !void` runs before the method. An error ends the request: an `http.refusal` with its status, any other as `500`.
- `fn after(C controller, http.request req, move http.response res): !http.response` runs after it, and gives the answer to send, which may be another one. After an error it does not run.
- `C` is `http.controller`, or a resource that the controller is or extends. An attribute on a controller that does not fit its `C` is a compile error.
- **Order:** the constructor; each `before` in the order in which the attributes stand; then the parameters are read and checked; then the method; then each `after`, the last attribute first. So a stranger learns nothing about a form from its error messages.
- At the controller itself such an attribute is for all of its methods, and goes before those at a method. At the base it is for every controller that extends it.
- For a WebSocket controller an attribute with a `before` stands at the controller or at `on_open`, and runs before that; `C` is then `http.wscontroller`. One with an `after` cannot stand there.
- Attributes without these methods are data, as everywhere (section 4.8).

**Requests from other sites**

A browser sends the cookies of a site also with a form that stands on a page of somebody else. So a request that changes something and comes from another site is refused before the controller is made, with `403`:

- **Which requests:** `post`, `put`, `patch` and `delete`. `get`, `head`, `query` and `options` are to change nothing, and are not looked at.
- **How it is known:** browsers say where a request comes from. `sec-fetch-site` has to be `same-origin`, or `none` for what the user did alone. Without it, `origin` has to name the host and the port that the request is for. A request with neither comes from a program, not from a page, and passes: a payment service that reports a payment, an app, `client.fetch`.
- **Neighbours count as others.** To a browser `one.host.com` and `two.host.com` are the same site, and the cookie's `SameSite=Lax` does not keep them apart; here they are two.
- **`@http.from_anywhere`** at a method, a controller or a base of controllers lets such requests in. It is for an address that other sites post to, such as the page to which a payment service sends the customer back.
- **Pages** (`kind = pages`) are looked at in the same way. A page that others post to has the declaration `const bool from_anywhere = true;`.

```
resource payment_done implements http.controller {
    const string route = "/paid";

    @http.from_anywhere
    fn post(string reference): !http.response { … }

    destruct {}
}
```

- **A token in each form** is for a site that wants both. It is the site's own attribute with a `before`, because the site decides where its tokens are kept:

```
attribute record with_token {
    fn before(shop_controller c, http.request req): !void {
        !string given = http.input<string>(try http.given(req), "token");
        if (given is error || !hash.equal(given.bytes(), c.token().bytes())) {
            return http.refusal(status: 403, message: "the form is too old; load the page again");
        }
    }
}
```

**How often a method may be asked**

```
resource search implements http.controller {
    const string route = "/search";

    @http.rate(per_minute: 300)
    fn get(string q): !http.response { … }

    destruct {}
}

resource login implements http.controller {
    const string route = "/login";

    @http.rate(per_minute: 5, burst: 10)
    fn post(string email, string password): !http.response { … }

    destruct {}
}
```

- **`@http.rate`** at a method or a controller says how many requests of one address are answered: `per_minute`, `per_hour` or both, and `burst`, how many may come at once (a third of `per_minute` unless it is said, at least one). What `per_hour` allows may come all at once, so `per_hour: 3` is three and then one in each 20 minutes. The numbers are written out, since the host reads them in the table of routes. What stands at a method is before what stands at its controller, and that before what stands at its base. The others get `429 Too Many Requests` with `Retry-After`. The compiler writes it into the table of routes, so ocak's router keeps to it and such a request does not reach the site; `std.http`'s own server does the same.
- The number is a hint of the one who knows the method. ocak's configuration has the rate of the methods without a hint, the most that a hint can ask for, and the networks that may ask more often (spec/ocak.md, Rates).
- An IPv6 address counts as its `/64`, since that is what one customer has.

`http.limiter` counts something else than addresses, such as the tries at one account:

```
static readonly http.limiter tries = http.limiter(name: "login", count: 5, per: 15m);

fn sign_in(string email, string password): !user {
    try tries.take(email);
    user u = try find_user(email, password);
    tries.clear(email);
    return u;
}
```

- `take(string key): !void` counts one. Past `count` in `per` it is an `http.refusal` of `429`, with the time to wait as `Retry-After`. `left(string key): int` is how many there still are, and `clear(string key)` forgets the key.
- In a site of ocak the counts are in memory that ocak keeps for the group, so they are the same for every mode of requests and outlive a restart of the worker and a deployment, but not one of ocak. In other programs they are in the program's own memory.
- **A name that anyone can use up is a way to shut someone out:** with the e-mail address alone as the key, a stranger who types wrong passwords locks the customer out. Count the address and the e-mail together with a small number, and the e-mail alone with a large one.

**Answers that are kept**

```
resource content implements http.controller {
    const string route = '/about/{slug}';

    @http.cached(life: 10m)
    fn get(string slug): !http.response { … }

    destruct {}
}
```

- **`@http.cached(life: …)`** at a `get` lets the server keep the answer and give it to the next visitors without asking the site. In ocak the router keeps it. Nothing is kept without the attribute.
- **Never for someone who is known:** a request with a session's cookie or with `authorization` always goes to the site. An answer is not kept when it sets a cookie, is streamed or a file, has another status than 200 or more than 1 MB, says `private` or `no-store` in `cache-control`, or has a `vary` other than `accept-encoding`. What a `before` decides by another header is not seen, so such a method is not one for this attribute. `cookies: ["sid", "basket"]` in the attribute names the cookies that make a visitor known; without it, it is `sid`, the name that sessions have.
- **What makes two requests the same:** the host, the path, and those parameters of the query that the method takes. So `?utm_source=…` does not make another copy. A method that takes the `http.request` itself has all of the query.
- **`http.forget(string path)`** takes the answers of one path out, after an edit; with `*` at its end, those of every path that begins so. It works in a request, a WebSocket event and a task, and holds for the site's vhost. An answer that was being made meanwhile is not kept. A deployment or a new worker takes out everything.
- `std.http`'s own server keeps nothing.
- The answer goes out with `cache-control: no-cache` unless it has one of its own, so a proxy or a browser asks each time: `http.forget` does not reach them.

**Work at set times**

```
class clean_up implements http.task {
    const string schedule = "daily 03:00";

    static fn run(): !void { … }
}
```

- A class that implements `http.task` has a `const string schedule` and a static `run()`. The compiler finds them, as it finds controllers, and tests the schedule.
- **Schedules:** `every 10s`, `every 15m`, `every 2h`; `hourly :20`; `daily 03:00`; `monday 08:00`, with several days as `monday,thursday 08:00`; `monthly 1 04:00`. Times are of the time zone in `const string zone`, or else of the computer. `every` counts from midnight.
- **Not twice at once:** a task that is still running when its time comes again is left out that time.
- **After a stop:** when ocak was not running at the time, the task runs once when it comes back; a server of `http.listen(…)` keeps no times, and begins with the next one. `const bool catch_up = false` leaves it out. This is not for `every`.
- **Changed clocks:** a time that a day does not have comes later by what the day lacks, so 02:30 is 03:30 on that day, and one that comes twice runs once. `hourly` and `every` follow the hours that there are.
- `monthly 31` is the last day of a shorter month.
- In ocak tasks run in a process of their own, with its own limits, so heavy work does not slow the pages down (spec/ocak.md, Tasks). That process loads the site as a worker does, so `init()` of `http.site` runs in it too. `serve()` of `http.listen(…)` runs each task on a thread of the program, as long as it serves, and pide runs those of the site that it shows.
- An error of `run` goes to the log. The task runs again at its next time.

**Work for later** needs nothing more than a task and a table of the site's own. What is to be done is a row, written in the same transaction as the order that it is about; a row is done once, in the order of the rows:

```
class later implements http.task {
    const string schedule = "every 10s";

    static fn run(): !void {
        sqlite.database db = try open_db();
        foreach (try db.fetch_all(<:sql select * from automation where status = 'pending' order by id :>) as a) {
            string status = "success";
            if (r = done(a.func_name, a.parameters_json) is) {
                void: {}
                error: {
                    status = "fail";
                    discard log.warning(r.message);
                }
            }
            int id = a.id;
            discard try db.run(<:sql update automation set status = :status, executed_at = current_timestamp where id = :id :>);
        }
    }
}

fn done(string func_name, string parameters): !void {
    if (func_name == "create_invoice") {
        invoice_data d = try json.decode(parameters, invoice_data);
        try create_invoice(d.order_id);
    } else {
        return error("there is no function `{func_name}` for later");
    }
}
```

Work that was cut off in the middle is still `pending` and is done again, so a function has to stand being called twice.

**Routes**

| `route` | Answers |
| --- | --- |
| none, or `null` | The class's namespace and name: class `reports` in namespace `admin` gives `/admin/reports` |
| `"/about"` | That path |
| `'/products/{id}'` | Any one part in place of `{id}`, given to the method parameter named `id` |
| `"/docs/*"` | Everything under `/docs/`; the rest of the path is `req.rest` |
| `"*"` | Every path no other route takes |

- A route is one string literal. A part is fixed text of letters, digits, `-`, `.`, `_` and `~`, or a whole `{name}`; `*` may only be the last part. Two controllers whose routes every path fits alike are a compile error.
- A method parameter with the name of a `{name}` part takes that part: as it is for `string`, and as a number for `int`. A part that is not a whole number written in its one way (so not `007`) answers `404`. A parameter of type `http.request` takes the request. Any other parameter is filled by what the request sends (Parameters, below).
- Order: a route without `*` before one with it; among those the route with more fixed parts; among routes with `*` the longer one; and a fixed part before a `{name}` at the first place two routes differ. So `/products/new` is tried before `/products/{id}`.

**Early hints**

```
resource home implements http.controller {
    const string route = "/";
    const array<string> early_hints = ["</style.css>; rel=preload; as=style", "<https://cdn.example>; rel=preconnect"];

    fn get(): http.response { … }

    destruct {}
}
```

- `early_hints` is an array of string literals, each the value of a `Link` field, starting with the address in `<…>`. The server sends them in a `103 Early Hints` answer before the real one, so a browser can fetch what the page needs while the controller works: as soon as the route is known, before the controller is made (in ocak, by the router, while the request waits for its worker).
- Only for GET and QUERY of HTTP/1.1: never for HTTP/1.0, which knows no 1xx answers, never for HEAD, and never when a file of the static root answers. A 2xx answer to GET and QUERY has the same `Link` fields too, unless it has `Link` fields of its own, for clients that do not take a 103.
- A hint that is not a string literal, has a line break, or does not start with `<…>` is a compile error, and so are hints on a controller without `get` or `query`, and on a WebSocket controller. They are in the route table, and in `ppl_site_info` as `early_hints` of each route.
- Browsers take 103 answers only over HTTP/2 and later today; over HTTP/1.1 they help behind a proxy or CDN that passes them on.

**A request that must finish: `ignore_abort`.**

```
resource payment implements http.controller {
    const string route = "/pay";
    const bool ignore_abort = true;

    fn post(order o): !http.response { … }

    destruct {}
}
```

- A controller's method always runs to its end, whether or not its client is still there. `ignore_abort` decides what the server does when the client ends its side of the connection while the request runs. Without it, the server takes the client as gone: the connection is closed and the answer is dropped. With `const bool ignore_abort = true;`, the server keeps the connection, sends the answer, and closes then; a client that only closed its sending half still gets it.
- A streamed response of such a controller runs to its end when its client is gone: `w.write` gives no error, and what is written is dropped. Without `ignore_abort`, the next `w.write` gives an error, which ends the writer.
- The value is `true` or `false` written out; anything else is a compile error, and so is `ignore_abort` on a WebSocket controller. It is in `ppl_site_info` as `ignore_abort` of the route. `ocak` applies it; `std.http`'s own server does not.

**Parameters**

```
record address { string city; string country = "TR"; }

resource order implements http.controller {
    fn post(array<string> tags, address ship_to, ?string note, int copies = 1,
            ?http.upload receipt): !http.response {
        return http.response.text("ordered", status: 201);
    }

    destruct {}
}
```

- A parameter that is not a part of the path and not the request is filled, by its name, from what the request sends: the query string, and then the body of a request that is not GET or HEAD. A value of the body takes the place of a value of the query string with the same name. Names that no parameter has are ignored.
- The body is read when its `content-type` is `application/x-www-form-urlencoded`, `multipart/form-data`, or `application/json` (or ends with `+json`); JSON must be an object. A body of another kind is not read for parameters.
- The compiler writes the call that fills the parameters when it builds the program, and the values are read the way `json.decode` reads them (section 19.6), so every type that can be decoded can be a parameter: simple types, enums, arrays, records and classes. A function cannot.

| Parameter | Not sent | Sent empty, or `null` in JSON | |
| --- | --- | --- | --- |
| `string email` | `400` | `400` | Required |
| `?string email` | `null` | `null` | May be left out |
| `??string email` | `undefined` | `null` | Tells "not sent" from "cleared", for PATCH |
| `int page = 1` | `1` | `400` | The default stands in when nothing is sent |

- **Names with brackets** make lists and records in a query string or a form, as in PHP: `tags[]=a&tags[]=b` fills `array<string> tags`; `ship_to[city]=Izmir` fills the field `city` of the record `ship_to`; `lines[0][what]=pen` fills the first item of `array<line> lines`. Items are in the order of their numbers. JSON sends the same as it is: `{"tags": ["a", "b"], "ship_to": {"city": "Izmir"}}`.
- A plain name that is sent several times (`tag=a&tag=b`) is a list for an array parameter and its last value for any other; one value fills an array parameter as a list of one.
- **Text for numbers.** In a query string or a form every value is text, so `page=3` fills an `int`, and `1`, `true`, `on` and `yes` (or `0`, `false`, `off`, `no`) fill a `bool`. JSON stays strict: `"3"` does not fill an `int`.
- A value that is missing or does not fit answers `400 Bad Request` with a line that names it as the form does, such as `expected a whole number at lines[0][count], found the string "many"`. The method does not run.
- **Types with rules** (section 3.12) are parameters like others: `adult_age age` takes only what keeps its rule, and anything else answers `400`, as in `age: must be from 18 to 100`.
- **A plain name is a parameter, and a name with brackets is a part of one.** `name=…&price=…` fills `post(string name, string price)`, and `product[name]=…&product[price]=…` fills `post(product_form product)`. There is no other way to fill a record: a form with the plain names `name` and `price` and a method that takes only `product` answers `400`, "product is missing".
- **To answer mistakes itself,** a method takes `T|http.invalid`. It then runs also when what was sent does not fit, and gets every mistake at once, to show the form again.

```
record register_form { email mail; human_name name; ?adult_age age; }

// <input name="user[mail]"> <input name="user[name]"> <input name="user[age]">

resource register implements http.controller {
    fn post(register_form|http.invalid user): !http.response {
        if (user is http.invalid) {
            return page(user.errors, user.sent);
        }
        discard try db.insert(ddl.user, rows.user(email: user.mail, name: user.name, age: user.age));
        return http.response.redirect("/welcome");
    }

    destruct {}
}
```

| `http.invalid` | |
| --- | --- |
| `errors` | A list of `http.field_error`: `field`, as the form names it (`user[mail]`); `what`, one of `http.fault.missing`, `wrong_type` and `rule`; `message`, for people, in English; and `type_name`, `min` and `max`, for a program with messages of its own |
| `of(field)` | The errors of one field |
| `sent` | The texts and numbers that were sent, each by its name in the form, as `user[mail]`, to fill the form again |

- **A record of its own for each form.** A parameter of type `rows.user` (section 14.15) would let a visitor set every column, such as `type` or `id`.
- A request may send at most 1000 values, with at most 8 levels of brackets in a name; more answers `400`.
- **Files.** A file of a `multipart/form-data` form fills a parameter of type `http.upload`, `?http.upload` or `array<http.upload>` (sent as `name[]`, or under one name several times). `http.upload` is a record with `name` (what the other side called the file), `content_type`, `size` and `path: ?string`, and the methods `open(): !io.file`, which opens the file for reading, and `save_to(string path): !void`, which copies it (with `copy_file_range` where the system has it) to a place that must not be taken yet, `fs.already_exists` otherwise. The server writes each file to a temporary file while it reads the request, so a large file is never whole in memory, and `path` is that file, in a hosted site too. It is removed when the request has been answered: a controller that keeps the file copies it. `name` comes from the other side and must not be used as a path.
- **A file has its place by its name,** as a text has: `product[picture]` fills the field `picture` of `product`, and `product[pictures][]` a list of files there. Such a field has one of the three types above. A file that is missing or a text in its place is a mistake like any other, so `product_form|http.invalid` tells it with the rest. A file field that the user left empty is not sent.
- **Nobody can claim a file.** Only a file that the form really sent becomes an `http.upload`: text, or JSON with a `path`, is refused with "expected a file". `path` is set by the server alone, and `json.encode` leaves it out.
- For data whose names are not known when the program is built, a method takes the `http.request` and reads `req.json(type)` or `req.query(name)`.

**The request**

| Member | Gives |
| --- | --- |
| `method` | `http.method`, an enum backed by the name: `http.method.get.value` is `"GET"` |
| `path`, `target`, `query_text`, `version` | The decoded path, the path and query as sent, the text after `?`, and `"HTTP/1.1"` or `"HTTP/1.0"` |
| `rest` | What a route's `*` stands for |
| `query(name)`, `query_all(name)` | `?string` and `array<string>`, decoded, with `+` as a space |
| `header(name)`, `header_all(name)` | By name in any case; `headers` is the list of `http.field` |
| `cookie(name)` | `?string` |
| `remote_address`, `remote_port` | The other side's address, without its port, and its port |
| `local_address`, `local_port`, `scheme` | The address and port of this side that the request came to, and `"http"` or `"https"` |
| `method_text` | The method as sent; for a gateway route, which passes any method on, the one that `method` cannot hold |
| `body()`, `text()`, `json(type)` | The body as `!bytes`, `!string` or decoded like `json.decode`; `content` is the bytes |
| `body_reader()` | An `io.reader` over the body wherever it is: in `content` with this server; in a hosted site, the request's slot, memory or spooled file |

- **Paths:** a path whose raw form holds `%2F`, `%5C` or `%00`, in any case, is refused with 400, and so is a decoded path with a `.` or `..` part, so `path` never means another place than the one sent. `http.parse_head(raw, lim, any_method: true)` lets any method token through for gateway routes, with `method` as `get` and the token in `method_text`; without it, a method the enum does not have is 501.
- The body has been read whole before the controller runs, within the server's limit.
- `text()` and `json(type)` give an `http.refusal` with the status 400 for a body that is not UTF-8 or does not fit the type, so `try` passes the right answer on. A body whose `Content-Type` names a charset (`text/plain; charset=iso-8859-9`) is read in it and comes as UTF-8 (section 19.14); one that is not what it names is 400 as well, and a charset that `std.encoding` does not have is 415. `body()` gives the bytes as they came.

**The response**

A response is a resource with the fields `status`, `headers` and `body`. Its `status` is an `http.status_code`, a type with a rule (section 3.12): `@rule.range(100, 599) type status_code = int;`. A status written in the program, as `status: 201`, is taken as it is, and one that is no status is a compile error; a number from outside goes through `http.status_code.checked(n)`. The `status` of an `http.refusal`, of `http.redirect` and of `http.status` on a page have the same type. `http.reason_of(int)` takes any number. It has one owner: a controller makes one with a function of the table, changes it, and returns it.

| Function | Gives |
| --- | --- |
| `http.response.html(string page, http.status_code status = 200)` | `text/html; charset=utf-8` |
| `http.response.text(string text, http.status_code status = 200)` | `text/plain; charset=utf-8` |
| `http.response.json(item, http.status_code status = 200)` | `item` encoded like `json.encode` |
| `http.response.bytes(bytes data, string content_type = "application/octet-stream", http.status_code status = 200)` | |
| `http.response.redirect(string to, http.status_code status = 302)` | A `location` header |
| `http.response.file(string path, http.status_code status = 200)` | The file, sent without bringing it into the program; its type comes from the end of its name; `404` when it is not there |
| `http.response.not_found()`, `http.response.empty(http.status_code status = 204)` | |
| `http.response.streamed(fn(http.stream): !void writer, string content_type = "text/html; charset=utf-8", http.status_code status = 200)` | A body that `writer` writes while it is sent |
| `r.set_header(name, value)`, `r.set_cookie(http.cookie(...))` | Add a header to `r` |

- `http.cookie` has `name`, `value`, `path = "/"`, `domain = ""`, `?duration max_age = null`, `http_only = false`, `secure = false` and `same_site = "Lax"`.
- The server writes `date`, `content-length`, `transfer-encoding` and `connection` itself; a response's own headers of those names are dropped.
- **A response written while it is sent.** `http.stream` has `write(string)`, `write_bytes(bytes)` and `flush()`, and is an `io.writer`. What is written is held until 8192 bytes have come or until `flush()`, so a long page reaches the browser piece by piece and is never whole in memory. HTTP/1.1 gets the pieces as chunks and the connection stays open; HTTP/1.0 gets them as they are and the connection closes at the end. The status and the headers have gone out before `writer` runs, so an error it returns cannot become a `500`: it is told on standard error and the connection is closed, which the other side sees as a body that was cut off.
- A response whose status is not from 200 to 599, or with a header whose name or value would break the head apart (a line break or a 0 byte), is answered `500` and told on standard error.

**The server**

- `http.listen(string address, int threads = 32, int max_body = 10485760, ?string static_root = null, ?string upload_dir = null, duration request_time = 60s, array<string> ws_origins = [], int ws_max = 1000, int ws_message = 1048576, duration ws_idle = 5m): !http.server`. The four `ws_` options are for WebSocket routes (WebSocket controllers below). `request_time` is the deadline of each request once it has been read (section 19.5): a controller that passes `time.cancelled` on answers 504, and the thread takes the next request. `upload_dir` is the folder for the temporary files of uploads; without it, the system's folder for temporary files. `max_body` also bounds a form with its files. The address is `"host:port"`, `"[::1]:8080"` for IPv6, or `":8080"` for every address; port 0 lets the system pick, read back with `port()`.
- `serve()` answers requests on `threads` threads, each with one connection at a time, and returns only when the server can no longer take connections. It has no TLS: it is meant for development, tests, and running behind a proxy.
- With `static_root`, a GET or HEAD for a file under that folder is answered with the file, and a folder with its `index.html`. A path with a part that is empty, starts with `.` or holds a `\` names no file.
- A connection stays open for more requests unless either side says `connection: close`. The head of a request must come within 10 seconds, a connection that is kept open may stay quiet for 5, and each later read or write may take 30.

**Sessions** (`std.http.sessions`)

```
import std.http;
import std.http.sessions;

record visitor { string name; int visits = 0; }

static readonly sessions.store visitors = sessions.store(file: "/data/sessions.db");

resource home implements http.controller {
    const string route = "/";

    fn get(http.request req): !http.response {
        visitor v = (try visitors.read(req, visitor)) ?? visitor(name: "guest");
        v.visits += 1;
        http.response r = http.response.text("visit " + v.visits);
        try visitors.write(req, r, v);
        return r;
    }

    destruct {}
}
```

`std.http.sessions` keeps data of the site's own for each visitor: a record or a class, written as JSON into a row of an SQLite database. The visitor's cookie holds only an id. The module is apart from `std.http`, so only a program with sessions links SQLite. It is marked `@hosting_safe;`.

| Call | Does |
| --- | --- |
| `sessions.store(file: "...", life: 24h, cookie_name: "sid", secure: true)` | A record that says where and how sessions are kept. The file is made when it is not there; its folder must exist. One is enough for a program, and every request can use it |
| `read(req, type)` | `!?T`: the visitor's data; `null` without a session, with one that is past its time, or with data that no longer fits the type |
| `write(req, response, data, bool new_id = false, string user = "")` | `!void`: keeps the data; a visitor without a session gets one, and the response gets its cookie. `user` says whose session it is |
| `end(req, response)` | `!void`: removes the data and tells the browser to forget the cookie |
| `end_all(string user, ?http.request but = null)` | `!int`: removes the sessions of a user, on every device, and says how many; the one of the request `but` stays |
| `of_user(string user)` | `!array<sessions.seen>`: the sessions of a user that are still good, the last written first: `address`, `agent`, `started` and `written` |
| `sweep()` | `!int`: removes the sessions that are past their time, and says how many |

- The id is 128 bits from `random.token()` (section 19.3), which cannot be guessed. An id that the store did not give out is never taken over: a visitor who sends one gets a new id at the first `write`.
- **The database** has one table, `session`: `id`, `user`, `address`, `agent`, `started`, `written`, `ends` and `data`. `id` is the SHA-256 of what is in the cookie, so who gets a copy of the file cannot sign in with it. `address` and `agent` are those of the last request that wrote. Any program that opens SQLite databases shows it. It is the store's own, apart from the site's database, since every visit writes it.
- The cookie is `HttpOnly`, `Secure` and `SameSite=Lax`. `secure: false` is for trying a site on a computer of your own without HTTPS.
- `new_id: true` gives a new id to a visitor who already has one and removes the old one. A site does that when a visitor logs in, so that an id from before the login is worth nothing.
- `user` is any text that names a user of the site, such as the number of a row. Without it, `write` leaves the user that the session has. A new password is a good moment for `end_all`.
- A session lasts `life` after it was last written; reading does not make it last longer.
- **Sweeping:** a `write` that starts a session removes those that are past their time, and `sweep()` does the same.
- Two requests of one visitor that both read, change and write are not kept apart: the later one wins.

**What is read, and what is refused**

Reading is strict on purpose: a request that two programs could read in two ways is refused, never guessed at.

- Lines end with `\r\n` and nothing else. The first line is `METHOD target HTTP/1.1` or `HTTP/1.0` with single spaces; the target is a path that starts with `/`, or `*` for OPTIONS.
- A header is `name: value` on one line, with no space before the `:`. HTTP/1.1 needs exactly one `host`.
- The body comes with `content-length` or with `transfer-encoding: chunked`, never both. Several `content-length` headers must be the same; the value is digits only.
- `http.limits` has `head = 16384` bytes, `headers = 100` and `body = 10485760` bytes.

| Refused with | When |
| --- | --- |
| `400` | Anything above that is broken, a path that cannot be decoded, a request that ends early, a form that is broken, a parameter that is missing or does not fit |
| `408` | The request did not come in time |
| `413` | The body is over the limit |
| `417` | An `expect` header other than `100-continue` |
| `431` | The head or the number of headers is over the limit |
| `501` | An unknown method, or a `transfer-encoding` other than `chunked` |
| `505` | A version other than HTTP/1.0 and HTTP/1.1 |

After a refusal the connection is closed, so nothing that follows it is read as a request.

- For tests: `http.read_form_all(io.reader from, string boundary, string dir, http.limits lim): array<string>` reads a `multipart/form-data` body and describes its values and files; `http.parse_head(bytes raw, http.limits lim): !http.request` reads a head, `http.frame(req): !http.framing` reads how its body comes, and `http.read_all(io.reader from, http.limits lim): array<string>` reads every request a reader gives and describes each in a line. For servers that write their own heads, such as ocak's router: `http.reason_of(int status): string` gives the reason phrase (`"Not Found"`, and `"Status"` for a status it does not know), and `http.content_type_of(string path): string` the type that `response.file` gives a file of that name.

**Gateways: CGI answers and CGI programs**

A gateway passes a request to a CGI program or a FastCGI application and reads its answer. `std.http` has the one reader of those answers, shared by ocak's router, by `http.serve_cgi`'s tests and by the FastCGI client, and it is as strict as the request reader: an answer that could be read in two ways is refused.

```
public record gateway_head {
    int status = 200;              // from Status, or 302 for a client redirect
    array<field> fields = [];      // in lower case, without the fields of one connection
    ?string local_redirect = null; // a local Location with no other field and no body
    ?int content_length = null;
    bool buffering = true;         // false after X-Accel-Buffering: no, and for NPH
    bytes body_start = b"";        // what was read past the empty line
}
public fn read_gateway_head(io.reader from, bool nph = false, int max = 32768, int max_fields = 100): !gateway_head
public fn serve_cgi(int max_body = 10485760, ?string upload_dir = null, duration request_time = 60s): !void
```

- Lines end with `\n` or `\r\n`; a lone `\r`, a line that goes on in the next, a name that is not a token, a control character other than tab, or text that is not UTF-8 is refused. The head ends at the first empty line, within `max` bytes and `max_fields` fields.
- `Status` is three digits from 200 to 599 and an optional reason, which is not kept; a second one is refused. With `nph` the first line is `HTTP/1.0` or `HTTP/1.1`, a status and a reason in its place, and `buffering` is false.
- `Content-Length` must be digits, and two must agree. `X-Accel-Buffering: no` sets `buffering` to false; the field is not kept. `transfer-encoding`, `connection`, `keep-alive`, `te`, `trailer`, `upgrade`, `proxy-connection`, `date` and `server` are dropped.
- A `Location` that starts with one `/`, alone in a head with no `Status` and no body, is a local redirect, and `fields` is empty. Any other `Location` is a client redirect: 302, or the status from `Status`.
- An answer with a body and no `Content-Type` is refused (RFC 3875, 6.3.1). Whether a body follows is told by `Content-Length`, or else by whether anything comes after the head, which may take one more read. A 204 or 304 needs no type.
- Every refusal is an `http.refusal` with the status 502 and a message that names the rule; an error of the reader itself is passed on.
- `http.read_gateway_all(io.reader from, bool nph, int max, int max_fields): string` describes one head in a line, for tests.

`http.serve_cgi()` runs a program's controllers as a CGI program: it answers one request and returns.

- The request is made from the meta-variables. The routes match `PATH_INFO`, the path below the script, as WSGI does, so `/cgi-bin/app.cgi/users/7` is `/users/7` and the script itself is `/`; `target` is `REQUEST_URI` when the server set it. `QUERY_STRING`, `SERVER_PROTOCOL`, `HTTP_*` (with `_` read as `-`), `CONTENT_TYPE` and `CONTENT_LENGTH` give the rest of the head, and `SERVER_NAME` the `host` when there is no `HTTP_HOST`. `REMOTE_ADDR`, `REMOTE_PORT`, `SERVER_ADDR` and `SERVER_PORT` fill the addresses, and `HTTPS` (not `off`) or `REQUEST_SCHEME=https` makes the scheme `https`.
- The head made from the variables goes through `parse_head`, so the same rules hold as for a request on a connection, and `REQUEST_URI` is checked by them too: a path with `%2F` or a `..` part is 400 in both.
- The body is `CONTENT_LENGTH` bytes of the standard input, within `max_body`; a form's files go to `upload_dir` (the temporary folder when it is null) and are removed when the answer is written.
- The answer goes to the standard output as `Status: <code> <reason>`, the response's headers, `content-length` when the size is known, an empty line and the body. A streamed response has no `content-length` and ends with the program. A request that is refused is answered with its status, and `serve_cgi` returns without an error; its reason goes to the standard error, which a web server writes to its log.
- `request_time` is the request's deadline, as for `http.listen`.
- It is `@hosting_refused`, as `listen` is.

**FastCGI**

`std.http.fastcgi` is FastCGI version 1: its records, its parameters, and a client that sends one request to an application. `http.listen_fastcgi` runs a program's controllers as a FastCGI application.

```
public enum record_type: int {
    begin_request = 1; abort_request = 2; end_request = 3; params = 4; stdin = 5; stdout = 6;
    stderr = 7; data = 8; get_values = 9; get_values_result = 10; unknown_type = 11;
}
@rule.range(0, 65535) public type request_number = int;   // two bytes of each record; 0 is the connection itself
public record fcgi_record { record_type kind; request_number request_id; bytes content; }
public error record protocol_error {}
public error record unknown_record { int number; request_number request_id; }

public fn records(record_type kind, request_number request_id, bytes content): bytes          // split at 65,535, padded to 8
public fn write_record(io.writer to, record_type kind, request_number request_id, bytes content): !void
public fn read_record(io.reader from): !?fcgi_record                                // null at the end, between records
public fn encode_params(array<http.field> pairs): bytes
public fn decode_params(bytes data, int max_pairs = 1000): !array<http.field>
public fn begin_content(int role, bool keep_conn): bytes
public fn end_content(int app_status, int protocol_status): bytes
public fn request(net.connection c, array<http.field> params, io.reader body, bool keep_conn, fn(bytes): void on_stdout, fn(bytes): void on_stderr): !int

// in std.http
public fn listen_fastcgi(?string address = null, int threads = 32, int max_body = 10485760, ?string upload_dir = null, duration request_time = 60s): !http.server
```

- `read_record` reads exactly one record. A version other than 1, or a stream that ends inside a record's head, content or padding, is a `protocol_error`. A type the enum does not have is an `unknown_record` with its number, and the next record can still be read. The padding may have any length, as the protocol allows, and the reserved byte is not looked at.
- `decode_params` refuses a length that goes past the end, a name or value that is not UTF-8, an empty name, and more than `max_pairs` pairs. Lengths of 128 and more take four bytes, as the protocol says.
- `records` writes empty content as one empty record, which ends a stream. The constants `RESPONDER`, `AUTHORIZER`, `FILTER`, `REQUEST_COMPLETE`, `CANT_MPX_CONN`, `OVERLOADED`, `UNKNOWN_ROLE` and `MAX_CONTENT` give the protocol's numbers.
- `request` sends `begin_request` as request 1 with the responder role, the parameters, and `body` as `stdin`, each stream ended by an empty record, and reads the answer: `stdout` and `stderr` go to the two functions piece by piece, and `end_request` gives the application's status. Another protocol status, a record of another request or type, or a connection that ends first is a `protocol_error`. The bytes of `stdout` are a CGI answer, which `http.read_gateway_head` reads.
- `fastcgi.read_all(io.reader from, int max_pairs)` describes each record in a line, for tests.
- The module is marked `@hosting_safe;`: site code may talk to a FastCGI application, as it may to any local service.

`http.listen_fastcgi` gives an `http.server` whose `serve()` answers FastCGI connections in place of HTTP.

- `address` is a Unix socket's path, such as `/run/app.sock` or `unix:/run/app.sock`, where an old socket file is replaced (on Windows a full path is also one such as `C:/run/app.sock`, and an address must be given); or a TCP address such as `127.0.0.1:9000`. `null` takes the listening socket that a process manager such as `spawn-fcgi` left on descriptor 0 (`FCGI_LISTENSOCK_FILENO`), and is an error when descriptor 0 is not a socket.
- A connection carries one request at a time. `get_values` is answered with `FCGI_MAX_CONNS` and `FCGI_MAX_REQS` (the number of threads) and `FCGI_MPXS_CONNS=0`; a second `begin_request` while one is open is ended with `CANT_MPX_CONN`, another role than the responder with `UNKNOWN_ROLE`, and an unknown record type with `unknown_type`. `abort_request` ends the request. Without `keep_conn` the connection is closed after the request.
- The parameters are the meta-variables, read as `serve_cgi` reads them, except that the routes match `REQUEST_URI`, as the web server received it, since the application is the whole site; without `REQUEST_URI`, `SCRIPT_NAME` and `PATH_INFO`. The body is the `stdin` records, within `max_body`; past it the answer is 413.
- The answer goes out as `stdout` records of a CGI answer, as `serve_cgi` writes it, then an empty `stdout` record and `end_request` with the status 0. A streamed response sends a record at each `flush`.
- A record that breaks the protocol ends the connection, and its reason goes to the standard error. The parameters of one request may have 4 times `limits.head` bytes, and a connection may wait 60 seconds between requests and 30 within one.
- It is `@hosting_refused`.

**WebSocket controllers**

A WebSocket is message-driven: its controller's methods run once for each event, as short calls, and the server keeps the socket.

```
import std.http;

resource chat implements http.wscontroller {
    const string route = '/chat/{room}';

    fn on_open(http.ws ws, string room, string name = "guest"): !void {
        try ws.subscribe("room:" + room);
        try ws.data.set("name", name);
    }

    fn on_message(http.ws ws, http.ws_message m): !void {
        ?string text = m.text;
        if (text is string) {
            try ws.publish("room:" + (ws.data.get("room") ?? ""), text);
        }
    }

    fn on_close(http.ws ws, int code) {}

    destruct {}
}
```

- A WebSocket controller is a resource that implements `http.wscontroller`, never `http.controller` as well; the compiler writes both kinds into the same route table, so two controllers of either kind with the same route stop the build.
- Its public methods can only be `on_open`, `on_message` (required) and `on_close`, and each returns nothing or `!void`. Each takes `http.ws` first; the `{name}` parts of the route may follow by name in all three. `on_open` may also take `http.request`, the handshake, and parameters filled from its query string, with defaults as for controllers; `on_message` takes `http.ws_message`; `on_close` takes the close code as an `int` (1006 when the connection broke off). Anything else stops the build at the parameter.
- A new object is made for each call, so fields keep nothing from one message to the next; `ws.data` does.

| Call | Does |
| --- | --- |
| `ws.send(string text)`, `ws.send_bytes(bytes data)` | `!void`: sends a message to this socket; in `on_open` it waits until the handshake has been answered |
| `ws.close(int code = 1000, string reason = "")` | `!void`: closes the socket when the method returns; the code is 1000 or 3000 to 4999 |
| `ws.subscribe(string topic)`, `ws.unsubscribe(string topic)` | Adds the socket to a topic of the server, or takes it off; a socket leaves its topics when it closes |
| `ws.publish(string topic, string text)`, `ws.publish_bytes(...)` | Sends to every open socket of the topic, this one included if it is subscribed |
| `http.publish(string topic, string text)` | `int`: the same from any controller of the program; gives how many sockets it reached |
| `ws.data.get(key)`, `set(key, value)`, `remove(key)` | The socket's own store of strings, at most 4096 bytes of keys and values; `set` past it is an error |
| `ws.id`, `ws.remote_address`, `ws.opened` | A random id, the client's address, and when the socket opened |

`http.ws_message` holds `text`, set for a text message, which has been checked to be UTF-8, and `bytes`, the message's bytes, for both kinds.

**In `std.http`'s own server** (`http.listen`), a request on a WebSocket route takes the connection over:

- The handshake must pass `websocket.check_handshake` (400, or 426 with `sec-websocket-version: 13`). A request with an `origin` must come from the server itself (its scheme and `host`) or from one of `ws_origins` (`"*"` for any), or it is 403; a request without `origin` comes from a program and passes. Past `ws_max` open sockets the answer is 503.
- `on_open` runs within `request_time`. A `refusal` it returns answers the handshake with its status, any other error with 403, and no socket opens. Then the server answers `101` with `sec-websocket-accept`, and what `on_open` sent goes out.
- The socket's thread reads frames with the assembler (`ws_message` bytes at most, 1 MB by default) and calls `on_message` for each message, in order, each within `request_time`. An error from `on_message` is written to the standard error, and the socket stays open. A close that a method asked for goes out when it returns.
- After 30 quiet seconds the server sends a ping; a socket that has not answered by the next 30, or has sent no message for `ws_idle` (5 minutes), is closed with 1001.
- When the socket closes, from either side, `on_close` runs with the code.
- The server's sockets and their topics are kept by the runtime, behind one lock, so a frame that one thread publishes never cuts into one that another is writing. Through `serve_cgi` and `listen_fastcgi`, which cannot carry a WebSocket, a request on a WebSocket route is 400.

**The client**

```
public resource socket {
    public fn send(string text): !void
    public fn send_bytes(bytes data): !void
    public fn receive(?duration timeout = null): !?http.ws_message   // null once the server has closed
    public fn close(int code = 1000, string reason = ""): !void
}
public fn connect(string url, map<string, string> headers = [], ?duration timeout = 10s, int max_message = 1048576): !socket
```

- `websocket.connect("ws://host:port/path")` sends the handshake with `headers` added and checks the `101` and its `sec-websocket-accept`. `wss://` is an error until the WebSocket client uses `std.tls`.
- `receive` answers pings inside; with `timeout`, a longer wait is a `net.timed_out` error and the socket can still be used. A frame that breaks a rule is a `close_frame` error. Every frame the client sends has a new random mask.
- The deadline of the thread (section 19.5) applies to every wait.

**WebSocket frames**

`std.http.websocket` has the frames of RFC 6455 and the handshake, shared by ocak's router, `std.http`'s own server and the client. A frame that breaks a rule ends the socket with the code the RFC gives.

```
public enum opcode: int { continuation = 0; text = 1; binary = 2; close = 8; ping = 9; pong = 10; }
public record frame { bool fin = true; opcode op; bytes payload = b""; }
public error record close_frame { int code; }          // the reason is its message

public fn accept_key(string client_key): string        // base64(sha1(key + GUID))
public fn check_handshake(http.request req): !string   // the client's key, or a refusal: 400, or 426
public fn read_frame(io.reader from, bool masked, int max_payload): !frame
public fn frame_bytes(frame f, ?bytes mask = null): bytes
public fn write_frame(io.writer to, frame f, ?bytes mask = null): !void
public fn new_mask(): bytes
public fn close_payload(int code, string reason = ""): bytes
public class assembler {
    construct(int max_message = 1048576, bool masked = true)
    public fn next(io.reader from, io.writer to): !http.ws_message
    public fn close(io.writer to, int code, string reason = ""): !void
}

// in std.http
public record ws_message { ?string text = null; bytes bytes = b""; }
```

- `check_handshake` wants a GET over HTTP/1.1 with `upgrade: websocket`, `connection: upgrade` (as one item of the list, in any case), one `sec-websocket-version: 13` and one `sec-websocket-key` that is 16 bytes in base64. Another version is a `refusal` with 426, for which the server sends `sec-websocket-version: 13`; anything else is 400.
- `read_frame` refuses with a `close_frame` of 1002: a reserved bit, an unknown opcode, a mask that is missing on a client's frame (`masked`) or present on a server's, a length not written in its shortest form or with its top bit set, and a control frame that is fragmented or over 125 bytes. A payload over `max_payload` is 1009, and a connection that ends before or inside a frame is 1006. The long length is read with checked arithmetic (section 5.4).
- `assembler.next` joins fragments into one message of at most `max_message` bytes (1009 past it), checks that a text message is UTF-8 (1007), refuses a continuation with nothing to continue and a new message inside a fragmented one (1002), answers a ping with a pong and passes pongs over. A close from the other side is answered with the same code and comes back as a `close_frame`, with 1005 for a close without a code; a close of one byte or with a code that may not be sent is 1002, and a reason that is not UTF-8 is 1007. For a frame that breaks a rule the assembler sends a close with the code and its reason before the error comes back. A server reads with `masked` and sends without masks; a client the other way round, with a new random mask for each frame.
- **Not built:** extensions (`permessage-deflate`) and subprotocols; a handshake that offers them gets a socket without them.
- `websocket.read_all(io.reader from, io.writer to, bool masked, int max_message): array<string>` describes the messages of a stream, for tests.

**Site libraries**

A project whose `project.ini` says `kind = site` (controllers) or `kind = pages` (pages) is built with `pplc -c . --site -o site.so` into a shared library that a host, such as ocak's worker, loads once and calls for every request. A site has no start file. The compiler writes the module `std.http.entry`, whose five functions are the only way in; `lib/runtime/ppl_site.h` is the boundary, version 1, which a host includes:

```c
uint32_t    ppl_site_abi(void);                          // 1
const char *ppl_site_info(void);                         // JSON, below
int32_t     ppl_site_init(const ppl_host *host);         // 0 when `init()` passed
void        ppl_site_handle(const ppl_req *req, const ppl_resp *resp);
void        ppl_site_shutdown(void);
```

- `ppl_req` holds the method, the target as sent, the path decoded once, the query, the version, the scheme, both addresses with their ports, the headers, the body in memory or as a file (`body_fd`), the deadline on the monotonic clock, and the fields of a WebSocket event. `ppl_resp` holds functions that the site calls: `status`, `header`, `write`, `flush` (the head is final and the body is streamed), `file` (an open file that the host sends and closes) and `ws`. `ppl_host` gives the descriptor and caps of `std.log`, and a function for `http.publish`. Each struct starts with its `size`, so a later version adds fields at the end.
- Beside them, as for every library (section 15.6), `ppl_site_set_panic_hook`, `ppl_site_panicked`, `ppl_site_set_allocator` and `ppl_site_end`. `ppl_site_abi` and `ppl_site_info` do not start the library, so a host may call them before it sets the panic hook.
- `ppl_site_info` gives `{"abi":1,"kind":…,"compiler":…,"runtime":…,"build":…,"memory":…,"restricted":…,"threads":…,"site_class":…,"routes":[{"pattern":…,"verbs":[…],"websocket":…,"page":…}],"error_handlers":[],"modules":[…]}`, where `build` is random for each build.
- `http.site` is an interface of classes: `static fn init()`, which may give `!void`, runs in `ppl_site_init` after the statics, and `static fn shutdown()` in `ppl_site_shutdown`. A program has at most one such class, and needs none. An error from `init` is logged and `ppl_site_init` gives 1.
- **`static fn deploy()`** of the same class, which may give `!void`, runs once for each deployment, before the library is loaded to answer requests. It is the place for `migrate.run` (section 19.40). The entry point for it is `int32_t ppl_site_deploy(const ppl_host *host)`, which is there when the class has the method: a host loads the library in a process of its own, calls it after nothing else, and ends the process. pide, which runs a site while it is written, calls it before `init()` each time that it loads the site. It gives 0 when `deploy` passed; after anything else the build does not go live. The statics have run before it. A program with a start file has no deployments, and calls `migrate.run` itself.
- Each library carries its own runtime and shows only these names, so sites built by different compilers, or with different memory managers, run side by side in one process. A library counts with atomic operations, and objects that statics reach are shared between threads (sections 12.6 and 11); a controller method that changes a static is refused as for a thread that `std.http`'s own server starts, and the message names the static.
- `site_init`, `site_handle` and `run_page` of `std.http` are what the written code calls, with the structs' addresses; they are `@hosting_refused`.

**Pages** (`kind = pages`)

Each file under `pages/` is a page, answered at its path with `.ppl`: `pages/order.ppl` at `/order.ppl`, and `pages/index.ppl` also at `/`; files outside `pages/` are modules without an address. A page's statements run for every request, in a function that the compiler writes, so `return;` ends the page and `try` passes an error to the end of it. Its declarations stand before its first statement. A class that implements `http.controller` in a project of pages, and a `pages/` folder in a project of controllers, stop the build.

```
// pages/order.ppl
import std.http;
?string id = GET.get("id");
if (id is null) {
    http.status(404);
    echo "<p>No such order</p>";
    return;
}
http.header("cache-control", "no-store");
echo "<h1>Order ", id, "</h1>";
```

- `GET`, `POST`, `HEADER`, `COOKIE` and `SERVER` are `http.page_values`, a record whose `get(name): ?string` gives the first value of a name, with `has`, `all`, `keys` and `to_map`; `FILES.get(name)` gives an `?http.upload`. They hold the request of the thread they are read on, so they mean the page's own request in any function. The compiler imports them into every page.
- `http.status(code)`, `http.header(name, value)` and `http.redirect(to, status = 302)` set the answer; `http.current()` gives the whole `?http.request`.
- What `echo` writes is held and sent when the page ends, as `text/html; charset=utf-8` unless the page set a type. `http.flush()` sends the status, the headers and what is held, and what is written after it goes out at once; after it the status and headers do not change. In a site library only; elsewhere it does nothing. A page that holds more than the host's page buffer (8 MB unless the host says) answers 500.
- An error at the end of a page answers 500 (504 for `time.cancelled`) and goes to the log; after `http.flush()` it can only end the answer.

**The client (`std.http.client`).** `client.fetch(string url, http.method method = http.method.get, map<string, string> headers = [], bytes body = b"", ?duration timeout = null, int max_body = 67108864): !client.reply` asks an `http` or `https` address over HTTP/1.1 and reads the whole answer: by `content-length`, in chunks, or to the end of the connection. `reply` has `status`, `reason`, `headers` (`http.field`, names in lower case), `body`, `header(string name): ?string`, `text(): !string` and `json<T>(type<T> target): !T`. Every answer comes back whatever its status; an error means no answer came (a wrong address, no server, a certificate that is not trusted, the time ran out, a broken answer, or one larger than `max_body`). The certificate of an `https` address is always checked, as `std.tls` checks it. Each wait has a limit of 15 seconds without `timeout`; redirects are not followed; `host`, `content-length`, `connection` and `transfer-encoding` are the client's own, and a header that breaks a line is an error. It is a module of its own beside `std.http` because it links OpenSSL (`std.tls`); spec/ocak.md calls it `http.fetch` and `http.reply`.

### 19.13 Logs

`std.log` writes one line for each entry, which nothing in a message can break apart:

```
import std.log;

discard log.info("order {id} paid");
discard log.write(log.level.warning, "stock below {low}");
```

- `log.write(log.level l, string message): bool`, and `debug`, `info`, `warning` and `err` for each `level` (`error` is a keyword). Each gives `false` when the entry was dropped.
- **An entry** is the time in UTC as ISO 8601, the level and the message, as in `2026-12-19T16:30:00Z info order 7 paid`. Control characters in the message are written as `\n`, `\t`, `\r` or `\xNN`, and a backslash as `\\`, so an entry is always one line. A line longer than the cap is cut, on a character, and ends with `...`.
- Entries go to standard error, with a cap of 8,192 bytes a line and none for the day.
- `log.set_sink(int fd, int line_cap, int day_cap)` is for a host, such as ocak's worker: entries go to the descriptor `fd`, cut at `line_cap` bytes, and past `day_cap` bytes in one day (UTC) they are dropped until the day turns, when one line says how many were. It is marked `@hosting_refused`, so site code cannot call it.
- Entries of several threads never mix. `std.log` is marked `@hosting_safe;`.

### 19.14 Encodings and digests

`std.encoding` writes bytes as text and reads them back, and converts text between charsets; `std.hash` gives plain digests. Both are marked `@hosting_safe;`.

```
// std.encoding
public error record not_encoded {}
public fn base64(bytes data): string                    // RFC 4648, section 4: + and /, padded with =
public fn base64_url(bytes data, bool pad = false): string   // section 5: - and _
public fn from_base64(string text): !bytes
public fn from_base64_url(string text): !bytes          // padded or not
public fn hex(bytes data): string                       // lower case
public fn from_hex(string text): !bytes                 // either case

// charsets
public error record no_charset { string name; }
public fn charset_name(string name): ?string            // "Latin5" is "iso-8859-9"; null for one it does not have
public fn charsets(): array<string>
public fn decode(bytes data, string from, bool replace = false): !string
public fn encode(string text, string to, bool replace = false): !bytes

// std.hash
public fn sha1(bytes data): bytes                       // 20 bytes
public fn sha256(bytes data): bytes                     // 32 bytes
public fn sha512(bytes data): bytes                     // 64 bytes
public fn hmac_sha256(bytes key, bytes data): bytes     // RFC 2104
public fn hmac_sha512(bytes key, bytes data): bytes
public fn equal(bytes a, bytes b): bool                 // in a time that tells nothing
```

- Reading is strict, so one text means one value: a space or line break, a character of the other alphabet, padding that is missing (`from_base64`), wrong or in the middle, a length that no bytes give, and bits that a canonical text has as zero are a `not_encoded` error. `from_base64_url` takes a text with or without its padding, since both are in use.
- **Charsets.** A `string` is UTF-8 (section 3), so text in another charset is `bytes` until `decode` has read it, and `encode` writes it back. The charsets are `utf-8`, `us-ascii`, `utf-16`, `utf-16le`, `utf-16be`, `iso-8859-1` to `iso-8859-16` (there is no 12), `windows-1250` to `windows-1258`, `windows-874`, `koi8-r`, `koi8-u` and `macintosh`; their tables are the Unicode consortium's.
  - A name is read without its case and without `-`, `_` and spaces, and the usual other names are known: `Latin1`, `ISO_8859-9`, `latin5`, `cp1254`, `x-cp1250`, `greek`, `TIS-620`, `ASCII`. Another name is a `no_charset` error.
  - Reading is strict here too: a byte that the charset leaves undefined (0x81 in `windows-1252`), bytes that are not UTF-8, half of a UTF-16 pair and an odd last byte of UTF-16 are a `not_encoded` error whose message has the byte's place, and so is a character that `encode` has no byte for. With `replace: true` nothing is refused: `decode` writes U+FFFD and `encode` writes `?`.
  - Each name means its own table, so `iso-8859-1` is ISO-8859-1, whose bytes 0x80 to 0x9F are control characters, and not `windows-1252` as browsers read that name. A page that says Latin-1 and has `€` or curly quotes in it is `windows-1252`, and for Turkish `windows-1254` where it says `iso-8859-9`; ask for those by name.
  - `utf-16` reads a byte order mark and takes it away, and is big-endian without one (RFC 2781); `encode` writes the mark and big-endian. `utf-16le` and `utf-16be` have no mark. `utf-8` keeps a mark as the character it is.
  - `http.request.text()` reads a body in the charset its `Content-Type` names (section 19.12). The head of a request is not converted: it is UTF-8 or the request is refused, since nothing in a head says what else it is.
- `std.json` writes `bytes` with `encoding.base64` and reads them as it always has (section 19.6).
- **Signatures:** `hmac_sha256(key, data)` signs data with a secret key, as webhooks, cookies and signed links have it. Compare a signature that someone sent with `hash.equal` and not with `==`, whose time tells how much of it was right.
- A digest is no way to keep a password: it is too quick, and `std.password` is there for that (section 19.28). SHA-1 can be forged and is here for protocols that ask for it, such as the WebSocket handshake (section 19.12); SHA-256 and SHA-512 are for checksums and names made from content. Written in C in the runtime, so the standard library needs no other library.

### 19.17 Alphabetical order: std.collation

`<=>` on strings goes by code point, so `ç` comes after `z`. `std.collation` has the order of a language: `collation.turkish.compare(a, b)`. It is portable and is marked `@hosting_safe;`.

```
import std.collation.{collation};

names.sort(fn(string a, string b) => collation.turkish.compare(a, b));
array<string> list = collation.turkish.sorted(names);        // the same, faster
echo collation.turkish.lower("ISPARTA");                      // ısparta
echo collation.turkish.contains("Büyük İSTANBUL", "istan");   // true
collation czech = new collation("czech", "c<č h<ch r<ř s<š z<ž");
```

| Member | Gives |
| --- | --- |
| `collation.general` | The root order of Unicode's CLDR, for text of no language in particular |
| `collation.azerbaijani`, `.danish`, `.french`, `.german`, `.norwegian`, `.polish`, `.spanish`, `.swedish`, `.turkish` | The order of a language |
| `collation.find(name): ?collation` | The built-in one called `name`, as `"turkish"` |
| `compare(a, b): int` | Which comes first, as `<=>` |
| `key(s): string` | A text whose `<=>` order is the collation's, for sorting many texts by a key made once |
| `sorted(array<string>): array<string>` | The texts in order, equal ones as they were |
| `equals(a, b): bool` | The same but for the case of letters |
| `contains(text, part)`, `starts_with(text, part)` | For a search: neither case nor accents count |
| `ends_with(text, part)`, `like(text, pattern)` | The same; in a pattern `%` is any text, `_` one character, and `\` before one of these makes it plain |
| `find_in(text, part): ?span` | Where `contains` finds it first: `start` and `length`, in characters |
| `letters(s): string` | What `contains` compares, for searching many texts by keys made once |
| `lower(s)`, `upper(s)` | As the language writes them: `İ` with `i` and `I` with `ı` in Turkish and Azerbaijani |

- **The order:** signs, then digits, then Latin, Greek and Cyrillic letters. Letters decide first, then accents, then case, small letters first (in Danish capitals first). A letter that a language counts as its own, as Turkish `ş`, comes after every word with the letter before it, and a search for `s` does not find it. A letter and a combining mark count as the letter written as one character. The letters of other scripts come after these, by code point; French and German use the general order.
- **A language of the program's own:** `new collation(name, rules, dotless, upper_first)`. The rules are chains such as `c<č` (a letter of its own after `c`), `z<å<ä=æ<ö` (several; `=` for one that counts as the letter before it with an accent) and `h<ch` (two characters as one letter); capitals follow. A rule with a letter that the table does not have is a panic.
- **Compared with ICU:** the order is ICU's, except where ICU takes a composed letter apart: PPL keeps Turkish `Î` the capital of `î`, and does not read Danish `aå` as `aa` with a ring.
- **SQLite:** a statement of `std.sql.sqlite` names a collation as SQLite's own, `order by name collate turkish`, also in a column's or index's definition. Other programs that open such a database, as the `sqlite3` shell, do not know the name.
- **The table** `std.collation.table` is made by `tools/gen_collation.mjs` from the ICU of Node.

### 19.18 Rows of values: std.data

`std.data` has rows whose columns are known only while the program runs, wherever they come from. `std.sql` gives its rows as these, and a table of `std.ui` shows them, so neither needs the other. It is portable and is marked `@hosting_safe;`.

```
public type value = int|float|string|bytes|bool|null|decimal|time.date|time.clock_time|time.datetime|time.instant;

public class row {
    construct(public readonly array<string> names, public readonly array<value> values)
    fn has(string name): bool
    fn get(string name): value              // null when there is none
    fn at(int i): value
    fn text(string name): string
    fn replace(string name, value v): row   // a new row; adds the column when there is none
}

public interface row_source {               // rows that are not all in memory
    fn count(): int;
    fn row(int i): ?row;                    // null while it is not loaded
}

public fn text(value v): string             // numbers as PPL writes them, bytes as hex, dates and times as ISO 8601, null as "null"
public fn same(value a, value b): bool      // of the same kind and equal
```

### 19.19 Numbers and dates as people write them: std.format

`std.format` writes numbers in the way of a language and reads them back, and has the formats that a column of a table takes (section 19.15). It is portable and is marked `@hosting_safe;`.

```
number_style.turkish.write(1234567.5, 2);                // 1.234.567,50
try number_style.turkish.read("1.234,5");                // 1234.5
new money_format("₺").show(1250, number_style.turkish);  // ₺1.250,00
new date_format("d.m.Y").show("2026-12-22");             // 22.12.2026
```

- **Languages:** `number_style` has `plain`, as PPL writes numbers, and `english`, `azerbaijani`, `danish`, `french`, `german`, `italian`, `norwegian`, `polish`, `spanish`, `swedish` and `turkish`. `new number_style(name, point, group, group_from, percent)` makes another: `group` stands between three digits in numbers with `group_from` digits or more, and `percent` has `#` for the number.
- **Decimals:** a `decimal` is written exactly, with the digits after the point that its scale says, so `1.50d` stays `1,50`; and `read_decimal(text, shift = 0): !decimal` reads one with the digits that are written.
- **Writing:** `write(v, decimals = -1, grouped = true, shift = 0)`, with -1 for as many decimals as the number has. `shift` moves the point: 2 shows 1250 as 12.50 and -2 shows 0.25 as 25. A half is rounded away from zero, by the digits that PPL writes for the number, so 0.005 with two decimals is 0.01; the minus sign is always `-`; a number that rounds to zero has none.
- **Reading:** `read(text, shift = 0): !data.value` gives an `int` when the number is whole and a `float` otherwise. Groups may be left out, but where they stand they must have three digits. In a style whose groups have a point or a comma, that sign is a decimal mark where it cannot be one of groups: in Turkish `1.234` is 1234 and `1.5` is 1.5.
- **Formats:** a class that extends `value_format` and overrides `show(value, ?style = null): string`. There are `number_format(decimals = -1, prefix = "", suffix = "", grouped = true, shift = 0)`; `money_format(symbol, after = false, cents = false)`, with two decimals, where `after` puts the symbol behind and `cents` is for values that are whole cents; and `percent_format(decimals = 0)`, which shows 0.25 as `25%`. `null` is an empty text, and a value of another kind shows as it is.
- **Dates:** `date_format(pattern = "d.m.Y")` takes the patterns of `std.time` (section 19.5). Its values are a `date`, a `datetime` or an `instant`, as a query gives them, ISO texts, or an `int` of seconds since 1970; an `instant` and seconds show in the computer's zone. `read(text, before = null)` takes the parts in the order of the pattern with any signs between them, so `1.2.27` and `1/2/2027` are February 1, 2027. A missing year is that of `before`, or this one. The result is of the kind of `before`, and a time that the pattern does not have stays as it was. A pattern with names of days or months is read exactly.
- **Not yet:** the names of months and days in other languages than English, and digits that are not `0` to `9`.

### 19.20 Conditions as values: std.condition

`std.condition` has conditions on rows that a program builds while it runs, such as those of a filter that the user fills in. The same conditions choose rows in memory and in a database, and they choose the same rows. It is portable and is marked `@hosting_safe;`.

```
import std.condition.{and_or, condition, condition_list, condition_operator};

condition_list where = new condition_list(and_or.and);
where.add(new condition(condition_operator.eq, "status", "active"));
condition_list sub = new condition_list(and_or.or);
sub.add(condition_operator.contains, "name", "ayş");        // the same, shorter
sub.add(condition_operator.is_in, "city", ["Ankara", "İzmir"]);
where.add(sub);

array<data.row> found = where.filter(rows, collation.turkish);     // in memory
sql.clause c = try sql.where(db, where, order: collation.turkish);  // in a database
array<sql.any_row> same = try db.fetch_all(sql.raw(sql.any_row, "select * from person where " + c.text, c.params));
```

| Operator | The value at the right |
| --- | --- |
| `eq`, `ne`, `lt`, `le`, `gt`, `ge` | A value, or `new column_name("other")` for another column |
| `is_null`, `not_null` | None |
| `is_in`, `not_in` | An array of values |
| `between` | An array of two values, both included |
| `contains`, `starts_with`, `ends_with` | A text |
| `like`, `not_like` | A pattern, as that of `collation.like` (section 19.17) |

- **A condition:** `new condition(operator, left, right)`, where `left` is the name of a column. A right side that does not fit the operator is a panic.
- **Lists:** `new condition_list(and_or.and)` holds when all its conditions do, and with `and_or.or` when one does. A list in a list is a group. With `negated` it accepts what it would refuse. A list that is empty, or has only empty ones, accepts every row, also negated, as if it were not there.
- **Using them:** `matches(row, ?order = null): bool` for a `data.row`; `test(fn(string): data.value, ?order = null): bool` for data of any other kind; `filter(rows, ?order = null)` for the rows of an array, on a list; and `columns()` for the names they use. A column that a row does not have is `null`.
- **Sources:** `filterable` is an interface with `set_filter(condition_list where)`, for a `data.row_source` that chooses its rows itself, as with a query; a table of `std.ui` gives it its filter.
- **Null:** a condition is true or false, never unknown as in SQL. `null` is equal to `null` only, `ne`, `not_in` and `not_like` are true wherever `eq`, `is_in` and `like` are not, so also for `null`, and any other comparison with `null` is false. `sql.where` writes the SQL so that the database does the same.
- **Texts:** `eq` is exact. `lt` and the others that order go by `order`, or without it by code point. The searches count neither case nor accents, in the letters of `order` or of `collation.general`.
- **Kinds:** a `bool` counts as 1 or 0. Numbers come before texts and texts before `bytes`, and values of different kinds are not equal. A database may convert a value to its column's type first, so a value should have the kind of its column.
- **Other databases than SQLite:** a search is written with the database's `like`, whose own rules say whether case and accents count, and an `order` is an error.

### 19.21 Terminals: std.terminal

`std.terminal` gives a program the whole terminal: a screen of cells to draw in, the keys and the mouse. It is C only, for Linux, the BSDs and macOS, and it needs no library: it speaks the codes of xterm, which the terminals of today know.

```
import std.terminal;

terminal.screen s = try terminal.open();
while (true) {
    s.cells.clear();
    s.cells.text(2, 1, "Press q to end", terminal.style(bold: true));
    try s.show();                           // only what changed is sent
    terminal.event e = try s.next();
    if (e.key == "q") {
        break;
    }
}
```

- **`terminal.open(bool mouse = true, ?abilities can = null): !screen`** takes the terminal of the program. `terminal.missing` is the error without one, or with `TERM=dumb`; `terminal.taken` when the program has it already. Without `mouse` the terminal's own selecting of text works as before; with it, most terminals do that while Shift is held.
- **The terminal goes back to how it was** when the screen is closed, and also after a panic, a full stack, or a signal that ends the program. Only SIGKILL leaves it as it is.
- **What the program writes meanwhile** to standard output or standard error, when that is the terminal, would spoil the picture. It is held and shows after the end, so the message of a panic can be read. At most the last 64 KB.
- **What the terminal can do** is in `s.can`: `colors` (`terminal.color_depth`: `none`, `basic` for 16, `chosen` for 16 that the program sets, `indexed` for 256, `full`) and `unicode`. It comes from `TERM`, `COLORTERM`, `XTERM_VERSION` and the locale. Colors are always given in full, and the nearest one there is gets sent. Without Unicode, frames and arrows are drawn with `+`, `-`, `|`, `^`, and other characters are `?`.

| `screen` | Result | Notes |
| --- | --- | --- |
| `cells` | `grid` | The picture to be; of the size of the terminal, and empty after each change of that |
| `width()`, `height()` | `int` | In cells |
| `show()` | `!void` | Sends what changed since the last time |
| `show_all()` | `void` | Has the next `show` send all, for when another program wrote on the terminal |
| `next()` | `!event` | Waits for the next event |
| `next_within(duration timeout)` | `!?event` | `null` when none came in that time |
| `fds()` | `array<int>` | What `next` waits for, for `io.wait_any` with descriptors of the program's own; when one can be read, `next_within(0s)` |
| `set_title(string)`, `bell()`, `set_cursor(cursor_shape)` | `!void` | `usual`, `block`, `underline`, `bar` |
| `copy(string text)` | `!void` | To the clipboard, over SSH too. Some terminals refuse it, and do not say so |
| `stop()` | `void` | What Ctrl+Z does for other programs; it returns when the user brings the program back |
| `run(array<string> command, string dir = "")` | `!int` | Gives the terminal to another program, waits until it ends and takes the terminal again. The exit code, 128 and more for a signal; `terminal.failed_to_run` when it did not start. Ctrl+C is for that program meanwhile. `next` then gives a `resize` |

`terminal.wake()`, on any thread, makes `next` give a `wake` event.

| `grid` | Notes |
| --- | --- |
| `clear(style)`, `fill(x, y, width, height, style, string with_text = " ")` | |
| `text(x, y, string, style): int` | One row; gives the column after it |
| `frame(x, y, width, height, style)` | A frame of lines |
| `clip(x, y, width, height)`, `unclip()` | Nothing changes outside; one in another holds both |
| `cursor_x`, `cursor_y` | Where the cursor stands; hidden while `cursor_x` is negative |
| `at(x, y): string`, `style_at(x, y): style`, `row(y): string` | What is there |

- **`terminal.style`** is a record: `color` and `background` as `0xRRGGBB`, or -1 for the terminal's own; `bold`, `dim`, `italic`, `underline`, `strike` and `reverse`. The background `terminal.KEEP` leaves what is there.
- **Characters:** Chinese, Japanese and Korean characters and most emoji take two cells, and marks go on the character before them (Unicode 15.1). `terminal.width(s)` counts the cells of a text, and `terminal.cut(s, cells)` gives the start that fits. Terminals differ on emoji, so the place is given again after each.
- **A text cannot send codes:** a control character in it shows as `?`, and characters that turn the direction of a text or show nothing are left out.

| `event.kind` (`terminal.event_kind`) | Fields |
| --- | --- |
| `key` | `key` as in the DOM (`"Enter"`, `"ArrowUp"`, `"F5"`), or the character, a small letter when it is held with Ctrl or Alt; `mods`, of the bits `SHIFT`, `CTRL`, `ALT` and `META`; `text`, what the key types |
| `paste` | `text`, whole, with `\n` between its lines |
| `mouse_down`, `mouse_up`, `mouse_move` | `x`, `y`, `button` (0 left, 1 middle, 2 right, -1 for a move with none), `clicks`, `mods` |
| `wheel` | `dx`, `dy`, `x`, `y`, `mods` |
| `resize` | `width`, `height`. The program has to draw again |
| `focus_in`, `focus_out`, `wake` | |
| `closed` | The terminal is gone; after it `next` is the error `terminal.gone` |

- **Keys that older terminals cannot tell apart:** Ctrl+M is Enter, Ctrl+I is Tab, and Ctrl+Shift+N is Ctrl+N. xterm, kitty, foot, WezTerm, Ghostty, Alacritty and others tell them apart when they are asked, which `open` does. A program should have another way for each such key.
- **The Escape key** sends the byte that also begins the codes of other keys. It is the key when nothing follows for 50 ms.
- **The console of Linux** has 16 colors, of which only 8 can be behind a text, no mouse and fewer characters.
  - **Its colors** can be set, and `show` sets them to those that the picture needs. When there are more, the rest gets the nearest ones; a small thing of another color, as the button with the focus, still has its own. The console gets its own colors back, and an empty screen, when the program ends or another one runs. Bold, slanted and underlined letters would change the color there, so they show as others do.
  - **Its characters** are those of the font that is loaded, which it tells. For another one a similar one shows, as `→` for `▶`, or else what a terminal without Unicode gets.
  - **In tmux or screen** on the console, those pick the colors, and light ones are one grey there.
  - Not yet: its mouse, over gpm.
- **Not yet:** Windows, pictures, and the kinds of underlines.

### 19.22 Reading SQL: std.sql.tokens, std.sql.tree and std.sql.parser

Three modules read SQL as SQLite, MySQL or PostgreSQL does. The `sql` plugin (section 14.16) uses them, and so can any program that works with databases, such as an editor or a tool that compares tables. They need no connection and are hosting-safe.

```
import std.sql.parser;
import std.sql.tokens.{dialect};
import std.sql.tree.{create_table, select_query, statement};

parser.parsed p = parser.parse(try fs.read_text("sql/user.sql"), dialect.mysql);
foreach (p.statements as s) {
    if (s is create_table) {
        foreach (s.columns as c) {
            echo c.name.name, " ", c.of.name, "\n";
        }
    }
}
foreach (p.problems as e) {
    echo e.lo, ": ", e.message, "\n";
}
```

| Name | What it is |
| --- | --- |
| `tokens.dialect` | `sqlite`, `mysql` (also for MariaDB) or `postgres` |
| `new tokens.tokenizer(text, of)` | The words, signs and texts in `tokens`, ending with one of kind `end`, and the comments in `comments`. `ansi_quotes: true` and `backslashes: false` are for a MySQL with these modes |
| `tokens.position_of(text, at)` | The line and the column, both from 1, of a place |
| `parser.parse(text, of)` | Every statement of a text, in `statements`, and the mistakes, in `problems`. After a mistake it goes on with the next statement |
| `parser.parse_one(text, of)` | `!statement`: a text that is one statement |
| `parser.is_plain_name(name, of)` | Whether a name needs no quotes |

- **Places** are bytes from the start of the text: `lo` is the first and `hi` the one after the last. A mistake is a `parser.bad_sql`, an error record with `message`, `lo` and `hi`.
- **The tree** is in `std.sql.tree`: a class for each kind of statement (`select_query`, `insert_row`, `update_rows`, `delete_rows`, `create_table`, `alter_table`, `create_index`, `create_view`, `drop_table`) and one class `expr` for every value, whose `kind` says what it is. The comments in that module say what each field holds. A statement that it does not look into, such as `create trigger` or `begin`, is an `other_statement` with its first word; the parser finds its end.
- **Text only:** the parser knows no tables, so `select nothing from nowhere` is fine here. It refuses what the database refuses as syntax, with the words that each database keeps for itself.
- **Operators** bind as strongly as in the database, so `a || b` is a text joined in SQLite and PostgreSQL and an `or` in MySQL.
- **Spelling:** `==`, `!=`, `&&` and MySQL's `||` are given as `=`, `<>`, `and` and `or`. Function names and types are in small letters; names of tables and columns are as written.
- **Comments:** a `--` comment on the line of a column, or right after the `(` of a table, is the `comment` of that column or table when it has none by `comment '…'` (section 14.15).
- A text nested more than 200 deep is a mistake, so that a harmful one cannot use up the stack.
- **Not yet:** stored procedures, `merge`, `json_table` and full types of PostgreSQL's operators; MySQL 8's own reserved words, such as `rank`, are taken as names, because MariaDB does so.

### 19.23 Tables described: std.sql.ddl and std.sql.schema

`std.sql.ddl` describes the tables of a database in the same way for SQLite, MySQL and PostgreSQL. It is the base of the classes that the sql plugin writes (section 14.15). `std.sql.schema` reads such descriptions from `.sql` files; a program that only uses its tables does not need it. Both are hosting-safe.

```
import std.sql.ddl;
import std.sql.schema;
import std.sql.tokens.{dialect};

schema.schema s = schema.read([schema.sql_file(name: "users.sql", text: text)], dialect.mysql);
foreach (s.tables() as t) {
    echo t.__name, ": ", t.__columns().map(fn(ddl.column c) => c.name).join(", "), "\n";
}
foreach (s.problems as p) {
    echo p.file, ": ", p.message, "\n";
}
```

| Name | What it is |
| --- | --- |
| `column` | `name`, `sql_type` as the database writes it, `kind`, `primary`, `nullable`, `unique`, `automatic`, `generated`, `max_length` (digits for a decimal), `scale`, `values` of an enum, `default_sql`, `default_value`, `label`, `comment`; `references`, the `table` and `column` that it refers to, or `null`; `required()` tells whether an `insert` needs a value for it |
| `value_kind` | What a column holds in any database: `whole`, `big_unsigned`, `fraction`, `exact`, `truth`, `text`, `blob`, `date`, `clock`, `date_time`, `instant`, `json`, `one_of`, `some_of` or `other` |
| `table` | `__name`, `__label`, `__comment`, `__keys`, `__columns()`, `__column(name)`, `__primary()` |
| `table_of<R>` | A table whose rows are written from the record `R`; `__values(r)` gives what `r` says of each column, in the order of `__columns()`, and `undefined` where it says nothing |
| `key` | A primary key, an index or a foreign key: `kind`, `name`, `columns`, `target`, `target_columns` |
| `schema.read(files, of)` | A `schema.schema` from files, in the order of section 14.15 |
| `schema.schema` | `tables()`, `table(name)`, `column_of(reference)`, `views`, `problems`, each with `file`, `lo`, `hi` and `message`; `read(file)` applies one more file and `check()` looks at the foreign keys |
| `insert(db, table, row)`, `update(db, table, row)`, `delete(db, table, key)` | What `db.insert`, `db.update` and `db.delete` of section 14.15 call. A row that lacks a column which it needs gives the error `ddl.incomplete`, with `table` and `columns` |
| `directive(comment, name)` | What a comment says after `name:` |

- **`std.sql.definitions`** has `read(sql.connection db): !array<piece>`, what a database has as the statements that make it: `kind`, `name` and `text` of each table, index, view and trigger. `from-db` writes them to a file.
- **`std.sql.statements`** has `split(string text, dialect of): array<piece>`, a text cut into its statements: `text`, `lo`, `hi`, `line`, `verb`, and `all_rows` for an `update` or `delete` of a whole table. A `;` in a text, a comment or the body of a trigger ends none, and `delimiter` lines work as in MySQL's client.
- **`references` holds names** because two tables may refer to each other. `s.column_of(reference)` finds the column in a schema.
- **A default** that is a plain value is in `default_value`, as a value of the column's kind. One that the database calculates, such as `current_timestamp`, is in `default_sql` only.
- **Changes** act as in the database: a column that gets another name keeps its keys, and foreign keys of other tables follow it and its table. In one `alter table` of MySQL, what is dropped is what the table had before.
- **Rows of a driver** are another thing: `sql.raw_rows`, which a driver's `read` gives.
- **Not yet:** the columns of `create table … as select`, which are a mistake here; `check` rules and what `on delete` does are read and not kept; `drop index` is left alone.

### 19.24 Functions for rules: std.rule

Functions for `@rule.check` (section 3.12). Each takes the value last, and gives what is wrong with it, or `null`.

| Function | |
| --- | --- |
| `matches(pattern, s)` | The text fits a pattern of `std.regex`; without `^` and `$` a part of it is enough |
| `one_of(values, s)` | It is one of these texts |
| `not_blank(s)` | It has something other than white space |
| `token(s)` | A name as the protocols of the web have them: letters without accents, digits and ``! # $ % & ' * + - . ^ _ ` | ~``, at least one. The names of HTTP's headers, methods and cookies are such |
| `no_line_break(s)` | No line break and no zero byte, so that a text written into one line of a protocol cannot start another line there |
| `multiple_of(step, n)` | A whole number that `step` divides |

```
import std.rule.{matches, multiple_of};

@rule.check(matches, '^[A-Z]{3}-[0-9]+$')
type ticket = string;

@rule.range(0, 1000)
@rule.check(multiple_of, 25)
type weight = int;
```

### 19.25 Types with rules: std.types

Types for values that programs take from people and other programs. A function that takes an `email` needs no test of its own. It is hosting-safe.

| For | Types |
| --- | --- |
| Text | `line`, `text` (several lines), `human_name`, `company`, `username`, `code`, `slug`, `c_identifier`, `file_name` |
| Networks and telephones | `email`, `url` (`http` and `https`), `hostname`, `ipv4`, `ipv6`, `ip_address`, `cidr`, `port`, `mac_address`, `phone`, `phone_e164`, `header_name`, `header_value` (of HTTP) |
| Countries, money, products | `country_code` (ISO 3166-1), `currency_code` (ISO 4217), `language_code` (ISO 639-1), `iban`, `card_number`, `gtin`, `isbn`, each with its check digits |
| Numbers | `positive`, `percent`, `latitude`, `longitude`, and the record `geolocation` |
| Other programs | `hex_color`, `rgb_color`, `uuid`, `mime_type`, `semver`, `json_text`, `regex_pattern` |

- **What each takes** is said at its declaration in the module. `line` and `text` have no control characters, and none that turn the direction of writing.
- **`port`** is 1 to 65535, as a person names one. `std.net` has its own `net.port`, which may also be 0 (section 19.11); `net.port(p)` gives that with no test.
- **`header_name` and `header_value`** are for a name or a value of a header that comes from outside, such as a setting: a value with a line break in it would start a header of its own. A header that the program writes itself needs neither, since `std.http` tests every header that it sends.
- **Plain `string`** is a text that nothing is known of. `bytes`, the types of `std.time`, `decimal` and `http.upload` serve for blobs, dates and times, exact numbers and files.
- **Not there:** an `html` type, which needs a function that takes everything harmful out of a page first; dates as a country writes them, which `std.format` reads.
- The messages are in English. `check_error.type_name`, and `type_name` of an `http.field_error`, let a program write its own.

### 19.26 Texts in other languages: `__()`

A text that the user reads is written in the program in English, or whichever language the program is written in, and marked with `__()`. Translators work with gettext's `.po` files and tools such as Poedit. The compiler does the rest: it lists the texts, reads the translations and puts them into the program, which then needs no other file, no `msgfmt` and no libintl.

```
button save = new button(__("Save"));
echo __("Hello {name}!");
echo __("{n} file", "{n} files", n);
echo __("Open", context: "verb");
```

| Call | |
| --- | --- |
| `__(text)` | The text in the user's language, or as it is written when there is no translation |
| `__(one, more, n)` | The first text for 1, the second for any other number; a translation has as many forms as its language needs |
| `context: "…"` | Tells two texts apart that are the same in English and not elsewhere; the translator sees it, the user does not |

- **The text is written out in the call,** as a string literal of any kind, since the compiler has to find it. A variable there is a compile error, and so are an empty text and a `context` that is no plain literal.
- **Values in a text:** `{name}` works as in every string (section 3.2). The translator gets the pattern, `Hello {name}!`, and may put the values in another order. They are computed once each, in the order of the text in the program. A text that writes `\{n}` itself and has a value `{n}` too is a compile error, since a translator could not tell them apart.
- **Not in a constant expression:** a `const` and the default value of a parameter have their value before the program knows the language. `static readonly array<string> DAYS = [__("Monday"), …]` gets its value as the program starts.
- **It is a call by its name alone:** `__` is no value, it needs no import, and a program that declares a function `__` of its own keeps it, in the files that see it.
- **What is stored or compared is not marked:** a setting, a key or the name of a file is the same for every user. A program keeps the text that it is written with and translates it where it shows it.

#### The list of texts

- **`po/<name>.pot`,** with the `name` of `project.ini`, or that of the start file without one, is written by the compiler. A build writes it when the project has a folder `po`, and says so in one line, as in `po/shop.pot: 2 new texts, 1 gone`. Without the folder nothing is written and nothing else changes. `pplc pot` writes it without a build and makes the folder.
- **Only when a text changed:** the file has no date and no line numbers, so it stays the same byte for byte, and git with it, until a text, a context or a note to the translators is another one. It names the files that a text is in, in order.
- **Blocks:** the texts of `<:html` and `<:ui` blocks are in the list without a mark, unless `translate` says no (sections 14.17 and 14.18).
- **Libraries** (section 15.13): one with a folder `po` has its own list and translations, which every program that uses it gets, in the languages that the program has itself. What the program's file says for such a text goes before. The texts of a library without the folder are in the program's list.
- **Notes to translators:** a comment right above the call that starts with `// translators:` is copied, with the comment lines that follow it.
- The texts in `test` blocks are left out; those of the project's own modules are in, and those of `std` are not. `pplc check`, `run` and `test`, the language server and a build with `--restricted` do not write the file.

#### Translations

- **`po/<language>.po`,** such as `tr.po`, `pt_BR.po` or `sr@latin.po`, is one language. It starts as a copy of the `.pot`; `msgmerge -U po/tr.po po/shop.pot`, or Poedit, brings it up to date after the texts have changed. The next build has it in the program.
- **Only what can be shown goes in:** the texts that the program has and a language translates. A text that is empty in the file or marked `fuzzy` shows as written. A text that no language has costs nothing: the call is compiled as the plain literal.
- **What is checked:** a file that is not a `.po` file, or not in UTF-8, is a compile error at its line. A translation that has lost a `{name}` or has one that the text does not have, a wrong number of plural forms, a text given twice and a `Plural-Forms` that cannot be read are warnings at theirs. A form for a single number may leave the number out, as in "one file".
- **Plural forms** are gettext's: the line `Plural-Forms` in the header of the file is C's expression, and is compiled into the program. Without the line there are two forms, the first for 1. A negative number takes the form of a positive one that ends in the same digits, and never that of 1.
- The messages of `std` have translations in the compiler, now into Turkish and Irish: the words of `std.ui`'s menus, dialogs and tables. They are used for the languages that the program has itself, so a window is never half in one language and half in another.
- `pplc run` uses the translations too, from the folder `po` beside the file. `pplc test` does not: a test reads texts as they are written, whatever the language of the developer.

#### The user's language

- **As gettext does it:** the first of `LC_ALL`, `LC_MESSAGES` and `LANG` that is set and not empty names the locale. `C`, `C.UTF-8` and `POSIX` are no language, and the program stays as written. Otherwise `LANGUAGE`, a list such as `de:tr`, comes before it. For `tr_CY.UTF-8` the translations `tr_CY` and then `tr` are looked for. No locale has to be installed for it.
- **Each text by itself:** what the first language of the list lacks comes from the next one.
- **A program may choose itself,** as for a setting of its own: `language.choose("tr")` of `std.language` shows the texts from then on in that language, those of `std` too, whatever the system says. `"en"` shows them as they are written, and so does a language that the program does not have; `""` goes back to that of the system. A text that the program has asked for before, such as that of a button or of a `static readonly`, stays as it is, so the call belongs at the start. `language.chosen()` is what was chosen last, or `""`.
- `en`, when the program has no translation for it, ends the search, since the texts in the program are in it. So `LANGUAGE=en:tr` is English.
- **In a browser** the languages are those of the page's user, `navigator.languages`.
- The language is picked once, as the program starts. A web server that answers each user in a language of theirs, and the language of Windows' own settings, are left for later.
- **`.mo` files,** which gettext's own programs read when they run, are not read. A later version could, and `__()` would stay the same.

### 19.27 One system only: std.os

What the systems do alike has one module with the same functions everywhere: `std.fs`, `std.fs.notify`, `std.process`, `std.shm`. A program uses these first. What only some systems have is under `std.os`, in a module whose name says where it works:

| Module | Works on | Has |
| --- | --- | --- |
| `std.os.unix` | Linux, macOS and BSD | `link`, `link_pair`, `link_over`, `adopt_link`, `channel`, `channel_pair`, `adopt_channel`, `send_on`, `receive_on`, `adopt_file`, `adopt_connection`, `adopt_listener`, `close_fd` (section 19.10) |
| `std.os.linux` | Linux | `open_unnamed(string dir): !io.file`, a new file in `dir` with no name, for reading and writing, mode `0600`, which is gone when its last descriptor closes |
| `std.os.windows` | Windows | Nothing yet |

- `std.os.macos` and `std.os.bsd` are reserved.
- Importing such a module in a program for another system is a compile error that names the system. A program that runs on both puts that code in a module with a second form, `sys.ppl` and `sys_windows.ppl` (section 15.4).
- **In every other module** a part that one system does not have is a compile error where a program uses that part, and not where it imports the module. `platforms.md` lists them.
- `std.os` may change after 1.0.

### 19.28 Passwords: std.password

```
import std.password;

string kept = password.hash(given);                     // keep this text, in a column for 100 characters or more

if (password.verify(given, kept)) {
    if (password.outdated(kept)) { kept = password.hash(given); … }
}
```

| Function | Result | Notes |
| --- | --- | --- |
| `hash(string password, int memory = MEMORY, int passes = PASSES)` | `string` | `$argon2id$v=19$m=19456,t=2,p=1$salt$hash`, with a new salt each time |
| `verify(string password, string kept)` | `bool` | Whether `kept` was made of this password. `false` too for a text that is no such hash |
| `outdated(string kept, int memory = MEMORY, int passes = PASSES)` | `bool` | Whether `kept` is of less work than these numbers, or no such hash: hash the password again, now that it is known |

- **Argon2id,** version 1.3 (RFC 9106), written in C in the library, so no other library is needed. Hashes of other programs in the same form are read, with several lanes too.
- `MEMORY` is 19456 KiB and `PASSES` 2, which OWASP asks for at least: about 15 ms, and 19 MB while it works. More of either makes a password dearer to guess, and each sign-in dearer. The numbers may grow with a new edition; `outdated` finds the older hashes then.
- A hash that asks for more than 1 GiB, 64 passes or 16 lanes is not worked out, since it could be there to stop the server.
- The module is marked `@hosting_safe;`.
- For a key, a salt or a token there is `random.secret(int count): bytes`, bytes of the system that cannot be guessed, beside `random.token` (section 19.3).

### 19.29 Addresses: std.url

```
import std.url;

?url.address a = url.parse("https://example.org/shop?page=2&sort=price");
if (a is url.address) {
    echo a.param("page") ?? "1";                        // 2
    echo a.with_param("page", "3").href();              // https://example.org/shop?page=3&sort=price
}
?url.address next = url.parse("../help", a);            // from another address
string link = "/search?" + url.write_query([url.field(name: "q", value: "a & b")]);     // /search?q=a+%26+b
```

- **The URL standard** (url.spec.whatwg.org) says how an address is read, so it means here what it means in a browser: `HTTP://EXAMPLE.com:80/a/../b` is `http://example.com/b`. Names in other letters become the form of the network, `xn--mnchen-3ya.de`; letters that are written as a letter with a mark after it are not joined.
- `parse(string input, ?address base = null, ?fn(string): bytes coded = null): ?address` gives `null` for what is no address, and for one that is not whole, as `../a`, when there is no `base`. `coded` makes the bytes of a query for a page that is not in UTF-8.
- `address` is a record: `scheme`, `username`, `password`, `?string host`, `?int port` (`null` for the usual one), `array<string> path`, `opaque` (for `mailto:` and such, whose path is one text), `?string query` and `?string fragment`, all as they are written in the address.

| Method of `address` | Result | Notes |
| --- | --- | --- |
| `href(bool fragment = true)` | `string` | The whole address |
| `origin()` | `string` | `https://example.org`; `null` as a text for what is from nobody else |
| `path_text()`, `host_text()` | `string` | The path with its slashes; the host with the port |
| `params()`, `param(string name)` | `array<field>`, `?string` | The fields of the query, decoded; the first with this name |
| `with_param(string name, ?string value)` | `address` | A copy with this one field of the name; without it for `null` |
| `is_special()` | `bool` | Whether the standard knows the scheme: `http`, `https`, `ws`, `wss`, `ftp`, `file` |

| Function | Result | Notes |
| --- | --- | --- |
| `encode(string s, string which = COMPONENT_SET)` | `string` | With `%41` for what is in the set and for all that is not ASCII. The usual set is for a part of a path or a value; the others are `PATH_SET`, `QUERY_SET`, `SPECIAL_QUERY_SET`, `FRAGMENT_SET` and `USERINFO_SET` |
| `decode(string s)`, `decode_bytes(string s)` | `string`, `bytes` | A `%` without two digits stays; what is not UTF-8 becomes U+FFFD in a text |
| `encode_bytes(bytes b, string which = COMPONENT_SET)`, `text_of(bytes b)` | `string` | |
| `read_query(string query)`, `write_query(array<field> fields)` | `array<field>`, `string` | The form of queries and of `application/x-www-form-urlencoded`: `field { string name; string value; }` |
| `usual_port(string scheme)`, `is_special_scheme(string s)` | `?int`, `bool` | |

- The module is marked `@hosting_safe;`.

### 19.30 Tables as text: std.csv

```
import std.csv;

record user { string name; ?int age = null; bool active = true; }

foreach (try csv.read(text, user) as u) { echo u.name, "\n"; }     // by the names in the first line
string out = try csv.write(users);                                  // with the names of the fields

csv.reader r = try csv.open("big.csv");                             // a row at a time
while (true) {
    ?user u = try r.next(user);
    if (u is null) { break; }
    …
}
```

| Function | Result | Notes |
| --- | --- | --- |
| `read(string text, type<T> target, string separator = ",")` | `!array<T>` | The first line has the names. A cell is read as the type of its field, as a form's are (section 19.12); an empty cell is `null`, or `""` for a `string`. A column that `T` does not have is left out |
| `read_rows(string text, string separator = ",")` | `!array<array<string>>` | Every line, as texts |
| `write(array<T> items, string separator = ",")` | `!string` | The names of the fields, then a line for each; what is no text, number or truth value is written as JSON |
| `write_rows(array<array<string>> rows, …)`, `line(array<string> row, …)` | `string` | Several rows, or one with its end of the line |
| `open(string path, string separator = ",")`, `new csv.reader(move io.reader from, …)` | `!reader` | `next(type<T>)` gives `!?T` and `next_row()` `!?array<string>`, `null` at the end |

- **RFC 4180:** a cell in quotes may have separators, ends of lines and `""` for a quote in it. Lines end with `\r\n` or `\n`, and `\r\n` is written. The mark that some programs put in front of UTF-8 is passed over, and so are lines with nothing in them. The separator is one ASCII character: `;` is usual where numbers have a comma, and `\t` works.
- **Mistakes** are `csv.bad_csv { int at_line; }`: a quote that is not closed, something behind a cell in quotes, a line with more or fewer cells than the first, a cell that does not fit its field, text that is not UTF-8.
- **Spreadsheets** take a cell that starts with `=`, `+`, `-` or `@` for a formula. Cells that others wrote, in a table that someone will open there, are better written with a `'` in front.

### 19.31 The command line: std.options

```
import std.options;

record settings { array<string> files; string out = "."; bool dry_run = false; int jobs = 4; }

options.command c = new options.command("crop", "Cuts pictures.");
c.option("out", "The folder for the new pictures", "o", "folder");
c.option("jobs", "How many at the same time", "j", "n");
c.flag("dry-run", "Only says what it would do", "n");
c.argument("files", "The pictures", many: true);
settings s = c.read(settings);
```

| `command` | Result | Notes |
| --- | --- | --- |
| `option(string name, string about, string short = "", string value = "value")` | `void` | Has a value: `--out x`, `--out=x`, `-o x`, `-ox`. `value` is what the help calls it. The last one counts, or for an array all of them |
| `flag(string name, string about, string short = "")` | `void` | Is there or not: `--dry-run`, `-n`, and `-nv` for two |
| `argument(string name, string about, bool many = false)` | `void` | What comes without a name, in this order; the last may take all that is left |
| `read(type<T> target)` | `T` | From `process.args()`. For `--help` or `-h` it shows the help and ends the program with 0, and for a mistake it says what is wrong and ends it with 2 |
| `parse(array<string> args, type<T> target)` | `!T` | The same without an end of the program: `options.wrong_use` with a message, or `options.help_asked { string text; }`. `args` is without the program's name |
| `help()` | `string` | What `--help` shows |

- **The record says the types:** the field `dry_run` is the option `dry-run`. One that was not given has the default of its field; without a default it has to be given. Types with rules (section 3.12) are checked.
- `--` ends the options, and `-` alone is an argument.
- A program with commands of its own, as `tool add …`, looks at `process.args()` first and gives the rest to the `command` of that one.

### 19.32 Smaller bytes: std.gzip

| Function | Result | Notes |
| --- | --- | --- |
| `pack(bytes data, int level = 6)` | `bytes` | A gzip file (RFC 1952). `level` is from 1, the quickest, to 9, the smallest; 0 only wraps |
| `unpack(bytes data, int most = MOST)` | `!bytes` | What is in one, or in several that were put together. The checksum is looked at |
| `deflate(bytes data, int level = 6)`, `inflate(bytes data, int most = MOST)` | `bytes`, `!bytes` | Only the packed bytes (RFC 1951), without head and checksum |
| `inflated(bytes data, int most = MOST)` | `!raw` | `raw { bytes data; int used; }`, for data with something else behind it |
| `crc32(bytes data, int before = 0)` | `int` | The checksum of gzip, zip and PNG; `before` is that of what came first |

- **A limit always:** a few bytes can stand for a thousand times as many, so what others send may be too much. More than `most` bytes, 256 MB when nothing is said, is `gzip.too_large`. Data that is damaged or cut is `gzip.bad_data`.
- Written in C in the library, so no other library is needed. The module is marked `@hosting_safe;`.

### 19.33 Numbers that nobody else has: std.uuid

- `v4(): string` is one of chance alone, and `v7(): string` one that begins with the time (RFC 9562), so later ones sort behind earlier ones, which suits the key of a table; who sees it can tell when it was made. Both are texts such as `0198c9d8-2f5b-7c3a-9f21-6b1d0e4a7c55`, and their chance comes from the system (`random.secret`).
- `parse(string text): ?string` gives the usual form of one that was written in capitals, without the dashes, in `{…}` or after `urn:uuid:`, and `null` for what is none.
- `to_bytes(string uuid): ?bytes` and `from_bytes(bytes b): ?string` are for a column of 16 bytes.
- The module is marked `@hosting_safe;`.

### 19.34 Settings in a file: std.ini

```
import std.ini;

record server { string host; int port = 80; array<string> alias = []; }
record config { string name; bool debug = false; server web; }

config c = try ini.read(try fs.read_text("shop.ini"), config);

ini.document d = try ini.parse(text);
d.set("web", "port", "8080");                            // the remarks and the order stay
try fs.write_text("shop.ini", d.to_string());
```

- **The form:** `key = value`, sections `[name]`, and remarks on lines that start with `;` or `#`, or behind a value after a blank. A value in double quotes keeps its blanks, and has `\"`, `\\`, `\n`, `\r` and `\t`. A line that is none of these is `ini.bad_ini { int at_line; }`.
- `read(string text, type<T> target): !T` reads the settings above the first section into the fields of `T`, and each section into the field with its name, which is a record. Values are read as those of a form are (section 19.12): `yes`, `on` and `1` are `true`. A key that is there more than once fills an array; otherwise the last counts. What `T` does not have is left out.
- `parse(string text): !document`. A document has `get(section, key): ?string`, `all(section, key): array<string>`, `sections()`, `keys(section)`, `set(section, key, value)`, `remove(section, key)` and `to_string()`. The section `""` is what stands above the first.

### 19.35 Zip archives: std.zip

```
import std.zip;

zip.archive a = try zip.open("photos.zip");
foreach (a.entries as e) { echo e.name, " ", e.size, "\n"; }
bytes one = try a.read("2026/a.jpg");
try a.extract("photos");

try zip.pack_folder("site", "site.zip", skip: [".git"]);
```

| | Result | Notes |
| --- | --- | --- |
| `open(string path)`, `read(bytes data)` | `!archive` | The whole archive is in memory; a file is unpacked when it is asked for |
| `archive.entries`, `archive.find(string name)` | `array<entry>`, `?entry` | `entry` has `name`, `size`, `packed`, `modified` (a `time.datetime`, since an archive says no zone), `mode`, `is_link` and `is_dir()` |
| `archive.read(string name, int most = gzip.MOST)`, `archive.data(entry e, …)` | `!bytes` | The checksum is looked at |
| `archive.extract(string dir, int most = MOST, int most_files = MOST_FILES)` | `!void` | Nothing is written when a name leads out of the folder, an entry is a link, or there are more than `most` bytes (1 GB) or `most_files` files (100000) |
| `new zip.writer(move io.writer to)` | `writer` | `add(string name, bytes data, mode, modified, level)`, `add_folder(string dir, string name = "", array<string> skip = [])` and `finish()`, without which it is no archive |
| `pack_folder(string dir, string path, array<string> skip = [])` | `!void` | Links are left out |
| `stays_inside(string name)` | `bool` | Whether a name is of something in the folder that it is unpacked into |

- Files are packed with DEFLATE or not at all; names are UTF-8. Archives of more than 4 GB or 65534 files, and files with a password, are `zip.bad_zip`, as is what is damaged.
- **What others send** goes through `extract` with a `most` that fits. The module is marked `@hosting_safe;`.

### 19.36 Tar archives: std.tar

- `read(bytes data, int most = gzip.MOST): !array<entry>` reads a tar archive, and one that is packed with gzip. `write(array<entry> entries): bytes` makes one, and `gzip.pack` a `.tar.gz` of it. `entry { string name; bytes data; kind what; int mode; int modified; string target; }`, where `kind` is `file`, `folder`, `link`, `same_file` or `other`, and `modified` is in seconds since 1970.
- `of_folder(string dir, string name = "", array<string> skip = []): !array<entry>` has the files and folders of the disk, and `extract(array<entry> entries, string dir): !void` writes them. A name that leads out of the folder, a link and a device are errors before anything is written.
- Long names and large numbers are read in the ways of POSIX and of GNU, and written in that of POSIX. Damaged data is `tar.bad_tar`. The module is marked `@hosting_safe;`.

### 19.37 XML: std.xml

```
import std.xml;

xml.element feed = try xml.parse(text);
foreach (feed.elements("entry") as e) {
    echo e.attribute("id") ?? "", " ", e.child("title")?.text() ?? "", "\n";
}

xml.element a = new xml.element("order", ["id" => "7"]);
a.add(new xml.element("item", text: "Tea & milk"));
echo xml.document(a);
```

| `element` | Result | Notes |
| --- | --- | --- |
| `name`, `attributes`, `children` | `string`, `map<string, string>`, `array<node>` | As written, with prefixes. `node` is `element\|string` |
| `space`, `local_name()` | `string` | The address of its namespace, and the name without the prefix |
| `elements(string name = "")`, `child(string name)`, `find(string way)` | `array<element>`, `?element` | Those in it with this name, with or without its prefix; the first; the first on a way such as `channel/item/title` |
| `text()`, `attribute(string name)` | `string`, `?string` | All text in it and below it |
| `add(node what)`, `to_string(int indent = 0)` | `void`, `string` | |

- `parse(string text): !element` and `parse_bytes(bytes data): !element`, which reads the charset that the first line names. `document(element root, int indent = 2): string` writes a whole one, and `escape(string s, bool quoted = true)` a text.
- **Nothing outside is read.** A `<!DOCTYPE …>` is passed over: no file and no address that it names is opened, and an entity that it declares is an error where it is used. So what others send can reach no file of the server and cannot grow without an end. Elements may stand 1000 deep in each other.
- Mistakes are `xml.bad_xml { int at_line; }`; nothing is repaired. Remarks and `<?…?>` are left out. The module is marked `@hosting_safe;`.
- HTML is no XML: `std.html.markup` reads that.

### 19.38 Mail: std.mail and std.mail.smtp

```
import std.mail;
import std.mail.smtp;

mail.message m = mail.message(
    from: "Shop <shop@example.org>",
    to: ["Ada Lovelace <ada@example.org>"],
    subject: "Your order",
    text: "It is on its way.",
    html: "<p>It is on its way. <img src=\"cid:logo\"></p>",
    files: [mail.file(name: "bill.pdf", data: pdf, mime: "application/pdf"), mail.file(name: "logo.png", data: logo, mime: "image/png", id: "logo")],
);
smtp.server s = smtp.server(host: "mail.example.org", user: "shop", password: secret);
if (r = smtp.send(s, m) is) {
    smtp.refused: discard log.warning(r.message);        // r.is_for_now(): it may work later
    error: discard log.warning(r.message);
    void: {}
}
```

- **`mail.message`** has `from`, `to`, `cc`, `bcc`, `reply_to`, `subject`, `text`, `html`, `files`, `headers` and `date`. With `text` and `html` a reader shows the one that it can. A file with an `id` is a picture that the HTML shows as `cid:…`; the others are attached.
- `mail.write(message m): !string` is the message as it is sent, for another way of sending, and `mail.recipients(message m): !array<string>` whom it goes to; `bcc` is only there. `mail.read_address(string text): !mailbox` takes `Ada <ada@example.org>` apart, and says whether an address can be one at all; a domain in other letters becomes `xn--…`.
- **No line can be smuggled in:** the end of a line in an address, a subject, a header or the name of a file is `mail.bad_message`. So are lines of the head in `headers` that a message has already.
- **`smtp.server`** has `host`, `port` (587), `user`, `password`, `how`, `timeout` (30 s), `ca_file` and `name`. `how` is `security.starttls`, the usual one, `security.tls` for port 465, or `security.none` for a server on the same computer. The certificate is always checked, a server without STARTTLS is an error and not a reason to go on in the clear, and a password never goes without TLS.
- `smtp.send(server s, message m): !void` gives one message to the server for all of its addresses: when one is refused, nobody gets it. `smtp.send_all(server s, array<message> messages): !void` sends several with one connection, and stops at the first that is refused. `smtp.refused` has the `code` and the `address` that it was about.
- `smtp.send_ready(server s, string from, array<string> to, bytes text): !void` sends a message that is written already.
- Both modules are marked `@hosting_safe;`. `std.mail.smtp` needs OpenSSL, as `std.tls` does (section 19.11). A site that sends with it uses a mail server and a password of its own; ocak does not limit that, and the host's firewall can.

**The mail of the host**

`mail.send(message m): !void` gives a message to ocak, which passes it on to the mail server that its administrator has set. The site needs no password and does not wait for the mail server.

```
if (r = mail.send(m) is) {
    mail.refused: discard log.warning(r.message);
    error: discard log.warning(r.message);
    void: {}
}
```

- The message is written to a file in the folder `mail/new` of the group, which ocak watches (spec/ocak.md, Mail). So it is not lost when ocak or the computer stops.
- **`from` has to be an address of the site:** its domain is the name of a vhost of the group, one of its aliases, or a domain that the administrator allows. Anything else is `mail.refused`. The address of a visitor who filled in a form belongs in `reply_to`.
- More messages than the group may send in a minute or an hour wait and go later. When too many wait already, it is `mail.refused`.
- At most 50 addresses and 25 MB, unless the administrator allows other numbers.
- Outside of ocak it is `mail.refused`, unless `mail.folder(string path)` has named a folder, as in `init()` of a site that pide runs: each message is then a file in it, `….eml`, that a mail program opens.

### 19.39 Keeping and signing: std.secret

```
import std.secret;

fn link(string key, int user): string {
    return "https://shop.example/leave?" + secret.sign(key, "leave", "user={user}", life: 48h);
}

fn who(string key, string given): !string {
    return secret.check(key, "leave", given);
}

fn hide(string key, string iban): string {
    return secret.seal(key, "iban", iban);
}
```

| Function | Result | Notes |
| --- | --- | --- |
| `new_key()` | `string` | A key: 32 bytes that nobody can guess, as text |
| `seal(string key, string purpose, string text, ?duration life = null)` | `string` | `text` so that nobody can read it without the key, or change it unseen |
| `open(string key, string purpose, string sealed, array<string> older = [])` | `!string` | What `seal` was given |
| `sign(string key, string purpose, string text, ?duration life = null)` | `string` | `text` with a signature: everyone can read it, and nobody can change it |
| `check(string key, string purpose, string signed, array<string> older = [])` | `!string` | What `sign` was given |

- **`seal_bytes`** and **`open_bytes`** do the same for `bytes`, without making text of it.
- **The purpose** is a part of what is signed. What was made for one is refused for another, so the link that ends a newsletter cannot be used to set a password.
- **The life** is a part of it too. After it, `open` and `check` give `secret.too_old`. Everything else that is wrong, such as another key, another purpose or a changed letter, is `secret.not_ours`, without more words, since those would help whoever tries.
- **A new key:** make and sign with the new one, and name the former ones in `older` until what they made has run out.
- **The results** have only letters, digits, `-`, `_` and `.`, so they stand in an address, a cookie or a header as they are. `sealed` is longer than the text by about 60 characters and a third.
- **How:** XChaCha20-Poly1305 with a new random nonce of 24 bytes each time, and HMAC with SHA-256. The key of each purpose is made from `key`, so none is used for two things. Written in C in the library, so no other library is needed. There is nothing to choose, because the choices are where mistakes are made.
- **A key of another length** or form than those of `new_key()` is a panic, since it is a mistake in the settings. A password is no key: `std.password` is for those.
- **Where the key is kept:** in a file of settings outside of `public/` and outside of the version control, never in the program.
- The module is marked `@hosting_safe;`.

### 19.40 Changing tables: std.sql.migrate

`std.sql.migrate` brings a database to what the `.sql` files of the project say (section 14.15). The files are the project's own; there is no other form for a change.

```
import shop.migrations;
import std.sql.migrate;
import std.sql.sqlite;

class shop implements http.site {
    static fn deploy(): !void {
        sqlite.database db = try sqlite.open("/data/shop.db");
        migrate.report r = try migrate.run(db, migrations.files);
        foreach (r.differences as d) {
            discard log.warning(d);
        }
    }
}
```

- **The files in the program:** the sql plugin writes the module `migrations` with the texts of the `.sql` files, as `files`. Only a program that imports it has them in it.
- **From a shell** `ppl-sqlite migrate`, `ppl-mysql migrate` and `ppl-pgsql migrate` do the same with the files in the folder (section 14.15).

**Each statement runs once.** The table `ppl_migrations` of the database has a row for each statement that has run: `file`, `place` (1 for the first of the file), `hash`, `ran_at`. What is not there is run, file by file in the order of section 14.15, and written down.

- **A file that has run only grows at its end.** Its statements in the table have to be the first of the file, unchanged and in the same order; what comes after them is new. When one was edited, written in another way, taken out or put between, `run` is a `migrate.changed` before anything has run, with `in_file` and `at_line`. The change that is wanted goes into a new file.
- **The hash** is the SHA-256 of the statement as it is written, without what stands before and after it. Only ends of lines are made the same.
- **A file with a new name** would run again. So a new file that begins with the statements of one that has gone is a `migrate.changed` too.
- **An older program is no mistake.** A file that the table knows and the program does not, or one that is shorter than in the table, means that someone went back to the version before. There is nothing to run.
- **A late file:** two branches are worked on at the same time, and the one with the later `-- timestamp:` goes live first. The other one runs when it comes.
- **When a statement fails,** SQLite and PostgreSQL are left as before its file, since each file is a transaction. MySQL keeps every change of a table at once, so there the statements before it stay and are written down, and the next `run` begins with the one that failed. The error is a `migrate.failed` with `in_file`, `at_line` and what the database said.
- **Two at once:** `run` holds a lock of the database. Another one waits for it, and finds nothing left to do.

**`-- always run`** in the line after `-- timestamp:` is for a file whose statements run at each `run`, after all other files: a view or a procedure that is made anew, a table that is filled again from others. Such a file may be edited, and its statements have to stand being repeated. Views and procedures are best kept so: when two branches change the same one, the file that is in the program is what counts, and not which of them ran last.

**What the database has then** is compared with what the files say, because a late file, or a hand at work in the database, can leave another result than the same files on an empty one. The report says it and nothing is changed.

| Name | What it is |
| --- | --- |
| `run(sql.connection db, array<migrate.file> files)` | `!migrate.report` |
| `look(sql.connection db, array<migrate.file> files)` | `!migrate.report`: what `run` would do; nothing is changed |
| `mark_done(sql.connection db, array<migrate.file> files)` | `!migrate.report`: writes down that the statements have run, without running them. It is for a database that was there before, as after `from-db` |
| `file` | `name` and `text` |
| `report` | `ran`: the statements that ran, each with `file`, `line` and `sql`; `differences`: an array of texts, such as "`user.name` is varchar(100) in the database, and varchar(200) in the files" |

- **What is compared:** tables and columns that are missing or too many, and of each column its kind, length, digits, values, whether it takes null, and the primary key. The order of the columns does not count, since rows are read by name; an `insert` that names no columns is the one thing that depends on it.
- **There is no way back.** A change that takes a former one back is a new file.
- The module is portable among the three databases and is marked `@hosting_safe;`.
