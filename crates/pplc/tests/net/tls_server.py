#!/usr/bin/env python3
"""HTTPS for the test of std.tls and std.http.client: makes a CA and a
certificate for `localhost` in DIR (DIR/ca.pem), listens on 127.0.0.1, and
writes its port to DIR/port. Answers /length with a content-length,
/chunked in chunks, and /echo with the method, a header and the body."""
import datetime, http.server, os, ssl, sys
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.x509.oid import NameOID

D = sys.argv[1]
now = datetime.datetime.now(datetime.timezone.utc)
key = ec.generate_private_key(ec.SECP256R1())
ca_name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "net test CA")])
ca = (x509.CertificateBuilder().subject_name(ca_name).issuer_name(ca_name).public_key(key.public_key()).serial_number(1)
      .not_valid_before(now - datetime.timedelta(days=1)).not_valid_after(now + datetime.timedelta(days=2))
      .add_extension(x509.BasicConstraints(ca=True, path_length=None), critical=True).sign(key, hashes.SHA256()))
leaf_key = ec.generate_private_key(ec.SECP256R1())
leaf = (x509.CertificateBuilder().subject_name(x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "localhost")])).issuer_name(ca_name)
        .public_key(leaf_key.public_key()).serial_number(2).not_valid_before(now - datetime.timedelta(days=1))
        .not_valid_after(now + datetime.timedelta(days=2)).add_extension(x509.SubjectAlternativeName([x509.DNSName("localhost")]), critical=False)
        .sign(key, hashes.SHA256()))
open(os.path.join(D, "ca.pem"), "wb").write(ca.public_bytes(serialization.Encoding.PEM))
open(os.path.join(D, "leaf.pem"), "wb").write(leaf.public_bytes(serialization.Encoding.PEM))
open(os.path.join(D, "leaf.key"), "wb").write(leaf_key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))


class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def reply(self, body, chunked=False, status=200):
        self.send_response(status)
        if chunked:
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            for i in range(0, len(body), 1000):
                part = body[i:i + 1000]
                self.wfile.write(b"%x;ext=1\r\n%s\r\n" % (len(part), part))
            self.wfile.write(b"0\r\nX-Trailer: 1\r\n\r\n")
        else:
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    def do_GET(self):
        big = bytes((i * 7) % 251 for i in range(300000))
        if self.path == "/length":
            self.reply(big)
        elif self.path == "/chunked":
            self.reply(big, chunked=True)
        else:
            self.reply(b"not here", status=404)

    def do_POST(self):
        n = int(self.headers.get("content-length", "0"))
        b = self.rfile.read(n)
        self.reply(("%s %s %s %s" % (self.command, self.path, self.headers.get("x-test"), b.decode())).encode())

    def log_message(self, *a):
        pass


srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(os.path.join(D, "leaf.pem"), os.path.join(D, "leaf.key"))
srv.socket = ctx.wrap_socket(srv.socket, server_side=True)
open(os.path.join(D, "port.tmp"), "w").write(str(srv.server_port))
os.rename(os.path.join(D, "port.tmp"), os.path.join(D, "port"))
srv.serve_forever()
