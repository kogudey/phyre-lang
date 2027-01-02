/* Argon2id, version 1.3 (RFC 9106), with BLAKE2b (RFC 7693) in it: a part of
 * std.password. The lanes are worked out one after another, since a server has
 * other requests for its other cores. */
#include "password_sys.h"
#include <stdlib.h>
#include <string.h>

#define ROR64(x, n) (((x) >> (n)) | ((x) << (64 - (n))))

static uint64_t load64(const unsigned char *p) {
    uint64_t v = 0;
    for (int i = 7; i >= 0; i--) v = v << 8 | p[i];
    return v;
}

static void store64(unsigned char *p, uint64_t v) {
    for (int i = 0; i < 8; i++) p[i] = (unsigned char)(v >> (8 * i));
}

static void store32(unsigned char *p, uint32_t v) {
    for (int i = 0; i < 4; i++) p[i] = (unsigned char)(v >> (8 * i));
}

/* Memory with something of the password in it, before it is given back. */
static void wipe(void *p, size_t n) {
    memset(p, 0, n);
    __asm__ __volatile__("" : : "r"(p) : "memory");
}

/* ------------------------------------------------------------ BLAKE2b */

typedef struct {
    uint64_t h[8], count;
    unsigned char block[128];
    size_t held, out;
} blake;

static const uint64_t blake_iv[8] = {0x6a09e667f3bcc908u, 0xbb67ae8584caa73bu, 0x3c6ef372fe94f82bu, 0xa54ff53a5f1d36f1u,
                                     0x510e527fade682d1u, 0x9b05688c2b3e6c1fu, 0x1f83d9abfb41bd6bu, 0x5be0cd19137e2179u};
static const unsigned char blake_order[10][16] = {
    {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15}, {14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3},
    {11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4}, {7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8},
    {9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13}, {2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9},
    {12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11}, {13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10},
    {6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5}, {10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0}};

static void blake_start(blake *b, size_t out) {
    memset(b, 0, sizeof *b);
    memcpy(b->h, blake_iv, sizeof b->h);
    b->h[0] ^= 0x01010000u ^ out;
    b->out = out;
}

static void blake_block(blake *b, int last) {
    uint64_t v[16], m[16];
    for (int i = 0; i < 8; i++) v[i] = b->h[i], v[i + 8] = blake_iv[i];
    v[12] ^= b->count;
    if (last) v[14] = ~v[14];
    for (int i = 0; i < 16; i++) m[i] = load64(b->block + 8 * i);
#define G(a, b, c, d, x, y) \
    a += b + (x), d = ROR64(d ^ a, 32), c += d, b = ROR64(b ^ c, 24), a += b + (y), d = ROR64(d ^ a, 16), c += d, b = ROR64(b ^ c, 63)
    for (int r = 0; r < 12; r++) {
        const unsigned char *s = blake_order[r % 10];
        G(v[0], v[4], v[8], v[12], m[s[0]], m[s[1]]);
        G(v[1], v[5], v[9], v[13], m[s[2]], m[s[3]]);
        G(v[2], v[6], v[10], v[14], m[s[4]], m[s[5]]);
        G(v[3], v[7], v[11], v[15], m[s[6]], m[s[7]]);
        G(v[0], v[5], v[10], v[15], m[s[8]], m[s[9]]);
        G(v[1], v[6], v[11], v[12], m[s[10]], m[s[11]]);
        G(v[2], v[7], v[8], v[13], m[s[12]], m[s[13]]);
        G(v[3], v[4], v[9], v[14], m[s[14]], m[s[15]]);
    }
#undef G
    for (int i = 0; i < 8; i++) b->h[i] ^= v[i] ^ v[i + 8];
}

static void blake_add(blake *b, const void *from, size_t n) {
    const unsigned char *p = from;
    while (n > 0) {
        if (b->held == 128) {
            b->count += 128;
            blake_block(b, 0);
            b->held = 0;
        }
        size_t k = 128 - b->held < n ? 128 - b->held : n;
        memcpy(b->block + b->held, p, k);
        b->held += k, p += k, n -= k;
    }
}

static void blake_add32(blake *b, uint32_t v) {
    unsigned char x[4];
    store32(x, v);
    blake_add(b, x, 4);
}

static void blake_end(blake *b, unsigned char *out) {
    unsigned char all[64];
    b->count += b->held;
    memset(b->block + b->held, 0, 128 - b->held);
    blake_block(b, 1);
    for (int i = 0; i < 8; i++) store64(all + 8 * i, b->h[i]);
    memcpy(out, all, b->out);
    wipe(all, sizeof all);
    wipe(b, sizeof *b);
}

/* H' of the RFC: a digest of any length. */
static void long_hash(const unsigned char *in, size_t in_n, unsigned char *out, uint32_t n) {
    blake b;
    unsigned char v[64];
    blake_start(&b, n <= 64 ? n : 64);
    blake_add32(&b, n);
    blake_add(&b, in, in_n);
    if (n <= 64) {
        blake_end(&b, out);
        return;
    }
    blake_end(&b, v);
    while (n > 64) {
        memcpy(out, v, 32);
        out += 32, n -= 32;
        blake_start(&b, n > 64 ? 64 : n);
        blake_add(&b, v, 64);
        blake_end(&b, v);
    }
    memcpy(out, v, n);
    wipe(v, sizeof v);
}

/* ------------------------------------------------------------ Argon2 */

typedef struct { uint64_t v[128]; } block;

static inline uint64_t mul_add(uint64_t a, uint64_t b) {
    return a + b + 2 * (a & 0xffffffffu) * (b & 0xffffffffu);
}

#define G(a, b, c, d) \
    a = mul_add(a, b), d = ROR64(d ^ a, 32), c = mul_add(c, d), b = ROR64(b ^ c, 24), \
    a = mul_add(a, b), d = ROR64(d ^ a, 16), c = mul_add(c, d), b = ROR64(b ^ c, 63)
#define P(a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15) \
    G(a0, a4, a8, a12), G(a1, a5, a9, a13), G(a2, a6, a10, a14), G(a3, a7, a11, a15), \
    G(a0, a5, a10, a15), G(a1, a6, a11, a12), G(a2, a7, a8, a13), G(a3, a4, a9, a14)

/* `to` becomes the mix of two blocks, joined with what it was `over`. */
static void mix(const block *x, const block *y, block *to, int over) {
    block r, z;
    for (int i = 0; i < 128; i++) r.v[i] = x->v[i] ^ y->v[i];
    z = r;
    if (over) {
        for (int i = 0; i < 128; i++) z.v[i] ^= to->v[i];
    }
    for (int i = 0; i < 128; i += 16) {
        uint64_t *v = r.v + i;
        P(v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8], v[9], v[10], v[11], v[12], v[13], v[14], v[15]);
    }
    for (int i = 0; i < 16; i += 2) {
        uint64_t *v = r.v + i;
        P(v[0], v[1], v[16], v[17], v[32], v[33], v[48], v[49], v[64], v[65], v[80], v[81], v[96], v[97], v[112], v[113]);
    }
    for (int i = 0; i < 128; i++) to->v[i] = z.v[i] ^ r.v[i];
}

/* One slice of one lane. `q` blocks are in a lane, in four slices. */
static void fill(block *all, uint32_t blocks, uint32_t passes, uint32_t lanes, uint32_t q, uint32_t pass, uint32_t slice, uint32_t lane) {
    static const block zero;
    block input = {{0}}, picks = {{0}};
    uint32_t part = q / 4;
    /* The first half of the first pass looks at places that do not depend on
     * the password, and what follows at places that do. */
    int fixed = pass == 0 && slice < 2;
    if (fixed) {
        input.v[0] = pass, input.v[1] = lane, input.v[2] = slice, input.v[3] = blocks, input.v[4] = passes, input.v[5] = 2;
    }
    for (uint32_t i = 0; i < part; i++) {
        uint32_t at = slice * part + i;
        if (fixed && i % 128 == 0) {
            input.v[6]++;
            mix(&zero, &input, &picks, 0);
            mix(&zero, &picks, &picks, 0);
        }
        if (pass == 0 && at < 2) continue;
        block *mine = all + (size_t)lane * q;
        const block *before = mine + (at == 0 ? q - 1 : at - 1);
        uint64_t pick = fixed ? picks.v[i % 128] : before->v[0];
        uint32_t from = pass == 0 && slice == 0 ? lane : (uint32_t)(pick >> 32) % lanes;
        /* How many blocks may be picked, and the first of them. */
        uint32_t room = pass == 0 ? slice * part : q - part;
        if (from == lane) room += i - 1;
        else if (i == 0) room -= 1;
        uint64_t x = pick & 0xffffffffu;
        x = x * x >> 32;
        uint32_t back = (uint32_t)(room - 1 - (room * x >> 32));
        uint32_t first = pass == 0 ? 0 : (slice + 1) % 4 * part;
        mix(before, all + (size_t)from * q + (first + back) % q, mine + at, pass > 0);
    }
}

void *ppl_argon2id(const char *password, int64_t password_n, const char *salt, int64_t salt_n, const char *key, int64_t key_n,
                         const char *more, int64_t more_n, int32_t kib, int32_t passes, int32_t lanes) {
    unsigned char *out = malloc(32);
    uint32_t q = (uint32_t)kib / (4 * (uint32_t)lanes) * 4, blocks = q * (uint32_t)lanes;
    block *all = malloc((size_t)blocks * sizeof(block));
    if (!all || !out) {
        free(all);
        free(out);
        return NULL;
    }
    unsigned char seed[72], bytes[1024];
    blake b;
    blake_start(&b, 64);
    blake_add32(&b, (uint32_t)lanes);
    blake_add32(&b, 32);
    blake_add32(&b, (uint32_t)kib);
    blake_add32(&b, (uint32_t)passes);
    blake_add32(&b, 0x13);
    blake_add32(&b, 2);
    const char *parts[4] = {password, salt, key, more};
    int64_t sizes[4] = {password_n, salt_n, key_n, more_n};
    for (int i = 0; i < 4; i++) {
        blake_add32(&b, (uint32_t)sizes[i]);
        blake_add(&b, parts[i], (size_t)sizes[i]);
    }
    blake_end(&b, seed);
    for (uint32_t lane = 0; lane < (uint32_t)lanes; lane++) {
        for (uint32_t i = 0; i < 2; i++) {
            store32(seed + 64, i);
            store32(seed + 68, lane);
            long_hash(seed, sizeof seed, bytes, sizeof bytes);
            for (int k = 0; k < 128; k++) all[(size_t)lane * q + i].v[k] = load64(bytes + 8 * k);
        }
    }
    for (uint32_t pass = 0; pass < (uint32_t)passes; pass++) {
        for (uint32_t slice = 0; slice < 4; slice++) {
            for (uint32_t lane = 0; lane < (uint32_t)lanes; lane++) {
                fill(all, blocks, (uint32_t)passes, (uint32_t)lanes, q, pass, slice, lane);
            }
        }
    }
    block last = all[q - 1];
    for (uint32_t lane = 1; lane < (uint32_t)lanes; lane++) {
        for (int k = 0; k < 128; k++) last.v[k] ^= all[(size_t)lane * q + q - 1].v[k];
    }
    for (int k = 0; k < 128; k++) store64(bytes + 8 * k, last.v[k]);
    long_hash(bytes, sizeof bytes, out, 32);
    wipe(seed, sizeof seed);
    wipe(bytes, sizeof bytes);
    wipe(&last, sizeof last);
    wipe(all, (size_t)blocks * sizeof(block));
    free(all);
    return out;
}

void ppl_argon2id_free(void *sum) {
    wipe(sum, 32);
    free(sum);
}
