/* DEFLATE (RFC 1951) and the checksum of gzip: a part of std.gzip. */
#include "gzip_sys.h"
#include <stdlib.h>
#include <string.h>

void ppl_gzip_free(void *p) { free(p); }

/* ------------------------------------------------------------ CRC-32 */

uint32_t ppl_crc32(uint32_t crc, const char *from, int64_t n) {
    static uint32_t table[8][256];
    static int ready;
    if (!__atomic_load_n(&ready, __ATOMIC_ACQUIRE)) {
        /* Two threads may do this at the same time: both write the same. */
        for (uint32_t i = 0; i < 256; i++) {
            uint32_t c = i;
            for (int k = 0; k < 8; k++) c = c & 1 ? c >> 1 ^ 0xEDB88320u : c >> 1;
            __atomic_store_n(&table[0][i], c, __ATOMIC_RELAXED);
        }
        for (int i = 0; i < 256; i++) {
            for (int k = 1; k < 8; k++) {
                uint32_t c = table[k - 1][i];
                __atomic_store_n(&table[k][i], c >> 8 ^ table[0][c & 255], __ATOMIC_RELAXED);
            }
        }
        __atomic_store_n(&ready, 1, __ATOMIC_RELEASE);
    }
    const unsigned char *p = (const unsigned char *)from;
    crc = ~crc;
    while (n >= 8) {
        uint32_t a = crc ^ ((uint32_t)p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24);
        crc = table[7][a & 255] ^ table[6][a >> 8 & 255] ^ table[5][a >> 16 & 255] ^ table[4][a >> 24] ^ table[3][p[4]] ^ table[2][p[5]] ^ table[1][p[6]] ^
              table[0][p[7]];
        p += 8, n -= 8;
    }
    while (n-- > 0) crc = crc >> 8 ^ table[0][(crc ^ *p++) & 255];
    return ~crc;
}

/* ------------------------------------------------------------ both ways */

static const uint16_t len_base[29] = {3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258};
static const uint8_t len_more[29] = {0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0};
static const uint16_t dist_base[30] = {1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577};
static const uint8_t dist_more[30] = {0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13};
/* The order in which a block has the lengths of the codes for lengths. */
static const uint8_t clen_order[19] = {16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15};

static uint32_t turned(uint32_t v, int bits) {
    uint32_t r = 0;
    for (int i = 0; i < bits; i++) r = r << 1 | (v >> i & 1);
    return r;
}

/* ------------------------------------------------------------ reading */

/* A code as a table for its first bits: symbol << 4 | length. Longer codes go on in
 * `longer`, a search over the lengths. */
#define FAST 10
typedef struct {
    uint16_t fast[1 << FAST];
    uint16_t count[16], symbol[288];
} code;

/* 0 when the lengths are no code. One code alone may be incomplete (RFC 1951, 3.2.7). */
static int code_make(code *c, const uint8_t *lens, int n) {
    uint16_t at[16];
    memset(c->count, 0, sizeof c->count);
    memset(c->fast, 0, sizeof c->fast);
    for (int i = 0; i < n; i++) c->count[lens[i]]++;
    int all = n - c->count[0];
    c->count[0] = 0;
    int left = 1;
    for (int l = 1; l < 16; l++) {
        left = left * 2 - c->count[l];
        if (left < 0) return 0;
    }
    if (left > 0 && !(all == 0 || (all == 1 && c->count[1] == 1))) return 0;
    at[1] = 0;
    for (int l = 1; l < 15; l++) at[l + 1] = (uint16_t)(at[l] + c->count[l]);
    for (int i = 0; i < n; i++) {
        if (lens[i]) c->symbol[at[lens[i]]++] = (uint16_t)i;
    }
    uint32_t v = 0;
    int k = 0;
    for (int l = 1; l <= FAST; l++) {
        for (int i = 0; i < c->count[l]; i++, k++, v++) {
            for (uint32_t f = turned(v, l); f < 1 << FAST; f += 1u << l) c->fast[f] = (uint16_t)(c->symbol[k] << 4 | l);
        }
        v <<= 1;
    }
    return 1;
}

typedef struct {
    const unsigned char *p;
    int64_t n, at;
    uint64_t bits;
    int have;
    int64_t past; /* zero bytes that were put behind the end */
} input;

static inline void need(input *in) {
    while (in->have <= 56) {
        if (in->at < in->n) in->bits |= (uint64_t)in->p[in->at++] << in->have;
        else in->past++;
        in->have += 8;
    }
}

static inline uint32_t take(input *in, int k) {
    uint32_t v = (uint32_t)(in->bits & ((1u << k) - 1));
    in->bits >>= k, in->have -= k;
    return v;
}

/* The next symbol, with 15 bits at hand; -1 for none. */
static inline int sym(input *in, const code *c) {
    uint32_t e = c->fast[in->bits & ((1 << FAST) - 1)];
    if (e) {
        in->bits >>= e & 15, in->have -= (int)(e & 15);
        return (int)(e >> 4);
    }
    int v = 0, first = 0, index = 0;
    for (int l = 1; l < 16; l++) {
        v |= (int)(in->bits >> (l - 1) & 1);
        int k = c->count[l];
        if (v - k < first) {
            in->bits >>= l, in->have -= l;
            return c->symbol[index + (v - first)];
        }
        index += k;
        first = (first + k) << 1;
        v <<= 1;
    }
    return -1;
}

void *ppl_inflate(const char *from, int64_t from_n, int64_t most, int64_t *n, int64_t *used, int32_t *why) {
    input in = {(const unsigned char *)from, from_n, 0, 0, 0, 0};
    int64_t room = from_n < 1 << 20 ? from_n * 4 + 256 : from_n * 3, len = 0;
    if (room > most) room = most;
    unsigned char *out = malloc((size_t)room + 1);
    code *lit = malloc(2 * sizeof(code));
    *why = 3;
    if (!out || !lit) goto bad;
    code *dist = lit + 1;
    /* Room for `more` bytes; 0 after a reason. */
#define ROOM(more) \
    if (len + (more) > room) { \
        if (len + (more) > most) { *why = 2; goto bad; } \
        while (room < len + (more)) room = room * 2 + 256; \
        if (room > most) room = most; \
        unsigned char *wider = realloc(out, (size_t)room + 1); \
        if (!wider) { *why = 3; goto bad; } \
        out = wider; \
    }
    *why = 1;
    int last;
    do {
        need(&in);
        last = (int)take(&in, 1);
        int kind = (int)take(&in, 2);
        if (kind == 3 || in.past > 8) goto bad;
        if (kind == 0) {
            take(&in, in.have & 7);
            need(&in);
            uint32_t k = take(&in, 16), not = take(&in, 16);
            if ((k ^ not) != 0xffff) goto bad;
            /* What was read ahead goes back. */
            int64_t back = in.have / 8 - in.past;
            if (back < 0) goto bad;
            in.at -= back;
            in.bits = 0, in.have = 0, in.past = 0;
            if (in.n - in.at < k) goto bad;
            ROOM(k)
            memcpy(out + len, in.p + in.at, k);
            in.at += k, len += k;
            continue;
        }
        uint8_t lens[320];
        if (kind == 1) {
            for (int i = 0; i < 288; i++) lens[i] = i < 144 ? 8 : i < 256 ? 9 : i < 280 ? 7 : 8;
            if (!code_make(lit, lens, 288)) goto bad;
            /* 30 and 31 have a code and mean nothing. */
            for (int i = 0; i < 32; i++) lens[i] = 5;
            if (!code_make(dist, lens, 32)) goto bad;
        } else {
            int nl = (int)take(&in, 5) + 257, nd = (int)take(&in, 5) + 1, nc = (int)take(&in, 4) + 4;
            if (nl > 286 || nd > 30) goto bad;
            memset(lens, 0, 19);
            for (int i = 0; i < nc; i++) {
                need(&in);
                lens[clen_order[i]] = (uint8_t)take(&in, 3);
            }
            if (!code_make(lit, lens, 19)) goto bad;
            int i = 0;
            while (i < nl + nd) {
                need(&in);
                if (in.past > 8) goto bad;
                int s = sym(&in, lit);
                if (s < 0) goto bad;
                if (s < 16) {
                    lens[i++] = (uint8_t)s;
                    continue;
                }
                if (s == 16 && i == 0) goto bad;
                uint8_t v = s == 16 ? lens[i - 1] : 0;
                int k = s == 16 ? 3 + (int)take(&in, 2) : s == 17 ? 3 + (int)take(&in, 3) : 11 + (int)take(&in, 7);
                if (i + k > nl + nd) goto bad;
                while (k--) lens[i++] = v;
            }
            if (lens[256] == 0) goto bad;
            if (!code_make(dist, lens + nl, nd) || !code_make(lit, lens, nl)) goto bad;
        }
        for (;;) {
            need(&in);
            int s = sym(&in, lit);
            if (s >= 0 && s < 256) {
                ROOM(1)
                out[len++] = (unsigned char)s;
                /* One more fits into what is at hand. */
                s = sym(&in, lit);
                if (s >= 0 && s < 256) {
                    ROOM(1)
                    out[len++] = (unsigned char)s;
                    if (in.past > 8) goto bad;
                    continue;
                }
                need(&in);
            }
            if (s < 0 || s > 285 || in.past > 8) goto bad;
            if (s == 256) break;
            int64_t k = len_base[s - 257] + take(&in, len_more[s - 257]);
            int d = sym(&in, dist);
            if (d < 0 || d > 29) goto bad;
            int64_t back = dist_base[d] + take(&in, dist_more[d]);
            if (back > len) goto bad;
            ROOM(k)
            if (back >= k) memcpy(out + len, out + len - back, (size_t)k);
            else for (int64_t i = 0; i < k; i++) out[len + i] = out[len + i - back];
            len += k;
        }
    } while (!last);
    /* Whole bytes that were read ahead are not used. */
    int64_t back = in.have / 8 - in.past;
    if (back < 0) goto bad;
    *used = in.at - back;
    *n = len;
    *why = 0;
    free(lit);
    return out;
bad:
    free(lit);
    free(out);
    return NULL;
#undef ROOM
}

/* ------------------------------------------------------------ writing */

typedef struct {
    unsigned char *p;
    int64_t n, room;
    uint64_t bits;
    int have;
    int failed;
} output;

static void put(output *o, uint32_t v, int k) {
    o->bits |= (uint64_t)v << o->have;
    o->have += k;
    while (o->have >= 8) {
        if (o->n == o->room) {
            int64_t wider = o->room * 2 + 1024;
            unsigned char *p = realloc(o->p, (size_t)wider);
            if (!p) { o->failed = 1; o->have = 0; o->bits = 0; return; }
            o->p = p, o->room = wider;
        }
        o->p[o->n++] = (unsigned char)o->bits;
        o->bits >>= 8, o->have -= 8;
    }
}

/* The lengths of a code for symbols that are there `freq` times, none above `limit`: the
 * usual tree, and where it is too deep the lengths are moved until they fit. */
static void lengths(const uint32_t *freq, int n, int limit, uint8_t *lens) {
    int heap[288], count = 0;
    uint32_t weight[576];
    int16_t parent[576];
    memset(lens, 0, (size_t)n);
    /* Sorted by how often, the rarest first. */
    for (int i = 0; i < n; i++) {
        if (!freq[i]) continue;
        int k = count++;
        while (k > 0 && freq[heap[k - 1]] > freq[i]) heap[k] = heap[k - 1], k--;
        heap[k] = i;
    }
    if (count == 0) return;
    if (count == 1) {
        lens[heap[0]] = 1;
        return;
    }
    /* Two rows, the symbols and the pairs that were made, each in order. */
    for (int i = 0; i < count; i++) weight[i] = freq[heap[i]];
    int leaf = 0, node = count, made = count;
    while (made < 2 * count - 1) {
        int two[2];
        for (int t = 0; t < 2; t++) two[t] = leaf < count && (node >= made || weight[leaf] <= weight[node]) ? leaf++ : node++;
        weight[made] = weight[two[0]] + weight[two[1]];
        parent[two[0]] = parent[two[1]] = (int16_t)made;
        made++;
    }
    int per[32] = {0};
    uint8_t depth[576];
    depth[made - 1] = 0;
    for (int i = made - 2; i >= 0; i--) {
        depth[i] = (uint8_t)(depth[parent[i]] + 1);
        if (depth[i] > 31) depth[i] = 31;
        if (i < count) per[depth[i] > limit ? limit : depth[i]]++;
    }
    /* Too much is asked for when some were cut to `limit`: a shorter one goes down. */
    int64_t all = 0;
    for (int l = 1; l <= limit; l++) all += (int64_t)per[l] << (limit - l);
    while (all > (int64_t)1 << limit) {
        int l = limit - 1;
        while (per[l] == 0) l--;
        per[l]--;
        per[l + 1] += 2;
        per[limit]--;
        all--;
    }
    int k = 0;
    for (int l = limit; l > 0; l--) {
        for (int i = 0; i < per[l]; i++) lens[heap[k++]] = (uint8_t)l;
    }
}

static void codes(const uint8_t *lens, int n, uint16_t *out) {
    int count[16] = {0};
    uint32_t next[16], v = 0;
    for (int i = 0; i < n; i++) count[lens[i]]++;
    count[0] = 0;
    for (int l = 1; l < 16; l++) v = (v + (uint32_t)count[l - 1]) << 1, next[l] = v;
    for (int i = 0; i < n; i++) out[i] = lens[i] ? (uint16_t)turned(next[lens[i]]++, lens[i]) : 0;
}

/* What is found, before it is written: a letter, or 1 << 31 | length << 16 | distance. */
#define MOST_FOUND 32768

static int len_symbol(int len) {
    int s = 28;
    while (len_base[s] > len) s--;
    return s;
}

static int dist_symbol(int d) {
    int s = 29;
    while (dist_base[s] > d) s--;
    return s;
}

static void stored(output *o, const unsigned char *p, int64_t n, int last) {
    do {
        int64_t k = n > 65535 ? 65535 : n;
        put(o, last && k == n, 1);
        put(o, 0, 2);
        if (o->have & 7) put(o, 0, 8 - (o->have & 7));
        put(o, (uint32_t)k, 16);
        put(o, (uint32_t)k ^ 0xffff, 16);
        for (int64_t i = 0; i < k; i++) put(o, p[i], 8);
        p += k, n -= k;
    } while (n > 0 && !o->failed);
}

/* One block with what was found in `n` bytes at `p`. */
static void block(output *o, const uint32_t *found, int count, const unsigned char *p, int64_t n, int last, const uint8_t *len_sym) {
    uint32_t lf[286] = {0}, df[30] = {0}, cf[19] = {0};
    for (int i = 0; i < count; i++) {
        uint32_t f = found[i];
        if (f >> 31) lf[257 + len_sym[f >> 16 & 511]]++, df[dist_symbol((int)(f & 65535))]++;
        else lf[f]++;
    }
    lf[256] = 1;
    uint8_t ll[288], dl[32], cl[19], all[320], runs[320], more[320];
    uint16_t lc[288], dc[32], cc[19];
    lengths(lf, 286, 15, ll);
    lengths(df, 30, 15, dl);
    int nl = 286, nd = 30, k = 0;
    while (nl > 257 && !ll[nl - 1]) nl--;
    while (nd > 1 && !dl[nd - 1]) nd--;
    memcpy(all, ll, (size_t)nl);
    memcpy(all + nl, dl, (size_t)nd);
    /* The lengths themselves, with the same ones in a row counted. */
    for (int i = 0; i < nl + nd;) {
        int v = all[i], r = 1;
        while (i + r < nl + nd && all[i + r] == v) r++;
        i += r;
        if (v == 0) {
            while (r >= 11) { int t = r > 138 ? 138 : r; runs[k] = 18, more[k++] = (uint8_t)(t - 11), r -= t; }
            if (r >= 3) runs[k] = 17, more[k++] = (uint8_t)(r - 3), r = 0;
        } else {
            runs[k] = (uint8_t)v, more[k++] = 0, r--;
            while (r >= 3) { int t = r > 6 ? 6 : r; runs[k] = 16, more[k++] = (uint8_t)(t - 3), r -= t; }
        }
        while (r-- > 0) runs[k] = (uint8_t)v, more[k++] = 0;
    }
    for (int i = 0; i < k; i++) cf[runs[i]]++;
    lengths(cf, 19, 7, cl);
    int nc = 19;
    while (nc > 4 && !cl[clen_order[nc - 1]]) nc--;
    /* Which of the three kinds is the shortest, in bits. */
    int64_t extra = 0, own = 14 + 3 * nc, fixed = 0;
    for (int i = 0; i < 286; i++) {
        extra += i > 256 ? (int64_t)lf[i] * len_more[i - 257] : 0;
        own += (int64_t)lf[i] * ll[i];
        fixed += (int64_t)lf[i] * (i < 144 ? 8 : i < 256 ? 9 : i < 280 ? 7 : 8);
    }
    for (int i = 0; i < 30; i++) extra += (int64_t)df[i] * dist_more[i], own += (int64_t)df[i] * dl[i], fixed += (int64_t)df[i] * 5;
    for (int i = 0; i < 19; i++) own += (int64_t)cf[i] * (cl[i] + (i == 16 ? 2 : i == 17 ? 3 : i == 18 ? 7 : 0));
    int64_t best = own < fixed ? own : fixed;
    if ((n + (n / 65535 + 1) * 5) * 8 <= best + extra) {
        stored(o, p, n, last);
        return;
    }
    put(o, (uint32_t)last, 1);
    if (fixed <= own) {
        put(o, 1, 2);
        for (int i = 0; i < 288; i++) ll[i] = i < 144 ? 8 : i < 256 ? 9 : i < 280 ? 7 : 8;
        memset(dl, 5, 32);
        codes(ll, 288, lc);
        codes(dl, 32, dc);
    } else {
        put(o, 2, 2);
        put(o, (uint32_t)(nl - 257), 5);
        put(o, (uint32_t)(nd - 1), 5);
        put(o, (uint32_t)(nc - 4), 4);
        for (int i = 0; i < nc; i++) put(o, cl[clen_order[i]], 3);
        codes(cl, 19, cc);
        for (int i = 0; i < k; i++) {
            put(o, cc[runs[i]], cl[runs[i]]);
            if (runs[i] > 15) put(o, more[i], runs[i] == 16 ? 2 : runs[i] == 17 ? 3 : 7);
        }
        codes(ll, 286, lc);
        codes(dl, 30, dc);
    }
    for (int i = 0; i < count; i++) {
        uint32_t f = found[i];
        if (f >> 31) {
            int len = (int)(f >> 16 & 511), d = (int)(f & 65535), s = len_sym[len], t = dist_symbol(d);
            put(o, lc[257 + s] | (uint32_t)(len - len_base[s]) << ll[257 + s], ll[257 + s] + len_more[s]);
            put(o, dc[t], dl[t]);
            put(o, (uint32_t)(d - dist_base[t]), dist_more[t]);
        } else {
            put(o, lc[f], ll[f]);
        }
    }
    put(o, lc[256], ll[256]);
}

#define WINDOW 32768
#define HASH_BITS 15

static inline uint32_t hash_of(const unsigned char *p) {
    return ((uint32_t)p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16) * 0x9E3779B1u >> (32 - HASH_BITS);
}

void *ppl_deflate(const char *from, int64_t from_n, int32_t level, int64_t *n) {
    static const uint16_t tries[10] = {0, 4, 8, 16, 24, 48, 96, 256, 1024, 4096};
    const unsigned char *p = (const unsigned char *)from;
    output o = {0};
    o.room = from_n / 2 + 64;
    o.p = malloc((size_t)o.room);
    if (!o.p) return NULL;
    if (level <= 0) {
        stored(&o, p, from_n, 1);
        goto end;
    }
    if (level > 9) level = 9;
    uint8_t len_sym[259];
    for (int i = 3; i < 259; i++) len_sym[i] = (uint8_t)len_symbol(i);
    /* The last place of each hash, and of each place the one before it. */
    int64_t *head = malloc((1 << HASH_BITS) * sizeof *head + WINDOW * sizeof *head);
    uint32_t *found = malloc(MOST_FOUND * sizeof *found);
    if (!head || !found) {
        free(head), free(found), free(o.p);
        return NULL;
    }
    int64_t *prev = head + (1 << HASH_BITS);
    for (int i = 0; i < 1 << HASH_BITS; i++) head[i] = -1;
    int64_t i = 0, begun = 0;
    int count = 0;
    /* What was found one place before, when it is worth a look at the next. */
    int held = 0, held_at = 0;
    /* `lazy`: below this length the next place is tried as well. */
    int lazy = level < 4 ? 0 : level < 7 ? 32 : 258;
#define ENTER(at) \
    if ((at) + 2 < from_n) { uint32_t h_ = hash_of(p + (at)); prev[(at) & (WINDOW - 1)] = head[h_]; head[h_] = (at); }
    while (i < from_n) {
        int best = 0, far = 0;
        if (i + 2 < from_n) {
            int most = from_n - i > 258 ? 258 : (int)(from_n - i);
            int left = tries[level];
            int64_t c = head[hash_of(p + i)];
            best = held > 2 ? held : 2;
            int first = best;
            while (c >= 0 && i - c <= WINDOW && left-- > 0) {
                if (best < most && p[c + best] == p[i + best] && p[c] == p[i] && p[c + 1] == p[i + 1]) {
                    int k = 2;
                    while (k < most && p[c + k] == p[i + k]) k++;
                    if (k > best) {
                        best = k, far = (int)(i - c);
                        if (k == most) break;
                    }
                }
                int64_t before = prev[c & (WINDOW - 1)];
                if (before >= c) break;
                c = before;
            }
            if (best == first) best = 0;
            /* Three letters from far away take more room than they save. */
            if (best == 3 && far > 8192) best = 0;
        }
        if (held && best <= held) {
            /* The one before was the better one. */
            found[count++] = 1u << 31 | (uint32_t)held << 16 | (uint32_t)held_at;
            int64_t to = i - 1 + held;
            while (i < to) {
                ENTER(i)
                i++;
            }
            held = 0;
        } else {
            if (held) found[count++] = p[i - 1], held = 0;
            ENTER(i)
            if (best && best < lazy && i + 1 < from_n) {
                held = best, held_at = far;
                i++;
            } else if (best) {
                found[count++] = 1u << 31 | (uint32_t)best << 16 | (uint32_t)far;
                int64_t to = i + best;
                i++;
                while (i < to) {
                    ENTER(i)
                    i++;
                }
            } else {
                found[count++] = p[i++];
            }
        }
        if (count >= MOST_FOUND - 2 && !held) {
            block(&o, found, count, p + begun, i - begun, i == from_n, len_sym);
            begun = i, count = 0;
            if (i == from_n) begun = -1;
        }
    }
#undef ENTER
    if (held) found[count++] = 1u << 31 | (uint32_t)held << 16 | (uint32_t)held_at;
    if (begun >= 0) block(&o, found, count, p + begun, from_n - begun, 1, len_sym);
    free(head);
    free(found);
end:
    if (o.have > 0) put(&o, 0, 8 - o.have);
    if (o.failed) {
        free(o.p);
        return NULL;
    }
    *n = o.n;
    return o.p;
}
