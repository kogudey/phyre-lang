#!/usr/bin/env python3
"""A small ACME certificate authority (RFC 8555) for ocak's tests: HTTPS
with its own CA, checks every JWS (ES256) and nonce, checks HTTP-01
challenges by asking ocak, and signs certificates with its CA.

Usage: acme_ca.py DIR. It writes DIR/ca.pem and, once it listens,
DIR/port. It reads ocak's HTTP port from DIR/ocak_port when it checks a
challenge (waiting for the file up to 20 seconds)."""
import base64, datetime, hashlib, http.client, http.server, json, os, ssl, sys, threading, time
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.asymmetric.utils import encode_dss_signature
from cryptography.x509.oid import NameOID

D = sys.argv[1]
now = datetime.datetime.now(datetime.timezone.utc)


def b64d(s):
    return base64.urlsafe_b64decode(s + "=" * (-len(s) % 4))


def b64e(b):
    return base64.urlsafe_b64encode(b).rstrip(b"=").decode()


ca_key = ec.generate_private_key(ec.SECP256R1())
ca_name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "ocak test CA")])
ca = (x509.CertificateBuilder().subject_name(ca_name).issuer_name(ca_name).public_key(ca_key.public_key())
      .serial_number(1).not_valid_before(now - datetime.timedelta(days=1)).not_valid_after(now + datetime.timedelta(days=30))
      .add_extension(x509.BasicConstraints(ca=True, path_length=None), critical=True).sign(ca_key, hashes.SHA256()))
ca_pem = ca.public_bytes(serialization.Encoding.PEM)
open(os.path.join(D, "ca.pem"), "wb").write(ca_pem)


def issue(pub, names, days):
    return (x509.CertificateBuilder().subject_name(x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, names[0])]))
            .issuer_name(ca_name).public_key(pub).serial_number(x509.random_serial_number())
            .not_valid_before(now - datetime.timedelta(days=1)).not_valid_after(now + datetime.timedelta(days=days))
            .add_extension(x509.SubjectAlternativeName([x509.DNSName(n) for n in names]), critical=False)
            .sign(ca_key, hashes.SHA256()))


tls_key = ec.generate_private_key(ec.SECP256R1())
tls_cert = issue(tls_key.public_key(), ["localhost"], 30)
open(os.path.join(D, "server.pem"), "wb").write(tls_cert.public_bytes(serialization.Encoding.PEM))
open(os.path.join(D, "server.key"), "wb").write(tls_key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))

state = {"nonces": set(), "accounts": {}, "orders": {}, "authz": {}, "certs": {}, "n": 0, "log": []}
lock = threading.Lock()


def new_id():
    state["n"] += 1
    return str(state["n"])


def thumbprint(jwk):
    return b64e(hashlib.sha256(json.dumps({k: jwk[k] for k in ("crv", "kty", "x", "y")}, separators=(",", ":"), sort_keys=True).encode()).digest())


def public_key(jwk):
    x = int.from_bytes(b64d(jwk["x"]), "big")
    y = int.from_bytes(b64d(jwk["y"]), "big")
    return ec.EllipticCurvePublicNumbers(x, y, ec.SECP256R1()).public_key()


class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def base(self):
        return "https://localhost:%d" % self.server.server_port

    def answer(self, status, body=None, location=None, ctype="application/json"):
        data = b"" if body is None else (body if isinstance(body, bytes) else json.dumps(body).encode())
        nonce = b64e(os.urandom(12))
        state["nonces"].add(nonce)
        self.send_response(status)
        self.send_header("Replay-Nonce", nonce)
        self.send_header("Content-Length", str(len(data)))
        if data:
            self.send_header("Content-Type", ctype)
        if location:
            self.send_header("Location", location)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(data)

    def problem(self, status, kind, detail):
        state["log"].append(detail)
        self.answer(status, {"type": "urn:ietf:params:acme:error:" + kind, "detail": detail}, ctype="application/problem+json")

    def do_HEAD(self):
        self.answer(200)

    def do_GET(self):
        if self.path == "/dir":
            b = self.base()
            self.answer(200, {"newNonce": b + "/nonce", "newAccount": b + "/account", "newOrder": b + "/order", "meta": {"termsOfService": b + "/terms"}})
        else:
            self.answer(405)

    def do_POST(self):
        with lock:
            self.post()

    def post(self):
        n = int(self.headers.get("content-length", "0"))
        body = json.loads(self.rfile.read(n))
        if self.headers.get("content-type") != "application/jose+json":
            return self.problem(415, "malformed", "not application/jose+json")
        prot = json.loads(b64d(body["protected"]))
        if prot.get("alg") != "ES256":
            return self.problem(400, "badSignatureAlgorithm", "not ES256")
        if prot.get("nonce") not in state["nonces"]:
            return self.problem(400, "badNonce", "unknown nonce")
        state["nonces"].discard(prot["nonce"])
        if prot.get("url") != self.base() + self.path:
            return self.problem(401, "unauthorized", "url %s is not %s" % (prot.get("url"), self.base() + self.path))
        if "jwk" in prot:
            jwk = prot["jwk"]
            if self.path != "/account":
                return self.problem(400, "malformed", "jwk outside newAccount")
        else:
            acct = prot.get("kid", "").rsplit("/", 1)[-1]
            if acct not in state["accounts"]:
                return self.problem(400, "accountDoesNotExist", "unknown kid")
            jwk = state["accounts"][acct]
        sig = b64d(body["signature"])
        if len(sig) != 64:
            return self.problem(400, "malformed", "a signature of %d bytes" % len(sig))
        der = encode_dss_signature(int.from_bytes(sig[:32], "big"), int.from_bytes(sig[32:], "big"))
        try:
            public_key(jwk).verify(der, (body["protected"] + "." + body["payload"]).encode(), ec.ECDSA(hashes.SHA256()))
        except Exception:
            return self.problem(401, "unauthorized", "the signature does not verify")
        payload = json.loads(b64d(body["payload"])) if body["payload"] else None
        p = self.path
        if p == "/account":
            if not payload.get("termsOfServiceAgreed"):
                return self.problem(403, "userActionRequired", "terms not agreed")
            for k, v in state["accounts"].items():
                if v == jwk:
                    return self.answer(200, {"status": "valid"}, self.base() + "/acct/" + k)
            k = new_id()
            state["accounts"][k] = jwk
            return self.answer(201, {"status": "valid", "contact": payload.get("contact", [])}, self.base() + "/acct/" + k)
        if p == "/order":
            names = [i["value"] for i in payload["identifiers"]]
            o = new_id()
            auths = []
            for name in names:
                a = new_id()
                state["authz"][a] = {"name": name, "status": "pending", "token": b64e(os.urandom(16)), "thumb": thumbprint(jwk)}
                auths.append(self.base() + "/authz/" + a)
            state["orders"][o] = {"names": names, "auths": auths, "status": "pending"}
            return self.answer(201, self.order(o), self.base() + "/order/" + o)
        if p.startswith("/order/"):
            return self.answer(200, self.order(p[7:]))
        if p.startswith("/authz/"):
            return self.answer(200, self.authz(p[7:]))
        if p.startswith("/chall/"):
            a = state["authz"][p[7:]]
            a["status"] = "valid" if self.check(a) else "invalid"
            return self.answer(200, self.authz(p[7:])["challenges"][0])
        if p.startswith("/finalize/"):
            o = state["orders"][p[10:]]
            if any(state["authz"][u.rsplit("/", 1)[-1]]["status"] != "valid" for u in o["auths"]):
                return self.problem(403, "orderNotReady", "not authorized")
            csr = x509.load_der_x509_csr(b64d(payload["csr"]))
            sans = csr.extensions.get_extension_for_class(x509.SubjectAlternativeName).value.get_values_for_type(x509.DNSName)
            if sorted(sans) != sorted(o["names"]) or not csr.is_signature_valid:
                return self.problem(400, "badCSR", "the CSR names %s" % sans)
            cert = issue(csr.public_key(), o["names"], int(os.environ.get("ACME_DAYS", "90")))
            state["certs"][p[10:]] = cert.public_bytes(serialization.Encoding.PEM) + ca_pem
            o["status"] = "valid"
            return self.answer(200, self.order(p[10:]))
        if p.startswith("/cert/"):
            return self.answer(200, state["certs"][p[6:]], ctype="application/pem-certificate-chain")
        return self.problem(404, "malformed", "no such resource")

    def order(self, o):
        d = state["orders"][o]
        st = d["status"]
        if st == "pending" and all(state["authz"][u.rsplit("/", 1)[-1]]["status"] == "valid" for u in d["auths"]):
            st = "ready"
        out = {"status": st, "identifiers": [{"type": "dns", "value": n} for n in d["names"]], "authorizations": d["auths"], "finalize": self.base() + "/finalize/" + o}
        if st == "valid":
            out["certificate"] = self.base() + "/cert/" + o
        return out

    def authz(self, a):
        d = state["authz"][a]
        ch = {"type": "http-01", "url": self.base() + "/chall/" + a, "token": d["token"], "status": d["status"]}
        if d["status"] == "invalid":
            ch["error"] = {"detail": "the challenge was not answered"}
        return {"status": d["status"], "identifier": {"type": "dns", "value": d["name"]}, "challenges": [ch, {"type": "dns-01", "url": self.base() + "/nope", "token": "x"}]}

    def check(self, a):
        pf = os.path.join(D, "ocak_port")
        for _ in range(200):
            if os.path.exists(pf) and open(pf).read().strip():
                break
            time.sleep(0.1)
        c = http.client.HTTPConnection("127.0.0.1", int(open(pf).read().strip()), timeout=10)
        c.request("GET", "/.well-known/acme-challenge/" + a["token"], headers={"Host": a["name"]})
        r = c.getresponse()
        got = r.read().decode()
        state["log"].append("challenge %s: %d %s" % (a["name"], r.status, got))
        return r.status == 200 and got == a["token"] + "." + a["thumb"]

    def log_message(self, *args):
        pass


srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(os.path.join(D, "server.pem"), os.path.join(D, "server.key"))
srv.socket = ctx.wrap_socket(srv.socket, server_side=True)
open(os.path.join(D, "port.tmp"), "w").write(str(srv.server_port))
os.rename(os.path.join(D, "port.tmp"), os.path.join(D, "port"))
srv.serve_forever()
