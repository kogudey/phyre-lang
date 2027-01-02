# ocak: web server and shared hosting

This document says how ocak works: the web server of PPL, for one site or for the sites of many users of one computer. Section numbers such as "spec 9.6" are those of the PPL specification (`ppl.md`).

## Summary

PPL gets a web server, named ocak, in three layers: a plain `std.http` library for any PPL program, a hosting daemon that runs many users' sites on one machine, and a build service that compiles uploaded sites in a sandbox, so deploying a PPL site feels like deploying PHP.

A site is a PPL project compiled to a shared library. It is one of two kinds, never both: a site of controllers, which works like the worker mode of FrankenPHP, or a site of pages, where `index.ppl` and `order.ppl` each run like `index.php` and `order.php`. Each OS user on the host gets one worker process that loads that library once and calls it for every request. A router process of ocak's own receives every connection and passes each parsed request to the worker through shared memory. Static files are found by one thread per worker; dynamic requests each get their own thread by default.

**Goals**

- Shared hosting that is safe by default: users cannot read each other's files, keys or memory, and uploaded code cannot call C or run programs. A group that the admin allows CGI or FastCGI may run programs; there only the operating system layer protects (CGI and FastCGI below).
- PHP-like deployment: upload a zip, and the server compiles and switches to it.
- Performance close to the standalone `std.http` server, since site code is compiled C called in process.
- A configuration file that people can edit by hand and a GUI tool can edit later over SSH, plus a monitoring socket for status.

**Not in the first version**

- HTTP/2 and HTTP/3; the first version speaks HTTP/1.1.
- Handing a client's socket to a worker; every request is relayed by the router (Process model below).
- A connection pool for databases (`sql.pool`).
- Windows; the design uses Linux features (cgroups, seccomp, mount namespaces, memory files, `SCM_RIGHTS`, `sendfile`, `epoll`).
- FastCGI multiplexing, the Authorizer and Filter roles, FastCGI backends that ocak starts itself (`spawn`), and streaming a request body to a gateway before it has arrived whole.

## Overview

| Topic | What |
| --- | --- |
| Name and language | The server is ocak, written in PPL with a small internal C module for system calls and OpenSSL; its files are `ocak.conf` and its tool `ocakctl` |
| Process per OS user | One worker process per operating system user id |
| Site kinds | A site is of controllers (`kind = site`) or of pages (`kind = pages`); the two are never mixed in one project |
| Page mode | Files under `pages/` run like PHP files and are addressed by file name, `/order.ppl`; `GET`, `POST`, `HEADER` and the others are given, read-only; output is buffered by default |
| Static files | One thread per worker finds all static files; `public/` in the zip is extracted into `static_root` once per build, and the vhost answers 503 while it is switched |
| Request modes | One setting, `default_request_mode`: `light` (the default), `thread`, `pool` or `process`; `route` blocks override it per URL pattern, the longest match winning; the vhost config is the only place a mode is set |
| Pool switch | A server-wide `pool: off` turns every pool into thread mode, in case a pool bug mixes data between requests |
| User group config | A block with OS user, chroot, request limits, bandwidth, compile limits, multithreading forbidden, and vhosts; keys in `snake_case` |
| Bandwidth | Bits per second with the unit written out (`100mbit/s`), per group, plus an optional per-connection limit |
| On-demand compilation | Users upload a zipped PPL project into `deploy/` by SFTP; the builder, never root, opens and checks it and builds it under sandbox limits, and it is swapped in only if the build passes; one build at a time per group, a rate limit per group and a cap for the host; `ocakctl deploy` for admins |
| Restricted code | Uploaded code cannot use `unsafe` or `extern c`; it runs chrooted with a time limit and file count and size limits |
| Safe modules | Standard modules carry a safe mark, and a module without it is refused; the first safe set is strings, math, arrays, JSON, files inside the chroot, time and SQL |
| Network | Outgoing connections are allowed, as PHP sites call payment and mail services; the standard library gets a TLS client and an HTTP client for them. Limiting where a site may connect is left to the host's firewall, not to ocak |
| Reflection | Allowed but restricted to listed namespaces, as in `reflection allow namespace customer.*` |
| Site as shared library | The project compiles to a shared library loaded once per worker; each library keeps its own runtime for now |
| Controller | Any resource that implements `http.controller`, with a `const string route` and HTTP verbs as method names; a new controller object per request; static `init()` and `shutdown()` in one optional `http.site` class |
| Light threads | Requests run as light threads by default, in ordinary synchronous code; a controller that overruns its time slice moves to `thread` mode by itself, and so does one that panics repeatedly (Light threads) |
| Panics and timeouts | The failed request gets 500 or 504; a new worker starts at once and the old one drains, so the other requests finish; repeated panics slow the restarts and are logged |
| Validation | The types of the parameters are the rules, tested in the worker (Validation of what a request sends) |
| CSRF | A request that changes something and comes from another site is refused, by what the browser says of itself; tokens are the site's own (spec 19.12) |
| GUI admin tool | A separate tool edits the config file over SSH and reads status from a monitoring Unix socket |
| Router | ocak has its own router process, not nginx or Caddy in front; it owns ports 80 and 443, TLS and vhost routing |
| Relay | The router parses each request once and passes it to the worker through shared memory: a slot of 128 KB for a request and 1 MB for a response, and a memory file for anything larger |
| Process mode | A separate single-threaded process per site loads the library, runs `init()` and then only forks; database connections open after the fork |
| Worker confinement | Each worker has its own mount namespace with `pivot_root`, no `/proc` and no `/sys`, and a private `/tmp` |
| Busy queue | The dynamic queue has a length and a wait limit and answers 503 when full |
| Sandbox details | cgroups, seccomp, a separate build user, a read-only build store, rollback |
| Admin safety | `ocakctl check`, atomic config swap, hash check against concurrent edits |
| Extras | Automatic HTTPS, request size and slow-client limits, reload without dropped connections, typed requests, sessions, per-user logs |
| Router I/O | An `epoll` event loop in ocak's internal C module, with timers, nonblocking sockets and nonblocking OpenSSL; PPL code parses and applies policy once a whole head or body is there; limits on connections per router, per IP and per vhost |
| Router panics | The supervisor keeps the listening sockets and starts a new router at once; the router's parsers are panic-free by rule and fuzzed; a panic inside a parser ends only that connection |
| Request bodies | Files of a form always go to disk; other bodies stay in the request slot or in memory up to `input_buffer` (1 MB per group), then go to disk; a cap per group on bytes on disk |
| Worker files | The worker sees `/dev/null`, `/dev/zero`, `/dev/urandom`, the resolver files, the CA certificates and the time zones, read-only |
| Static or dynamic | The router matches the site's route table first; other GET and HEAD go to the static lane; a `"*"` route runs only after the static lane found no file |
| Early hints | A controller's `const array<string> early_hints` goes into the route table; the router sends them in a `103 Early Hints` as soon as a GET or QUERY of HTTP/1.1 takes the dynamic lane, before the request waits for its worker (spec ppl 19.12) |
| Paths | `%2F`, `%5C`, `%00`, `.`, `..` and an empty part (`//`) in a path answer 400; the raw target and the decoded path both travel, so nothing is decoded twice |
| Deadlines | Each request has a deadline that the runtime checks at every blocking call; a call past it gives `cancelled` and the request ends with 504, without draining the worker |
| Request body reader | `req.body_reader()` gives one reader over wherever the body is; the request still starts only once the whole body has arrived |
| Local services | Not restricted: sites may connect to services on the host, as web applications usually do |
| Logs | A size cap per group per day and a longest line; control characters escaped; past the cap the day's further lines are dropped with one note |
| Gateways | CGI scripts and FastCGI backends (such as php-fpm) per route, with `handler: cgi` or `handler: fastcgi <name>`; allowed per group by the admin; the router is the gateway client (CGI and FastCGI below) |
| CGI launcher | One single-threaded process per group that may run CGI, confined like the worker but allowed to run programs; the worker still cannot |
| PPL as a gateway app | `http.listen_fastcgi` and `http.serve_cgi`, so a PPL site runs behind other web servers |
| WebSockets | Message-driven: the router does the handshake, framing, ping and close; `http.wscontroller` resources with `on_open`, `on_message` and `on_close` run once per event as short requests; topics and a small per-socket store (`ws.data`) in the router; Origin checked by default |

## Process model

Three kinds of process run on a host: one root supervisor, one unprivileged router that owns the public ports (or several side by side, Several routers below), and one worker per OS user. A site with routes in `process` mode has one more process, its fork parent, and a group that may run CGI has one more, its CGI launcher. Builds run in short-lived builder processes. Only the supervisor keeps root, and it parses neither network input nor uploaded files.

Only the supervisor runs as root; site code runs confined to its own directory, as its own user.

Clients reach the router, which relays each one to the worker of the vhost's user; builds reach workers only through the read-only build store.

**Supervisor** (root). Reads the config, binds ports 80 and 443, starts the router and the workers, and restarts any that die. It creates each worker as follows: make the worker's cgroup, fork, enter the cgroup, make a mount namespace and switch its root to the group's directory with `pivot_root` (Isolation and limits below), drop to the group's user and groups, set `no_new_privs` and the seccomp filter, then load the site library. It also starts builders and serves the control socket. Keeping it small is the point: it handles config, process lifetimes and the control socket, nothing else.

**Router** (its own user, for example `ocak`). ocak has its own router; no other web server stands in front of it. It receives the bound sockets from the supervisor, accepts connections, terminates TLS, reads and parses each request, picks the vhost from the `Host` header, applies the limits (header size, body size, slow clients, the busy queue, bandwidth), and relays the request to the vhost's worker. It keeps every client connection for its whole life, also between keep-alive requests, and it writes the access log. It holds the TLS private keys, which workers never see.

### The router's event loop

A host keeps tens of thousands of idle keep-alive connections, and slow clients must not cost a thread each, so the router does not run a thread per connection, as `std.http`'s own server does.

- **In C.** The router's input and output run in an `epoll` event loop in ocak's internal C module: nonblocking sockets, timers for every time limit (head, body, keep-alive, `request_time`, gateways), bandwidth buckets, and OpenSSL's nonblocking API for TLS.
- **PPL for parsing and policy.** The loop calls PPL code only when a whole head or a whole body has arrived, or when a worker or gateway has answered: to parse, to pick the vhost and route, to apply limits, and to write the access log. PPL code in the router never waits.
- **Connection limits.** `connections.max` caps the client connections of one router, `connections.per_ip` those from one address, and `max_connections` those of one vhost (Key reference below). A connection past a limit is closed before its head is read; one past the vhost's limit gets 503.
- **Pipelining.** The router answers the requests of one connection in order and reads the next head only after the answer has gone, so the relay never holds two requests of one connection at once.
- Light threads are for site code, not for the router.

### Several routers

One router is one process on one core; past about 40,000 small requests a second it is the limit. `routers: N` in the main file, or `routers: auto` for one per processor, starts N routers that work side by side:

- **Listening.** The supervisor binds each address of `listen` once per router, every socket with `SO_REUSEPORT` on the same port, and gives router i its own socket of each address. The kernel shares the new connections out between the sockets; a connection stays with the router that accepted it for its whole life.
- **Workers.** A worker's request and response regions hold N times the group's slots, and router i owns the slots from i × slots: it maps only its part. The worker has one link to each router (descriptor 4 for the first, M_LINK for the others) and answers on the link of the router that owns the slot, or that asked the static lane. A CGI launcher has a link to each router too.
- **Limits.** The limits that count for the whole server are split between the routers, since each router counts only its own connections: `connections.max`, the group's `max_dynamic_requests`, `queue.length`, `max_static_requests`, `input_spool`, `bandwidth` and `websockets.max`, and the vhost's `max_connections` and `websockets.max`. The first routers take what is left over from the division, and each keeps at least one (none for the queue). Limits for one address or one connection (`connections.per_ip`, `websockets.per_ip`, `bandwidth_per_connection`, the request's own sizes and times) stay as they are, so one address may hold `per_ip` connections on each router.
- **WebSockets.** A publish goes to the sockets of the router where it happens and, through the supervisor (M_PUBLISH), to those of every other router, so a topic is the same topic on every router.
- **The control socket** asks every router and adds their counts up; `requests` lists the requests of all of them, and `status` names each router's pid.
- **A router that ends** ends the others too, and they start again together with a new worker for each group, as when the one router ends: the slots of the old workers were shared out between the routers that are gone.
- `routers` changes when ocak starts again, not on a reload, since the sockets are bound once.

### The static cache

The static lane asks the group's worker for every file: a message, a thread, an open, and the descriptor sent back. That trip cost more than the rest of a small file's answer (over half of a router's time in the kernel, most of it process switches), so the router keeps what the worker found for a moment:

- **What is kept:** for a host and a path, the open file and its answer's head up to the content type, for `static_cache` (1 second by default, 0 for none). A file of up to 32 KB is kept as its bytes (64 MB in all per router), so its answer is one write; a larger one is sent from the kept file with `sendfile`.
- **Answered in C.** When a head comes, the event loop looks it up before any PPL code runs, and answers a match itself: the same head and body as the static lane, the same access-log line, and the same counts, which PPL code writes once a second. Only a plain `GET` or `HEAD` of HTTP/1.1 is looked up: a path of characters that need no decoding and with no `.`, `..` or empty part, one `Host`, no body, no upgrade, and not on TLS. Anything else goes to PPL code as before.
- **What it never changes.** The worker still opens every file, beneath the vhost's root and without following links; the router keeps only what the worker gave it. A vhost with `max_connections` and a group with bandwidth limits are never cached, since the cache does not count or slow connections.
- **Scripts too**: the script that the static lane found for a path of a CGI or FastCGI route is kept for the same time, so the requests that follow ask no worker. At most 4096 are kept, none whose path is longer than about 1000 bytes, and never that there was none. For CGI the launcher still checks the script itself before each run.
- **When it is emptied:** when the configuration, a group's worker or a site's routes change (a deploy, a reload, a panic), and when the router stops. A file changed on disk without a deploy is seen once its `static_cache` time is over.

### Panics in the router

The router reads every byte that every client sends and every response slot that every worker writes. A panic there would stop every site of the host, so three layers keep it from doing so:

1. **Restart.** The supervisor keeps the listening sockets, as for reloads, and starts a new router at once. Open connections are lost; restarts are counted, logged and shown on the control socket.
2. **Panic-free by rule.** Every length or number read from the network, a slot, a config file or a gateway is checked before use; arithmetic on such values uses the checked integer methods, which give an error instead of panicking; every parser has a fuzz test: the HTTP reader (`tools/fuzz-http.py`), the slot reader, the config parser, and the CGI and FastCGI readers.
3. **A panic ends one connection.** The loop hands its PPL calls to a small pool of the router's threads, behind the same boundary as a site library: a panic inside a parser stops that thread, not the process; the loop closes the connection with 400 or 502 and starts a new thread for the pool. The runtime change is the one that site libraries need ("the runtime does not call `exit(101)`"), built once for both.

### Relay through shared memory

The router never gives a client's socket to a worker. It parses each request once and passes it on already parsed, so a worker never reads raw bytes from a client and there is no second parser that could read a request differently.

- **Two regions per worker**, made with `std.shm`. The router writes the request region and the worker maps it read-only. The worker writes the response region and the router reads it.
- **Fixed slots.** Each region is a table of slots, one per request in flight. The number of slots is `max_dynamic_requests` plus `queue.length`, so the busy queue is "no free slot".
- **A request slot is 128 KB.** It holds the method, the raw target, the decoded path, the query text, headers as offset and length pairs, the scheme, the local and remote addresses with their ports, the deadline, and the body when it fits.
- **A response slot is 1 MB.** It holds the status, the headers and the body when it fits. The worker gives the pages of a slot back to the kernel when the slot is freed.
- **A larger request body** stays in the router's memory while the group's bodies outside slots fit in `input_buffer` (default 1 MB per group), and is then passed in a memory file (`memfd`); past that it is written to disk, to an unnamed file (`O_TMPFILE`) in the router's spool folder, readable only by the router, and passed by its descriptor. A `multipart/form-data` body is passed as any other, whole; the site library takes it apart (Uploads below). The bytes on disk of one group are capped by `input_spool`; a request that would pass it gets 503 with `Retry-After`. The worker reads any of these with `body_reader()` (The request below).
- **A large response** goes in a memory file of its own, which the worker passes back the same way.
- **Read-only views.** The router makes every read-only view of a block or memory file before it sends it, since `shm.read_only()` opens the block again through `/proc`, which a worker does not have.
- **The Unix socket** between router and worker only wakes the other side and carries file descriptors.

The worker runs the user's code and the router serves everyone, so the router trusts nothing in the response region:

- it reads each length and offset once into its own memory, checks it against the size of the region, and only then uses it;
- no lock is shared with a worker; each slot has one writer at a time and a state field that changes atomically;
- memory files are sealed against shrinking before the router reads them;
- the time limit is the router's: a slot whose worker has not answered within `request_time` is answered 504 and taken back.

HTTPS and plain HTTP take the same way. Kernel TLS with a direct handover of the socket is a possible later step, to be taken only if measurements show that the relay costs too much.

**Worker** (one per OS user). Confined to the group's directory, running as that user, inside its own cgroup. It loads each of the user's site libraries once, runs their static initializers and `init()`, and then serves:

- the **static lane**: a small pool of threads (`static_threads`, default 4) that answers every static file request, up to `max_static_requests` at once, so one slow disk read does not hold the others. It finds the file under `static_root`, opens it as the group's user, and passes the open file to the router, which sends it. It also finds the scripts of CGI and FastCGI routes (CGI and FastCGI below);
- the **dynamic lane**: requests that need site code, run in one of the modes below, up to `max_dynamic_requests` at once, with the rest waiting in the queue;
- **light threads** for dynamic requests by default (Light threads below).

**Builder** (one per build, short-lived). Compiles an uploaded project in the sandbox described under on-demand compilation, then exits.

**CGI launcher** (one per group that may run CGI). Starts the group's CGI scripts; described under CGI and FastCGI.

### Static or dynamic

The router decides which lane a request goes to, without asking the worker first:

1. The router holds the route table of each site, from `ppl_site_info`, and the vhost's gateway routes. A path that a site route matches, other than the route `"*"`, goes to the dynamic lane at once, as does a path of a gateway route without `script:`.
2. Any other GET or HEAD goes to the static lane.
3. When the static lane answers "no file", the request goes to the `"*"` route of the site, or to the `script:` of a gateway route, if there is one, and is 404 otherwise.
4. Any other method on a path no route matches is 404, or 405 when the path is a static file.

### Static answers

A file of the static lane is answered with `last-modified`, an `etag` made of the time it last changed and its size, and `accept-ranges: bytes`.

- **Still good:** a request whose `if-none-match` lists that tag (or `*`), or, without one, whose `if-modified-since` is the `last-modified` as it was sent, gets `304 Not Modified` and no body.
- **A part:** a GET with `range: bytes=a-b`, `bytes=a-` or `bytes=-n` gets `206 Partial Content` with `content-range`, and `416` with `content-range: bytes */size` when the file has no such part. `if-range` must name the tag or the `last-modified`, or the whole file is sent. Several ranges at once, another unit, or a range that cannot be read get the whole file with 200.
- **The static cache** answers none of these: a request with `range`, `if-range`, `if-none-match`, `if-modified-since`, `if-match` or `if-unmodified-since` goes to PPL code. `if-match` and `if-unmodified-since` are not applied.

### Dynamic request modes

| Mode | How it runs | What is shared between requests | Cost |
| --- | --- | --- | --- |
| `thread` (default) | A new thread per request, ended when the response is sent | Statics | One thread start, about 10 to 20 microseconds |
| `pool` | A fixed set of threads take requests from the queue | Statics, plus anything the runtime keeps per thread | Lowest |
| `light` (the default) | Light threads on a few carriers per worker; a blocking call parks the light thread (Light threads below) | Statics | Lowest per request and per waiting request |
| `process` | The site's fork parent forks a child; the child handles one request and exits | Nothing written during a request survives it | One `fork`, roughly 0.1 to 1 ms depending on the site's memory |

The group's `default_request_mode` picks the mode, and `route` blocks in a vhost override it for URL patterns, the longest pattern winning (Configuration file below). A server-wide `pool: off` in `ocak.conf` turns every `pool` route into `thread` mode at once, the switch for a suspected pool bug. One point matters for the safety goal: PPL has no thread-local variables visible to code, so what leaks between requests in thread and pool modes is static state, not threads. Turning pools off guards against runtime bugs in reused threads; it does not reset statics. Only `process` mode gives each request a clean copy of the program as it stood after `init()`, which is the PHP model.

### The fork parent of process mode

`fork` copies only the thread that calls it. The locks that other threads held, such as the one inside `malloc`, stay locked in the child for ever. So a child is never forked from the worker, which has threads.

- For a site with any route in `process` mode, the supervisor starts one more process, the fork parent. It loads the library, runs `init()`, and after that only waits to be told "fork now". It never starts a thread.
- Each child takes one request slot from the shared memory, handles it, writes the response and exits.
- Routes of the same site in thread or pool mode run in the normal worker, which loads the same library by itself. `init()` then runs in both processes, so it must be safe to run twice.
- A database connection is opened after the fork, never before it: SQLite forbids using a connection in a child that the parent opened, and a network connection would be shared by all children.

### Busy queue

When `max_dynamic_requests` requests are running, new ones wait in the request slots that are left, at most `queue.length` of them, for at most `queue.wait`. A request that finds no free slot, or waits too long, gets `503 Service Unavailable` with `Retry-After`, whose value is `queue.wait` rounded up to whole seconds. The router sees the slots itself, so it answers 503 without asking the worker.

### Response hand-off

A response that is not streamed is built whole before it is sent, and the request thread does not send it. It writes the finished response into its response slot, or into a memory file when it is over 1 MB, and ends. The router sends it. A slow client, such as a phone on a weak connection, therefore never keeps a request thread or a `max_dynamic_requests` slot busy after the page was built.

- **All modes answer the same way.** A thread, a pool thread and the child of process mode each write the slot or pass a memory file; the child then exits at once.
- **Memory cap.** Memory files that wait to be sent count against the worker's memory, and `output_buffer` (default 4 MB per worker) caps them. When it is full, a request thread waits for room before it passes another one.
- **Very large output** belongs in a streamed response (`http.response.streamed`) or in a file sent with `http.response.file`.
- **Keep-alive** is the router's business; a worker never sees a connection.
- **A client that ends its side.** When the client's end of input comes with its request, the request is answered and the connection closes after it. When it comes later, while the request runs, the router takes the client as gone and closes, unless the controller has `const bool ignore_abort = true;` (spec ppl 19.12): then the answer is sent first, and a stream of that controller runs to its end. The method runs to its end either way. Gateway routes have no such setting: a script is stopped when its client goes.

### Crashes and panics

A panic stops the whole process (section 8.5), and a thread cannot be stopped safely in the middle of PPL code. In thread and pool modes one failing request would then take every other request of the site with it. So a worker that has a panic, or a request past `request_time` that is busy computing (Deadlines below), is drained, not killed:

1. The failing thread stops where it is. After a panic it writes the message and the place in the source to the group's error log and waits; after a timeout it is left running.
2. The worker tells the supervisor that it is damaged. The supervisor starts a fresh worker at once, and the router sends every new request there.
3. The router answers the failed request with `500 Internal Server Error` after a panic, or `504 Gateway Timeout` after a timeout.
4. The other requests in the old worker run to their normal end.
5. The old worker exits when they are done, or after `drain_time` at the latest.

Nothing new is started in the old worker, because the failed thread may hold a lock or may have left a static half written. For a short time the group has two workers; the cgroup limit counts both. In a site library the runtime does not call `exit(101)` on a panic; it stops the thread and tells the server.

In `process` mode a panic or a timeout ends only that request's child. If a worker panics more than 5 times in a minute, the supervisor waits before restarting it and reports it on the control socket.

### Deadlines

Most requests that run too long wait on something: a database, `client.fetch`, an outside service. Draining the worker for each of them would let anyone who finds one slow URL make the worker restart again and again, and run `init()` each time. So each request carries a deadline:

- The router writes the request's deadline, its start plus `request_time`, into the request slot. The worker gives it to the request's thread, and the site's runtime keeps it per thread.
- Every blocking call goes through the runtime (`PPL_STILL`, section 19.16), and the runtime checks the deadline there: reads and writes of sockets, files and pipes, `accept`, connecting, waiting for a program, and SQLite, whose long queries the runtime interrupts. A call that would block past the deadline waits only until it, then gives the error `cancelled`. `time.sleep` returns at the deadline, and the next call that can fail gives `cancelled`. Waits that are part of the language (`lock`, channels, `wait`, `select`) have no way to give an error; a restricted build with `threads: forbidden` refuses all of them, and elsewhere a thread that waits there past its deadline is drained like one that computes.
- The error goes up like any other. A method that passes it on with `try` ends the request, which the router answers with `504 Gateway Timeout`. The worker stays.
- Site code reads the deadline with `time.deadline()` and can set a shorter one around a call with `time.within(5s, fn ...)`, never a longer one.
- Only a thread that is still busy past the deadline without reaching a blocking call, in pure computation, is drained as above.

In `light` mode there is a check at every turn of a loop and at the start of functions (Light threads below), so pure computation ends there as an ordinary error too and nothing needs draining.

## Configuration file

The configuration is plain text in blocks: one main file `/etc/ocak/ocak.conf` for server-wide settings, and one file per user group in `/etc/ocak/groups/<name>.conf`. One file per group lets the GUI tool and a person edit different users without touching the same file, and lets the server reload one group alone.

```
// /etc/ocak/groups/abc.conf
user_group abc {
    os_user: abc
    chroot: /path/web/abc

    max_dynamic_requests: 5            // more requests wait in the queue
    queue { length: 50  wait: 10s }
    max_static_requests: 100
    bandwidth: 100mbit/s               // whole group, both lanes
    bandwidth_per_connection: 20mbit/s // optional
    default_request_mode: light        // light | thread | pool | process
    request_time: 30s
    streams { max: 10  idle: 30s  max_time: 1h }  // streamed responses
    memory: 2gb                        // the worker's cgroup limit
    cpu: 200%                          // the cgroup's CPU share: two whole cores
    max_threads: 256                   // the cgroup's process and thread count
    output_buffer: 4mb                 // large responses waiting to be sent
    input_buffer: 1mb                  // request bodies held in memory outside the slots
    input_spool: 2gb                   // request bodies and form files on disk
    tmp_size: 64mb                     // the worker's private /tmp
    drain_time: 30s
    logs { per_day: 200mb  line: 8kb  keep: 14 days }

    compile {
        // modules: every standard module marked safe; nothing else
        threads: forbidden
        reflection { allow_namespace: customer.* }
        dsl_plugins {                  // DSLs this group's sites may use, with the admin's plugins
            html: /usr/local/libexec/pplc/dsl/html
        }
        time: 120s  memory: 1gb  files: 5000  size: 200mb
        builds_per_hour: 10
    }

    vhost {
        name: abc.com
        aliases { www.abc.com }
        tls: auto                      // Let's Encrypt; or tls { cert: ...  key: ... }
        max_connections: 2000
        static_root: /sites/shop/public  // public/ of each build is extracted here
        site: shop                     // the name of the site in the build store
        max_body: 10mb
        page_buffer: 8mb               // pages only: the most output held before a flush
        route "/checkout/*" { request_mode: process; }
    }

    vhost {
        name: xyz.abc.com
        static_root: /sites/xyz/public
        site: xyz
        route "/chat/*" { request_mode: pool; }
        route "/admin/*" { request_mode: process; }
    }
}
```

### Rules

- A file holds blocks (`name { ... }`, optionally `name label { ... }`) and settings (`key: value`). A setting ends at the end of the line, at `;` or at `}`. A value may hold spaces only where its key has a known shape that holds them, such as `20 errors/min` or `14 days`; any other value ends at the first space, so `queue { length: 50  wait: 10s }` is two settings.
- Keys are lowercase with `_`. A key that the server does not know is an error, so a typo never passes silently.
- Values are words, paths, numbers, quoted strings, and lists in braces separated by commas.
- Sizes take `b`, `kb`, `mb`, `gb` (powers of 1024). Rates take `kbit/s`, `mbit/s`, `gbit/s` for bits and `kb/s`, `mb/s` for bytes. Durations use PPL's literal form (`500ms`, `30s`, `2m`). A number with no unit is an error where a unit is expected.
- `//` and `/* */` comments, as in PPL.
- Paths inside a group are inside its chroot unless the key says otherwise (`chroot` itself and `tls` paths are host paths). The key is named `chroot` because it is the directory the site sees as `/`; the worker is confined with a mount namespace (Isolation and limits below).
- Defaults come from a `defaults { }` block in the main file, so a group sets only what differs. It may hold every key marked "defaults" in the key reference below, with the group's blocks (`queue`, `streams`, `logs`, `compile`, `cgi`) inside it.
- A group's `chroot` is root's and not writable by its group or by others, where ocak runs as root; the group's user writes in the folders below it (`deploy`, which ocak makes, its sites and each `static_root`). `ocak check` refuses any other owner, and `ocak serve` does not start. A group's name, a `site` and a vhost's names are plain names (letters, digits, `.`, `_`, `-`; host names in lower case without a port), and no path may hold a `.` or `..` part; `os_user` cannot be root.
- Group files may hold `cgi { }` and `fastcgi <name> { }` blocks, and the main file `gateways: allowed | forbidden` (CGI and FastCGI below).

The main file holds what is the same for every group:

```
// /etc/ocak/ocak.conf
listen { http: 0.0.0.0:80, https: 0.0.0.0:443 }
connections { max: 20000  per_ip: 256 }
pool: on                               // off turns every pool route into thread mode
gateways: allowed                      // forbidden turns every CGI and FastCGI route off
spool_dir: /var/spool/ocak             // request bodies and form files on disk
acme { terms: agreed  email: admin@abc.com }  // for `tls: auto`; read the authority's terms first
defaults {
    request_time: 30s
    queue { length: 50  wait: 10s }
    cgi { system_mounts { /usr, /lib, /lib64, /bin } }
}
```

### Request modes per vhost

- `default_request_mode` may be set in a group and in a vhost; the vhost's value wins for its own requests.
- `route "<pattern>" { request_mode: ...; }` sets the mode for paths that match; `*` matches the rest of the path. The longest matching pattern wins, so `/checkout/*` beats `/*`. A `;` may end a setting, so a route fits on one line.
- The vhost config is the only place a mode is set. Site code cannot ask for one, so an admin can always see and change a site's mode without reading its code.
- ocak has no setting for where a site may connect. Outgoing connections are open, services on the host itself included, as for most web applications (Isolation and limits below).
- A route may send its requests to a gateway instead of the site, with `handler:` (CGI and FastCGI below); such a route has no request mode.

A controller in `light` mode moves to `thread` mode by itself when it overruns its time slice or panics too often, unless its route block says `pin: on` (Light threads below).

### Built for tools as well as people

- The parser keeps every comment, blank line and the order of settings, the same way `pplc fmt` keeps comments. A tool that changes one value writes the file back with only that value changed.
- `ocakctl check [file]` parses and validates a file without applying it, and prints errors as `file:line:column: message`. A setting that has no effect gets a line with `warning:`, and the file stays good. It also catches what one file cannot see: two groups claiming the same vhost, two groups with the same OS user, a chroot that is not owned correctly.
- `ocakctl config dump --json` prints the effective configuration (with defaults filled in) for tools to read.

### Key reference

Where a key may stand: **M** the main file, **D** its `defaults { }` block, **G** a group, **V** a vhost, **R** a route block. A key that may stand in several places takes the closest value: route, then vhost, then group, then defaults.

| Key | Where | Value | Default | What |
| --- | --- | --- | --- | --- |
| `listen { http, https }` | M | addresses | `0.0.0.0:80`, `0.0.0.0:443` | The sockets the supervisor binds |
| `connections { max, per_ip }` | M | numbers | 20000, 256 | Client connections of the router, and from one address (Router's event loop) |
| `proxies <name> { addresses, addresses_file, client_header }` | M | networks, host path, header | none, none, `x-forwarded-for` | Proxies whose word about the visitor is believed (Proxies in front of ocak) |
| `network <name> { addresses, rate }` | M | networks, `x<number>` or `unlimited` | required | Who may ask more often (Rates) |
| `mail_relay { address, tls, user, password_file, warn_to }` | M | host and port, `auto`, `starttls`, `tls` or `none`, name, host path, address | none, `auto`, none | Where mail goes; without it no site can send by ocak (Mail) |
| `routers` | M | number from 1 to 32, or `auto` | 1 | Routers that share the listening sockets (Several routers) |
| `pool` | M | `on`, `off` | `on` | `off` turns every `pool` route into `thread` mode |
| `gateways` | M | `allowed`, `forbidden` | `allowed` | `forbidden` turns every CGI and FastCGI route off |
| `spool_dir` | M | host path | `/var/spool/ocak` | Where request bodies and form files go on disk |
| `group_dir` | M | host path | `groups/` beside the main file | The folder of the group files |
| `run_dir` | M | host path | `/run/ocak` | Sockets while ocak runs |
| `log_dir` | M | host path | `/var/log/ocak` | The groups' logs |
| `router_user` | M | user name | `ocak` | The user the routers run as |
| `control_socket` | M | host path | `control.sock` in `run_dir` | The monitoring socket (Administration) |
| `admin_group` | M | system group | `ocak-admin` | Who may read the control socket |
| `acme { terms, email, directory, state_dir }` | M | `agreed`, address, URL, host path | none, none, Let's Encrypt, `/var/lib/ocak/acme` | Certificates for `tls: auto`, which needs `terms: agreed` (Other features) |
| `build_store` | M | host path | `/var/lib/ocak/builds` | Where builds are kept |
| `compiler` | M | host path | `/usr/local/bin/pplc`, or `/usr/bin/pplc` when only that is there | The `pplc` that builds uploads |
| `max_builds` | M | number | 2 | Builds at once on the host |
| `os_user` | G | user name | required | The group's operating system user |
| `build_user` | G | user name | `<os_user>-build` | The user its builds run as; it must exist |
| `chroot` | G | host path | required | The directory the group sees as `/` |
| `max_dynamic_requests` | D G | number | 8 | Dynamic requests running at once |
| `queue { length, wait }` | D G | number, duration | 50, 10s | The busy queue; `Retry-After` is `wait` rounded up |
| `max_static_requests` | D G | number | 100 | Static requests at once |
| `static_cache` | D G | duration | 1s | How long the router keeps a file the static lane found; 0 for not at all (The static cache) |
| `static_threads` | D G | number | 4 | Threads of the static lane |
| `bandwidth`, `bandwidth_per_connection` | D G | rate in bits | none | Token buckets in the router |
| `default_request_mode` | D G V | `light`, `thread`, `pool`, `process` | `light` | See Light threads; a site built without them runs as `thread`. `async` is an old name that is still taken and runs as `thread`; `ocak check` warns. `process` runs as `thread` until it is built |
| `request_time` | D G V R | duration | 30s | Deadline of a dynamic request (Deadlines) |
| `streams { max, idle, max_time }` | D G | number, durations | 10, 30s, 1h | Streamed responses, also of gateways |
| `light { slice, stack }` | D G | duration, size | 10ms, 256kb | The time a light thread may compute before it gives way; the stack of each one (Light threads) |
| `fallback { time, overruns, panics }` | D G | duration, numbers | 20ms, 10, 3 | A request that computes for `time` without waiting counts once; past `overruns` of them in a minute, or `panics` panics in ten minutes, its controller leaves `light` mode; 0 for no limit |
| `pin` | R | `on`, `off` | `off` | Keeps the route block's `request_mode`, whatever its controller does |
| `memory` | D G | size | 2gb | The worker's cgroup `memory.max` |
| `cpu` | D G | percent of one core | half the host's cores | The cgroup's `cpu.max`; without it, half the cores the supervisor may use, rounded up and at least one: 200% on 4 cores, 300% on 5 |
| `max_threads` | D G | number | 256 | The cgroup's `pids.max`: the worker's processes and threads |
| `output_buffer` | D G | size | 4mb | Memory files of responses waiting to be sent |
| `input_buffer` | D G | size | 1mb | Request bodies the router holds in memory outside the slots |
| `input_spool` | D G | size | 2gb | Request bodies and form files on disk |
| `tmp_size` | D G | size | 64mb | The worker's private `/tmp` |
| `drain_time` | D G | duration | 30s | Longest a drained worker may run on |
| `deploy_time` | D G | duration | 10m | Longest that `deploy()` of a site may take (Once for each deployment) |
| `rate_max { per_minute }` | D G | number | none | The most that `@http.rate` can ask for (Rates) |
| `answer_cache` | D G | size | 32mb | Answers of `@http.cached` that the router keeps |
| `tasks { max, time, memory }` | D G | number, duration, size | 2, 10m, 512mb | Work at set times (Tasks) |
| `mail { per_minute, per_hour, max_waiting, max_size, max_recipients, keep_trying, senders }` | D G | numbers, size, duration, domains | 20, 100, 1000, 25mb, 50, 2 days, none | The group's mail (Mail); `senders` only in the group |
| `logs { per_day, line, keep }` | D G | size, size, days | 200mb, 8kb, 14 days | Log caps (Logs under Other features) |
| `compile { threads, reflection, dsl_plugins, time, memory, files, size, builds_per_hour }` | D G | as in the example | `forbidden`, none, none, 120s, 1gb, 5000, 200mb, 10 | Builds (On-demand compilation) |
| `cgi { ... }`, `fastcgi <name> { ... }` | D G | blocks | none | CGI and FastCGI below; without them the group runs no gateway |
| `name`, `aliases` | V | host names | `name` required | |
| `tls` | V | `auto`, `off`, or `tls { cert: <host path>  key: <host path> }` | `off` | Certificates (Other features) |
| `static_root` | V | path | none | Static files, and the document root of gateways |
| `site` | V | site name | none | Required when a route uses `handler: site` |
| `default_handler` | V | `site`, `cgi`, `fastcgi <name>` | `site` | |
| `index` | V | list of file names | `index.html` | Files that stand for a folder |
| `max_body` | V R | size | 10mb | Largest request body (413) |
| `page_buffer` | V | size | 8mb | Pages only: output held before a flush |
| `max_connections` | V | number | none | Client connections of one vhost (503 past it) |
| `route "<pattern>" { ... }` | V | block | none | |
| `request_mode` | R | mode | none | Site routes only |
| `fallback_mode`, `fallback_after` | R | mode, `N errors/min` | none | Taken, but without effect: `ocak check` warns. Automatic moves come with light threads, under other keys (Light threads) |
| `async_stall` | M | duration | none | Taken, but without effect, as above |
| `handler`, `script`, `cgi_root` and the time limits of gateways | R | see CGI and FastCGI | `site` | Gateway routes |
| `websockets { max, per_ip, max_handlers, message, idle, ping, inbox, send_buffer, data }` | D G | numbers, sizes, durations | 1000, 20, 8, 1mb, 5m, 30s, 16, 1mb, 4kb | WebSocket limits of the group (WebSockets) |
| `websockets { max }` | V | number | the group's | Open sockets of one vhost |
| `require_header { <name>: <value> }` | V | header and value | none | What every request has to bring (Proxies in front of ocak) |
| `rate { per_minute, per_hour, burst }` | V R | numbers | none | Requests of one address (Rates) |
| `ws_origins` | R | list of origins, or `*` | the vhost's own | Origins allowed to open a socket |

## Site as a shared library

A site is a PPL project whose `project.ini` names its kind: `kind = site` for a site of controllers, or `kind = pages` for a site of pages (Page mode below). The two are never mixed: a class that implements `http.controller` in a project of pages stops the build, and so does a `pages/` folder in a site of controllers. `pplc` compiles either kind to one `.so` with a fixed C entry point, so site authors never write `export c`. This section describes a site of controllers.

```
[project]
name = shop
kind = site
```

```
import std.http;
import std.sql;

// optional, at most one per project: work done once per worker
class shop implements http.site {
    static sql.pool db;                         // a connection pool; left for later, see below
    static fn init(): !void { db = try sql.pool("sqlite:/data/shop.db", size: 8); }
    static fn shutdown() { ... }
}

// a controller is a resource, so it can keep a pooled connection as a field
resource product implements http.controller {
    const string route = '/products/{id}';      // single quotes: {id} is text here
    sql.connection db = shop.db.take();         // back to the pool when the request ends

    fn get(int id): !http.response { ... }
    fn patch(int id, ??string name, ??float price): !http.response { ... }

    destruct { }                                // the fields close after this
}

// namespace shop.admin; no route, so the path of the name gives /admin/reports
resource reports implements http.controller {
    fn get(): !http.response { ... }

    destruct { }
}
```

- A controller is a resource that implements `http.controller`; a class cannot implement it, because in PPL one interface is implemented by classes or by resources, not both. ocak matches each request that is not a static file to one controller by its route (Routing below) and calls the method named after the HTTP verb.
- An error returned from a controller method goes to the site's error handler for that status, or becomes `500 Internal Server Error`; the error's message goes to the group's error log, never to the client.
- `sql.pool` in the example does not exist yet. A controller opens its own connection, for example with `sqlite.open`, and keeps it as a field for the request.
- The site has no start file statements. `pplc -c . --site -o site.so` finds every controller and error handler, checks that no two controllers share a route, that controllers' public methods are only HTTP verbs, and that there is at most one `http.site` class, and writes the route table into the library.

### The entry point

The compiler writes these C functions into every site library. Everything crosses as plain C data, so the server and the site each keep their own runtime.

```c
uint32_t    ppl_site_abi(void);                       // boundary version, 1 for now
const char *ppl_site_info(void);                      // JSON, below
int32_t     ppl_site_init(const ppl_host *host);      // statics, then http.site init(); 0 when it passed
void        ppl_site_handle(const ppl_req *req, const ppl_resp *resp);
void        ppl_site_shutdown(void);
```

The structs are in `ppl_site.h`, which a host includes in its C file as `#include "ppl_site.h"`; `pplc` brings that header (`lib/runtime/ppl_site.h`, spec 19.12).

- `ppl_req` holds the method, the target as sent, the decoded path, the query text, the version, the scheme, both addresses with their ports and the headers as pointer and length pairs, the body in memory or as a file (`body_fd`), the deadline, and the fields of a WebSocket event.
- `ppl_resp` holds functions the generated code calls to set the status, add headers, write body bytes, flush, hand back a file for the router to send, and act on a WebSocket.
- `ppl_host` gives the site the few services it may use from the server: where `std.log` writes and its caps, `http.publish`, and the page buffer.
- `ppl_site_info` is JSON that the server reads once at load: the boundary version, the compiler and runtime versions, a build id, the route table (with each route's `early_hints`) and error handlers, whether the build is restricted, the modules it imports and (later) the validation rules of each handler.

The server refuses a library whose `ppl_site_abi` it does not speak. Because each library carries its own runtime, two sites built by different compiler versions can run side by side in one worker. The worker makes each of its threads known to a site's runtime when a request first enters that library on it, so the cycle check of that runtime can stop the thread while it runs. A shared runtime library (`libppl_rt.so`) is a possible later step to save memory, and with it the server would also refuse a runtime version it does not match.

### One controller object per request

The generated code makes a new controller object for each request and lets it go after the response, as PHP does. Fields of the controller are then per-request state, and the only state shared between requests is static. This keeps the rule for site authors short: anything in a field is yours for this request; anything static is shared by every request.

A controller is a resource. PPL classes cannot hold resources, and a database connection is a resource, so a controller can keep a connection as a field: it takes the connection from a pool when it is made, and when the request ends its `destruct` runs and the connection goes back to the pool. A controller that needs no such field still declares an empty `destruct { }`. Work done once per worker, such as making the pool, goes in the static `init()` and `shutdown()` of the project's one optional `http.site` class.

### Statics and concurrent requests

In thread and pool modes, several requests run controller methods at once and reach the same statics. Today the thread rules of section 11 are checked at `spawn`, which site code never writes, so the compiler must treat every controller method as if it were spawned:

- a static that code reachable from a controller method writes must be `shared` (used inside `lock`) or atomic; otherwise it is a compile error that names the static and the path from the method;
- the memory manager follows the same rule: an object that a static reaches is reached by several threads, so its count changes with atomic operations (section 12.6);
- `static readonly` values are fine to read from every request;
- resources in statics, such as a database connection, must be `shared` too, so only one request uses them at a time. A small connection pool in `std.sql` is the better answer; it is left for later.

### Once for each deployment

`static fn deploy()` of the `http.site` class runs once for each deployment, before `init()`, in a process of its own that is shut in as a worker is. It brings the database up to date with `migrate.run` (spec 19.40). The old build answers meanwhile, and for a moment it works on the new tables: to take a column away, one deployment stops using it and the next one drops it.

- **When:** after an upload was built, and after `rollback`, which is a deployment of an older build. Not when a worker starts again after a crash, a reload or a start of ocak, and not in the fork parent.
- **How long:** `deploy_time`, 10 minutes by default, since a change of a large table takes its time.
- **When it fails,** or takes longer, the build does not go live, the old one stays, and the deploy is reported as failed with the error.

### Redeploy

A new build loads into a fresh worker process. The supervisor starts it, waits for `init()` to succeed, then tells the router to send new connections to it, and tells the old worker to drain: finish its requests, run `shutdown()` and exit, within `drain_time` (default 30 seconds). If `init()` fails, the old worker keeps serving and the deploy is reported as failed.

- **Static files.** At the switch, after `init()` succeeded, the `public/` folder of the build is extracted into the vhost's `static_root` (Deploy and rollback below). While that runs, the router answers every new request for the vhost with `503 Service Unavailable` and `Retry-After`, so nobody gets a new page with an old stylesheet. Requests that already run in the old worker finish.
- **All vhosts of the user.** A worker serves every vhost of its OS user, so a new build of one vhost drains the worker for all of them.

## Page mode

A site of pages has no controllers. Each file under `pages/` in the project is a page: its statements run for every request to it, as the statements of a PHP file do.

```
[project]
name = shop
kind = pages
```

```
// pages/order.ppl, answered at /order.ppl
import shop.orders;                       // a module outside pages/: code only, no address

?string id = GET.get("id");
if (id is null) {
    http.status(404);
    echo <:html:string <h1>No such order</h1> :>;
    return;
}
string state = (try orders.find(id)).state;
http.header("cache-control", "no-store");
echo <:html:string <h1>Order {id}</h1><p>{state}</p> :>;
```

- **Addresses.** A page is addressed by its file name with the extension: `pages/order.ppl` is `/order.ppl`, `pages/admin/users.ppl` is `/admin/users.ppl`, and `/` runs `pages/index.ppl`. `/order` without the extension is `404 Not Found`. The source is never served: only the compiled library is on the host's serving path, so `/order.ppl` is the name of a route.
- **Pages and modules.** Every `.ppl` file under `pages/` is a page. A file outside it is a module that pages import; it has no address.
- **The request.** `GET`, `POST`, `HEADER`, `COOKIE`, `FILES` and `SERVER` are given, as in PHP. Each is a read-only `http.page_values` record, with `get`, `has`, `all`, `keys` and `to_map` (`FILES.get(name)` gives an `?http.upload`). They mean "the request this thread is working on", so they work in every function of the site and are never shared between requests. `GET.get("page")` is a `?string`, so a missing value must be handled. For a key that is sent more than once `get` gives the first value and `all` every one; `http.current()` gives the whole request, as an `?http.request`. `POST` is filled from a form body, on first use; a JSON body is read with the `json(...)` of that request.
- **Status and headers.** `http.status(404)`, `http.header(name, value)` and `http.redirect("/login.ppl")` set the answer. They may be called at any point before the output is sent.
- **Output.** `echo` writes to the response, and the output is buffered by default, so an error half way through a page sends a clean 500 and not half a page. The buffer has a limit per vhost, `page_buffer`. `http.flush()` sends what is buffered and makes the response a stream, counted under `streams.max`; after it the status and headers cannot change. A page that passes the limit without a flush ends with a 500 and a log line that names the limit.
- **Ending early.** `return;` at the top level of a page ends it.
- **State.** The variables at the top level of a page are new for every request. Statics in modules are shared between requests, as in a site of controllers; a vhost that wants a clean program for every request sets `request_mode: process`.
- **Errors.** An error that reaches the top level becomes `500 Internal Server Error`; its message goes to the group's error log, never to the client.
- **Inside the compiler.** Each page becomes a controller that the compiler writes, with the file's address as its route and its statements as the body, answering every verb. The server therefore knows one model, and request modes, limits, restricted builds and deploys are the same for both kinds of site.
- **Deploy.** A site of pages is uploaded as a zip and built like any other site. A changed file on the host does not start a build.

## std.net and std.http

`std.http` is one library used in three places: a standalone server any PPL program can start, the code inside hosted sites, and the request parsing in the hosting daemon. It sits on a new `std.net` module.

### std.net (C only)

`std.net` exists already (section 19 of the spec). What it has:

- `net.listener` resource: `net.listen_tcp("0.0.0.0", 8080)` and `net.listen_unix(path)`, with `accept(timeout)`.
- `net.connection` resource implementing `io.reader` and `io.writer`: `net.connect_tcp(host, port, timeout)` and `net.connect_unix(path, timeout)`, with `set_timeout`, `peer()`, `read_line`, `close_write`.

What the server adds to it:

- `send_file(io.file f, int offset = 0, ?int length = null)` on a connection. Built.
- A TLS client: a connection that reads and writes through TLS, written over OpenSSL in an internal C module, as the router's TLS is. A certificate is always checked; there is no option to turn the check off.
- Every blocking read, write and accept goes through the runtime, as section 19.16 asks, so light threads can park there without changing PPL code.
- Client connections work in hosted sites too, since sites call payment and mail services. ocak does not limit them (Isolation and limits below).
- `local_address()` and `peer_address()` on a connection, each with its port, for the request's addresses.
- `peer_credentials()` on a Unix connection (`SO_PEERCRED`): the process, user and group of the other side, which the control socket needs.
- A wait on several descriptors at once with a time limit (`io.wait_any`), for the CGI launcher and the supervisor, which are not in the router's event loop.
- A restricted build refuses `net.listen_tcp` and `net.listen_unix` at compile time, with the line, since the worker's seccomp filter refuses listening sockets anyway.
- Every blocking call checks the request's deadline (Deadlines above) and gives `cancelled` past it.

Passing file descriptors to another process (`SCM_RIGHTS`) is in `std.os.unix`, which the daemon uses and uploaded code may not import. Its links carry any descriptor: blocks, connections, listeners, files, memory files and pipes. Its channels carry messages: bytes and up to 32 descriptors together, one record each, so threads may send on one channel at once. Ocak's links between its processes are channels: PPL code sends with `unix.send_on`, the worker's threads and the router's event loop speak the same format in C.

### The request

```
http.request req;
req.method               // http.method enum: get, query, head, post, put, patch, delete, options
req.target               // path and query as sent, not decoded: "/users/7?tab=a%2Fb"
req.path                 // decoded path, "/users/7"; decoded once, by the router
req.query("page")        // ?string, first value
req.query_all("tag")     // array<string>
req.header("accept")     // ?string, case-insensitive name
req.cookie("sid")        // ?string
req.remote_address       // string
req.remote_port          // int
req.local_address        // string: the address the client connected to
req.local_port           // int
req.scheme               // "https" or "http"
try req.body()           // !bytes, up to the vhost's max_body
io.reader r = req.body_reader()  // the body as a stream, wherever it is
try req.json(signup)     // !signup, decoded like json.decode
```

- **Paths.** The router refuses with 400 a path whose raw form holds `%2F`, `%5C` or `%00`, and a path with a `.` or `..` segment or an empty one (`//`), before routing. It decodes the path once and passes both forms, the decoded one marked as such, so no part of ocak or a site decodes it again. `std.http`'s own server follows the same rules.
- **`body_reader()`** gives the body as an `io.reader`, read from wherever it is: the request slot, a memory file, or a file on disk. It is for bodies of a type that the typed parameters do not read, such as an upload sent as `application/octet-stream` or a custom format. The request still starts only once the whole body has arrived; a body that streams in while the method runs is not in this version.
- **Addresses.** `remote_port`, `local_address`, `local_port` and `scheme` are new, in `ppl_req` and `http.request`, and part of boundary version 1, so sites can build absolute addresses and gateways can fill `SERVER_ADDR`, `SERVER_PORT`, `REMOTE_PORT` and `HTTPS`.
- **Methods.** `http.method` stays a closed set for sites, and any other method is 501. Gateway routes pass any method that is a token (CGI and FastCGI below).

### The client

Sites call other services over HTTPS, so there is a client beside the server, in a module of its own, `std.http.client`, because it links OpenSSL:

```
client.reply r = try client.fetch("https://api.example.com/v1/charges",
                                  method: http.method.post,
                                  headers: ["authorization" => "Bearer " + key],
                                  body: form, timeout: 10s);
charge c = try r.json(charge);
```

- The certificate of an `https` address is always checked.
- A call always has a time limit; without `timeout:` it is 10 seconds, because a call that hangs holds a request thread and a `max_dynamic_requests` slot.
- For these calls the worker's view of the system holds the resolver files, the CA certificates and the time zone data, read-only (Isolation and limits below).

### The response

```
return http.response.html(page);
return http.response.json(user);              // encoded like json.encode
return http.response.text("ok", status: 201);
return http.response.redirect("/login");      // 302; status: 301 or 303 if asked
return http.response.file("/files/report.pdf"); // the router sends the file
return http.response.not_found();

http.response r = http.response.html(page);   // a response is changed in place
r.set_header("cache-control", "no-store");
r.set_cookie(http.cookie(name: "sid", value: id, http_only: true, secure: true));
return r;
```

A response is a resource with one owner: a controller makes it, changes it and returns it, and nothing large is copied. It is a resource and not a record because a record cannot hold a function, and a streamed response holds its writer.

### Streaming responses

A controller can return a streamed response for output that is produced while it is sent, such as a long-running job's progress or a large generated file (a CSV export, a ZIP built on the fly). The writer function sends the body in parts with chunked transfer encoding. What it writes is held until 8192 bytes have come or until `w.flush()`.

```
return http.response.streamed(fn(http.stream w): !void {
    foreach (rows as row) { try w.write(row.csv_line()); }
} using (rows), content_type: "text/csv");
```

- **Counted apart.** A stream holds its request thread (or its process child) for as long as it runs, so streams are counted apart from normal requests, with their own cap, `streams.max` in the group config. Open streams never use up the slots of `max_dynamic_requests`.
- **Idle timeout.** A stream that writes nothing for `streams.idle` (default 30 seconds) is closed, and `streams.max_time` caps its whole length. `request_time` does not apply to streams.
- **Backpressure.** `w.write` waits while the client is slow, and the group's bandwidth limits apply as usual.
- **Errors after the start.** Once the headers have gone out, a panic or error cannot become a 500 any more; ocak cuts the connection and counts it as a route error.
- **Existing files.** A large file that already exists is not a stream: `http.response.file` passes the open file to the router, which sends it and holds no thread of the worker.
- **In `light` mode** a stream is a light thread that parks while the client reads, so many long streams (live progress, server-sent events) cost little.

### WebSockets

A WebSocket stays open for minutes or hours and carries messages both ways, so it does not fit a request thread that ends with its answer. ocak makes it **message-driven**: the router keeps the socket and does everything that belongs to the protocol, and the site's code runs once per event (the socket opened, a message came, the socket closed), as a short request.

```
import std.http;

resource chat implements http.wscontroller {
    const string route = '/chat/{room}';

    @signed_in                                  // its `before` runs at the handshake
    fn on_open(http.ws ws, string room): !void {
        try ws.subscribe("room:{room}");
        try ws.data.set("room", room);
    }

    fn on_message(http.ws ws, http.ws_message m): !void {
        ?string room = ws.data.get("room");
        ?string text = m.text;
        if (room is string && text is string) {
            try ws.publish("room:" + room, text);
        }
    }

    fn on_close(http.ws ws, int code) {}

    destruct {}
}
```

**The controller**

- A WebSocket controller is a resource that implements `http.wscontroller`, an interface of its own, never `http.controller`: a project can have both kinds, but one resource is one or the other. Its `route` follows the rules of Routing below, and the compiler writes it into the same route table, so two controllers of either kind with the same route stop the build.
- Its public methods can only be `on_open`, `on_message` and `on_close`. `on_message` is required; the other two are optional. Any other public method stops the build.
- Each method takes `http.ws` first. The `{name}` parts of the route may follow, by name, in all three. `on_open` may also take `http.request`, the handshake, and parameters filled from its query string, as for controllers. `on_message` takes `http.ws_message`; `on_close` takes the close code as an `int` (1006 when the connection broke off without a close).
- As for every controller, a new object is made for each call and let go after it, so fields hold nothing from one message to the next.
- An attribute with a method `before`, on the controller or on `on_open`, runs at the handshake (spec 19.12).

**What a method can do with `http.ws`**

| Call | What it does |
| --- | --- |
| `ws.send(string text)`, `ws.send_bytes(bytes data)` | Sends a text or a binary message to this socket |
| `ws.close(int code = 1000, string reason = "")` | Closes this socket after what was sent before it |
| `ws.subscribe(string topic)`, `ws.unsubscribe(string topic)` | Adds this socket to a topic of its vhost, or takes it off |
| `ws.publish(string topic, string text)`, `ws.publish_bytes(...)` | Sends a message to every socket of the topic, this one included if it is subscribed |
| `ws.data` | The socket's own small store (below) |
| `ws.id`, `ws.remote_address`, `ws.opened` | A random id of the socket, the client's address, when it opened |

What a method does with `ws` is collected in the call's response slot, in order, and the router carries it out when the method returns, so a call is answered as a whole, like a response. An error returned from a method drops what it collected (Errors below).

**Messages.** `http.ws_message` holds `text`, a `?string` that is set for a text message, and `bytes`, the message's bytes, for both kinds. The router has checked that a text message is UTF-8 before it reaches the site.

**State: `ws.data`.** Each call may run on another thread, and after a redeploy in another worker, so a socket's state cannot live in the site's memory. `ws.data` is a small store of string keys and values that the router keeps with the socket: at most `websockets.data` (default 4 KB) in all. It is copied into the request slot of every call, and the changes a call makes (`set`, `remove`) come back in its response slot. `set` past the cap is an error. Larger state belongs in `std.http.sessions` or a database, keyed by `ws.id` or by the visitor's session.

### WebSockets in the router

The router does the handshake and the framing in its event loop (The router's event loop above); a worker only ever sees whole messages.

**The handshake.** A GET with `upgrade: websocket`, `connection: upgrade`, `sec-websocket-version: 13` and a `sec-websocket-key` of 16 bytes in base64, on a path that a `wscontroller` route matches. Anything else on such a path is 400, or 426 with `sec-websocket-version: 13` for another version.

1. **Origin.** A browser sends `origin`. It must be the vhost itself: its scheme, its `name` or an alias, and its port when that is not the default. Other origins are allowed only when the route lists them with `ws_origins { https://app.example.com }` (or `*`). A request whose `origin` is not allowed gets 403, so a page of another site cannot open a socket with a visitor's cookies. A request without `origin` comes from a program, not a browser, and is let through.
2. **Limits.** `websockets.max` for the group and for the vhost, and `websockets.per_ip`, are checked; past them the answer is 503.
3. **`on_open`.** The router passes the handshake to the worker as an event in a request slot, which runs the guards and `on_open` under the request's deadline. An error, a failed guard or a panic answers the handshake: 403, the guard's status, or the status of an `http.refusal`, and no socket opens.
4. **101.** Only then does the router answer `101 Switching Protocols` with `sec-websocket-accept`, and the socket is open. What `on_open` sent goes out first.

**Frames** (RFC 6455). The router reads frames and puts messages together:

- Frames from the client must be masked; an unmasked frame, a reserved bit, an unknown opcode or a control frame over 125 bytes closes the socket with 1002.
- Fragments are joined into one message, at most `websockets.message` bytes (default 1 MB); a larger one closes with 1009. A text message that is not UTF-8 closes with 1007.
- Ping, pong and close are the router's business: it answers pings, sends its own ping every `websockets.ping` (default 30s) and closes a socket that has not answered the next one, and it answers a close frame and ends the connection.
- A socket with no message either way for `websockets.idle` (default 5 minutes) is closed with 1001.
- No extension is agreed to, so a client that offers `permessage-deflate` gets a socket without it.

**The inbox and backpressure.**

- Each complete message becomes an event for the worker: a request slot with the message, the socket's `ws.data` and its route. The worker runs `on_message` on a request thread, under `request_time` and the deadline of the request (Deadlines above), and answers in the response slot.
- **One at a time per socket.** The router sends a socket's next event only when the one before has been answered, so messages of one socket are handled in order, and `ws.data` never has two writers.
- **The inbox.** Messages that come while one is being handled wait in the socket's inbox, at most `websockets.inbox` of them (default 16). When it is full the router stops reading from that socket, so the client is slowed by TCP itself. If it is still full after `queue.wait`, the router closes the socket with 1013 (try again later).
- **Their own cap.** `websockets.max_handlers` caps the events of the group that run at once. They are counted apart from `max_dynamic_requests`, so a busy chat cannot take the threads that pages need, and they wait in their inboxes, not in the busy queue.
- **Sending.** What the router sends to a socket waits in a buffer of at most `websockets.send_buffer` (default 1 MB). A client that reads so slowly that its buffer fills is closed with 1008, so one slow phone cannot hold the memory of a topic's messages. Bandwidth limits apply as for any connection.

**Topics.** A topic is a name inside one vhost, so the sites of different vhosts and groups never reach each other's sockets. The router keeps, for each topic, the sockets subscribed to it, and `publish` copies the message into the send buffer of each, in the router, without waking a worker. Any controller of the vhost, not only a WebSocket one, can also publish, with `http.publish(topic, text)`, so a POST that saves an order can tell every open page. A socket leaves its topics when it closes.

**Closing and `on_close`.** When a socket closes for any reason, from either side, by a limit, or because the connection broke off, the router sends one last event, and the worker runs `on_close` with the code. It can no longer send; what it does with `ws.data` is dropped.

**Errors.**

- An error returned from `on_message` is logged, counted as an error of the route, and what the call collected is dropped. The socket stays open.
- A panic in a call, or a call still busy past its deadline, closes the socket with 1011, after the worker has been drained as for any request (Crashes and panics above).
- A socket whose call hit `cancelled` stays open; the message is dropped, as for an error.

**Request modes.** A `wscontroller` route runs in `thread`, `pool` or `process` mode, as its vhost says; each event is one request of that mode.

**Redeploys and restarts.** Sockets belong to the router, so a redeploy does not close them: after the switch, new events go to the new worker, with the socket's `ws.data` and topics as they were, and `on_open` does not run again. A new build whose route table no longer has a `wscontroller` for a socket's route closes it with 1001, without `on_close`. When the router itself is restarted (Panics in the router), its sockets are lost, as its other connections are; clients reconnect.

**Configuration.**

```
user_group abc {
    websockets { max: 2000  per_ip: 20  max_handlers: 8  message: 1mb  idle: 5m  ping: 30s }

    vhost {
        name: abc.com
        websockets { max: 500 }        // this vhost's share of the group's
        route "/chat/*" { ws_origins { https://www.abc.com, https://app.abc.com } }
    }
}
```

**`std.http`'s own server** answers `wscontroller` routes too, with the same three methods. It runs one thread per socket, as it runs one per connection, calls the methods on it, and keeps topics in its own memory, so a site moves between the two without a change.

**Not in the first version.** Compression (`permessage-deflate`); WebSockets through CGI or FastCGI, which cannot carry them (an upgrade on a gateway route is 400); choosing a subprotocol (`sec-websocket-protocol`); WebSockets over HTTP/2 (RFC 8441), with HTTP/2 itself; and the thread-per-socket model, which may come after light threads.

### Routing

```
const ?string route = null;             // default: from the path of the name, shop.admin.reports gives /admin/reports
const string route = "/about";          // exact match
const string route = '/products/{id}';  // {id} goes to the method parameter named id
const string route = "/docs/*";         // anything under /docs/
const string route = "*";               // any URL no other controller matches
```

Each controller has one `route` constant, a `string` or a `?string`. With none, or `null`, the route is the class path without the project's own namespace. A route with a `{name}` part is written in single quotes, because in double quotes `{name}` puts a variable into the string. Routes use only `{name}` and `*`; there are no regular expressions in URLs, because they cause more problems than they solve.

- `{name}` matches one path segment. Its value goes to the method parameter with the same name and is converted to that parameter's type, so `int id` with `/products/abc` is `404 Not Found`.
- `*` may only end a route, and the rest of the path is in `req.rest`.
- Matching order: exact routes first, then routes with `{name}`, the one with more fixed segments first, then routes ending in `*`, the longest first, then `"*"` alone. Two controllers with the same route stop the build.
- The compiler writes the route table at build time, so ocak matches a request without running site code or reflection. No router object and no route attributes are needed.

### HTTP verbs as method names

A controller's public methods can only be `get`, `query`, `post`, `put`, `patch`, `delete`, `head` and `options`, and the method name is the request method, so no attribute names it. Any other public method stops the build; private helpers are fine.

- `query()` also answers GET when the controller has no `get()`. For GET it reads the parameters from the URL, and for QUERY from the body. A controller that has both gets each kind of request in its own method.
- `head()` comes from `get()` or `query()` with the body left out, and ocak answers `options()` with the allowed methods and the validation rules, unless the controller writes its own.
- A verb the controller does not have gets `405 Method Not Allowed` with an `Allow` header. CONNECT and TRACE are refused by the router before any site sees them.

### Before and after a method

An attribute with a method `before` or `after` runs around the methods it stands at, and what all controllers of a site need stands in an abstract resource that they extend. Spec 19.12 has the rules (A base for controllers; Before and after a method). ocak brings no such attribute of its own. Requests from other sites are refused before any of them (spec 19.12, Requests from other sites).

### Error handlers

A class that implements `http.error_handler` handles error answers for the whole site. It names its status with a const, such as `const int status = 404;`, or `0` for any status no other handler takes, and its `fn handle(http.request req, error e): http.response` builds the page. ocak finds the handlers once per vhost from the table the compiler wrote; two handlers for the same status stop the build. If a handler itself fails or panics, ocak sends its own plain page.

### Typed input, cookies and sessions

- Handler parameters beyond those in the path are filled from the query string, the form or the JSON body, by name, with decode code the compiler writes per handler as it does for `std.json`. A value that does not convert is `400 Bad Request` with the field named.
- `T` must be present; `?T` may be missing or empty and then is `null`; `??T` tells missing (`undefined`) apart from `null`, for PATCH, as section 3.4 intends.
- `std.http.sessions` stores session data in an SQLite database inside the user's chroot, keyed by a random id in an `HttpOnly`, `Secure`, `SameSite=Lax` cookie. Session data is a record type the site names, encoded as JSON.
- **Uploads.** The site library reads a `multipart/form-data` body itself, from wherever the router put it (the slot, a memory file or a file on disk), piece by piece, so that it is never whole in the worker's memory. Its files go to the worker's `/tmp`, which is private to the group, and are removed when the request has been answered, as `std.http`'s own server does. So an `http.upload` is the same in both: `open()`, `save_to(path)`, and `path` while the request lasts. `tmp_size` must have room for the files of the requests that run at once.
- A request that changes something and comes from another site is refused with 403 (spec 19.12, Requests from other sites). A token in each form is an attribute with a `before` that the site writes, since it decides where the tokens are kept.

### The standalone server

```
import std.http;

http.server s = try http.listen("0.0.0.0:8080", threads: 32);
try s.serve();          // until the process is told to stop
```

The standalone server runs one thread per connection (or a pool), parses HTTP/1.1, serves no static files unless asked (`static_root:`), and has no TLS; it is meant for development, tests, and running behind a reverse proxy. `http.listen_fastcgi` and `http.serve_cgi` run the same controllers as a FastCGI application or a CGI program (CGI and FastCGI below). It finds the same controllers through the route table that the compiler writes for any program that imports std.http, and runs the same controller code as a hosted site, so moving between the two changes no PPL code.

## On-demand compilation

A user uploads a zip of a PPL site project, of either kind, and the server checks it, compiles it in a sandbox with `pplc --restricted`, and switches the vhost to the new build only if every step passes. The previous builds stay for rollback.

### Upload

- The user copies `website.zip` into `deploy/` in their chroot, by SFTP or any other way they already reach their files. The supervisor watches that folder (`inotify`) and starts a builder when a file finishes writing (closed after write, or renamed into place). It does not open the file.
- A `deploy` command on the control socket does the same for admins and the GUI tool, and `ocakctl deploy <group> <vhost> <zip>` wraps it on the command line.
- The zip names its vhost with a `deploy.ini` at its root, or the drop folder has one subfolder per vhost (`deploy/abc.com/website.zip`).

### Who touches the upload

The user owns `deploy/`, so a file there may be a link to a file that only root can read, or may be changed between a check and its use. And a zip from a user is untrusted input, like a request from the network. So root never opens it:

1. The supervisor only sees that a file appeared. It starts a builder, already running as the group's build user inside its sandbox, and gives it the folder.
2. The builder opens the file itself, without following links, checks that it is a regular file owned by the group's user, and copies it into its own work area. Every later step uses that copy.
3. Unpacking, the archive checks and the compiling all run inside the sandbox, under the same limits.
4. The supervisor takes only the result: it checks the finished library in the builder's output folder and moves it into the build store.

### The build queue

- **One build at a time per group.** An upload that arrives for a vhost while a build runs replaces the one that waits, so ten quick uploads make two builds.
- **A rate limit per group**, `builds_per_hour` in the `compile` block (default 10). Over it, the upload stays in `deploy/`, and a log in `deploy/logs/` says when it will be built.
- **A cap for the whole host** on builds that run at once, so many users who deploy together cannot starve the sites that are serving.

### Checking the archive

Before anything is unpacked: at most `compile.files` entries and `compile.size` bytes unpacked; no absolute paths, no `..`, no links, no device files; the unpacked size is counted from the actual bytes, not the zip header, so a zip bomb stops at the limit.

### The restricted build

`pplc --restricted` is a build mode that the server always uses for uploaded code, and that anyone can use locally to check a site before uploading. In this mode the compiler refuses, with an error at the line:

| Refused | Why |
| --- | --- |
| `unsafe;` and `extern c` | No C calls, so no raw memory and no system calls the server did not plan for |
| `export c fn` | The compiler writes the only entry point itself |
| Importing a module that is not `marked safe` | A module is usable from uploaded code only once someone has decided it is safe |
| `spawn`, `shared`, atomics, channels, `select` (when `threads: forbidden`) | Requests are already concurrent; site code adds no threads of its own |
| `net.listen_tcp` and `net.listen_unix` | The worker's seccomp filter refuses listening sockets; refused at the line, the error is clear |
| `[dsl]` plugins that the group did not list | Plugins are programs; only ones the admin installed may run |
| `[build]` settings that change the C compiler or its flags | The builder chooses these |
| `.c`, `.a`, `.so` files in the project | Nothing outside PPL is compiled or linked |

Standard modules carry a mark, the line `@hosting_safe;`, that says uploaded code may import them; a restricted build refuses any module without it, so a new module stays refused until someone decides it is safe. The safe set is: strings, math and arrays (built-in methods, always there), `std.json`, files through `std.fs` and `std.io` (which reach only inside the chroot), `std.time`, `std.sql` and `std.sql.sqlite`. `std.http` and `std.net` are marked too, since sites serve HTTP and call other services. `std.process` and `std.env` stay unmarked. The site's own namespaces are always allowed.

### Restricted reflection

Reflection is allowed, but only over the namespaces the group lists:

```
compile {
    reflection { allow_namespace: customer.* }
}
```

The compiler takes a new option, `--reflect-allow customer.*` (repeatable), and writes reflection data only for classes, records and functions in those namespaces. `reflect.classes()`, `reflect.subclasses()` and the rest return only those; `reflect.of(type<T>)` on a type outside them is a compile error when the type is known, and `null` otherwise. Since `m.function<I>()` is the only way to get something callable and it works from that data, calls through reflection stay inside the allowed namespaces with no check at run time. Standard library types are never listed.

### The sandbox

The builder runs as a build user of its own for each group (`abc-build`), not as the group's user, so the user's other processes (an SSH shell, a cron job) cannot trace it or change its files mid-build. It runs in its own mount namespace, with a copy of the unpacked project writable, the compiler and C toolchain bind-mounted read-only, and nothing else of the host visible. It gets no network, `compile.time` of wall-clock time, `compile.memory` through its cgroup, a process count limit, and a size limit on what it writes. The C compiler runs inside the same sandbox. Allowed DSL plugins run there too, under the same limits, since they are the only code that runs during a build. A build that hits a limit fails with the limit named.

The restriction is only worth something if a user cannot put native code into the worker some other way. So the built libraries live where the user cannot write: in `/var/lib/ocak/builds/<group>/`, owned by the server, and bind-mounted read-only into the chroot at `/.ocak` (the group's own part of the store). The worker loads libraries only from there, never from the user's own files, and only after it has shut itself in: as the group's user, under the seccomp filter.

### Deploy and rollback

Each build goes to `<vhost>/<build id>/` in that store, with the `.so`, the `public/` folder of the zip, the build log and `ppl_site_info`. When a build succeeds, the supervisor starts a worker with it (as in Redeploy above), and only after `init()` succeeds does `<vhost>/current` switch to it, by renaming a symbolic link, which is atomic. The last 5 builds are kept; `rollback` on the control socket switches `current` back one build, or with `build` to any build that is kept, and is refused while a build of the group runs, which would take its place. `upload` takes a zip over the control socket, for a vhost, in parts of base64 (`part` from 0, `last`, `data`) that come one after the other on one connection, each under the line limit of 1 MB; the last queues the build. Together they may not be larger than `compile.size`. `ocakctl upload <group> <vhost> <zip>` sends one, and `builds` also lists the logs in the user's `deploy/logs`, which `build_log` reads by name. A failed build changes nothing that is serving, and its log is copied to `deploy/logs/` where the user can read it.

Static files are served from one place, the vhost's `static_root` in the user's own directory. The `public/` folder of a build is extracted into it once, at the switch:

- **When.** After the build passed and `init()` succeeded, so a failed deploy changes no static file. The vhost answers 503 while it runs (Redeploy above).
- **Who.** A process running as the group's user, never root, and it does not write through links.
- **Same name.** A file from the build replaces a file of the same name. Each file is written under a temporary name and renamed.
- **Old files.** A file in `static_root` that the new build does not have is left alone. The server cannot tell a file of an earlier build from one the site saved there, so it deletes nothing.
- **Rollback.** Going back one build extracts that build's `public/` again. Files that only the newer build had stay.

### Library compatibility

The server records which compiler version built each library. After a server update that changes the boundary version, the supervisor rebuilds every site from its kept sources before switching, so users do not have to upload again.

## Isolation and limits while running

The compiler's restrictions keep site code from calling C; the operating system keeps a worker inside its own user, files and share of the machine, even if a bug in the runtime or a standard module lets something through. Both layers are on for every group.

| Layer | What it does | Set by |
| --- | --- | --- |
| OS user and mount namespace | The worker has its own mount namespace, and its root is the group's directory (`pivot_root`). It sees that directory, the read-only build store, and the system files a worker needs, read-only: `/dev/null`, `/dev/zero` and `/dev/urandom`, the resolver files (`/etc/resolv.conf`, `/etc/hosts`, `/etc/nsswitch.conf`), the CA certificates and the time zone data. There is no `/proc` and no `/sys`, and `/tmp` is its own, in memory and limited to `tmp_size`. It acts with its own file permissions, with the umask 077 | `os_user`, `chroot`, `tmp_size` |
| cgroup v2, one per group | Caps memory (`memory.max`), CPU share (`cpu.max`), process and thread count (`pids.max`) and disk I/O for the worker and its children | `memory`, `cpu`, `max_threads` |
| seccomp filter | Allows only the system calls a worker needs: reading and writing sockets it was given and files, `mmap`, threads, `futex`, `epoll`, `sendfile`, clocks. Refuses `execve`, `ptrace`, listening sockets, mounts, and module loading. The CGI launcher and its children have a profile of their own that allows `execve` (CGI and FastCGI below) | Fixed |
| `no_new_privs` | No set-uid program or file capability can raise the worker's rights | Always |
| Outgoing network | Allowed, as PHP sites use it for payments and mail, services on the host itself included, as for most web applications. ocak does not limit it. Every worker runs as its own OS user in its own cgroup, so an admin who wants a rule per user can write one in the host's firewall. FastCGI backends are the exception that ocak cares about: they are reached by Unix sockets that no worker can see (CGI and FastCGI below) | Outside ocak |
| Disk quota | Normal filesystem quotas on the chroot bound what sessions, uploads and SQLite files can fill | Outside ocak |

Standard modules may use `extern c` themselves, as `std.sql.sqlite` does; they are part of the trusted compiler. The restriction applies to the project's own code.

The mounts of a worker belong to its namespace and are gone when it exits. The builder is started with the same code. A site that reads `/proc` does not work; `std.process` is not in the safe set, so uploaded code has no use for it. The runtime itself must not need `/proc` in a worker: the router makes every read-only view of a block, `random.next` takes its seed from `getrandom` and gives an error rather than a seed made from the time, and stopping a program's children uses process groups instead of a search through `/proc`.

Workers, CGI launchers and builders run with the umask 077, so the files they make, the temporary files of uploads included, are private to the user.

### Per-request limits

- **Time.** Each dynamic request has `request_time` (default 30 seconds), which the router measures, and a deadline that the runtime checks at every blocking call (Deadlines above). A request that runs out gets `504 Gateway Timeout`. One that ends at a blocking call leaves the worker as it is; one still busy computing cannot be stopped safely in the middle of PPL code, so in thread and pool modes the worker is then drained and replaced, like after a panic (Crashes and panics above); in process mode only that child is killed. The log names the request.
- **Memory.** One request's memory cannot be measured apart from the others in the same process, so the cap is per worker, through the cgroup. When the worker reaches it, the kernel ends it and the supervisor restarts it. Process mode adds a per-child limit (`RLIMIT_AS`).
- **Body and headers.** The router refuses heads over 16 KB or 100 headers (`431`), and bodies over the vhost's `max_body` (`413`), before the worker sees them. Bodies that do not fit in their slot are held in memory up to the group's `input_buffer` and then written to disk, up to `input_spool`; the files of a form always go to disk (Relay through shared memory).
- **Slow clients.** The head must arrive within 10 seconds, and the body at no less than 1 KB per second after the first 10 seconds. Slow clients are closed by the router; a worker never sees a client, and a dynamic thread starts only when the whole request has arrived.

### Bandwidth

`bandwidth` is a token bucket per group that both lanes draw from, so one user's downloads cannot fill the host's link. The unit is always written out, in bits per second (`100mbit/s`). An optional `bandwidth_per_connection` keeps one download from taking all of a group's share. The router enforces it when it writes to the client, so the limit is outside the reach of site code.

## CGI and FastCGI

ocak runs two kinds of program besides PPL sites: CGI scripts (CGI/1.1, RFC 3875), started once for each request, and FastCGI applications such as php-fpm, which stay running and take requests over a socket. Both are **gateways**: a route of a vhost sends its requests to one instead of to the vhost's PPL site. They are what lets a host keep its PHP, Perl and Python sites next to PPL ones, and they let a PPL site run behind another web server.

FastCGI backends that ocak starts itself (`spawn`) are not built.

**In short**

- A vhost picks a handler per route: `site` (the PPL site, as before), `cgi`, or `fastcgi <name>`. A vhost may have gateway routes only, with no PPL site at all.
- The **router is the gateway client.** It already parses every request, holds every client connection and enforces every limit, so it also builds the CGI meta-variables, speaks FastCGI to backends, and reads and checks what CGI scripts and FastCGI applications answer. It trusts their answers no more than it trusts a worker's response slot.
- CGI scripts are started by a **CGI launcher**, one small process per group, running as the group's user, confined like its worker but allowed to run programs. The worker itself still cannot run programs.
- FastCGI backends are run by the admin, such as a php-fpm pool per user. Backends that ocak starts and keeps running itself (`spawn`) come later.
- Gateways are **off unless the admin turns them on for a group**, because a group that may run CGI scripts or PHP runs native code that no restricted build has checked.

### What it changes in the goals

The first goal says that uploaded code cannot call C or run programs. That holds for PPL sites, which only reach the host as restricted builds. A CGI script is a program, and php-fpm runs PHP with whatever extensions the admin installed, so for a group with gateways turned on the operating system layer (Isolation and limits above) is the only protection. The design keeps that layer whole:

- The worker keeps its seccomp filter without `execve`. Programs run only in the CGI launcher and its children, which have a filter of their own.
- A gateway is allowed per group by the admin, in the group's file, and is refused everywhere else. The main file can forbid it for the whole host.
- What a group's gateways start runs as the group's user, in the group's cgroup and mount namespace, so a script can reach no more than the group's worker can.

### Where it runs

**Router.** Matches the route, asks the worker's static lane to find the script, builds the meta-variables, and passes the request on: to the CGI launcher, which gives back the script's output pipes, or over a FastCGI connection. It reads the answer, checks its head, and sends it to the client with the usual limits, bandwidth and access log. It writes what scripts send on standard error to the group's error log.

**Worker, static lane.** Finds the script, as it finds static files: as the group's user, inside the group's directory, without following links (Finding the script below). The router runs as its own user and cannot read the users' files, so it never looks at them itself. A group whose vhosts have no PPL site still gets a worker, with the static lane only.

**CGI launcher.** One per group that may run CGI, started by the supervisor like the fork parent of process mode: a separate, single-threaded process, so `fork` is safe in it. It starts every CGI script of the group, and later also the FastCGI applications that ocak keeps running for the group (`spawn` below). It never reads a script's output: it hands the output pipes to the router and only waits for its children to end.

The supervisor makes the launcher the way it makes a worker (Supervisor above), with three differences:

- **Mounts.** Its own mount namespace: the group's directory as `/`, as for the worker, plus the system folders that the admin lists in `cgi.system_mounts`, read-only, since scripts need their interpreters (`/usr`, `/lib`, `/lib64`, `/bin`). The worker's namespace stays as bare as it is. It has `/dev/null`, `/dev/zero` and `/dev/urandom`, a private `/tmp` of its own and, as for the worker, no `/proc` and no `/sys`. So `/dev/fd` does not work either, and a shell script that uses it (bash's `<(…)`) fails; giving scripts a `/proc` safely needs a PID namespace of their own, a later step.
- **cgroup.** A child of the group's cgroup, `<group>/cgi`, with its own `memory.max` and `pids.max`, so scripts count against the group and cannot take the memory or the process count that the worker needs.
- **seccomp.** The `cgi` profile: what a general program needs, `execve`, `execveat`, `fork` and `clone` without new namespaces included. It refuses `ptrace`, `process_vm_readv` and `process_vm_writev`, mounts, `unshare`, `setns`, new user namespaces, `bpf`, `perf_event_open`, `userfaultfd`, `keyctl`, `kexec_load`, module loading and `pivot_root`. `no_new_privs` is set, so a set-uid program gains nothing.

### One CGI request

1. The router reads the whole request (the body too, as for any dynamic request) and matches a route with `handler: cgi`.
2. The static lane finds the script and splits the path into `SCRIPT_NAME` and `PATH_INFO`. It answers with the split and the file's mode and owner, or with "no such script".
3. The router builds the meta-variables and asks the launcher, over their Unix socket, to run the script. With the message go a memory file holding the body, sealed against writes, or nothing for an empty body.
4. The launcher opens the script's folder without following links, checks the script in it itself, with the checks of Finding the script, and forks. It does not compare the file with the one the static lane found: only the group's own user could change it in between, and what is run must pass the launcher's checks either way. The child starts a new session, sets its limits, puts the body on descriptor 0 (or `/dev/null`) and the write ends of two pipes on 1 and 2, closes every other descriptor, moves into the opened folder with `fchdir` and runs `./<name>` with `execve`. An interpreter named in a `#!` line is found inside the launcher's namespace. Running the opened file itself (`execveat` with `AT_EMPTY_PATH`) does not work for scripts with a `#!` line without `/proc`, since the kernel then names the script `/dev/fd/<n>` to its interpreter. The short gap between the check and `execve` can only be used by the group's own user, who may run that program anyway.
5. The launcher sends the router the read ends of both pipes and the child's process id, then waits for the child.
6. The router reads the response head from the first pipe (Reading the answer below), then the body, and sends it to the client. It reads the second pipe into the error log while the script runs.
7. When the script ends, the launcher tells the router its exit status for the logs. When it runs past a time limit, or the client goes away, the router tells the launcher to stop it (Time limits below).

### One FastCGI request

1. As for CGI, the router reads the whole request and matches a route with `handler: fastcgi <name>`, and the static lane finds the script.
   The router keeps what was found for `static_cache`, as it does files (The static cache).
2. The router takes a connection to the backend from that backend's set (Connections below), or opens one.
3. It sends `FCGI_BEGIN_REQUEST` with the role `FCGI_RESPONDER`, the meta-variables as `FCGI_PARAMS` records, and the body as `FCGI_STDIN` records, each stream ended by an empty record.
4. It reads `FCGI_STDOUT` into the same response reader as CGI output, `FCGI_STDERR` into the error log, and ends at `FCGI_END_REQUEST`.
5. The connection goes back to the set or is closed (`keep_conn`).

### Configuration

Gateways are configured in the group's file, beside its vhosts: a `cgi` block for the group's CGI settings, one `fastcgi <name>` block per backend, and a `handler` in the route blocks that use them. The main file holds `gateways: allowed | forbidden` and, in `defaults`, the `cgi.system_mounts` that scripts see (Configuration file above).

```
// /etc/ocak/groups/abc.conf
user_group abc {
    os_user: abc
    chroot: /path/web/abc
    // ...the settings of the group, as before...

    cgi {                              // without this block the group runs no CGI
        max_processes: 10              // scripts running at once; more wait in the busy queue
        memory: 1gb                    // the cgroup <group>/cgi
        max_threads: 128               // its pids.max: processes and threads of all scripts
        limits { cpu: 30s  memory: 256mb  files: 64  file_size: 100mb }   // per script
        path: /usr/local/bin:/usr/bin:/bin
        env { TZ: Europe/Istanbul }    // added to every script's variables
        nph: off                       // off | compatible (NPH scripts below)
    }

    fastcgi php {                      // a php-fpm pool that the admin runs as user abc
        address: unix:/run/ocak/fcgi/abc/php.sock   // host path, outside the chroot
        script_root: /path/web/abc     // what the backend calls the chroot's /, for SCRIPT_FILENAME
        connections: 16                // requests at once; at most php-fpm's pm.max_children
        keep_conn: off
        connect_time: 2s
        extensions { .php }            // the only scripts it is given
        pass_authorization: on
    }

    fastcgi reports {                  // a FastCGI program on another machine
        address: tcp:10.0.0.12:9000
        script_root: /srv/reports
        extensions { .fcgi }
        connections: 8
    }

    vhost {
        name: blog.abc.com
        static_root: /sites/blog       // the document root; no site, so no `site:`
        index { index.php, index.html }
        route "*.php" { handler: fastcgi php; }
        route "/*" { handler: fastcgi php; script: /index.php; }   // a front controller
        route "/cgi-bin/*" { handler: cgi; cgi_root: /sites/blog/cgi-bin; }
    }

    vhost {
        name: abc.com
        site: shop                     // the PPL site serves everything else
        route "/reports/*" { handler: fastcgi reports; }
    }
}
```

**Rules**

- `handler` is `site` (the default), `cgi` or `fastcgi <name>`, where `<name>` is a `fastcgi` block of the same group. A route with a gateway handler cannot set `request_mode`, `fallback_mode` or `fallback_after`; those are about site code.
- A vhost needs `site:` only when some route, or the default, uses `handler: site`. `default_handler` may be set on the vhost, so a vhost of PHP alone says `default_handler: fastcgi php` and needs no routes.
- **Extension patterns.** A pattern whose last part is `*.ext`, such as `"*.php"` or `"/blog/*.php"`, matches a path that has, after the fixed part, a segment ending in `.ext`. Extension patterns are tried before all other routes, and among them the longest fixed part wins; then the other routes follow as before. So `"*.php"` takes `/index.php` even when `"/*"` also matches it.
- **Front controller.** `script:` names one script that answers every request of the route, as `try_files $uri /index.php` does elsewhere. For GET and HEAD, the static lane first looks for a file at the path: a file is sent as a static file, unless it matches an extension of a gateway of the vhost; anything else goes to the script with `PATH_INFO` empty and `REQUEST_URI` as the client sent it.
- `cgi_root` is the folder, inside the chroot, whose files a `cgi` route runs. A path under the route's fixed part is looked for under `cgi_root`. Without `cgi_root`, the scripts are under `static_root`, and the route must be an extension pattern, so `"*.cgi"` runs `.cgi` files and nothing else.
- `index` lists the files that stand for a folder, tried in order; a gateway file in it is run, any other file is sent.
- `address` is `unix:<host path>` or `tcp:<host>:<port>`. (Later, `spawn` will stand in its place.)
- `script_root` defaults to the chroot as the host sees it, for a backend that runs outside the group's chroot; a php-fpm pool with `chroot = /path/web/abc` sets `script_root: /`.
- A group with any gateway needs `gateways: allowed` in the main file (the default) and a `cgi` block or a `fastcgi` block of its own; `ocakctl check` says which is missing.

### Finding the script

The static lane finds a gateway's script as the group's user, inside the group's mount namespace, and never follows a link: every part of the path is opened with `openat2` and `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS` from the route's root. The path is the decoded path of the request.

- **Refused at once (400):** a raw path that holds `%2F`, `%5C` or `%00`, since decoding would make one segment into two or hide a separator; and a decoded path with an empty segment, a segment `.` or `..`, or a `\`.
- **Not found (404):** a segment that starts with `.`, a missing file, a folder where a file is needed, and anything reached through a link.
- **Splitting the path.** The segments are walked from the route's fixed part. For an extension route, the first segment that ends in the extension must be a regular file, and it ends `SCRIPT_NAME`; if it is not a file, the request is 404, and no later segment is tried. For a `cgi_root` route, the first segment that is a regular file ends `SCRIPT_NAME`. What follows is `PATH_INFO`, which never chooses a script. This shuts out the old trick of PHP's `cgi.fix_pathinfo`, where `/uploads/photo.jpg/x.php` ran an uploaded picture as PHP: here `photo.jpg` does not end in `.php` and `x.php` is not a file, so it is 404.
- **A CGI script must** be a regular file the group's user may run, owned by that user or by root, and not writable by its group or by others; the folders on its way, from the route's root down, may not be writable by others. These are the checks of Apache's suexec, without its set-uid program, since the launcher already runs as the user. A script that fails one is 403, and the log says which check.
- **A FastCGI script** must be a regular file with one of the backend's `extensions`; ocak does not look at its permissions, since the backend reads it and does not run it.
- **Source is never sent.** The static lane refuses to send, as a static file, any file that matches an extension of a gateway of the vhost, and any file under a `cgi_root`, so `/index.php` is never sent as text, whichever route matched.

### Meta-variables

The router makes the variables of each request from nothing. A script never inherits the environment of the launcher, of the supervisor or of the router; it gets exactly the variables below and the admin's `env` block. FastCGI gets the same list as `FCGI_PARAMS`.

| Variable | Value |
| --- | --- |
| `GATEWAY_INTERFACE` | `CGI/1.1` |
| `SERVER_SOFTWARE` | `ocak/<version>` |
| `SERVER_NAME` | The vhost name or alias the request was routed by, in lower case, without the port |
| `SERVER_ADDR`, `SERVER_PORT` | The local address and port of the client's connection |
| `SERVER_PROTOCOL` | `HTTP/1.1` or `HTTP/1.0`, as the client sent it |
| `REQUEST_METHOD` | The method, in upper case |
| `REQUEST_SCHEME`, `HTTPS` | `https` and `on` over TLS; `http`, and `HTTPS` not set, otherwise |
| `REQUEST_URI` | The path and query as the client sent them, not decoded |
| `QUERY_STRING` | The text after `?`, not decoded; empty when there is none |
| `SCRIPT_NAME` | The decoded path up to the end of the script's segment |
| `PATH_INFO` | The decoded rest of the path; not set when it is empty |
| `PATH_TRANSLATED` | `DOCUMENT_ROOT` followed by `PATH_INFO`; not set when `PATH_INFO` is not |
| `SCRIPT_FILENAME` | The script's path: inside the chroot for CGI, under `script_root` for FastCGI |
| `DOCUMENT_ROOT` | The vhost's `static_root`, or the route's `cgi_root`, in the same view as `SCRIPT_FILENAME` |
| `REMOTE_ADDR`, `REMOTE_PORT` | The client's address and port |
| `CONTENT_LENGTH` | The body's size in bytes; not set when there is no body |
| `CONTENT_TYPE` | The request's `content-type`; not set when it has none |
| `REDIRECT_STATUS` | `200`, which `php-cgi` asks for; after a local redirect also `REDIRECT_URL` (Reading the answer below) |
| `PATH` | The group's `cgi.path` (CGI only) |
| `HTTP_*` | One for each request header the rules below let through |
| From `env` | The admin's variables, last |

`AUTH_TYPE`, `REMOTE_USER`, `REMOTE_IDENT` and `REMOTE_HOST` are never set, since ocak does no authentication and looks up no names.

**Headers as variables**

- A header named `x-request-id` becomes `HTTP_X_REQUEST_ID`: upper case, with `-` made `_`.
- **Names with `_` are dropped.** `x_forwarded_for` and `x-forwarded-for` would both become `HTTP_X_FORWARDED_FOR`, so a client could forge a header that a script believes ocak set. ocak's parser lets `_` into names, as HTTP allows; here they are left out, and the access log counts them.
- **`proxy` is dropped.** As `HTTP_PROXY` it would tell many HTTP libraries which proxy to use, so a client could send the script's own outgoing calls through a server of its choice (the "httpoxy" hole).
- **Not passed:** `content-length` and `content-type` (they are `CONTENT_LENGTH` and `CONTENT_TYPE`), and the headers that belong to one connection: `connection`, `keep-alive`, `te`, `trailer`, `transfer-encoding`, `upgrade`, `proxy-connection`, `expect`, and every header that `connection` names.
- `authorization` is passed as `HTTP_AUTHORIZATION` when `pass_authorization: on` (the default for FastCGI). It is off by default for CGI, as RFC 3875 advises, and a CGI route can turn it on.
- A header sent several times becomes one variable with the values joined by `, `, except `cookie`, joined by `; `.
- **The admin's `env`** may not name a variable of the list above, any `HTTP_` variable, or the variables that change how programs load or run: names starting with `LD_`, `DYLD_`, `GCONV_`, `MALLOC_`, and `PERL5OPT`, `PERL5LIB`, `PYTHONPATH`, `PYTHONSTARTUP`, `RUBYOPT`, `NODE_OPTIONS`, `BASH_ENV`, `ENV`, `IFS`. `ocakctl check` refuses them.
- A request whose variables, all together, are over 64 KB answers 431, so a script never meets a limit of the system that would stop it from starting.

### The request body

The router reads the whole body before it passes a request on, as it does for site code, so a slow client never holds a script, a backend connection or a slot of `max_dynamic_requests`.

- **CGI:** the body is on the script's descriptor 0, read-only: a sealed memory file for a body that was in its slot or in memory, or the file on disk for a body that was spooled (Relay through shared memory). `CONTENT_LENGTH` is therefore always exact, even for a body that came in chunks, and a script that does not read its input cannot block. A request without a body gets `/dev/null`.
- **FastCGI:** the body goes out, from wherever it is, as `FCGI_STDIN` records of at most 65,535 bytes. A backend that stops reading for `send_time` is a timeout (Time limits below).
- `max_body` of the vhost applies, and a gateway route may set a larger or smaller one. Uploads to PHP sites can be large; `input_buffer` and `input_spool` keep them out of the router's memory. A form sent to a gateway is passed as it came, as one body, since the backend reads the form itself.
- Streaming a body to a backend while it still arrives is a later route setting.
- `Expect: 100-continue` is answered by the router, as for any request.

### Reading the answer

CGI output and FastCGI `FCGI_STDOUT` go through the same reader in the router. The reader is strict, as the request reader of `std.http` is: an answer that could be read in two ways is refused, never guessed at.

**The head**

- Lines end with `\n` or `\r\n`; a lone `\r`, a line that goes on in the next one, a name that is not a token, or a value with a control character other than tab is an error. The head ends at the first empty line.
- The head may be at most 32 KB with at most 100 fields, and must be complete within `header_time`.
- `Status: <code> <reason>` gives the status: three digits from 200 to 599. ocak writes its own reason phrase. `1xx` and a second `Status` are errors.
- `Content-Type` is required when a body follows. An answer with a body and no `Content-Type` is an error, so no browser has to guess the type of what a script wrote.
- **Dropped,** because the router sets them or because they belong to one connection: `content-length` (checked, below), `transfer-encoding`, `connection`, `keep-alive`, `te`, `trailer`, `upgrade`, `proxy-connection`, `date` and `server`.
- **`Content-Length`,** if the script sends it, must be a number, and the body must have exactly that many bytes. A body that is longer is cut at that length and the client's connection is closed; a shorter one closes the connection, since the client would wait for the rest. The router frames every answer itself.
- `X-Accel-Buffering: no` turns off the buffering of this answer (below), as nginx does for PHP applications that already send it; the field is not passed on.
- Every other field goes to the client as it is, `Set-Cookie` as often as it was sent.
- An error in the head answers `502 Bad Gateway` and logs the line that was wrong.

**Redirects** (RFC 3875, section 6.2)

- **Local redirect.** A head with only `Location`, whose value starts with one `/` (not `//`), and no body, makes the router answer as if the client had asked for that path: the request starts again, from routing, as a GET without a body, on the same vhost and connection, with `REDIRECT_STATUS` and `REDIRECT_URL` set. After 10 such redirects in one request the answer is 500.
- **Client redirect.** Any other `Location` is sent to the client with 302, or with the status from `Status`. A local path with a `Status` is a client redirect too, as Apache does.

**The body and buffering**

- The router reads up to `response_buffer` (default 1 MB, the size of a response slot) before it sends anything. When the whole answer fits, it is sent with a `content-length` and the connection stays open, as an ordinary response, and the script or backend connection is free at once.
- A larger answer, or one with buffering off, is sent while it comes: in chunks for HTTP/1.1, or until the connection closes for HTTP/1.0. It then counts as a stream, under `streams.max`, `streams.idle` and `streams.max_time`, as a streamed response of a site does. A slow client slows the script down, since the pipe or the connection fills.
- For HEAD, and for 204 and 304, the router sends no body and reads the script's to its end.
- After the head has gone out, a failure can only cut the connection, as for streamed responses.

**NPH scripts.** An NPH ("non-parsed header") script writes the whole HTTP answer itself, status line included, and expects the server to copy it to the client. ocak never copies bytes from a program to a client unread: the router frames every answer on a connection it keeps open, and a raw copy would let a script break that framing for the next request on the same connection. So, with `nph: compatible`, a script whose name starts with `nph-` may begin with an `HTTP/1.x <code> <reason>` line in place of `Status`; the router reads the rest of the head with the same rules, turns buffering off, and closes the connection after the answer. With `nph: off` (the default) such a script is an ordinary CGI script, and a status line is an error.

### Time limits

| Setting | Default | What it bounds | When it runs out |
| --- | --- | --- | --- |
| `connect_time` | 2s | Connecting to a FastCGI backend; for CGI, from the router's message to the launcher until the script has started | 502 for a refused or missing backend, 504 for one that did not answer |
| `send_time` | 30s | Writing the body to a FastCGI backend that is not reading it | 504 |
| `header_time` | `request_time` | From sending the request to the end of the answer's head | 504 |
| `streams.idle` | 30s | Between two pieces of the body once it is sent as a stream | The connection is cut |
| `streams.max_time` | 1h | A whole answer sent as a stream | The connection is cut |
| `kill_grace` | 2s | Between `SIGTERM` and `SIGKILL` when a script is stopped | |

Each setting may be in the `cgi` block, in a `fastcgi` block, or in a route; the closest one wins.

**Stopping a script.** A CGI script runs in a session of its own, so the launcher sends `SIGTERM` to its whole process group, then `SIGKILL` after `kill_grace`. A script that left its group with `setsid` is still in the cgroup `<group>/cgi`; when the group's scripts are over their limits or the launcher drains, the supervisor ends everything in that cgroup with `cgroup.kill`. Nothing here reads `/proc`, which the launcher does not have. A script is also stopped when the client goes away before the answer is complete.

**FastCGI.** A request that runs out of time ends its connection, which php-fpm and most backends take as the end of the request. The backend's own limit (php-fpm's `request_terminate_timeout`) should be a little longer than `header_time`, so that ocak answers first and the log says why.

### Process limits and pooling

**CGI** has no pool: a script is started for every request, by definition.

- `cgi.max_processes` caps the scripts running at once in the group. A request that finds none free waits in the group's busy queue (`queue.length`, `queue.wait`) and gets 503 with `Retry-After` when the queue is full or the wait is over, as for site requests.
- `cgi.limits` sets limits for each script: `cpu` (`RLIMIT_CPU`), `memory` (`RLIMIT_AS`), `files` (`RLIMIT_NOFILE`), `file_size` (`RLIMIT_FSIZE`), and core dumps off (`RLIMIT_CORE` 0), since a dump may hold the data of a request. `RLIMIT_NPROC` is not used: Linux counts it for the whole user, threads of the worker included. The cgroup's `pids.max` bounds the number of processes instead.
- `cgi.memory` is the `memory.max` of the cgroup `<group>/cgi`, so the scripts together cannot take more, and the worker keeps what the group's `memory` leaves it.
- `cgi.max_threads` is the `pids.max` of that cgroup: the processes and threads of all scripts together. Without it, half the group's `max_threads`; `ocak check` refuses more than the group's.
- The scripts of a group get the umask 077, so files they make are private to the user, as the temporary files of uploads should be.

**FastCGI connections**

- `connections` caps the requests in flight to one backend. A request that finds none free waits in the group's busy queue. A backend with no free connection is not tried harder: php-fpm answers late or not at all when all its children are busy, so `connections` should be at most its `pm.max_children`.
- `keep_conn: off` (the default) sends `FCGI_BEGIN_REQUEST` without `FCGI_KEEP_CONN`, and the backend closes the connection after each request, as nginx does by default. With `keep_conn: on`, ocak keeps up to `idle_connections` (default 2) open for `idle_time` (default 5s) and reuses them. A kept connection holds one php-fpm child for as long as it is open, which is why it is off by default and why `idle_time` is short.
- **No multiplexing in the first version.** ocak sends one request at a time on a connection, with request id 1. php-fpm and most backends refuse more (`FCGI_MPXS_CONNS` is 0). A later version can ask with `FCGI_GET_VALUES` when it first connects and multiplex only a backend that answers `FCGI_MPXS_CONNS=1` and has `multiplex: on`.
- **Spawned backends (later step).** With `spawn`, the launcher starts `processes` copies of `command`, as the FastCGI specification asks: each gets a Unix socket that ocak is listening on as descriptor 0 (`FCGI_LISTENSOCK_FILENO`), its variables made from nothing, and the same limits and cgroup as CGI scripts, but no time limit of its own. The socket lives in a folder of the router's (`/run/ocak/fcgi/<group>/`), which no worker and no script can see. A copy that ends is started again, with the delay used for workers that panic; `restart_after` starts a copy again after that many requests, for programs that leak. `ocakctl restart <group> fastcgi <name>` restarts them by hand.

### Unix and TCP sockets

- **Unix sockets are the default.** For a backend run by the admin, the socket file must be in a folder that the router can reach and no worker can see; under `/run/ocak/fcgi/<group>/`, which is outside every mount namespace of the workers, is the convention. The router checks, before each connect, that the socket file is owned by the group's `os_user` (php-fpm's `listen.owner`), so a typing mistake cannot send one group's requests to another group's pool. `check_owner: off` turns this off for backends that other software runs.
- **Abstract Unix sockets are refused.** Their names are shared by every process of the network namespace, workers included.
- **TCP** is for backends on other machines. A FastCGI backend has no login of its own: whoever can connect can make it run any script it can read, by sending its own `SCRIPT_FILENAME`. Sites may open outgoing connections (`std.net` is marked safe), so a backend on `127.0.0.1` or another local address is open to every site of the host unless the host's firewall keeps it apart. `ocakctl check` warns about a `tcp:` backend on a loopback or local address.
- `std.net` already gives Unix and TCP connections with time limits; the router uses them unchanged.

### The FastCGI protocol as ocak speaks it

ocak follows the FastCGI specification 1.0, in the Responder role, and reads strictly:

- A record is an 8-byte head (version 1, type, request id, content length, padding length, a reserved byte), at most 65,535 bytes of content, and the padding. ocak pads its own records to a multiple of 8 bytes.
- Names and values of `FCGI_PARAMS` are written with lengths of one byte below 128 and of four bytes (high bit set) above.
- From the backend ocak accepts only `FCGI_STDOUT`, `FCGI_STDERR` and `FCGI_END_REQUEST` for the request it sent, and `FCGI_GET_VALUES_RESULT` when it asked. Any other type, another request id, version, or a record after `FCGI_END_REQUEST` is a protocol error: the connection is closed, and the answer is 502 if no head was sent.
- `FCGI_END_REQUEST`: `FCGI_REQUEST_COMPLETE` ends the answer, and its application status goes to the access log. `FCGI_OVERLOADED` answers 503 with `Retry-After`. `FCGI_CANT_MPX_CONN` and `FCGI_UNKNOWN_ROLE` answer 502 and are logged as configuration errors.
- A stream that ends before `FCGI_END_REQUEST` is an error, as is an `FCGI_END_REQUEST` that comes before the end of the head.
- **Aborting.** When the client goes away, ocak closes the connection. With `keep_conn: on` it sends `FCGI_ABORT_REQUEST` first and keeps the connection only if `FCGI_END_REQUEST` follows within `kill_grace`.
- The Authorizer and Filter roles are not used in the first version. An Authorizer would fit as a route setting (`authorizer: fastcgi <name>`) that answers before the route's handler runs, if a real case needs it.

### Errors

| What happened | Client gets | Logged |
| --- | --- | --- |
| The group may not run this gateway | 500 | Configuration error; `ocakctl check` refuses it earlier |
| A path with `%2F`, `%5C`, `%00`, `.` or `..` | 400 | Access log only |
| No such script, a link, a hidden file | 404 | Access log only |
| A CGI script that fails a check of Finding the script | 403 | The check that failed |
| The script cannot be started (`execve` failed, bad `#!` line) | 500 | The reason from the launcher |
| No process or connection free, queue full or wait over | 503 with `Retry-After` | Counted |
| The backend refused or is not there | 502 | Once per backend per minute, and an event on `watch` |
| `FCGI_OVERLOADED` | 503 with `Retry-After` | Counted |
| A time limit before the head | 504 | Which limit |
| A bad head, a script that ended before its head, a protocol error | 502 | The line or record that was wrong |
| Any failure after the head was sent | The connection is cut | As a route error |

ocak sends its own plain page for these. The 5xx answers count as errors of the route, as for sites, so the per-route statistics show a failing backend. `fallback_mode` does not apply to gateway routes.

### Logs

- **Standard error.** What a CGI script writes on descriptor 2, and what a backend sends as `FCGI_STDERR`, goes to the group's error log, one entry per line, with the time, vhost, request id, handler and script. A line is cut at the group's `logs.line`, control characters and bytes that are not UTF-8 are written escaped, and one request may write at most 64 KB; past that the rest is dropped and the entry says so. The group's daily cap (Logs under Other features) holds here too. Nothing a script writes can therefore make a log line of its own or fill the disk outside the user's quota.
- **Access log.** Each entry of a gateway request also has the handler, the script, the time until the head came, and the script's exit status or the backend's application status.
- **Launcher events.** A script killed for a limit, a spawned backend that ended, and a backend that cannot be reached go to the error log and to `watch` on the control socket.

### Monitoring

The control socket gains a few fields and one command:

- `group <name>`: the scripts running and the limit, and for each `fastcgi` block the connections busy and idle, the queue, the errors of the last minute and, with `spawn`, the copies running.
- `requests <group>`: the handler and the script of each gateway request.
- `stats <group> <period>`: the same figures per backend, with the time until the head as percentiles.
- `restart <group> fastcgi <name>`: starts the spawned copies of a backend again, one by one, draining each.

### Security, in one list

Most of these are above; they are listed here so a review can tick them off.

1. Gateways are allowed per group by the admin, and can be forbidden for the whole host.
2. The worker keeps a seccomp filter without `execve`; programs run only in the launcher's children, under the `cgi` profile, with `no_new_privs`.
3. Scripts run as the group's user, in the group's mount namespace and in the cgroup `<group>/cgi`. ocak has no set-uid helper: the launcher is already that user. Running scripts as another user means making another group.
4. Paths: encoded `/`, `\` and NUL refused; `.`, `..` and empty segments refused; no links followed (`RESOLVE_NO_SYMLINKS`); the script's folder opened once more by the launcher, which checks the script itself before it runs.
5. `PATH_INFO` never chooses a script, and a FastCGI script must be an existing file with an allowed extension, which closes the `cgi.fix_pathinfo` hole. For php-fpm, `security.limit_extensions = .php` should be set too.
6. Gateway files are never sent as static files.
7. Variables are made from nothing: no inherited environment, headers with `_` dropped, `proxy` dropped (httpoxy), headers of the connection dropped, admin variables that change how programs load refused.
8. The answer's head is read strictly and framed by the router, so a script can neither split a response nor break the framing of a kept-open connection. NPH output is read, never copied.
9. Limits per script (CPU, memory, files, file size, no core dumps), per group (`max_processes`, the cgroup's memory and process count), and time limits that end the whole process group and, if needed, the cgroup.
10. A child gets descriptors 0, 1 and 2 only; everything else is closed before `execve`.
11. Backends are reached by Unix sockets that no site can see, with the socket's owner checked. TCP backends on the host itself are warned about, since any site could reach them.
12. Standard error is cut, escaped and capped before it is logged.

### PPL programs as CGI and FastCGI applications

The other direction is small, because the site library already has a fixed C entry point (The entry point above) and `std.http` has the route table.

- **As a FastCGI application.** `http.listen_fastcgi("unix:/run/app.sock")` opens a server that speaks the Responder role in place of HTTP, with the same controllers and the same threads as `http.listen`. Started by a server that gives it a listening socket on descriptor 0, as ocak's `spawn` and Apache's `mod_fcgid` do, `http.listen_fastcgi()` without an address takes that socket. It answers `FCGI_GET_VALUES` with `FCGI_MPXS_CONNS=0` in the first version. This lets a PPL site run behind nginx, Apache or ocak's own `fastcgi` handler, and it is the quickest way to test ocak's FastCGI client against a server written with the same code.
- **As a CGI program.** `http.serve_cgi()` reads one request from the variables and standard input, answers it with the program's controllers, writes the answer in CGI form (`Status`, the fields, an empty line, the body) to standard output, and returns. A site of either kind built into one such program (`pplc --site --cgi`, not built yet) would let a site of pages run on any host that runs CGI, as PHP-CGI does. Its `init()` would run for every request, so it would be slow by design.
- Both read the meta-variables into the same `http.request` as the HTTP server: `REQUEST_URI` is the target, `HTTPS` sets the scheme, and `HTTP_*` become headers again. Neither trusts variables that a front server did not set: a request id or forwarded address comes only from a variable the program's own settings name.

## Light threads

A dynamic request runs as a light thread unless the configuration says something else. Site code stays ordinary synchronous PPL, with no `async` or `await`: a call that would block parks the request's light thread, and another one runs on the same OS thread. A controller that turns out not to suit light threads moves to `thread` mode by itself.

- **The model** is that of Go and of Java's virtual threads. A request has a stack of its own, on a few OS threads called carriers, one for each core that the group's `cpu` allows. The carriers watch the routers' links and start a request's light thread themselves, so a request does not pass from one thread of the worker to another.
- **The runtime** (spec 11.10) parks a light thread in `std.net`, `time.sleep`, `lock`, channels, `select` and `wait`. Calls that wait and have no ready signal, such as files and the look-up of names, run on helper threads, and the light thread goes on when the answer is there. SQLite runs on the carrier, since a query on an index is shorter than the way to a helper; a long query holds its carrier.
- **Site libraries** export `ppl_site_light` (`ppl_site.h`). One without it runs its requests in `thread` mode.
- **Stacks** are fixed: `light.stack` (256 KB) of address space each, with a guard page, of which the kernel uses only the pages that are touched.
- **Carriers share work:** one without work takes light threads that have not run yet from the line of another. One that has started stays where it is, since the runtime keeps values for each OS thread.

**Endless loops.** No compiler can prove that every loop ends, so:

- **Safe points:** there is a check at every turn of a loop, and at the start of every function that calls another function of the program, in every program with threads, which site libraries are. On a loop that does nothing but call a small function this is about 11% of the instructions.
- **The watchdog** sets a carrier's flag when its light thread has run for `light.slice` (10 ms) without waiting; at the next safe point the light thread gives way to others.
- **A request that computes past `request_time`** is ended at its next safe point: the client gets 504, the group's error log gets a line, and the worker stays. With a `lock` held it counts as a panic. In `thread` and `pool` mode the worker drains.
- **A panic** ends its request with 500 and replaces the worker, as in every mode.

**When a controller leaves light mode.** The worker tells its router of every slice that a light request used up, and the router knows of every panic; it counts both for the request's controller, which it names by its vhost and the pattern of its route.

- A request counts once, when it has computed for `fallback.time` (20 ms) without waiting. The time is counted in whole slices. Time spent parked does not count, and answers of 4xx and 5xx that the site gives itself do not either.
- Past `fallback.overruns` such requests in a minute (10), or `fallback.panics` panics in ten minutes (3), the controller's requests run in `thread` mode.
- The supervisor keeps the marks, tells every router, and writes them to `modes.json` in the build store, so they hold after a start of ocak. A new build of the site clears them, and so does `ocakctl route reset <vhost> [controller]`.
- A route block with `pin: on` keeps its mode, whatever its controller does.
- Each move is a line in the group's error log, and `stats` names the controllers that moved and why. Each router counts for itself, so with several a controller may use up a few more slices before it moves.

## Validation of what a request sends

- **The types are the rules.** A parameter of a controller has a type with a rule (spec 3.12), such as `types.email`, a type of the site with `@rule.length`, `@rule.range` or `@rule.check`, or a record of such types. The compiler writes the tests into the site library. The same types serve in the rest of the program, for JSON and for queries, so there is one set of rules and no second way to write them.
- **A value that breaks a rule** answers `400` with the name of the field and what is wrong with it. A parameter of type `!T` takes the error instead, and the method runs.
- **Missing and empty values** follow the types: `T` has to be there, `?T` may be missing or empty and is `null` then, and `??T` tells "not sent" from "cleared".
- **What is not about one value,** such as a scan for viruses or whether the visitor may call, is an attribute with a `before` (above). Those run before the parameters are read.
- The tests run in the worker, not in the router, because a pattern or a function of a rule is written by the site: a slow one must be able to hurt only its own site.

```
@rule.length(1, 80) type product_name = string;

resource product extends shop_controller {
    const string route = '/products/{id}';

    @needs(role: "editor")
    fn patch(int id, ??product_name name, ??float price, !string description): !http.response { … }
}
```

**Later:** the same types and the list of routes can give an OpenAPI description of the site.

## Proxies in front of ocak

Cloudflare, Azure Front Door, Azure Application Gateway and others connect to ocak in the place of the visitors. Without more, every visitor has the proxy's address: `connections.per_ip` and `websockets.per_ip` then count thousands of people as one, and logs, `req.remote_address` and PHP's `REMOTE_ADDR` name the wrong one.

```
// in ocak.conf
proxies cloudflare {
    addresses_file: /etc/ocak/cloudflare.txt
    client_header: cf-connecting-ip
}
proxies azure {
    addresses { 10.1.0.0/16 }
    client_header: x-forwarded-for
}
```

- **Who is believed:** the header counts only on a connection from one of the addresses. From anyone else it is a header like any other, since a visitor can send whatever they like.
- **The addresses are the administrator's:** in the block, or in a file with one address or network in each line, `#` for a remark. ocak never fetches or changes them; a reload reads the file again. A network that holds every address, such as `0.0.0.0/0`, is an error.
- **`client_header`:** `x-forwarded-for` has several addresses. It is read from its end, over those that are proxies themselves, to the first that is not; what stands before it can be forged. Any other header has one address. An address may have a port, as Application Gateway writes it, and `[…]` around IPv6. When the header is missing or is no address, the request is answered as from the proxy itself, and a line in `router.log` says so, once in a minute.
- **The scheme:** `x-forwarded-proto: https` from a proxy makes the request one of HTTPS for the site and for gateways. `http` does not make an HTTPS connection less.
- **Where the visitor's address counts:** the rates, `websockets.per_ip`, the access log (which also has `proxy`, the address that connected), `req.remote_address`, `REMOTE_ADDR`. `connections.per_ip` counts connections, and so leaves proxies out.
- **Each request has its own,** because a proxy sends the requests of many visitors over one connection.
- **An address is not the whole proof:** everyone can let their own account at Cloudflare or Front Door point to this server, and then comes from the same addresses. A vhost can ask for more with `require_header { x-azure-fdid: <the id> }`, a header that only its own proxy sends; without it the answer is 403. The value is a secret and is not in the logs.

## Rates

How often one address may ask. Too often is answered by the router with `429` and `Retry-After`, before the site or a gateway hears of it.

```
vhost {
    name: abc.com
    rate { per_minute: 600  burst: 100 }
    route "*.php" { rate { per_minute: 120 } }
}
```

- **`rate { per_minute, per_hour, burst }`** in a vhost is for all its dynamic requests together; in a route block for those of its pattern, apart from the others. There is none unless it is set. Static files are not counted: one page asks for fifty of them.
- **A method with `@http.rate`** (spec 19.12) has a count of its own and the number that it says, whether that is more or less than the vhost's.
- **`rate_max { per_minute }`** of a group is the most that a hint can ask for.
- **Networks** that may ask more often, such as a school whose students share an address, are the administrator's:

```
// in ocak.conf
network campus {
    addresses { 193.140.0.0/16, 10.0.0.0/8 }
    rate: x20
}
network office {
    addresses { 198.51.100.7 }
    rate: unlimited
}
```

  `x20` multiplies every rate, also those of hints. A limit of the site's own, as `http.limiter`, stays: it counts accounts and not addresses.
- **The counts** are in memory that all routers share, so four routers do not make four times the rate. They are token buckets: `burst` at once, and then as many as the rate fills again. When the table is full, the oldest entry goes.
- The same memory has the counts of `http.limiter`, for each group apart.
- `ocakctl rates <group>` lists the addresses that were refused in the last hour: how often, when last, and by which rate.

## Answers the router keeps

An answer of a method with `@http.cached` (spec 19.12) stays in the router and is given to the next visitors, from the same place as the static cache. `answer_cache` of a group is how much there may be (32 MB), 0 for none; an answer above 1 MB is not kept. When an answer has run out, the next request goes to the site and the others get the old one meanwhile, for at most 10 seconds. A kept answer has `age`, answers HEAD and `if-none-match`, counts for no rate, and has the lane `kept` in the access log. `http.forget` reaches every router. Gateways are not kept.

## Tasks

The classes of a site that implement `http.task` (spec 19.12) run in a process of their own for each group, which loads the same libraries, under the same isolation as a worker.

- **The supervisor** keeps the times. It starts the process when a task is due and ends it when none has run for a minute. When a task last ran is in the build store (`<site>/tasks.json`), so what was missed is known after a start of ocak. It looks twice a second, so a task may begin half a second late.
- **`tasks { max, time, memory }`** of a group: how many tasks run at once (2), how long one may take (10 minutes) and the memory of the process (512 MB, a cgroup of its own inside the group's). One that takes longer gets `cancelled` at its next waiting call, as a request does, and a minute later the process is ended.
- **A deployment** waits for running tasks up to `drain_time`. The tasks of the new build begin once it is live.
- `ocakctl tasks [<group>]` lists them with their last and next time and the last error; `ocakctl task run <group> <name>` runs one now, or once more when it is running.
- PHP and CGI sites go on using cron.

## Mail

Sites send mail with `mail.send` (spec 19.38). ocak checks it, sends it no faster than is good, and gives it to the mail server that the administrator names. ocak is no mail server: it listens on no port for mail, and does not deliver to the servers of the recipients itself. A mail server of our own may become a project by itself.

```
// in ocak.conf
mail_relay {
    address: 127.0.0.1:25
    warn_to: admin@abc.com
}
defaults {
    mail { per_minute: 20  per_hour: 100  max_waiting: 1000 }
}
```

- **The relay,** the mail server that gets everything, is `address` of `mail_relay`. `tls` says how the way there is kept from others: `starttls`, `tls` or `none`. With `auto`, the default, it is `none` for a server on this computer and `starttls` for any other, whose certificate is checked. `user` and `password_file` sign in there. Without `mail_relay` there is no mail, and `mail.send` is an error.
- **The folder:** `mail/new` in the group's directory. A message is a file whose name ends in `.mail`: a line of JSON, `{"from": "a@abc.com", "to": ["b@else.com"]}`, and then the message as it is sent. It is written beside its place and moved in, so no half message is ever read.
- **Programs that know `sendmail`,** such as PHP, send with `ocak sendmail <folder> [-t] [-i] [-f <address>] [<address>…]`, where the folder is the `mail` of the group as the program sees it. For PHP: `sendmail_path = "/usr/local/bin/ocak sendmail /web/abc/mail -t -i"`.
- **Who reads it:** the supervisor sees that something came, or looks every 30 seconds, and starts `ocak mail`, one short run for a group. It starts a helper that becomes the group's user, takes the messages out of the folder and gives them over a pipe; then it becomes the user of the routers, and only after that reads a message. So root opens nothing that a user wrote. What waits is in `mail/<group>` of `spool_dir`, and is there after a start of ocak.
- **The sender:** the address given to the relay, and those in the lines `From:` and `Sender:`, have to be of a domain of the group: the `name` or an alias of one of its vhosts, where a leading `www.` is left out, or one in `senders { … }` of the group, which the administrator writes. All vhosts of a group count, because they are one user and a file does not say which of them wrote it. A domain above a vhost's does not count by itself: a customer at `one.host.com` is not to write as `host.com`.
- **What else is refused:** more than `max_recipients` addresses (50) or `max_size` (25 MB), several lines `From:`, and a line `Bcc:`. Ends of lines are made the same, so that none can end a message for the next server and not for this one. What is refused or fails goes to `mail/failed`, with the reason in a file beside it, and into the group's error log.
- **The rates** count recipients, not messages, for the group: 20 in a minute and 100 in an hour. What is above waits, in the order in which it came. A message with more recipients than a rate has goes when nothing else went in that time. The counts begin anew when ocak starts.
- **When the relay does not answer,** or says "later", it is tried again after 1, 5, 15 and 60 minutes and then every 3 hours, for two days (`keep_trying`). After that, or when it says "never", the message has failed.
- **A long queue:** from half of `max_waiting` on, ocak says so, and `warn_to` gets a mail from itself, once in 6 hours. What to do is the administrator's decision: a higher rate, or one of the commands below. At `max_waiting` no more are taken from the folder, and when as many are there, `mail.send` is an error.
- `ocakctl mail [<group>]` lists what waits, with the last answer of the relay, and the last 50 that failed. `ocakctl mail hold <group>` keeps everything back, `mail release <group>` lets it go and tries all at once, and `mail delete <group> <id or all>` takes messages away.
- When the mail process is killed in the moment in which the relay takes a message, that one may come twice.
- A site with a mail provider of its own uses `std.mail.smtp` and is not limited by any of this.

## Administration

The server is managed through two plain interfaces, so a GUI tool can come later without server changes: the config files, which the tool edits over SSH, and a monitoring Unix socket for status and commands.

### Editing the config safely

The GUI tool edits the file directly, and the server gives it three helpers so a bad or clashing edit never goes live:

1. The tool reads the group's file and remembers its SHA-256.
2. It writes the edited text next to it (`abc.conf.new`) over SFTP.
3. It runs `ocakctl config apply groups/abc.conf --expect-hash <sha256>`, which checks that the current file still has that hash (otherwise someone else changed it, and the tool must reload and merge), runs `check` on the new file, keeps the old one as `abc.conf.bak.<time>`, renames the new one into place, and reloads that group.

A person editing by hand runs `ocakctl check` and `ocakctl reload` the same way. Since the parser keeps comments and order (Configuration file above), hand-written comments survive the GUI's edits as long as the tool changes values in place. The simplest way for a C++ or curses tool to do that is to ask the server: `ocakctl config set groups/abc.conf user_group.abc.max_dynamic_requests 8` edits one value and leaves every other byte as it was.

The commands for tools, all also on the control socket. The edits take `--expect-hash`, check the whole configuration with the change, keep the old file, and reload:

| Command | What it does |
| --- | --- |
| `config files` | The main file and the files of the group folder |
| `config read <file>` | Its text, its SHA-256, and its items as a tree, each with its path and line |
| `config keys` | The key reference: for each kind of block its keys, with type, default, choices and whether a key is required or may repeat. `common` holds the keys that `group` and `defaults` share; a key without a default has `null` |
| `config set <file> <path> <value>` | Sets a value, or writes the setting if it is not there yet, with the blocks around it where those need no name. A list is its words with commas between them |
| `config add <file> <path> <text>` | Writes settings or blocks, given as a file has them, into the block at `path`; `""` is the file itself |
| `config remove <file> <path>` | Takes a setting or a block out |
| `config edit <file> <changes>` | Several of the three above, all or none, with one reload: a JSON array of `{"op": "set", "path": "...", "value": "..."}`, where `op` is `set`, `add` or `remove`. On the control socket the array is the field `edits` |
| `config create <file> <text>` | A new file in the group folder |
| `config replace` | The whole configuration at once, on the control socket only: `files` is an array of `{"path", "text", "expect_hash"}` with the main file and group files; every other file of the group folder goes. All or nothing, with a backup of each file that was there |
| `config delete <file>` | Takes a group's file away, kept as `<file>.bak.<time>`; its group stops |

With `--dry-run` (`"dry_run": true` on the socket) a change is checked but not made, and the answer holds the file's text `before` and `after`. Every answer says with `restart_needed` which changed settings a reload does not take (`listen`, the folders of ocak's data, `router_user`, `routers`, the control socket), and with `router_restarts` whether the change starts the router again, which ends its open connections: that is so when a group goes away. `missing` lists what the change still needs on the host: users, folders with their owner, and the compiler, as `{"kind": "user", "name": "..."}`. The change is made without them too, so a tool asks with `dry_run` first.

A path names a block by its label in brackets, or a vhost by its `name`: `user_group[abc].vhost[b.com].route[/admin/*].request_mode`. The name may be left out where there is only one such block, and the older `user_group.abc.memory` still works. With several vhosts, a path that names none is an error; it used to change the first one.

### The monitoring socket

`/run/ocak/control.sock`, speaking JSON, one object per line, as the DSL plugin protocol does (section 14.7). The first message from the server is `{"hello": "ocak", "protocol": 1, "version": "..."}`; both sides ignore fields they do not know.

| Command | Answer | Who |
| --- | --- | --- |
| `status` | Uptime, version, router and worker states, totals | admin group, root |
| `mail [group]` | What waits and what failed (Mail) | admin group, root |
| `mail hold`, `mail release`, `mail delete` | Done or an error | root |
| `tasks [group]` | The tasks with their times and last errors (Tasks) | admin group, root |
| `task run <group>` | Runs one now | root |
| `rates <group>` | Addresses that were refused for asking too often (Rates) | admin group, root |
| `groups`, `group <name>` | Per group: worker pid, lane counts, queue length, memory and CPU from the cgroup, bandwidth used, current build per vhost | admin group, root |
| `requests <group>` | Requests in flight: path, start time, lane, thread | admin group, root |
| `stats <group> <period>` | Requests, status codes, bytes, latency percentiles | admin group, root |
| `config files`, `config read`, `config keys`, `config dump` | The configuration files, the key reference, and the effective configuration | admin group, root |
| `config set`, `config add`, `config remove`, `config edit`, `config create`, `config delete`, `config apply` | The new hash and the backup's name, or an error | root |
| `builds <group>` and `build_log <id>` | Build history and logs | admin group, root |
| `watch` | A stream of events: worker restarts, panics, deploys, config reloads | admin group, root |
| `reload [group]`, `drain <group>`, `restart <group>` | Done or an error | root |
| `stop` | Done; then ocak stops as on SIGTERM: the routers take no new connections, the workers drain, and the supervisor ends | root |
| `deploy`, `upload`, `rollback` | Done or an error | root |

The server learns who is asking from the socket itself (`SO_PEERCRED`): root may do everything, members of the `ocak-admin` group may only read. A later version can give each OS user a read-only view of their own group.

### Reaching it over SSH

The GUI connects with SSH and runs `ocakctl --stdio`, which joins its standard input and output to the socket. This works through any SSH setup, including ones that turn off socket forwarding. SSH forwarding of the socket itself (`ssh -L /tmp/local.sock:/run/ocak/control.sock`) works too where it is allowed.

### The GUI tool

The tool is `ocak-conf/`, written in PPL with std.ui (spec 19.15): a program with a window of its own on the admin's computer, which reaches ocak through `ocakctl --stdio`, over SSH or on the same host. It shows the traffic, the groups, the events and the configuration files; it also adds and removes sites and changes the settings of groups and sites, with the `config` commands; its forms are made from `config keys`, which has a line about each key for them. A site in the configuration that has no build yet serves the files of its `static_root` and answers 503 for every other path until its first upload is built; the other sites of its group run on. A site with code serves files too: the app's routes come first, and a GET or HEAD that no route takes goes to `static_root`, where the `public/` of each build is put and other files may stand beside it. Given the path of an ocak that has no `ocak.conf`, it opens a wizard that writes one, with the file of a first group, after `ocak check` has tried them. A pane at its left keeps a list of servers, each with its SSH user, port, password or key, and shows the one chosen. Its Configuration page names the folders of `ocak.conf` and of the control socket, and its overview stops ocak with the `stop` command and starts an ocak of the same computer with `ocak serve`.

Its window never waits for ocak: one thread keeps the connection and sends what it learns on a channel, another does what takes longer (a check, an upload), and both wake the window, which shows their answers. Since everything goes through `ocakctl --stdio` and the `config` commands, the tool needs no parser of its own.

## Other features

These round out a hosting server. Automatic HTTPS, reloads without dropped connections, logs and statistics are built (statistics without latencies); the PHP backend is not.

- **Automatic HTTPS.** `tls: auto` on a vhost gets a Let's Encrypt certificate through the ACME HTTP-01 challenge, which the router answers itself, and renews it 30 days before it runs out. Keys stay readable only by the router's user. TLS itself comes from OpenSSL through an internal C module, since PPL has no TLS of its own. The same module is under the TLS client of the standard library.
- **Reload without dropped connections.** The supervisor keeps the listening sockets. On a reload or a server update it starts a new router with the same sockets, and the old router stops accepting and finishes its open connections. Workers are replaced by drain, as in Redeploy. The same sockets let the supervisor start a new router at once after a crash (Panics in the router). Every process of ocak drains on SIGTERM through `process.on_stop`.
- **Logs.** Per group, outside the chroot and readable by the user through a read-only bind mount: an access log (one JSON object per request: time, vhost, method, path, status, bytes, duration, lane, and for gateways the handler and script) and an error log (errors returned by `handle`, panics with stack traces, timeouts, build failures, what CGI scripts and FastCGI backends write on standard error). Rotated daily, kept `logs.keep` (14 days by default). `std.log` (section 19.13) writes to the error log from site code. Logs are outside the user's disk quota, so they have caps of their own: at most `logs.per_day` bytes per group per day, past which the day's further lines are dropped and one line says how many; no line longer than `logs.line`; control characters and bytes that are not UTF-8 written escaped, so no text can make a line of its own. The caps hold for `std.log`, panic traces and gateways alike; the daemon passes them to `std.log`.
- **The router's own log.** A request that is refused before its vhost is known belongs to no group: a head that cannot be read (400, 431, 408) or a `Host` that is no vhost here (421). Each leaves one JSON line in `router.log` in `log_dir`, the admin's alone: time, the client's address, status, the reason, and the start of its first line (at most 200 bytes, escaped). At most 50 MB a day, past which lines are dropped and counted; it turns with the day and is kept 14 days.
- **Statistics.** Counters per group, vhost and route (requests, errors, panics, timeouts, and any route that has fallen back to another mode) kept by the router in shared memory, read by `stats` on the control socket, so measuring costs no messages.
- **During development,** pide runs a site with a small server of its own (`spec/ide.md`, Web projects), which loads the site library as ocak's worker does. There is no `pplc serve`, so that the compiler has no server in it.
- **A PHP backend later.** Section 15.6 plans PHP output. Because ocak reaches every controller through one generated dispatch function and the route table, the PHP backend can emit a small `index.php` that builds the request from PHP's globals and calls the same dispatch, as section 19.16 intended.

## Building and starting it

    cd ocak && pplc -c . --release -o ocak
    ocak check -c /etc/ocak/ocak.conf     # prints file:line:col: problem
    ocak serve -c /etc/ocak/ocak.conf

Under the name `ocakctl`, or as `ocak ctl`, the same program is the command line of the control socket.

## How the parts work

**Site libraries and pages**

- Before its root changes, a worker loads the system libraries that a site may need (`ocak_preload_libs` in `ocak/sys/isolate.inc.c`). A standard module that links another C library needs a line there.
- `GET`, `POST`, `HEADER`, `COOKIE` and `SERVER` of a page are `http.page_values` records, and `FILES` is `http.page_files`; they read the request of the thread. `http.current()` gives the whole request.
- The statements of a page are put into a function on the same lines, so messages keep their lines; functions and types of a page stand before its first statement.
- `ppl_site_abi` and `ppl_site_info` do not start the library, so a host reads them before it sets the panic hook.
- A site never gives the path of an `http.upload`: only the server sets it. `max_body` bounds a form with its files.

**Processes and their links**

- One program takes every role: `ocak serve` and `ocak check`, and those that only the supervisor starts, such as `router`, `worker`, `deploy`, `tasks` and `mail`. `ocakctl` is the same program.
- A link is a channel of `std.os.unix`: one record for each message, with its descriptors, so several threads may send. A message above 64 KB travels in a sealed memory file.
- A router that starts again gets new workers, since the regions belong to the worker that maps them, and the requests in them are gone. With several routers all start again when one ends.
- While a group's worker starts, its router holds new requests, up to `queue.length` and `max_dynamic_requests` of them for at most `queue.wait`.
- `SIGHUP` reads the configuration again and gives each group a new worker, while the old one drains. A configuration with problems changes nothing. Groups that are removed or reordered need a new router too.
- Started as another user than root, ocak runs every process as that user, without isolation and without builds, and says so. This is for trying it.

**Requests and answers**

- An answer that does not read the request's body (a static file, 404, 405, 421) closes the connection after it. A refused body is read for up to 2 seconds or 4 MB first, so that the client gets the answer.
- Streams count under `streams.max`, and not as running requests. One that sends nothing for `streams.idle`, or runs past `streams.max_time`, is cut. A client that takes nothing of an answer for 60 seconds is closed.
- A stream that fails after its head is cut without its last chunk.
- Request lines and headers are UTF-8 only (400 otherwise, with the reason), a target written as a whole address is refused, and `if-match` and `if-unmodified-since` are not applied to static files. A body is read in the charset that its `Content-Type` names (spec 19.14).

**Isolation**

- `dev`, `etc` and `tmp` in the group's directory, and `.ocak` for its builds, are mount points that the supervisor makes, owned by root. A worker mounts on each only after it has opened it without following a link and seen that root owns it.
- The seccomp filter refuses a list of calls (programs, tracing, mounts, namespaces, modules, `listen`, keys, `bpf`, `io_uring_setup` and others, and any other architecture) instead of allowing a list, which would have to follow every change of the C library.
- The cgroup of a group is `groups/<group>` in that of the service, when systemd leaves that to ocak (`Delegate=yes`, as in `ocak.service`), with ocak's own processes beside it in `supervisor`; started in another way, it is `ocak/<group>` at the top. It has parts for the worker, the scripts and the tasks. Where a host has only the v1 hierarchies, the same limits go there; with neither, the supervisor says once that they are not applied.
- Bandwidth is a token bucket of a second's worth for the group and for the connection; what may be sent is the smaller of the two.

**Logs**

- A line past `logs.line` and the lines past `logs.per_day` are dropped, and the first line of the next day counts them. At the turn of the day (UTC), and on `SIGUSR1`, the logs are renamed with their date, and files older than `logs.keep` go.
- The access log has the files that the static cache answered with at most a second's delay.

**CGI**

- The launcher sees the folders of `cgi.system_mounts` (`/usr`, `/lib`, `/lib64`, `/bin`) read-only, and `/etc/alternatives`. It opens each folder on the way to a script without following links, checks that others cannot write it, and checks the script as suexec does; else the answer is 403 and the error log says why.
- A script gets its body on descriptor 0, pipes on 1 and 2, and nothing else. What is left of its session when it ends is killed.

**WebSockets**

- An event is a request slot with the request that opened the socket, its id, its `ws.data` and the message. It counts against `max_handlers`, and takes a free slot of the worker; one that finds none waits with its socket.
- `http.publish` from a request goes out with its answer, and gives 0, since the worker cannot tell how many sockets it reaches.

**The control socket**

- Commands are JSON objects: `{"id": 1, "command": "group", "name": "abc"}`. The answer is `{"id": 1, "ok": true, ...}` or `{"id": 1, "ok": false, "error": "..."}`, and an event of `watch` is `{"event": "reload", "time": "...", "text": "..."}`. The user that ocak runs as counts as root.
- `drain <group>` gives the group a new worker and lets the old one finish; `restart <group>` ends the worker at once.
- `stats <group> <period>` is the difference to a sample of that time ago; there is one every 10 seconds, for an hour.
- `config apply` needs `--expect-hash`, and `config set` takes it. Both check the whole configuration with the change before they make it.

**TLS**

- The supervisor reads certificates and keys as root and sends them to the router, which never reads a key file. The router picks one by the name that the client sends; the first is for the others.
- `ocak acme` is a process of its own, at the start and every 12 hours. Keys are P-256, and the account's key stays in `state_dir`.

**Builds**

- A build runs in `<build_store>/.work/<group>-…`, as the build user, with the compiler, the system's folders and the deploy folder read-only, a network namespace of its own, and limits of memory, time, processes and file size from `compile`.
- An upload has to be a regular file of the group's user that others can read, and is opened without following a link. An archive has stored and deflated entries only; Zip64 and encryption are refused.
- `deploy/logs/<time>-<number>-<vhost>.log` says how a build went, `….start.log` with the same number whether the site started, and `….wait.log` when a build over `builds_per_hour` comes.
- `ocakctl deploy` reads the admin's archive as root.

**Speed**

- `cpu` decides the most: a group has half the host's cores unless it says otherwise. A site that has the machine to itself gets all of them.
- `pool` and `light` answer more requests than `thread`, which starts a thread for each.
- `sqlite.reuse(path)` keeps connections, with their prepared statements, for later requests.

**Not built**

- `process` mode, which runs as `thread`; the panic boundary around the router's parsers; `input_buffer` and `output_buffer` (a body over 96 KB is a file in the spool).
- For gateways: `keep_conn`, `connections` and `idle_connections`, `connect_time` and `send_time` apart from `header_time`, the busy queue for scripts, `REDIRECT_URL`.
- Redirecting HTTP to HTTPS, OCSP stapling, HTTP/2, other challenges than HTTP-01, wildcard certificates.
- A limit on what a socket keeps in `ws.data`; a request mode for WebSocket events; compression.
- Latencies in `stats`; a cgroup and a disk quota for a build; building every site anew after an update that changes the boundary; a view of their own group for each user.
- Later perhaps: a pool of connections in `std.sql`, an OpenAPI description of a site, kernel TLS.
