/* XChaCha20-Poly1305 (RFC 8439, with the longer nonce of draft-irtf-cfrg-xchacha): a part of
 * std.secret. No step depends on what is secret in its time or in the memory that it reads. */
#include "secret_sys.h"
#include <stdlib.h>
#include <string.h>

#define ROL(x, n) (((x) << (n)) | ((x) >> (32 - (n))))

static uint32_t load32(const unsigned char *p) { return (uint32_t)p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24; }

static void store32(unsigned char *p, uint32_t v) {
    for (int i = 0; i < 4; i++) p[i] = (unsigned char)(v >> (8 * i));
}

static void wipe(void *p, size_t n) {
    memset(p, 0, n);
    __asm__ __volatile__("" : : "r"(p) : "memory");
}

/* ------------------------------------------------------------ ChaCha20 */

static void rounds(uint32_t x[16]) {
#define QUARTER(a, b, c, d) \
    x[a] += x[b], x[d] = ROL(x[d] ^ x[a], 16), x[c] += x[d], x[b] = ROL(x[b] ^ x[c], 12), \
    x[a] += x[b], x[d] = ROL(x[d] ^ x[a], 8), x[c] += x[d], x[b] = ROL(x[b] ^ x[c], 7)
    for (int i = 0; i < 10; i++) {
        QUARTER(0, 4, 8, 12);
        QUARTER(1, 5, 9, 13);
        QUARTER(2, 6, 10, 14);
        QUARTER(3, 7, 11, 15);
        QUARTER(0, 5, 10, 15);
        QUARTER(1, 6, 11, 12);
        QUARTER(2, 7, 8, 13);
        QUARTER(3, 4, 9, 14);
    }
#undef QUARTER
}

/* The key and the first 16 bytes of the nonce, or the counter and the rest of it. */
static void begin(uint32_t x[16], const unsigned char key[32], const unsigned char last[16]) {
    x[0] = 0x61707865, x[1] = 0x3320646e, x[2] = 0x79622d32, x[3] = 0x6b206574;
    for (int i = 0; i < 8; i++) x[4 + i] = load32(key + 4 * i);
    for (int i = 0; i < 4; i++) x[12 + i] = load32(last + 4 * i);
}

/* HChaCha20: a key for this nonce alone. */
static void key_of(unsigned char out[32], const unsigned char key[32], const unsigned char nonce[16]) {
    uint32_t x[16];
    begin(x, key, nonce);
    rounds(x);
    for (int i = 0; i < 4; i++) store32(out + 4 * i, x[i]), store32(out + 16 + 4 * i, x[12 + i]);
    wipe(x, sizeof x);
}

static void stream(unsigned char out[64], const unsigned char key[32], uint32_t count, const unsigned char nonce[8]) {
    uint32_t x[16], first[16];
    unsigned char last[16] = {0};
    store32(last, count);
    memcpy(last + 8, nonce, 8);
    begin(first, key, last);
    memcpy(x, first, sizeof x);
    rounds(x);
    for (int i = 0; i < 16; i++) store32(out + 4 * i, x[i] + first[i]);
    wipe(x, sizeof x);
    wipe(first, sizeof first);
}

static void mix(unsigned char *out, const unsigned char *in, size_t n, const unsigned char key[32], const unsigned char nonce[8]) {
    unsigned char block[64];
    uint32_t count = 1; /* block 0 is the key of Poly1305 */
    for (size_t at = 0; at < n; at += 64) {
        stream(block, key, count++, nonce);
        size_t some = n - at < 64 ? n - at : 64;
        for (size_t i = 0; i < some; i++) out[at + i] = in[at + i] ^ block[i];
    }
    wipe(block, sizeof block);
}

/* ------------------------------------------------------------ Poly1305 */

typedef struct {
    uint32_t r[5], h[5], pad[4];
} poly;

static void poly_begin(poly *p, const unsigned char key[32]) {
    p->r[0] = load32(key) & 0x3ffffff;
    p->r[1] = (load32(key + 3) >> 2) & 0x3ffff03;
    p->r[2] = (load32(key + 6) >> 4) & 0x3ffc0ff;
    p->r[3] = (load32(key + 9) >> 6) & 0x3f03fff;
    p->r[4] = (load32(key + 12) >> 8) & 0x00fffff;
    memset(p->h, 0, sizeof p->h);
    for (int i = 0; i < 4; i++) p->pad[i] = load32(key + 16 + 4 * i);
}

/* Whole blocks of 16 bytes; what is left is filled with zeros, as the construction of RFC 8439
 * asks for. */
static void poly_add(poly *p, const unsigned char *m, size_t n) {
    uint32_t r0 = p->r[0], r1 = p->r[1], r2 = p->r[2], r3 = p->r[3], r4 = p->r[4];
    uint32_t s1 = r1 * 5, s2 = r2 * 5, s3 = r3 * 5, s4 = r4 * 5;
    uint32_t h0 = p->h[0], h1 = p->h[1], h2 = p->h[2], h3 = p->h[3], h4 = p->h[4];
    unsigned char last[16];
    for (size_t at = 0; at < n; at += 16) {
        const unsigned char *b = m + at;
        if (n - at < 16) {
            memset(last, 0, 16);
            memcpy(last, b, n - at);
            b = last;
        }
        h0 += load32(b) & 0x3ffffff;
        h1 += (load32(b + 3) >> 2) & 0x3ffffff;
        h2 += (load32(b + 6) >> 4) & 0x3ffffff;
        h3 += (load32(b + 9) >> 6) & 0x3ffffff;
        h4 += (load32(b + 12) >> 8) | 1u << 24;
        uint64_t d0 = (uint64_t)h0 * r0 + (uint64_t)h1 * s4 + (uint64_t)h2 * s3 + (uint64_t)h3 * s2 + (uint64_t)h4 * s1;
        uint64_t d1 = (uint64_t)h0 * r1 + (uint64_t)h1 * r0 + (uint64_t)h2 * s4 + (uint64_t)h3 * s3 + (uint64_t)h4 * s2;
        uint64_t d2 = (uint64_t)h0 * r2 + (uint64_t)h1 * r1 + (uint64_t)h2 * r0 + (uint64_t)h3 * s4 + (uint64_t)h4 * s3;
        uint64_t d3 = (uint64_t)h0 * r3 + (uint64_t)h1 * r2 + (uint64_t)h2 * r1 + (uint64_t)h3 * r0 + (uint64_t)h4 * s4;
        uint64_t d4 = (uint64_t)h0 * r4 + (uint64_t)h1 * r3 + (uint64_t)h2 * r2 + (uint64_t)h3 * r1 + (uint64_t)h4 * r0;
        d1 += d0 >> 26, h0 = (uint32_t)d0 & 0x3ffffff;
        d2 += d1 >> 26, h1 = (uint32_t)d1 & 0x3ffffff;
        d3 += d2 >> 26, h2 = (uint32_t)d2 & 0x3ffffff;
        d4 += d3 >> 26, h3 = (uint32_t)d3 & 0x3ffffff;
        h0 += (uint32_t)(d4 >> 26) * 5, h4 = (uint32_t)d4 & 0x3ffffff;
        h1 += h0 >> 26, h0 &= 0x3ffffff;
    }
    wipe(last, sizeof last);
    p->h[0] = h0, p->h[1] = h1, p->h[2] = h2, p->h[3] = h3, p->h[4] = h4;
}

static void poly_end(poly *p, unsigned char tag[16]) {
    uint32_t h[5], g[5], c;
    memcpy(h, p->h, sizeof h);
    c = h[1] >> 26, h[1] &= 0x3ffffff;
    h[2] += c, c = h[2] >> 26, h[2] &= 0x3ffffff;
    h[3] += c, c = h[3] >> 26, h[3] &= 0x3ffffff;
    h[4] += c, c = h[4] >> 26, h[4] &= 0x3ffffff;
    h[0] += c * 5, c = h[0] >> 26, h[0] &= 0x3ffffff;
    h[1] += c;
    /* h - (2^130 - 5), which counts when it is not below zero. */
    c = 5;
    for (int i = 0; i < 5; i++) g[i] = h[i] + c, c = g[i] >> 26, g[i] &= 0x3ffffff;
    uint32_t take = 0u - c; /* all ones when h was 2^130 - 5 or more */
    for (int i = 0; i < 5; i++) h[i] = (h[i] & ~take) | (g[i] & take);
    uint32_t w[4] = {h[0] | h[1] << 26, h[1] >> 6 | h[2] << 20, h[2] >> 12 | h[3] << 14, h[3] >> 18 | h[4] << 8};
    uint64_t sum = 0;
    for (int i = 0; i < 4; i++) {
        sum += (uint64_t)w[i] + p->pad[i];
        store32(tag + 4 * i, (uint32_t)sum);
        sum >>= 32;
    }
    wipe(h, sizeof h);
    wipe(g, sizeof g);
    wipe(p, sizeof *p);
}

/* ------------------------------------------------------------ both together */

static void tag_of(unsigned char tag[16], const unsigned char key[32], const unsigned char nonce[8], const char *also, size_t also_n, const unsigned char *hidden, size_t n) {
    unsigned char block[64], lengths[16];
    stream(block, key, 0, nonce);
    poly p;
    poly_begin(&p, block);
    poly_add(&p, (const unsigned char *)also, also_n);
    poly_add(&p, hidden, n);
    store32(lengths, (uint32_t)also_n), store32(lengths + 4, (uint32_t)((uint64_t)also_n >> 32));
    store32(lengths + 8, (uint32_t)n), store32(lengths + 12, (uint32_t)((uint64_t)n >> 32));
    poly_add(&p, lengths, 16);
    poly_end(&p, tag);
    wipe(block, sizeof block);
}

void *ppl_secret_seal(const char *key, const char *nonce, const char *also, int64_t also_n, const char *text, int64_t text_n) {
    size_t n = (size_t)text_n;
    unsigned char *out = malloc(n + 16);
    if (!out) return NULL;
    unsigned char own[32];
    const unsigned char *last = (const unsigned char *)nonce + 16;
    key_of(own, (const unsigned char *)key, (const unsigned char *)nonce);
    mix(out, (const unsigned char *)text, n, own, last);
    tag_of(out + n, own, last, also, (size_t)also_n, out, n);
    wipe(own, sizeof own);
    return out;
}

void *ppl_secret_open(const char *key, const char *nonce, const char *also, int64_t also_n, const char *sealed, int64_t sealed_n) {
    if (sealed_n < 16) return NULL;
    size_t n = (size_t)sealed_n - 16;
    const unsigned char *in = (const unsigned char *)sealed, *last = (const unsigned char *)nonce + 16;
    unsigned char own[32], tag[16], differs = 0;
    key_of(own, (const unsigned char *)key, (const unsigned char *)nonce);
    tag_of(tag, own, last, also, (size_t)also_n, in, n);
    for (int i = 0; i < 16; i++) differs |= tag[i] ^ in[n + (size_t)i];
    unsigned char *out = differs ? NULL : malloc(n + 1);
    if (out) mix(out, in, n, own, last);
    wipe(own, sizeof own);
    return out;
}

void ppl_secret_free(void *p, int64_t n) {
    if (!p) return;
    wipe(p, (size_t)n);
    free(p);
}
