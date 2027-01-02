# Threads

`spawn` runs a call beside the rest of the program, and `wait` gets its result.

```ppl
//! run
fn slow_square(int n): int {
    return n * n;
}

array<thread<int>> all = [];
foreach ([1, 2, 3, 4] as n) {
    all.push(spawn slow_square(n));
}
echo (wait all).sum(), "\n";
```

A thread has to be waited for. If the end of the function comes and nobody did, the program does not compile, so no thread is lost.

## What may be used by two

Numbers, texts, lists and records are copied into a thread. An object may be read by both, but not changed while the thread runs. What is to be changed by several is `shared`, and is used inside a `lock`:

```ppl
//! run
shared map<string, int> seen = [];

fn count(array<string> words, shared map<string, int> seen) {
    foreach (words as w) {
        lock seen { seen[w] = seen.get(w, 0) + 1; }
    }
}

thread<void> a = spawn count(["tea", "milk", "tea"], seen);
thread<void> b = spawn count(["milk", "tea"], seen);
wait a, b;
lock seen { echo seen.get("tea", 0), " ", seen.get("milk", 0), "\n"; }
```

Outside of the `lock`, `seen` cannot be read or written at all:

```ppl
//! error
shared int n = 0;
n = 5;
```

To lock several things, write them together, as in `lock (a, b)`. The compiler chooses the order, the same one everywhere, so two threads cannot wait for each other.

## An object that locks itself

A `shared class` does it in each of its methods:

```ppl
//! run
shared class till {
    private decimal total = 0;
    fn add(decimal amount) { this.total += amount; }
    fn sum(): decimal { return this.total; }
}

shared till t = new till();
array<thread<void>> all = [];
foreach (range(1, 50) as i) {
    all.push(spawn { t.add(0.50d); } using (t));
}
wait all;
echo t.sum(), "\n";
```

## Sending instead of sharing

A `channel` carries values from one thread to another. It ends when it is closed, and a `foreach` over it ends then too.

```ppl
//! run
channel<string> letters = channel<string>(capacity: 2);
thread<void> writer = spawn {
    foreach (["a", "b", "c"] as l) { letters.send(l); }
    letters.close();
} using (letters);

while (true) {
    ?string l = letters.receive();
    if (l is null) { break; }
    echo l;
}
wait writer;
echo "\n";
```
