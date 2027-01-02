#!/usr/bin/env python3
"""Feeds changed and random requests to the request reader of std.http.

Usage: tools/fuzz-http.py PROGRAM [--seconds N] [--seed N] [--form | --cgi | --fastcgi | --websocket | --slots | --conf | --frames]

PROGRAM is crates/pplc/tests/http/fuzz.ppl, built with pplc. Each round
makes 2000 cases from a list of requests by changing, cutting, joining and
repeating their bytes, and gives them to PROGRAM. A round fails when
PROGRAM does not end with exit code 0 within 60 seconds: that is a panic,
a memory fault, a wait that does not end, or two ways of reading one case
that do not agree. The cases of a failed round are kept in a file whose
name is printed.

With --form the cases are multipart/form-data bodies, for the reader of
forms; its temporary files go to a folder that is made for the run and
removed at its end.

With --cgi the cases are the answers of CGI programs, for the reader of
their heads (http.read_gateway_head); some are read as NPH answers.

With --fastcgi the cases are FastCGI records, for the reader of records
and of their parameters (std.http.fastcgi).

With --websocket the cases are WebSocket frames, for the reader of frames
and the assembler of messages (std.http.websocket); some are read as a
client reads them, without masks.

With --slots the cases are response slots as an ocak worker leaves them,
for the router's slot reader; with --frames they are WebSocket frames for
the router's frame reader; with --conf they are ocak configuration
files, for its parser and checker. PROGRAM is then ocak itself, which is
run as `ocak fuzz slots` or `ocak fuzz conf`.

Exit code: 0 nothing found, 1 a round failed, 2 wrong usage or PROGRAM
cannot be run.
"""
import argparse
import os
import random
import subprocess
import sys
import tempfile
import time

CASES = 2000

SEEDS = [
    b"GET / HTTP/1.1\r\nHost: h\r\n\r\n",
    b"GET /a/b?x=1&y=%20 HTTP/1.1\r\nHost: example\r\nAccept: */*\r\nCookie: a=b; c=d\r\n\r\n",
    b"POST /in HTTP/1.1\r\nHost: h\r\nContent-Length: 5\r\n\r\nhello",
    b"POST /c HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n5;x=1\r\nhello\r\nA\r\n0123456789\r\n0\r\nX-Sum: 1\r\n\r\n",
    b"GET /old HTTP/1.0\r\n\r\n",
    b"OPTIONS * HTTP/1.1\r\nHost: h\r\n\r\n",
    b"QUERY /search HTTP/1.1\r\nHost: h\r\nContent-Length: 3\r\nExpect: 100-continue\r\n\r\nq=1",
    b"PUT /caf%C3%A9 HTTP/1.1\r\nHost: h\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    b"POST / HTTP/1.1\r\nHost: h\r\nContent-Length: 5\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
    b"DELETE /x HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n",
]

FORM_SEEDS = [
    b'--b\r\nContent-Disposition: form-data; name="a"\r\n\r\none\r\n--b--\r\n',
    b'--b\r\nContent-Disposition: form-data; name="f"; filename="x.txt"\r\nContent-Type: text/plain\r\n\r\nfile text\r\n--b\r\n'
    b'Content-Disposition: form-data; name="t[]"\r\n\r\n1\r\n--b\r\nContent-Disposition: form-data; name="t[]"\r\n\r\n2\r\n--b--\r\n',
    b'preamble\r\n--b\r\ncontent-disposition: form-data; name="q\\"uote"; filename=""\r\n\r\n\r\n--b--\r\nepilogue',
    b'--b\r\nContent-Disposition: form-data; name="big"; filename="b"\r\n\r\n' + b'0123456789' * 400 + b'\r\n--b--',
]

CGI_SEEDS = [
    b"Content-Type: text/html\r\n\r\n<p>hi</p>",
    b"Status: 404 Not Found\nContent-Type: text/plain\nSet-Cookie: a=1\nSet-Cookie: b=2\n\nnone",
    b"Location: /other?x=1\r\n\r\n",
    b"Location: https://example.com/\r\nStatus: 301\r\n\r\n",
    b"Content-Type: text/event-stream\r\nX-Accel-Buffering: no\r\nContent-Length: 5\r\n\r\nhello",
    b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nraw",
    b"Status: 204\r\n\r\n",
]

CGI_WORDS = [
    b"\r\n", b"\n", b"\r", b" ", b"\t", b":", b"\x00", b"\xff", b"\x7f", b"Status: ", b"Status: 200\r\n",
    b"Status: 99\r\n", b"Location: ", b"Location: /x\r\n", b"//", b"Content-Length: ", b"Content-Type: a\r\n",
    b"X-Accel-Buffering: no\r\n", b"HTTP/1.1 ", b"HTTP/1.0 302 Found\r\n", b"99999999999999999999", b"-1",
    b"\r\n\r\n", b"\n\n", b"A" * 3000, b"X: y\r\n" * 30,
]

def fcgi(kind, rid, content, padding=None):
    if padding is None:
        padding = (8 - len(content) % 8) % 8
    return bytes([1, kind, rid >> 8, rid & 255, len(content) >> 8, len(content) & 255, padding, 0]) + content + b"\0" * padding


def fcgi_pairs(pairs):
    out = b""
    for name, value in pairs:
        for part in (name, value):
            out += bytes([len(part)]) if len(part) < 128 else (len(part) | 0x80000000).to_bytes(4, "big")
        out += name + value
    return out


FCGI_PARAMS = fcgi_pairs([(b"REQUEST_METHOD", b"GET"), (b"REQUEST_URI", b"/a?b=1"), (b"HTTP_HOST", b"h"), (b"N" * 130, b"v" * 300)])

FASTCGI_SEEDS = [
    fcgi(1, 1, b"\0\1\1\0\0\0\0\0") + fcgi(4, 1, FCGI_PARAMS) + fcgi(4, 1, b"") + fcgi(5, 1, b"hello") + fcgi(5, 1, b""),
    fcgi(9, 0, fcgi_pairs([(b"FCGI_MPXS_CONNS", b""), (b"FCGI_MAX_CONNS", b"")])),
    fcgi(6, 1, b"Status: 200\r\nContent-Type: text/plain\r\n\r\nok") + fcgi(7, 1, b"warning") + fcgi(3, 1, b"\0\0\0\0\0\0\0\0"),
    fcgi(2, 3, b"") + fcgi(99, 0, b"\0" * 8) + fcgi(8, 2, b"data", padding=0),
]

FASTCGI_WORDS = [
    b"\x01", b"\x00", b"\xff", b"\x80", b"\x7f\xff\xff\xff", b"\x80\x00\x00\x10", b"\x01\x04\x00\x01\x00\x10\x00\x00",
    b"\x01\x06\x00\x01\xff\xff\x00\x00", b"\x02", b"\x01\x0b", b"\x00" * 8, b"\xff" * 8, b"A" * 200,
]

def ws(op, payload, fin=True, mask=b"\x37\xfa\x21\x3d"):
    head = bytes([(0x80 if fin else 0) | op])
    bit = 0x80 if mask else 0
    n = len(payload)
    if n < 126:
        head += bytes([bit | n])
    elif n < 65536:
        head += bytes([bit | 126]) + n.to_bytes(2, "big")
    else:
        head += bytes([bit | 127]) + n.to_bytes(8, "big")
    if mask:
        payload = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        return head + mask + payload
    return head + payload


WEBSOCKET_SEEDS = [
    ws(1, b"Hello") + ws(2, b"\x00\x01\x02") + ws(8, b"\x03\xe8bye"),
    ws(1, b"Hel", fin=False) + ws(9, b"ping") + ws(0, b"lo"),
    ws(2, b"z" * 300) + ws(10, b"") + ws(8, b""),
    ws(1, "değer".encode()) + ws(1, b"x" * 1500, fin=False) + ws(0, b"y" * 1000),
    ws(1, b"Hello", mask=None) + ws(9, b"", mask=None),
]

WEBSOCKET_WORDS = [
    b"\x81", b"\x01", b"\x80", b"\x88", b"\x89", b"\x8a", b"\x82", b"\xc1", b"\x8f", b"\x7e", b"\x7f", b"\xfe", b"\xff",
    b"\x00\x7d", b"\xff\xff", b"\x80\x00\x00\x00\x00\x00\x00\x00", b"\x00\x00\x00\x00\x00\x01\x00\x00",
    b"\x03\xe8", b"\x03\xed", b"\xc3\x28", b"\x00" * 4, b"A" * 200,
]

def slot_record(tag, data):
    return tag.to_bytes(4, "little") + len(data).to_bytes(4, "little") + data + b"\0" * ((8 - len(data) % 8) % 8)


def slot(status, records, flags=0, offset=0, length=0, used=None):
    recs = b"".join(slot_record(t, d) for t, d in records)
    head = (7).to_bytes(8, "little") + status.to_bytes(4, "little") + flags.to_bytes(4, "little")
    head += (len(recs) if used is None else used).to_bytes(4, "little") + b"\0" * 4
    head += offset.to_bytes(8, "little") + length.to_bytes(8, "little")
    return head + b"\0" * (64 - len(head)) + recs


# Response slots: records 1 a header's name, 2 its value, 3 body, 4 a
# WebSocket action (ocak/proto.ppl).
SLOT_SEEDS = [
    slot(200, [(1, b"content-type"), (2, b"text/plain"), (3, b"hello")]),
    slot(404, []),
    slot(302, [(1, b"location"), (2, b"/x"), (1, b"set-cookie"), (2, b"a=b; Path=/"), (3, b"")]),
    slot(200, [(3, b"a" * 100), (3, b"b" * 7)]),
    slot(200, [(1, b"x-bad"), (2, b"a\r\nb: c")]),
    slot(200, [(4, b"\x01\x00\x00\x00\x03\x00\x00\x00abcdata")], flags=4),
    slot(200, [], flags=2, offset=5, length=10),
    slot(500, [(1, b"x")], used=4),
]

SLOT_WORDS = [b"\x01\x00\x00\x00", b"\x02\x00\x00\x00", b"\xff\xff\xff\xff", b"\x00\x00\x00\x80", b"content-length", b"\r\n", b":"]

CONF_SEEDS = [
    b"listen { http: 0.0.0.0:80  https: 0.0.0.0:443 }\nconnections { max: 20000  per_ip: 256 }\npool: on\nbuild_store: /var/lib/ocak/builds\n",
    b"defaults { max_dynamic_requests: 8  queue { length: 50  wait: 10s } }\n",
    b"""user_group abc {
    os_user: abc
    chroot: /path/web/abc
    max_dynamic_requests: 5            // more requests wait in the queue
    queue { length: 50  wait: 10s }
    bandwidth: 100mbit/s
    default_request_mode: thread
    request_time: 30s
    streams { max: 10  idle: 30s  max_time: 1h }
    memory: 2gb
    cpu: 200%
    logs { per_day: 200mb  line: 8kb  keep: 14 days }
    vhost {
        name: abc.com
        aliases { www.abc.com }
        tls: auto
        static_root: /sites/shop/public
        site: shop
        max_body: 10mb
        route "/checkout/*" { request_mode: process; }
    }
}
""",
    b"user_group x { os_user: x  chroot: /w/x  vhost { name: a.b  tls { cert: /c  key: /k }  route \"/f/*\" { handler: fastcgi php  script: /index.php } } }\n",
    b"/* a comment */ user_group \"q\" { websockets { max: 10  message: 1mb  idle: 5m } }\n",
]

CONF_WORDS = [b"{", b"}", b"\"", b"//", b"/*", b":", b";", b",", b"\n", b"user_group", b"vhost", b"route", b"10s", b"2gb", b"100mbit/s", b"200%", b"\\"]

FORM_WORDS = [
    b"\r\n", b"--b", b"\r\n--b", b"--b--", b"\r\n\r\n", b"--", b'"', b";", b"=", b"\\", b"\x00", b"\xff",
    b'Content-Disposition: form-data; name="x"', b'; filename="y"', b"Content-Type: ", b"-", b"\r", b"\n",
    b"A" * 9000, b"\r\n-", b"\r\n--", b"filename=", b"name=",
]

WORDS = [
    b"\r\n", b"\n", b"\r", b" ", b"\t", b":", b";", b"%", b"%00", b"%ff", b"0", b"-1", b"\x00", b"\xff",
    b"Content-Length: ", b"Transfer-Encoding: chunked\r\n", b"Host: h\r\n", b"HTTP/1.1", b"HTTP/1.0",
    b"99999999999999999999", b"ffffffffffffffff", b"7fffffffffffffff", b"chunked", b"GET ", b"POST ",
    b"\r\n\r\n", b"0\r\n\r\n", b"A" * 300, b"/" * 50, b"?", b"#", b"*", b",",
]


def changed(rng, data, seeds=None, words=None):
    """One case: a seed with a few changes."""
    seeds = seeds or SEEDS
    words = words or WORDS
    data = bytearray(data)
    for _ in range(rng.randint(1, 6)):
        kind = rng.randint(0, 7)
        at = rng.randint(0, len(data)) if data else 0
        if kind == 0 and data:
            data[rng.randrange(len(data))] = rng.randrange(256)
        elif kind == 1 and data:
            del data[at:at + rng.randint(1, 8)]
        elif kind == 2:
            data[at:at] = rng.choice(words)
        elif kind == 3 and data:
            end = rng.randint(at, len(data))
            data[at:at] = data[at:end]
        elif kind == 4:
            data += rng.choice(seeds)
        elif kind == 5 and data:
            del data[at:]
        elif kind == 6:
            data[at:at] = bytes(rng.randrange(256) for _ in range(rng.randint(1, 6)))
        elif data:
            other = rng.choice(seeds)
            cut = rng.randint(0, len(other))
            data[at:] = other[cut:]
    return bytes(data[:8000])


def one_round(rng, kind):
    seeds = {"form": FORM_SEEDS, "cgi": CGI_SEEDS, "fastcgi": FASTCGI_SEEDS, "websocket": WEBSOCKET_SEEDS, "slots": SLOT_SEEDS, "conf": CONF_SEEDS, "frames": WEBSOCKET_SEEDS}.get(kind, SEEDS)
    words = {"form": FORM_WORDS, "cgi": CGI_WORDS, "fastcgi": FASTCGI_WORDS, "websocket": WEBSOCKET_WORDS, "slots": SLOT_WORDS, "conf": CONF_WORDS, "frames": WEBSOCKET_WORDS}.get(kind, WORDS)
    out = bytearray()
    for _ in range(CASES):
        case = bytes([rng.randrange(256)]) + changed(rng, rng.choice(seeds), seeds, words)
        out += len(case).to_bytes(4, "little") + case
    return bytes(out)


def main():
    parser = argparse.ArgumentParser(description="Feeds changed requests to the request reader of std.http.")
    parser.add_argument("program")
    parser.add_argument("--seconds", type=int, default=60)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--form", action="store_true", help="feed forms to the reader of multipart/form-data")
    parser.add_argument("--cgi", action="store_true", help="feed answers of CGI programs to the reader of their heads")
    parser.add_argument("--fastcgi", action="store_true", help="feed FastCGI records to the reader of records and parameters")
    parser.add_argument("--websocket", action="store_true", help="feed WebSocket frames to the reader of frames and messages")
    parser.add_argument("--slots", action="store_true", help="feed response slots to ocak's slot reader (PROGRAM is ocak)")
    parser.add_argument("--conf", action="store_true", help="feed configuration files to ocak's parser (PROGRAM is ocak)")
    parser.add_argument("--frames", action="store_true", help="feed WebSocket frames to ocak's frame reader (PROGRAM is ocak)")
    args = parser.parse_args()
    if not os.access(args.program, os.X_OK):
        print("fuzz-http: cannot run %s" % args.program, file=sys.stderr)
        return 2
    rng = random.Random(args.seed)
    if args.form + args.cgi + args.fastcgi + args.websocket + args.slots + args.conf + args.frames > 1:
        print("fuzz-http: --form, --cgi, --fastcgi, --websocket, --slots, --conf and --frames cannot go together", file=sys.stderr)
        return 2
    args.kind = "form" if args.form else "cgi" if args.cgi else "fastcgi" if args.fastcgi else "websocket" if args.websocket else "slots" if args.slots else "conf" if args.conf else "frames" if args.frames else "http"
    if args.slots or args.conf or args.frames:
        return rounds_of(args, rng, [args.program, "fuzz", args.kind])
    if args.cgi or args.fastcgi or args.websocket:
        return rounds_of(args, rng, [args.program, args.kind])
    if not args.form:
        return rounds_of(args, rng, [args.program])
    with tempfile.TemporaryDirectory(prefix="fuzz-http-form-") as folder:
        found = rounds_of(args, rng, [args.program, "form", folder])
        left = os.listdir(folder)
        if found == 0 and left:
            print("FAILED: %d temporary files were left behind, such as %s" % (len(left), left[0]))
            return 1
        return found


def rounds_of(args, rng, command):
    started = time.monotonic()
    rounds = 0
    answers = {}
    while time.monotonic() - started < args.seconds:
        data = one_round(rng, args.kind)
        why = ""
        try:
            done = subprocess.run(command, input=data, capture_output=True, timeout=60)
            if done.returncode != 0:
                why = "exit code %d: %s%s" % (
                    done.returncode,
                    done.stdout[-300:].decode("utf-8", "replace"),
                    done.stderr[-300:].decode("utf-8", "replace"),
                )
            else:
                lines = done.stdout.decode("ascii").splitlines()
                if len(lines) != CASES:
                    why = "%d lines for %d cases" % (len(lines), CASES)
                for line in lines:
                    status = line.split()[1]
                    answers[status] = answers.get(status, 0) + 1
        except subprocess.TimeoutExpired:
            why = "no end within 60 seconds"
        if why:
            with tempfile.NamedTemporaryFile(prefix="fuzz-http-", suffix=".bin", delete=False) as keep:
                keep.write(data)
            print("FAILED in round %d (seed %d): %s" % (rounds + 1, args.seed, why))
            print("the cases of that round are in %s" % keep.name)
            return 1
        rounds += 1
    print("nothing found: %d rounds, %d cases, %d seconds, seed %d" % (rounds, rounds * CASES, int(time.monotonic() - started), args.seed))
    print("answers by status (0 is no refusal): " + ", ".join("%s: %d" % (k, answers[k]) for k in sorted(answers)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
