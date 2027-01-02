/* The TLS of std.tls on Windows, over Schannel, which comes with the system
 * and takes its certificate authorities from it.
 *
 * The socket never waits (ppl_win_net.c), so each call goes as far as it can
 * and then says what it waits for. The certificate is checked here, right
 * after the handshake and before a byte of the program goes out: Schannel by
 * itself could not take the authorities of a file. */

#define WIN32_LEAN_AND_MEAN
#define UNICODE
#define SECURITY_WIN32
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <security.h>
#include <schannel.h>
#include <wincrypt.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "tls_sys.h"

#ifndef SCH_USE_STRONG_CRYPTO
#define SCH_USE_STRONG_CRYPTO 0x00400000
#endif
#define FIRST_SOCKET 0x40000000 /* PPL_W_SOCKET of ppl_win.h */
#define FLAGS (ISC_REQ_SEQUENCE_DETECT | ISC_REQ_REPLAY_DETECT | ISC_REQ_CONFIDENTIALITY | ISC_REQ_EXTENDED_ERROR | ISC_REQ_ALLOCATE_MEMORY | ISC_REQ_STREAM | ISC_REQ_MANUAL_CRED_VALIDATION | ISC_REQ_USE_SUPPLIED_CREDS)

typedef struct {
    char *p;
    size_t at, n, cap;
} buf;

typedef struct {
    SOCKET s;
    char *host, *only, *more;
    bool address;
    CredHandle cred;
    CtxtHandle ctx;
    bool has_cred, has_ctx, up, ended, distrust;
    bool hungry; /* what came is not a whole message yet */
    SecPkgContext_StreamSizes sizes;
    buf in, plain, out;
    size_t given; /* where what was read last begins in `plain` */
    int going; /* how much of the program's bytes `out` holds */
    char why[160];
} tls;

static void *room(size_t n) {
    void *p = calloc(1, n ? n : 1);
    if (!p) {
        fputs("panic: out of memory\n", stderr);
        _exit(101);
    }
    return p;
}

static void add(buf *b, const void *from, size_t n) {
    if (b->at == b->n) b->at = b->n = 0;
    if (b->cap - b->n < n && b->at) {
        memmove(b->p, b->p + b->at, b->n - b->at);
        b->n -= b->at;
        b->at = 0;
    }
    if (b->cap - b->n < n) {
        size_t cap = (b->n + n) * 2;
        char *p = room(cap);
        if (b->n) memcpy(p, b->p, b->n);
        free(b->p);
        b->p = p;
        b->cap = cap;
    }
    if (from) {
        memcpy(b->p + b->n, from, n);
        b->n += n;
    }
}

static wchar_t *wide(const char *s) {
    int n = MultiByteToWideChar(CP_UTF8, 0, s, -1, NULL, 0);
    wchar_t *w = room(sizeof *w * (size_t)(n + 1));
    MultiByteToWideChar(CP_UTF8, 0, s, -1, w, n);
    return w;
}

static int fail(tls *t, const char *why, DWORD code) {
    if (code) snprintf(t->why, sizeof t->why, "%s (0x%08lX)", why, (unsigned long)code);
    else snprintf(t->why, sizeof t->why, "%s", why);
    return -1;
}

void *ppl_tls_new(int fd, const char *host, int address, const char *only, const char *more) {
    tls *t = room(sizeof *t);
    t->s = (SOCKET)(uint32_t)(fd - FIRST_SOCKET);
    t->host = _strdup(host);
    t->only = _strdup(only);
    t->more = _strdup(more);
    t->address = address != 0;
    t->hungry = true;
    return t;
}

/* ---- the socket */

/* Sends what waits to go out: 1, or what to wait for. */
static int flush(tls *t) {
    while (t->out.at < t->out.n) {
        int r = send(t->s, t->out.p + t->out.at, (int)(t->out.n - t->out.at), 0);
        if (r > 0) {
            t->out.at += (size_t)r;
            continue;
        }
        int e = WSAGetLastError();
        if (e == WSAEWOULDBLOCK) return PPL_TLS_WANT_WRITE;
        return fail(t, "the other side closed the connection", 0);
    }
    return 1;
}

/* 1 when more came, 0 at the end. */
static int fill(tls *t) {
    add(&t->in, NULL, 16384 + 512);
    int r = recv(t->s, t->in.p + t->in.n, (int)(t->in.cap - t->in.n), 0);
    if (r > 0) {
        t->in.n += (size_t)r;
        t->hungry = false;
        return 1;
    }
    if (r == 0) return 0;
    if (WSAGetLastError() == WSAEWOULDBLOCK) return PPL_TLS_WANT_READ;
    return fail(t, "the other side broke off the connection", 0);
}

void ppl_tls_unblock(int fd) {
    u_long on = 1;
    ioctlsocket((SOCKET)fd, FIONBIO, &on);
}

void ppl_tls_wait(void *p, int read, int ms) {
    tls *t = p;
    fd_set s;
    FD_ZERO(&s);
    FD_SET(t->s, &s);
    struct timeval to = {ms / 1000, ms % 1000 * 1000};
    select(0, read ? &s : NULL, read ? NULL : &s, NULL, &to);
}

/* ---- the certificate */

/* Adds the certificates of a PEM file; false when it has none. */
static bool add_file(HCERTSTORE to, const char *path) {
    wchar_t *w = wide(path);
    HANDLE h = CreateFileW(w, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, 0, NULL);
    free(w);
    if (h == INVALID_HANDLE_VALUE) return false;
    LARGE_INTEGER size;
    bool some = false;
    if (GetFileSizeEx(h, &size) && size.QuadPart < (64 << 20)) {
        char *text = room((size_t)size.QuadPart + 1);
        DWORD got = 0;
        if (ReadFile(h, text, (DWORD)size.QuadPart, &got, NULL)) {
            static const char from[] = "-----BEGIN CERTIFICATE-----", to_[] = "-----END CERTIFICATE-----";
            for (char *a = text; (a = strstr(a, from));) {
                char *b = strstr(a, to_);
                if (!b) break;
                b += sizeof to_ - 1;
                DWORD n = 0;
                BYTE *der = NULL;
                if (CryptStringToBinaryA(a, (DWORD)(b - a), CRYPT_STRING_BASE64HEADER, NULL, &n, NULL, NULL)) {
                    der = room(n);
                    if (CryptStringToBinaryA(a, (DWORD)(b - a), CRYPT_STRING_BASE64HEADER, der, &n, NULL, NULL) && CertAddEncodedCertificateToStore(to, X509_ASN_ENCODING, der, n, CERT_STORE_ADD_USE_EXISTING, NULL)) some = true;
                    free(der);
                }
                a = b;
            }
        }
        free(text);
    }
    CloseHandle(h);
    return some;
}

/* Whether the certificate names the address t->host as an address: its host
 * names do not count, as everywhere. */
static bool names_address(tls *t, const CERT_CONTEXT *cert) {
    unsigned char ip[16];
    DWORD n = 4;
    if (inet_pton(AF_INET, t->host, ip) != 1) {
        n = 16;
        if (inet_pton(AF_INET6, t->host, ip) != 1) return false;
    }
    CERT_EXTENSION *e = CertFindExtension(szOID_SUBJECT_ALT_NAME2, cert->pCertInfo->cExtension, cert->pCertInfo->rgExtension);
    CERT_ALT_NAME_INFO *all = NULL;
    DWORD size = 0;
    bool found = false;
    if (!e || !CryptDecodeObjectEx(X509_ASN_ENCODING, X509_ALTERNATE_NAME, e->Value.pbData, e->Value.cbData, CRYPT_DECODE_ALLOC_FLAG, NULL, &all, &size)) return false;
    for (DWORD i = 0; i < all->cAltEntry; i++) {
        CERT_ALT_NAME_ENTRY *a = &all->rgAltEntry[i];
        if (a->dwAltNameChoice == CERT_ALT_NAME_IP_ADDRESS && a->IPAddress.cbData == n && memcmp(a->IPAddress.pbData, ip, n) == 0) found = true;
    }
    LocalFree(all);
    return found;
}

/* What is wrong with the certificate, or 0. `own` has the certificates of
 * the program's files: an authority that the system does not know is taken
 * when it is one of them. With `alone`, only those are taken. */
static DWORD judge(tls *t, const CERT_CONTEXT *cert, HCERTSTORE own, bool alone) {
    CERT_CHAIN_PARA para = {.cbSize = sizeof para};
    char *use[] = {(char *)szOID_PKIX_KP_SERVER_AUTH};
    para.RequestedUsage.dwType = USAGE_MATCH_TYPE_OR;
    para.RequestedUsage.Usage.cUsageIdentifier = 1;
    para.RequestedUsage.Usage.rgpszUsageIdentifier = use;
    /* What the server sent, and the files. */
    HCERTSTORE all = CertOpenStore(CERT_STORE_PROV_COLLECTION, 0, 0, 0, NULL);
    if (!all) return GetLastError();
    CertAddStoreToCollection(all, cert->hCertStore, 0, 0);
    if (own) CertAddStoreToCollection(all, own, 0, 0);
    const CERT_CHAIN_CONTEXT *chain = NULL;
    BOOL made = CertGetCertificateChain(NULL, cert, NULL, all, &para, 0, NULL, &chain);
    DWORD bad = made ? 0 : GetLastError();
    CertCloseStore(all, 0);
    if (!made) return bad ? bad : (DWORD)TRUST_E_FAIL;

    DWORD faults = chain->TrustStatus.dwErrorStatus;
    const CERT_SIMPLE_CHAIN *first = chain->cChain ? chain->rgpChain[0] : NULL;
    const CERT_CONTEXT *root = first && first->cElement ? first->rgpElement[first->cElement - 1]->pCertContext : NULL;
    const CERT_CONTEXT *same = own && root ? CertFindCertificateInStore(own, X509_ASN_ENCODING, 0, CERT_FIND_EXISTING, root, NULL) : NULL;
    bool ours = same && chain->cChain == 1 && !(faults & CERT_TRUST_IS_PARTIAL_CHAIN);
    if (same) CertFreeCertificateContext(same);
    if (ours) faults &= ~(DWORD)CERT_TRUST_IS_UNTRUSTED_ROOT;
    else if (alone) faults |= CERT_TRUST_IS_UNTRUSTED_ROOT;

    if (faults & (CERT_TRUST_IS_UNTRUSTED_ROOT | CERT_TRUST_IS_PARTIAL_CHAIN)) bad = (DWORD)CERT_E_UNTRUSTEDROOT;
    else if (faults & CERT_TRUST_IS_NOT_TIME_VALID) bad = (DWORD)CERT_E_EXPIRED;
    else if (faults & CERT_TRUST_IS_REVOKED) bad = (DWORD)CERT_E_REVOKED;
    else if (faults & CERT_TRUST_IS_NOT_VALID_FOR_USAGE) bad = (DWORD)CERT_E_WRONG_USAGE;
    /* Any fault at all is one, also when the policy below would let it pass. */
    else if (faults & CERT_TRUST_IS_NOT_SIGNATURE_VALID) bad = (DWORD)TRUST_E_CERT_SIGNATURE;
    else if (faults) bad = (DWORD)TRUST_E_FAIL;
    if (!bad) {
        wchar_t *host = wide(t->host);
        SSL_EXTRA_CERT_CHAIN_POLICY_PARA ssl = {.cbSize = sizeof ssl};
        ssl.dwAuthType = AUTHTYPE_SERVER;
        ssl.pwszServerName = host;
        if (t->address) ssl.fdwChecks = 0x00001000; /* SECURITY_FLAG_IGNORE_CERT_CN_INVALID: names_address looks */
        CERT_CHAIN_POLICY_PARA policy = {.cbSize = sizeof policy, .pvExtraPolicyPara = &ssl};
        if (ours) policy.dwFlags = CERT_CHAIN_POLICY_ALLOW_UNKNOWN_CA_FLAG;
        CERT_CHAIN_POLICY_STATUS status = {.cbSize = sizeof status};
        if (!CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_SSL, chain, &policy, &status)) bad = (DWORD)TRUST_E_FAIL;
        else bad = status.dwError;
        free(host);
        if (!bad && t->address && !names_address(t, cert)) bad = (DWORD)CERT_E_CN_NO_MATCH;
    }
    CertFreeCertificateChain(chain);
    return bad;
}

static int check(tls *t) {
    const CERT_CONTEXT *cert = NULL;
    SECURITY_STATUS s = QueryContextAttributesW(&t->ctx, SECPKG_ATTR_REMOTE_CERT_CONTEXT, &cert);
    if (s != SEC_E_OK || !cert) return fail(t, "the server showed no certificate", (DWORD)s);
    HCERTSTORE own = NULL;
    if (t->only[0] || t->more[0]) {
        own = CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, CERT_STORE_CREATE_NEW_FLAG, NULL);
        if (own && t->only[0]) add_file(own, t->only);
        if (!own || (t->more[0] && !add_file(own, t->more))) {
            if (own) CertCloseStore(own, 0);
            CertFreeCertificateContext(cert);
            char what[160];
            snprintf(what, sizeof what, "cannot read the certificates in %.100s", t->more);
            return fail(t, what, 0);
        }
    }
    DWORD bad = judge(t, cert, own, t->only[0] != 0);
    bool early = CertVerifyTimeValidity(NULL, cert->pCertInfo) < 0;
    if (own) CertCloseStore(own, 0);
    CertFreeCertificateContext(cert);
    if (!bad) return 1;
    t->distrust = true;
    switch (bad) {
    case (DWORD)CERT_E_UNTRUSTEDROOT: return fail(t, "its authority is not known here", 0);
    case (DWORD)CERT_E_EXPIRED: return fail(t, early ? "certificate is not yet valid" : "certificate has expired", 0);
    case (DWORD)CERT_E_CN_NO_MATCH: return fail(t, t->address ? "IP address mismatch" : "hostname mismatch", 0);
    case (DWORD)CERT_E_REVOKED: return fail(t, "certificate revoked", 0);
    case (DWORD)TRUST_E_CERT_SIGNATURE: return fail(t, "certificate signature failure", 0);
    case (DWORD)CERT_E_WRONG_USAGE: return fail(t, "it is not for a server", 0);
    }
    return fail(t, "it is not valid", bad);
}

/* ---- the handshake */

static int hello(tls *t) {
    SCHANNEL_CRED c = {.dwVersion = SCHANNEL_CRED_VERSION};
    c.grbitEnabledProtocols = SP_PROT_TLS1_2_CLIENT;
    c.dwFlags = SCH_CRED_MANUAL_CRED_VALIDATION | SCH_CRED_NO_DEFAULT_CREDS | SCH_USE_STRONG_CRYPTO;
    SECURITY_STATUS s = AcquireCredentialsHandleW(NULL, (wchar_t *)UNISP_NAME_W, SECPKG_CRED_OUTBOUND, NULL, &c, NULL, NULL, &t->cred, NULL);
    if (s != SEC_E_OK) return fail(t, "the system has no TLS 1.2", (DWORD)s);
    t->has_cred = true;
    return 1;
}

/* One step of the handshake with what has come. */
static int step(tls *t) {
    SecBuffer in[2] = {{(unsigned long)(t->in.n - t->in.at), SECBUFFER_TOKEN, t->in.p ? t->in.p + t->in.at : NULL}, {0, SECBUFFER_EMPTY, NULL}};
    SecBuffer out[2] = {{0, SECBUFFER_TOKEN, NULL}, {0, SECBUFFER_ALERT, NULL}};
    SecBufferDesc ind = {SECBUFFER_VERSION, 2, in}, outd = {SECBUFFER_VERSION, 2, out};
    /* An address is not sent as the name of the server. */
    wchar_t *host = t->address ? NULL : wide(t->host);
    ULONG got = 0;
    SECURITY_STATUS s = InitializeSecurityContextW(&t->cred, t->has_ctx ? &t->ctx : NULL, host, FLAGS, 0, 0, t->has_ctx ? &ind : NULL, 0, &t->ctx, &outd, &got, NULL);
    free(host);
    if (s == SEC_E_INCOMPLETE_MESSAGE) {
        t->hungry = true;
        return 0;
    }
    bool ok = s == SEC_E_OK || s == SEC_I_CONTINUE_NEEDED || s == SEC_I_INCOMPLETE_CREDENTIALS;
    if (ok && !t->has_ctx) t->has_ctx = true;
    for (int i = 0; i < 2; i++)
        if (out[i].pvBuffer) {
            if (out[i].cbBuffer) add(&t->out, out[i].pvBuffer, out[i].cbBuffer);
            FreeContextBuffer(out[i].pvBuffer);
        }
    if (!ok) {
        flush(t); /* the alert that says why */
        if (s == SEC_E_ILLEGAL_MESSAGE) return fail(t, "the server broke off, or does not speak TLS", 0);
        if (s == SEC_E_ALGORITHM_MISMATCH) return fail(t, "no version or cipher in common; this side speaks TLS 1.2", 0);
        return fail(t, "the system's TLS says", (DWORD)s);
    }
    if (in[1].BufferType == SECBUFFER_EXTRA) t->in.at = t->in.n - in[1].cbBuffer;
    else t->in.at = t->in.n;
    /* With SEC_I_INCOMPLETE_CREDENTIALS the server asks who the client is;
     * the next step goes on without an answer. */
    if (s == SEC_I_CONTINUE_NEEDED) t->hungry = t->in.at == t->in.n;
    if (s == SEC_E_OK) t->up = true;
    return 0;
}

int ppl_tls_start(void *p) {
    tls *t = p;
    if (!t->has_cred) {
        int r = hello(t);
        if (r == 1) r = step(t);
        if (r < 0) return r;
        t->hungry = true;
    }
    for (;;) {
        int r = flush(t);
        if (r != 1) return r;
        if (t->up) break;
        if (t->hungry) {
            r = fill(t);
            if (r == 0) return fail(t, "the server closed the connection", 0);
            if (r != 1) return r;
        }
        r = step(t);
        if (r < 0) return r;
    }
    SECURITY_STATUS s = QueryContextAttributesW(&t->ctx, SECPKG_ATTR_STREAM_SIZES, &t->sizes);
    if (s != SEC_E_OK) return fail(t, "the system's TLS says", (DWORD)s);
    t->hungry = t->in.at == t->in.n;
    return check(t);
}

/* ---- the program's bytes */

int ppl_tls_read(void *p, int max) {
    tls *t = p;
    for (;;) {
        size_t have = t->plain.n - t->plain.at;
        if (have) {
            int n = have > (size_t)max ? max : (int)have;
            t->given = t->plain.at;
            t->plain.at += (size_t)n;
            return n;
        }
        if (t->ended) return 0;
        if (t->hungry) {
            int r = fill(t);
            if (r == 0) t->ended = true;
            if (r != 1) return r;
        }
        SecBuffer b[4] = {{(unsigned long)(t->in.n - t->in.at), SECBUFFER_DATA, t->in.p + t->in.at}, {0, SECBUFFER_EMPTY, NULL}, {0, SECBUFFER_EMPTY, NULL}, {0, SECBUFFER_EMPTY, NULL}};
        SecBufferDesc d = {SECBUFFER_VERSION, 4, b};
        SECURITY_STATUS s = DecryptMessage(&t->ctx, &d, 0, NULL);
        if (s == SEC_E_INCOMPLETE_MESSAGE) {
            t->hungry = true;
            continue;
        }
        if (s == SEC_I_CONTEXT_EXPIRED) {
            t->ended = true;
            return 0;
        }
        if (s != SEC_E_OK) return fail(t, s == SEC_I_RENEGOTIATE ? "the server wants to begin TLS again, which is not done here" : "the system's TLS says", s == SEC_I_RENEGOTIATE ? 0 : (DWORD)s);
        size_t rest = 0;
        for (int i = 1; i < 4; i++) {
            if (b[i].BufferType == SECBUFFER_DATA && b[i].cbBuffer) add(&t->plain, b[i].pvBuffer, b[i].cbBuffer);
            if (b[i].BufferType == SECBUFFER_EXTRA) rest = b[i].cbBuffer;
        }
        t->in.at = t->in.n - rest;
        t->hungry = rest == 0;
    }
}

void *ppl_tls_data(void *p) {
    tls *t = p;
    return t->plain.p + t->given;
}

int ppl_tls_write(void *p, const void *from, int n) {
    tls *t = p;
    if (!t->going && n > 0) {
        if ((unsigned long)n > t->sizes.cbMaximumMessage) n = (int)t->sizes.cbMaximumMessage;
        size_t all = t->sizes.cbHeader + (size_t)n + t->sizes.cbTrailer;
        add(&t->out, NULL, all);
        char *to = t->out.p + t->out.n;
        memcpy(to + t->sizes.cbHeader, from, (size_t)n);
        SecBuffer b[4] = {{t->sizes.cbHeader, SECBUFFER_STREAM_HEADER, to}, {(unsigned long)n, SECBUFFER_DATA, to + t->sizes.cbHeader}, {t->sizes.cbTrailer, SECBUFFER_STREAM_TRAILER, to + t->sizes.cbHeader + n}, {0, SECBUFFER_EMPTY, NULL}};
        SecBufferDesc d = {SECBUFFER_VERSION, 4, b};
        SECURITY_STATUS s = EncryptMessage(&t->ctx, 0, &d, 0);
        if (s != SEC_E_OK) return fail(t, "the system's TLS says", (DWORD)s);
        t->out.n += b[0].cbBuffer + b[1].cbBuffer + b[2].cbBuffer;
        t->going = n;
    }
    /* Called again with the same bytes until all of them are out. */
    int r = flush(t);
    if (r != 1) return r;
    n = t->going;
    t->going = 0;
    return n;
}

const char *ppl_tls_why(void *p) { return ((tls *)p)->why; }
int ppl_tls_distrust(void *p) { return ((tls *)p)->distrust; }

void ppl_tls_free(void *p) {
    tls *t = p;
    if (t->up && !t->going) {
        /* That nothing more comes, for the other side. */
        DWORD what = SCHANNEL_SHUTDOWN;
        SecBuffer b = {sizeof what, SECBUFFER_TOKEN, &what};
        SecBufferDesc d = {SECBUFFER_VERSION, 1, &b};
        if (ApplyControlToken(&t->ctx, &d) == SEC_E_OK) {
            SecBuffer o = {0, SECBUFFER_TOKEN, NULL};
            SecBufferDesc od = {SECBUFFER_VERSION, 1, &o};
            ULONG got;
            InitializeSecurityContextW(&t->cred, &t->ctx, NULL, FLAGS, 0, 0, NULL, 0, &t->ctx, &od, &got, NULL);
            if (o.pvBuffer) {
                add(&t->out, o.pvBuffer, o.cbBuffer);
                FreeContextBuffer(o.pvBuffer);
                flush(t);
            }
        }
    }
    if (t->has_ctx) DeleteSecurityContext(&t->ctx);
    if (t->has_cred) FreeCredentialsHandle(&t->cred);
    free(t->in.p);
    free(t->plain.p);
    free(t->out.p);
    free(t->host);
    free(t->only);
    free(t->more);
    free(t);
}
