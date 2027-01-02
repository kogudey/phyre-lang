#!/usr/bin/env python3
"""A small FastCGI backend for tests/ocak.rs, in the Responder role.

Usage: fcgi_backend.py SOCKET

It listens on the Unix socket SOCKET and answers one request on each
connection, by the script's name (the end of SCRIPT_FILENAME):

- vars.php: the variables it got, one `NAME=value` a line, sorted, and
  the body's length and the sum of its bytes;
- big.php: 3 MB of text, in records of 8 KB;
- stream.php: a head with `X-Accel-Buffering: no` and three lines;
- err.php: a line on standard error, then an answer;
- moved.php: a local redirect to /app/;
- bad.php: a head without its empty line;
- busy.php: FCGI_END_REQUEST with FCGI_OVERLOADED;
- anything else: 404 from the backend, with the script's name.
"""
import os
import socket
import sys
import threading


def record(kind, content, rid=1):
    out = b""
    while True:
        part, content = content[:65535], content[65535:]
        pad = (8 - len(part) % 8) % 8
        out += bytes([1, kind, rid >> 8, rid & 255, len(part) >> 8, len(part) & 255, pad, 0]) + part + b"\0" * pad
        if not content:
            return out


def end(conn, app=0, proto=0):
    conn.sendall(record(3, app.to_bytes(4, "big") + bytes([proto, 0, 0, 0])))


def read_records(conn):
    held = b""
    params = b""
    stdin = b""
    while True:
        data = conn.recv(65536)
        if not data:
            return None, None
        held += data
        while len(held) >= 8:
            length = (held[4] << 8) | held[5]
            pad = held[6]
            if len(held) < 8 + length + pad:
                break
            kind = held[1]
            content = held[8:8 + length]
            held = held[8 + length + pad:]
            if kind == 4:
                params += content
            elif kind == 5:
                if not content:
                    return params, stdin
                stdin += content


def pairs(data):
    out = {}
    at = 0

    def length():
        nonlocal at
        if data[at] < 128:
            at += 1
            return data[at - 1]
        n = int.from_bytes(data[at:at + 4], "big") & 0x7FFFFFFF
        at += 4
        return n

    while at < len(data):
        n = length()
        v = length()
        out[data[at:at + n].decode()] = data[at + n:at + n + v].decode()
        at += n + v
    return out


def serve(conn):
    try:
        raw, body = read_records(conn)
        if raw is None:
            return
        env = pairs(raw)
        script = os.path.basename(env.get("SCRIPT_FILENAME", ""))
        out = lambda data: conn.sendall(record(6, data))
        if script == "vars.php":
            text = "".join("%s=%s\n" % (k, env[k]) for k in sorted(env))
            text += "body %d %d\n" % (len(body), sum(body))
            out(b"Content-Type: text/plain\r\nX-From: backend\r\n\r\n" + text.encode())
        elif script == "big.php":
            out(b"Content-Type: text/plain\r\n\r\n")
            chunk = b"0123456789abcdef" * 512
            for _ in range(3 * 1024 * 1024 // len(chunk)):
                out(chunk)
        elif script == "stream.php":
            out(b"Content-Type: text/plain\r\nX-Accel-Buffering: no\r\n\r\n")
            for i in range(3):
                out(b"line %d\n" % i)
        elif script == "err.php":
            conn.sendall(record(7, b"something went wrong\x07here\n"))
            out(b"Status: 500 Oops\r\nContent-Type: text/plain\r\n\r\nfailed\n")
        elif script == "moved.php":
            out(b"Location: /app/\r\n\r\n")
        elif script == "bad.php":
            out(b"Content-Type: text/plain\r\nno end of head")
        elif script == "busy.php":
            end(conn, 0, 2)
            return
        else:
            out(b"Status: 404 Not Found\r\nContent-Type: text/plain\r\n\r\nno such script: " + script.encode() + b"\n")
        conn.sendall(record(6, b""))
        end(conn)
    except (BrokenPipeError, ConnectionResetError):
        pass
    finally:
        conn.close()


def main():
    path = sys.argv[1]
    try:
        os.unlink(path)
    except FileNotFoundError:
        pass
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.bind(path)
    os.chmod(path, 0o666)
    s.listen(64)
    print("ready", flush=True)
    while True:
        conn, _ = s.accept()
        threading.Thread(target=serve, args=(conn,), daemon=True).start()


if __name__ == "__main__":
    main()
