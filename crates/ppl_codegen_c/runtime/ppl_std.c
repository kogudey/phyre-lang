
/* ------------------------------------------------------------ string and bytes methods (19.1)
 *
 * Each takes its arguments borrowed and gives back a value the caller
 * holds. A `string` counts characters and `bytes` count bytes, so the
 * functions that take or give positions have a `text` flag. */

/* The code point at p (n bytes left), and its length in *k. Bytes that
 * are not valid UTF-8 read as themselves, one at a time. */
PPL_UNUSED static uint32_t ppl_utf8_get(const char *p, int64_t n, int64_t *k) {
    const unsigned char *u = (const unsigned char *)p;
    int64_t len = ppl_utf8_size(u[0]);
    if (len > n) len = 1;
    *k = len;
    switch (len) {
    case 2: return ((uint32_t)(u[0] & 0x1F) << 6) | (u[1] & 0x3F);
    case 3: return ((uint32_t)(u[0] & 0x0F) << 12) | ((uint32_t)(u[1] & 0x3F) << 6) | (u[2] & 0x3F);
    case 4: return ((uint32_t)(u[0] & 0x07) << 18) | ((uint32_t)(u[1] & 0x3F) << 12) | ((uint32_t)(u[2] & 0x3F) << 6) | (u[3] & 0x3F);
    default: return u[0];
    }
}

PPL_UNUSED static int ppl_utf8_put(uint32_t c, char *out) {
    if (c < 0x80) { out[0] = (char)c; return 1; }
    if (c < 0x800) { out[0] = (char)(0xC0 | (c >> 6)); out[1] = (char)(0x80 | (c & 0x3F)); return 2; }
    if (c < 0x10000) {
        out[0] = (char)(0xE0 | (c >> 12)); out[1] = (char)(0x80 | ((c >> 6) & 0x3F)); out[2] = (char)(0x80 | (c & 0x3F));
        return 3;
    }
    out[0] = (char)(0xF0 | (c >> 18)); out[1] = (char)(0x80 | ((c >> 12) & 0x3F));
    out[2] = (char)(0x80 | ((c >> 6) & 0x3F)); out[3] = (char)(0x80 | (c & 0x3F));
    return 4;
}

/* Whether the bytes are valid UTF-8 (no surrogates, no overlong forms). */
PPL_UNUSED static bool ppl_utf8_valid(const char *s, int64_t n) {
    const unsigned char *p = (const unsigned char *)s;
    int64_t i = 0;
    while (i < n) {
        /* Plain ASCII is checked eight bytes at a time. */
        while (i + 8 <= n) {
            uint64_t w;
            memcpy(&w, p + i, 8);
            if (w & UINT64_C(0x8080808080808080)) break;
            i += 8;
        }
        if (i >= n) break;
        /* The last few bytes of text of 8 bytes or more: the 8 that end it,
         * read at once, instead of a byte at a time. */
        if (n - i < 8 && n >= 8) {
            uint64_t w;
            memcpy(&w, p + n - 8, 8);
            if (!(w & UINT64_C(0x8080808080808080))) break;
        }
        unsigned char c = p[i];
        if (c < 0x80) { i++; continue; }
        int64_t k;
        uint32_t min;
        if ((c >> 5) == 0x6) { k = 2; min = 0x80; }
        else if ((c >> 4) == 0xE) { k = 3; min = 0x800; }
        else if ((c >> 3) == 0x1E) { k = 4; min = 0x10000; }
        else return false;
        if (i + k > n) return false;
        for (int64_t j = 1; j < k; j++)
            if ((p[i + j] & 0xC0) != 0x80) return false;
        int64_t got;
        uint32_t cp = ppl_utf8_get(s + i, n - i, &got);
        if (cp < min || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) return false;
        i += k;
    }
    return true;
}

/* A part of s that shares its storage, held by the caller. */
PPL_UNUSED static ppl_str ppl_s_part(ppl_str s, int64_t from, int64_t to) {
    if (to <= from) return (ppl_str){"", 0, NULL};
    return ppl_str_rt((ppl_str){s.p + from, to - from, s.h});
}

/* The byte offset of character number idx (0 to the length). */
PPL_UNUSED static int64_t ppl_s_off(ppl_str s, int64_t idx) { return ppl_str_off(s, idx); }

/* The character number at byte offset off: the characters that start
 * before it. */
PPL_UNUSED static int64_t ppl_s_idx(ppl_str s, int64_t off) {
    if (off > s.len) off = s.len;
    int64_t n = 0, i = 0;
    for (; i + 8 <= off; i += 8) n += ppl_utf8_starts8(s.p + i);
    for (; i < off; i++) n += !ppl_utf8_cont(s.p[i]);
    return n;
}

/* A position as `find` reads it: negative counts from the end, and it is
 * clamped to 0 .. n (section 19.1). */
PPL_UNUSED static int64_t ppl_s_pos(int64_t p, int64_t n) {
    if (p < 0) p += n;
    if (p < 0) return 0;
    return p > n ? n : p;
}

/* A position as `slice` reads it: clamped to 0 .. n, so a negative one is
 * 0 and not counted from the end (section 19.1, December 20, 2026). */
PPL_UNUSED static int64_t ppl_s_clamp(int64_t p, int64_t n) {
    if (p < 0) return 0;
    return p > n ? n : p;
}

/* The first match of x in s at or after byte `from`, or -1. */
PPL_UNUSED static int64_t ppl_s_search(ppl_str s, ppl_str x, int64_t from) {
    if (x.len == 0) return from <= s.len ? from : -1;
    for (int64_t i = from; i + x.len <= s.len; i++)
        if (s.p[i] == x.p[0] && memcmp(s.p + i, x.p, (size_t)x.len) == 0) return i;
    return -1;
}

PPL_UNUSED static bool ppl_s_contains(ppl_str s, ppl_str x) { return ppl_s_search(s, x, 0) >= 0; }

PPL_UNUSED static bool ppl_s_starts(ppl_str s, ppl_str x) {
    return x.len <= s.len && (x.len == 0 || memcmp(s.p, x.p, (size_t)x.len) == 0);
}

PPL_UNUSED static bool ppl_s_ends(ppl_str s, ppl_str x) {
    return x.len <= s.len && (x.len == 0 || memcmp(s.p + s.len - x.len, x.p, (size_t)x.len) == 0);
}

PPL_UNUSED static int64_t ppl_s_find(ppl_str s, ppl_str x, int64_t from, bool text) {
    int64_t n = text ? ppl_str_len(s) : s.len;
    if (from > n) return -1;
    int64_t f = ppl_s_pos(from, n);
    int64_t off = text ? ppl_s_off(s, f) : f;
    int64_t at = ppl_s_search(s, x, off);
    if (at < 0) return -1;
    return text ? ppl_s_idx(s, at) : at;
}

PPL_UNUSED static int64_t ppl_s_find_last(ppl_str s, ppl_str x, bool text) {
    for (int64_t i = s.len - x.len; i >= 0; i--)
        if (x.len == 0 || memcmp(s.p + i, x.p, (size_t)x.len) == 0) return text ? ppl_s_idx(s, i) : i;
    return -1;
}

PPL_UNUSED static ppl_str ppl_s_slice(ppl_str s, int64_t start, int64_t end, bool text) {
    int64_t n = text ? ppl_str_len(s) : s.len;
    int64_t a = ppl_s_clamp(start, n), b = ppl_s_clamp(end, n);
    if (b <= a) return (ppl_str){"", 0, NULL};
    if (text) {
        a = ppl_s_off(s, a);
        b = ppl_s_off(s, b);
    }
    return ppl_s_part(s, a, b);
}

PPL_UNUSED static ppl_str ppl_s_replace(ppl_str s, ppl_str x, ppl_str y, int64_t line) {
    if (x.len == 0) ppl_panic_c(line, "replace: the text to replace is empty");
    int64_t at = ppl_s_search(s, x, 0);
    if (at < 0) return ppl_str_rt(s);
    ppl_buf b = {0};
    int64_t i = 0;
    while (at >= 0) {
        ppl_buf_add(&b, s.p + i, at - i);
        ppl_buf_add(&b, y.p, y.len);
        i = at + x.len;
        at = ppl_s_search(s, x, i);
    }
    ppl_buf_add(&b, s.p + i, s.len - i);
    return ppl_buf_done(&b);
}

#if defined(__GNUC__) && defined(__BYTE_ORDER__) && __BYTE_ORDER__ == __ORDER_LITTLE_ENDIAN__
#define PPL_REPLACE_V16 1
/* 16 bytes at once. GCC and Clang turn these into SSE2 on
 * x86-64 and NEON on ARM. A lane that matches is 0xFF, any other 0. */
typedef unsigned char ppl_v16 __attribute__((vector_size(16)));

/* Copies the rem bytes at q to out[0..32), rem <= 16, with zeros after
 * them, without reading past q + rem. */
static inline void ppl_load16(const char *q, int64_t rem, unsigned char out[32]) {
    uint64_t w[4] = {0, 0, 0, 0};
    if (rem >= 16) {
        memcpy(w, q, 16);
    } else if (rem > 8) {
        memcpy(&w[0], q, 8);
        memcpy(&w[1], q + rem - 8, 8);
        w[1] >>= (16 - rem) * 8;
    } else if (rem >= 4) {
        uint32_t x, y;
        memcpy(&x, q, 4);
        memcpy(&y, q + rem - 4, 4);
        w[0] = x | ((uint64_t)y << ((rem - 4) * 8));
    } else {
        for (int64_t k = 0; k < rem; k++) w[0] |= (uint64_t)(unsigned char)q[k] << (k * 8);
    }
    memcpy(out, w, 32);
}

/* Which of the first rem lanes of v equal one of the un patterns, as the
 * top bit of each byte of two words. */
static inline void ppl_v16_hits(const unsigned char lanes[32], int64_t rem, const ppl_v16 *pat, int un,
                                uint64_t bits[2]) {
    ppl_v16 v, any = {0};
    memcpy(&v, lanes, 16);
#pragma GCC unroll 8
    for (int k = 0; k < un; k++) any |= (ppl_v16)(v == pat[k]);
    memcpy(bits, &any, 16);
    bits[0] &= 0x8080808080808080ull;
    bits[1] &= 0x8080808080808080ull;
    if (rem < 16) {
        if (rem <= 8) {
            bits[1] = 0;
            if (rem < 8) bits[0] &= (1ull << (rem * 8)) - 1;
        } else {
            bits[1] &= (1ull << ((rem - 8) * 8)) - 1;
        }
    }
}
/* The sum of the 16 bytes of v. */
static inline int64_t ppl_v16_sum(ppl_v16 v) {
    uint64_t w[2];
    memcpy(w, &v, 16);
    int64_t t = 0;
    for (int h = 0; h < 2; h++) {
        uint64_t x = (w[h] & 0x00FF00FF00FF00FFull) + ((w[h] >> 8) & 0x00FF00FF00FF00FFull);
        t += (int64_t)((x * 0x0001000100010001ull) >> 48);
    }
    return t;
}

/* The lanes below rem, rem <= 16, as 0xFF. */
static inline ppl_v16 ppl_v16_below(int64_t rem) {
    const ppl_v16 at = {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15};
    unsigned char r = (unsigned char)rem;
    ppl_v16 rv = {r, r, r, r, r, r, r, r, r, r, r, r, r, r, r, r};
    return (ppl_v16)(at < rv);
}

/* The top bits of the bytes of bits[2], as one bit per lane. */
static inline uint32_t ppl_v16_mask(const uint64_t bits[2]) {
    uint64_t lo = ((bits[0] >> 7) * 0x0102040810204080ull) >> 56;
    uint64_t hi = ((bits[1] >> 7) * 0x0102040810204080ull) >> 56;
    return (uint32_t)(lo | (hi << 8));
}
#endif

/* The length of s with the n bytes in from replaced by the texts in to,
 * and whether any byte is replaced, for more than 8 bytes or without
 * vectors. */
PPL_UNUSED static int64_t ppl_rep_len_table(ppl_str s, const char *from, int n, const ppl_str *to, bool *hit) {
    signed char which[256];
    memset(which, -1, sizeof which);
    for (int i = 0; i < n; i++) which[(unsigned char)from[i]] = (signed char)i;
    int64_t len = s.len;
    *hit = false;
    for (int64_t i = 0; i < s.len; i++) {
        int w = which[(unsigned char)s.p[i]];
        if (w >= 0) {
            len += to[w].len - 1;
            *hit = true;
        }
    }
    return len;
}

/* Writes s with the bytes replaced to p and gives the byte after it. */
PPL_UNUSED static char *ppl_rep_put_table(char *p, ppl_str s, const char *from, int n, const ppl_str *to) {
    signed char which[256];
    memset(which, -1, sizeof which);
    for (int i = 0; i < n; i++) which[(unsigned char)from[i]] = (signed char)i;
    for (int64_t i = 0; i < s.len; i++) {
        int w = which[(unsigned char)s.p[i]];
        if (w < 0) {
            *p++ = s.p[i];
        } else if (to[w].len) {
            memcpy(p, to[w].p, (size_t)to[w].len);
            p += to[w].len;
        }
    }
    return p;
}

/* Up to 8 bytes to replace, in two steps: the
 * length, then the text. The compiler passes each byte once, and the bytes
 * and texts as constants, so once these are inlined the loops over them
 * unroll. 16 bytes are looked at together, and the text is written 16
 * bytes at a time, so ppl_rep_put needs 16 bytes of room after the end
 * of what it writes; only a hit costs more than a copy. */
static inline __attribute__((always_inline)) int64_t ppl_rep_len(ppl_str s, const char *from, int n,
                                                                 const ppl_str *to, bool *hit) {
#ifdef PPL_REPLACE_V16
    if (n > 8) return ppl_rep_len_table(s, from, n, to, hit);
    ppl_v16 pat[8] = {{0}};
#pragma GCC unroll 8
    for (int k = 0; k < n; k++) {
        unsigned char c = (unsigned char)from[k];
        pat[k] = (ppl_v16){c, c, c, c, c, c, c, c, c, c, c, c, c, c, c, c};
    }
    unsigned char lanes[32];
    int64_t len = s.len;
    bool small = true;
#pragma GCC unroll 8
    for (int k = 0; k < n; k++) small = small && to[k].len <= 255;
    if (small) {
        /* No branch per hit: each lane that matches adds its
         * replacement's length and takes away its own byte. */
        int64_t add = 0, hits = 0;
        for (int64_t i = 0; i < s.len; i += 16) {
            int64_t rem = s.len - i < 16 ? s.len - i : 16;
            ppl_load16(s.p + i, rem, lanes);
            ppl_v16 v, w = {0}, c = {0}, live = ppl_v16_below(rem);
            memcpy(&v, lanes, 16);
#pragma GCC unroll 8
            for (int k = 0; k < n; k++) {
                ppl_v16 e = (ppl_v16)(v == pat[k]) & live;
                unsigned char l = (unsigned char)to[k].len;
                w += e & (ppl_v16){l, l, l, l, l, l, l, l, l, l, l, l, l, l, l, l};
                c -= e;
            }
            add += ppl_v16_sum(w);
            hits += ppl_v16_sum(c);
        }
        *hit = hits != 0;
        return len + add - hits;
    }
    uint64_t bits[2];
    uint64_t any = 0;
    for (int64_t i = 0; i < s.len; i += 16) {
        ppl_load16(s.p + i, s.len - i, lanes);
        ppl_v16_hits(lanes, s.len - i, pat, n, bits);
        any |= bits[0] | bits[1];
        for (int h = 0; h < 2; h++)
            for (uint64_t m = bits[h]; m; m &= m - 1) {
                char c = (char)lanes[h * 8 + (__builtin_ctzll(m) >> 3)];
#pragma GCC unroll 8
                for (int k = 0; k < n; k++)
                    if (c == from[k]) {
                        len += to[k].len - 1;
                        break;
                    }
            }
    }
    *hit = any != 0;
    return len;
#else
    return ppl_rep_len_table(s, from, n, to, hit);
#endif
}

static inline __attribute__((always_inline)) char *ppl_rep_put(char *p, ppl_str s, const char *from, int n,
                                                               const ppl_str *to, bool hit) {
    if (!hit) {
        if (s.len) memcpy(p, s.p, (size_t)s.len);
        return p + s.len;
    }
#ifdef PPL_REPLACE_V16
    if (n > 8) return ppl_rep_put_table(p, s, from, n, to);
    ppl_v16 pat[8] = {{0}};
#pragma GCC unroll 8
    for (int k = 0; k < n; k++) {
        unsigned char c = (unsigned char)from[k];
        pat[k] = (ppl_v16){c, c, c, c, c, c, c, c, c, c, c, c, c, c, c, c};
    }
    unsigned char lanes[32];
    uint64_t bits[2];
    bool short_to = true;
#pragma GCC unroll 8
    for (int k = 0; k < n; k++) short_to = short_to && to[k].len <= 16;
    if (short_to) {
        /* Each replacement padded to 16 bytes, so a hit copies 16 bytes
         * from the one it picks without a branch on which byte it is, and
         * one loop runs over the hits of all 16 lanes. */
        char pad[8][16];
        int64_t plen[8];
#pragma GCC unroll 8
        for (int k = 0; k < n; k++) {
            memset(pad[k], 0, 16);
            if (to[k].len) memcpy(pad[k], to[k].p, (size_t)to[k].len);
            plen[k] = to[k].len;
        }
        for (int64_t i = 0; i < s.len; i += 16) {
            int64_t rem = s.len - i < 16 ? s.len - i : 16;
            ppl_load16(s.p + i, rem, lanes);
            ppl_v16_hits(lanes, rem, pat, n, bits);
            int64_t at = 0;
            memcpy(p, lanes, 16);
            for (uint32_t m = ppl_v16_mask(bits); m; m &= m - 1) {
                int64_t b = __builtin_ctz(m);
                p += b - at;
                char c = (char)lanes[b];
                int64_t w = 0;
#pragma GCC unroll 8
                for (int k = 1; k < n; k++) w = c == from[k] ? k : w;
                __asm__("" : "+r"(w));
                memcpy(p, pad[w], 16);
                p += plen[w];
                at = b + 1;
                memcpy(p, lanes + at, 16);
            }
            p += rem - at;
        }
        return p;
    }
    for (int64_t i = 0; i < s.len; i += 16) {
        int64_t rem = s.len - i < 16 ? s.len - i : 16;
        ppl_load16(s.p + i, rem, lanes);
        ppl_v16_hits(lanes, rem, pat, n, bits);
        int64_t at = 0; /* the first lane not yet written */
        memcpy(p, lanes, 16);
        for (int h = 0; h < 2; h++)
            for (uint64_t m = bits[h]; m; m &= m - 1) {
                int64_t b = h * 8 + (__builtin_ctzll(m) >> 3);
                p += b - at;
#pragma GCC unroll 8
                for (int k = 0; k < n; k++)
                    if ((char)lanes[b] == from[k]) {
                        if (to[k].len) memcpy(p, to[k].p, (size_t)to[k].len);
                        p += to[k].len;
                        break;
                    }
                at = b + 1;
                memcpy(p, lanes + at, 16);
            }
        p += rem - at;
    }
    return p;
#else
    return ppl_rep_put_table(p, s, from, n, to);
#endif
}

/* `s.replace(a, x).replace(b, y) …` with one-byte texts to replace, in one
 * pass. The compiler fuses a chain only when no later byte
 * appears in an earlier replacement, so one pass gives what the chain
 * gives. A string with nothing to replace is shared, not copied. */
PPL_UNUSED static inline __attribute__((always_inline)) ppl_str
ppl_s_replace_set(ppl_str s, const char *from, int n, const ppl_str *to) {
    bool hit;
    int64_t len = ppl_rep_len(s, from, n, to, &hit);
    if (!hit) return ppl_str_rt(s);
    char *p;
    ppl_str r = ppl_str_new_room(len, 16, &p);
    if (p) ppl_rep_put(p, s, from, n, to, true);
    return r;
}

/* A growing array of strings, for split, lines and chars. */
typedef struct { ppl_vec v; int64_t n; } ppl_s_list;

PPL_UNUSED static void ppl_s_list_add(ppl_s_list *l, ppl_str s) {
    if (!l->v.h || l->n == l->v.h->cap) {
        int64_t cap = l->v.h ? l->v.h->cap * 2 : 8;
        ppl_vh *h = ppl_vh_alloc((int64_t)sizeof(ppl_str), cap);
        if (l->v.h) {
            memcpy(h + 1, l->v.h + 1, sizeof(ppl_str) * (size_t)l->n);
            ppl_free(l->v.h);
        }
        l->v.h = h;
    }
    ((ppl_str *)(l->v.h + 1))[l->n++] = s;
    l->v.h->len = l->n;
}

PPL_UNUSED static ppl_vec ppl_s_split(ppl_str s, ppl_str x, int64_t line) {
    if (x.len == 0) ppl_panic_c(line, "split: the separator is empty");
    ppl_s_list l = {{NULL}, 0};
    int64_t i = 0, at;
    while ((at = ppl_s_search(s, x, i)) >= 0) {
        ppl_s_list_add(&l, ppl_s_part(s, i, at));
        i = at + x.len;
    }
    ppl_s_list_add(&l, ppl_s_part(s, i, s.len));
    return l.v;
}

/* Lines end with \n or \r\n; a newline at the very end starts no line. */
PPL_UNUSED static ppl_vec ppl_s_lines(ppl_str s) {
    ppl_s_list l = {{NULL}, 0};
    int64_t i = 0;
    while (i < s.len) {
        const char *nl = memchr(s.p + i, '\n', (size_t)(s.len - i));
        int64_t end = nl ? nl - s.p : s.len;
        int64_t cut = end > i && s.p[end - 1] == '\r' ? end - 1 : end;
        ppl_s_list_add(&l, ppl_s_part(s, i, cut));
        i = end + 1;
    }
    return l.v;
}

PPL_UNUSED static ppl_vec ppl_s_chars(ppl_str s) {
    ppl_s_list l = {{NULL}, 0};
    for (int64_t i = 0; i < s.len;) {
        int64_t k = ppl_utf8_size((unsigned char)s.p[i]);
        if (i + k > s.len) k = s.len - i;
        ppl_s_list_add(&l, ppl_s_part(s, i, i + k));
        i += k;
    }
    return l.v;
}

PPL_UNUSED static ppl_str ppl_s_repeat(ppl_str s, int64_t n, int64_t line) {
    if (n < 0) ppl_panic_c(line, "repeat: the count is negative");
    if (n == 0 || s.len == 0) return (ppl_str){"", 0, NULL};
    if (n == 1) return ppl_str_rt(s);
    if (s.len > INT64_MAX / n) ppl_panic_c(line, "repeat: the result is too long");
    char *p;
    ppl_str r = ppl_str_new(s.len * n, &p);
    for (int64_t i = 0; i < n; i++) memcpy(p + i * s.len, s.p, (size_t)s.len);
    return r;
}

PPL_UNUSED static uint32_t ppl_case_lookup(uint32_t c, const ppl_case_run *rs, int64_t nr, const ppl_case_multi *ms, int64_t nm, const char **multi, int32_t *mlen) {
    *multi = NULL;
    int64_t lo = 0, hi = nm - 1;
    while (lo <= hi) {
        int64_t mid = (lo + hi) / 2;
        if (ms[mid].cp == c) { *multi = ms[mid].to; *mlen = ms[mid].len; return c; }
        if (ms[mid].cp < c) lo = mid + 1; else hi = mid - 1;
    }
    lo = 0;
    hi = nr - 1;
    while (lo <= hi) {
        int64_t mid = (lo + hi) / 2;
        if (c < rs[mid].lo) hi = mid - 1;
        else if (c > rs[mid].hi) lo = mid + 1;
        else return (c - rs[mid].lo) % (uint32_t)rs[mid].step == 0 ? (uint32_t)((int32_t)c + rs[mid].delta) : c;
    }
    return c;
}

PPL_UNUSED static bool ppl_sigma_in(uint32_t c, const ppl_sigma_range *r, int64_t n) {
    int64_t lo = 0, hi = n - 1;
    while (lo <= hi) {
        int64_t mid = (lo + hi) / 2;
        if (c < r[mid].lo) hi = mid - 1;
        else if (c > r[mid].hi) lo = mid + 1;
        else return true;
    }
    return false;
}

/* Whether the capital sigma of two bytes at `at` ends a word: the nearest
 * character before it that is not case ignorable is a cased letter, and
 * the nearest after it is not. */
PPL_UNUSED static bool ppl_final_sigma(ppl_str s, int64_t at) {
    const int64_t ncased = (int64_t)(sizeof ppl_cased_ranges / sizeof *ppl_cased_ranges);
    const int64_t nskip = (int64_t)(sizeof ppl_ignorable_ranges / sizeof *ppl_ignorable_ranges);
    bool before = false;
    for (int64_t i = at; i > 0;) {
        do i--; while (i > 0 && ppl_utf8_cont(s.p[i]));
        int64_t k;
        uint32_t c = ppl_utf8_get(s.p + i, s.len - i, &k);
        if (ppl_sigma_in(c, ppl_ignorable_ranges, nskip)) continue;
        before = ppl_sigma_in(c, ppl_cased_ranges, ncased);
        break;
    }
    if (!before) return false;
    for (int64_t i = at + 2; i < s.len;) {
        int64_t k;
        uint32_t c = ppl_utf8_get(s.p + i, s.len - i, &k);
        i += k;
        if (ppl_sigma_in(c, ppl_ignorable_ranges, nskip)) continue;
        return !ppl_sigma_in(c, ppl_cased_ranges, ncased);
    }
    return true;
}

PPL_UNUSED static ppl_str ppl_s_case(ppl_str s, bool up) {
    const ppl_case_run *rs = up ? ppl_upper_runs : ppl_lower_runs;
    const ppl_case_multi *ms = up ? ppl_upper_multi : ppl_lower_multi;
    int64_t nr = up ? (int64_t)(sizeof ppl_upper_runs / sizeof *rs) : (int64_t)(sizeof ppl_lower_runs / sizeof *rs);
    int64_t nm = up ? (int64_t)(sizeof ppl_upper_multi / sizeof *ms) : (int64_t)(sizeof ppl_lower_multi / sizeof *ms);
    ppl_buf b = {0};
    bool changed = false;
    for (int64_t i = 0; i < s.len;) {
        int64_t k;
        uint32_t c = ppl_utf8_get(s.p + i, s.len - i, &k);
        const char *multi;
        int32_t mlen;
        uint32_t d;
        if (c < 0x80) d = up ? (c >= 'a' && c <= 'z' ? c - 32 : c) : (c >= 'A' && c <= 'Z' ? c + 32 : c), multi = NULL;
        else d = ppl_case_lookup(c, rs, nr, ms, nm, &multi, &mlen);
        if (c == 0x3A3 && !up && ppl_final_sigma(s, i)) d = 0x3C2;
        if (multi) {
            ppl_buf_add(&b, multi, mlen);
            changed = true;
        } else if (d != c) {
            char tmp[4];
            ppl_buf_add(&b, tmp, ppl_utf8_put(d, tmp));
            changed = true;
        } else {
            ppl_buf_add(&b, s.p + i, k);
        }
        i += k;
    }
    if (!changed) {
        ppl_buf_free(&b);
        return ppl_str_rt(s);
    }
    return ppl_buf_done(&b);
}

PPL_UNUSED static ppl_str ppl_s_lower(ppl_str s) { return ppl_s_case(s, false); }
PPL_UNUSED static ppl_str ppl_s_upper(ppl_str s) { return ppl_s_case(s, true); }

/* Unicode Alphabetic, from the table in ppl_alpha.h. */
PPL_UNUSED static bool ppl_is_alpha(uint32_t c) {
    if (c < 0x80) return (c | 32) >= 'a' && (c | 32) <= 'z';
    int64_t lo = 0, hi = (int64_t)(sizeof ppl_alpha_ranges / sizeof *ppl_alpha_ranges) - 1;
    while (lo <= hi) {
        int64_t mid = (lo + hi) / 2;
        if (c < ppl_alpha_ranges[mid].lo) hi = mid - 1;
        else if (c > ppl_alpha_ranges[mid].hi) lo = mid + 1;
        else return true;
    }
    return false;
}

/* `s.is_letter()`: not empty, and every character is Alphabetic. */
PPL_UNUSED static bool ppl_s_is_letter(ppl_str s) {
    if (s.len == 0) return false;
    for (int64_t i = 0; i < s.len;) {
        int64_t k;
        uint32_t c = ppl_utf8_get(s.p + i, s.len - i, &k);
        if (!ppl_is_alpha(c)) return false;
        i += k;
    }
    return true;
}

/* Unicode White_Space. */
PPL_UNUSED static bool ppl_is_space(uint32_t c) {
    return (c >= 0x09 && c <= 0x0D) || c == 0x20 || c == 0x85 || c == 0xA0 || c == 0x1680 ||
           (c >= 0x2000 && c <= 0x200A) || c == 0x2028 || c == 0x2029 || c == 0x202F || c == 0x205F || c == 0x3000;
}

/* where: 1 the start, 2 the end, 3 both. */
PPL_UNUSED static ppl_str ppl_s_trim(ppl_str s, int where) {
    int64_t a = 0, b = s.len;
    if (where & 1) {
        while (a < b) {
            int64_t k;
            if (!ppl_is_space(ppl_utf8_get(s.p + a, b - a, &k))) break;
            a += k;
        }
    }
    if (where & 2) {
        while (b > a) {
            int64_t start = b - 1;
            while (start > a && ((unsigned char)s.p[start] & 0xC0) == 0x80 && b - start < 4) start--;
            int64_t k;
            uint32_t c = ppl_utf8_get(s.p + start, b - start, &k);
            if (start + k != b || !ppl_is_space(c)) break;
            b = start;
        }
    }
    return ppl_s_part(s, a, b);
}

/* Pads to `length` characters with copies of `with`, the last copy cut
 * to fit, at the start or the end. */
PPL_UNUSED static ppl_str ppl_s_pad(ppl_str s, int64_t length, ppl_str with, bool at_start, int64_t line) {
    int64_t have = ppl_str_len(s);
    if (have >= length) return ppl_str_rt(s);
    if (with.len == 0) ppl_panic_c(line, "pad: the padding text is empty");
    int64_t need = length - have, wn = ppl_str_len(with);
    ppl_buf b = {0};
    if (!at_start) ppl_buf_str(&b, s);
    while (need >= wn) {
        ppl_buf_str(&b, with);
        need -= wn;
    }
    if (need > 0) ppl_buf_add(&b, with.p, ppl_s_off(with, need));
    if (at_start) ppl_buf_str(&b, s);
    return ppl_buf_done(&b);
}

/* ------------------------------------------------------------ number methods (19.3) */

PPL_UNUSED static ppl_str ppl_n_to_base(uint64_t mag, bool neg, int64_t base, int64_t line) {
    if (base < 2 || base > 36) {
        char m[80];
        snprintf(m, sizeof m, "to_base: the base %" PRId64 " is not from 2 to 36", base);
        ppl_panic_c(line, m);
    }
    char buf[72];
    int i = (int)sizeof buf;
    do {
        buf[--i] = "0123456789abcdefghijklmnopqrstuvwxyz"[mag % (uint64_t)base];
        mag /= (uint64_t)base;
    } while (mag);
    if (neg) buf[--i] = '-';
    char *p;
    ppl_str r = ppl_str_new((int64_t)sizeof buf - i, &p);
    memcpy(p, buf + i, sizeof buf - (size_t)i);
    return r;
}

/* `round(digits)`: rounds the shortest decimal text that reads back as x,
 * half away from zero, so 2.675.round(2) is 2.68 as it is written. */
PPL_UNUSED static double ppl_n_round(double x, int64_t digits) {
    if (!isfinite(x) || x == 0) return x;
    if (digits > 400) return x;
    if (digits < -400) return x < 0 ? -0.0 : 0.0;
    char text[40];
    for (int p = 0; p <= 16; p++) {
        snprintf(text, sizeof text, "%.*e", p, x);
        if (strtod(text, NULL) == x) break;
    }
    /* text is "-d.ddde+XX": collect the digits and the exponent. */
    char d[24];
    int nd = 0;
    const char *t = text;
    bool neg = *t == '-';
    if (neg) t++;
    for (; *t && *t != 'e'; t++)
        if (*t >= '0' && *t <= '9') d[nd++] = *t;
    int64_t ex = strtol(t + 1, NULL, 10);
    int64_t keep = ex + 1 + digits;
    if (keep >= nd) return x;
    if (keep < 0) return neg ? -0.0 : 0.0;
    bool up = d[keep] >= '5';
    char out[64];
    int64_t n = keep;
    char m[24];
    memcpy(m, d, (size_t)n);
    int64_t shift = 0;
    if (up) {
        int64_t i = n - 1;
        while (i >= 0 && m[i] == '9') m[i--] = '0';
        if (i >= 0) m[i]++;
        else {
            memmove(m + 1, m, (size_t)n);
            m[0] = '1';
            n++;
            shift = 1;
        }
    }
    if (n == 0) return neg ? -0.0 : 0.0;
    m[n] = 0;
    snprintf(out, sizeof out, "%s0.%se%" PRId64, neg ? "-" : "", m, ex + 1 + shift);
    return strtod(out, NULL);
}

/* ------------------------------------------------------------ the standard library (section 19)
 *
 * The functions that std modules declare in `extern c` blocks are named
 * pplx_<module>_<name>. Like the methods above, they borrow their
 * arguments and give back values the caller holds. */

/* std.math */
PPL_UNUSED static double pplx_std_math_sqrt(double x) { return sqrt(x); }
PPL_UNUSED static double pplx_std_math_pow(double x, double y) { return pow(x, y); }
PPL_UNUSED static double pplx_std_math_exp(double x) { return exp(x); }
PPL_UNUSED static double pplx_std_math_log(double x) { return log(x); }
PPL_UNUSED static double pplx_std_math_log10(double x) { return log10(x); }
PPL_UNUSED static double pplx_std_math_sin(double x) { return sin(x); }
PPL_UNUSED static double pplx_std_math_cos(double x) { return cos(x); }
PPL_UNUSED static double pplx_std_math_tan(double x) { return tan(x); }
PPL_UNUSED static double pplx_std_math_asin(double x) { return asin(x); }
PPL_UNUSED static double pplx_std_math_acos(double x) { return acos(x); }
PPL_UNUSED static double pplx_std_math_atan(double x) { return atan(x); }
PPL_UNUSED static double pplx_std_math_atan2(double y, double x) { return atan2(y, x); }

/* ------------------------------------------------------------ descriptors
 *
 * Every descriptor is made close-on-exec in the call that opens it. Set
 * afterwards, a program that another thread starts in between would keep
 * it, and a pipe then stays open until that program ends. */

#ifdef __linux__
#include <sys/socket.h>
/* C libraries declare these only for _GNU_SOURCE. */
extern int pipe2(int p[2], int flags);
extern int accept4(int fd, struct sockaddr *addr, socklen_t *len, int flags);
#else
PPL_UNUSED static void ppl_fd_cloexec(int fd) {
    int f = fcntl(fd, F_GETFD);
    if (f >= 0) fcntl(fd, F_SETFD, f | FD_CLOEXEC);
}
#endif

/* ------------------------------------------------------------ errors from the system
 *
 * A function that can fail sets these for the thread and returns an empty
 * value; the std module's PPL code then reads them with last_kind() and
 * last_message() and makes the error record (std.fs not_found and so on).
 * Kinds: 0 none, 1 not found, 2 permission denied, 3 already exists,
 * 4 any other failure. */

PPL_STATE _Thread_local int ppl_os_kind;
PPL_STATE _Thread_local char ppl_os_msg[512];

/* Text from the system as a string. The system's names and messages may be
 * any bytes; each one that is not UTF-8 becomes U+FFFD, since a string
 * holds only valid text. */
PPL_UNUSED static ppl_str ppl_sys_str(const char *c) {
    int64_t n = (int64_t)strlen(c);
    if (ppl_utf8_valid(c, n)) return ppl_cstr(c);
    ppl_buf b = {0};
    for (int64_t i = 0; i < n;) {
        int64_t k = ppl_utf8_size((unsigned char)c[i]);
        if (k <= n - i && ppl_utf8_valid(c + i, k)) {
            ppl_buf_add(&b, c + i, k);
            i += k;
        } else {
            ppl_buf_add(&b, "\xEF\xBF\xBD", 3);
            i++;
        }
    }
    return ppl_buf_done(&b);
}

/* How many bytes of s to show in a message: at most `max`, and no part of
 * a character. */
PPL_UNUSED static int ppl_cut(ppl_str s, int max) {
    if (s.len <= max) return (int)s.len;
    while (max > 0 && ((unsigned char)s.p[max] & 0xC0) == 0x80) max--;
    return max;
}

/* "No such file" reads better in lower case after a colon. */
PPL_UNUSED static const char *ppl_lower(const char *text) {
    static _Thread_local char low[200];
    snprintf(low, sizeof low, "%s", text);
    if (low[0] >= 'A' && low[0] <= 'Z' && low[1] >= 'a' && low[1] <= 'z') low[0] = (char)(low[0] + 32);
    return low;
}

PPL_UNUSED static const char *ppl_why(int err) { return ppl_lower(strerror(err)); }

PPL_UNUSED static void ppl_os_ok(void) { ppl_os_kind = 0; ppl_os_msg[0] = 0; }

/* Sets the error from errno for `what` (such as "cannot read") on path. */
PPL_UNUSED static void ppl_os_fail(const char *what, ppl_str path, int err) {
    ppl_os_kind = err == ENOENT || err == ENOTDIR ? 1 : err == EACCES || err == EPERM ? 2 : err == EEXIST ? 3 : 4;
    const char *why = ppl_why(err);
    snprintf(ppl_os_msg, sizeof ppl_os_msg, "%s \"%.*s\": %s", what, ppl_cut(path, 300), path.p, why);
}

PPL_UNUSED static void ppl_os_fail_text(int kind, const char *what, ppl_str path, const char *why) {
    ppl_os_kind = kind;
    snprintf(ppl_os_msg, sizeof ppl_os_msg, "%s \"%.*s\": %s", what, ppl_cut(path, 300), path.p, why);
}

/* A path as a C string; NULL (with the error set) when it is empty or
 * holds a 0 byte. */
PPL_UNUSED static char *ppl_os_path(ppl_str p, const char *what) {
    if (p.len == 0) {
        ppl_os_fail(what, p, ENOENT);
        return NULL;
    }
    if (memchr(p.p, 0, (size_t)p.len)) {
        ppl_os_fail_text(4, what, p, "the path holds a 0 byte");
        return NULL;
    }
    char *c = ppl_alloc((size_t)p.len + 1);
    memcpy(c, p.p, (size_t)p.len);
    c[p.len] = 0;
    return c;
}

/* std.fs */

PPL_UNUSED static int64_t pplx_std_fs_last_kind(void) { return ppl_os_kind; }
PPL_UNUSED static ppl_str pplx_std_fs_last_message(void) { return ppl_sys_str(ppl_os_msg); }

PPL_UNUSED static ppl_str ppl_fs_read(ppl_str path, bool text) {
    ppl_os_ok();
    ppl_str none = {"", 0, NULL};
    char *c = ppl_os_path(path, "cannot read");
    if (!c) return none;
    FILE *f = fopen(c, "rbe");
    ppl_free(c);
    if (!f) {
        ppl_os_fail("cannot read", path, errno);
        return none;
    }
    ppl_buf b = {0};
    char chunk[65536];
    size_t n;
    while ((n = fread(chunk, 1, sizeof chunk, f)) > 0) ppl_buf_add(&b, chunk, (int64_t)n);
    int bad = ferror(f) ? errno : 0;
    fclose(f);
    if (bad) {
        ppl_buf_free(&b);
        ppl_os_fail("cannot read", path, bad ? bad : EIO);
        return none;
    }
    if (text && !ppl_utf8_valid(b.p, b.len)) {
        ppl_buf_free(&b);
        ppl_os_fail_text(4, "cannot read", path, "the file is not valid UTF-8");
        return none;
    }
    return ppl_buf_done(&b);
}

PPL_UNUSED static ppl_str pplx_std_fs_read_text_c(ppl_str path) { return ppl_fs_read(path, true); }
PPL_UNUSED static ppl_str pplx_std_fs_read_bytes_c(ppl_str path) { return ppl_fs_read(path, false); }

PPL_STATE int64_t ppl_fs_tmp_n;

/* The descriptor of this program that a path such as /proc/self/fd/1 names,
 * or -1. /dev/stdout is a link to that one. */
static int ppl_fs_own_fd(const char *c) {
    const char *n = strncmp(c, "/proc/self/fd/", 14) == 0 ? c + 14 : strncmp(c, "/dev/fd/", 8) == 0 ? c + 8 : "";
    size_t len = strlen(n);
    return len > 0 && len < 9 && strspn(n, "0123456789") == len ? atoi(n) : -1;
}

/* The file that path c names once links are followed, from malloc; it need
 * not exist. NULL with errno set when there are too many links. */
static char *ppl_fs_target(const char *c) {
    char *at = strdup(c);
    if (!at) ppl_oom();
    struct stat st;
    for (int links = 0; ppl_fs_own_fd(at) < 0 && lstat(at, &st) == 0 && S_ISLNK(st.st_mode); links++) {
        char to[4097];
        ssize_t n = readlink(at, to, sizeof to);
        if (n == (ssize_t)sizeof to) errno = ENAMETOOLONG;
        if (links == 40) errno = ELOOP;
        if (n < 0 || n == (ssize_t)sizeof to || links == 40) {
            free(at);
            return NULL;
        }
        /* A relative link starts from the folder it is in. */
        const char *slash = to[0] == '/' ? NULL : strrchr(at, '/');
        size_t dir = slash ? (size_t)(slash - at) + 1 : 0;
        char *next = malloc(dir + (size_t)n + 1);
        if (!next) ppl_oom();
        memcpy(next, at, dir);
        memcpy(next + dir, to, (size_t)n);
        next[dir + (size_t)n] = 0;
        free(at);
        at = next;
    }
    return at;
}

/* Makes and opens a new file in the folder of `target`; its path, from
 * malloc, goes in *tmp. -1 with errno set on failure. The name is short,
 * so a target with the longest name allowed works, and a file or link
 * that is there already is left alone. */
static int ppl_fs_tmp(const char *target, mode_t mode, char **tmp) {
    const char *slash = strrchr(target, '/');
    size_t dir = slash ? (size_t)(slash - target) + 1 : 0;
    char *t = malloc(dir + 64);
    if (!t) ppl_oom();
    memcpy(t, target, dir);
    for (int tries = 0; tries < 1000; tries++) {
        snprintf(t + dir, 64, ".ppl-tmp-%ld-%" PRId64, (long)getpid(), __atomic_fetch_add(&ppl_fs_tmp_n, 1, __ATOMIC_RELAXED));
        int fd = open(t, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, mode);
        if (fd >= 0) {
            *tmp = t;
            return fd;
        }
        if (errno != EEXIST) break;
    }
    int e = errno;
    free(t);
    errno = e;
    return -1;
}

/* Writes data to fd and closes it; 0 or an errno. */
static int ppl_fs_put(int fd, ppl_str data, bool sync) {
    int64_t done = 0;
    int err = 0;
    while (!err && done < data.len) {
        int64_t left = data.len - done;
        ssize_t w = write(fd, data.p + done, left > (INT64_C(1) << 30) ? (size_t)1 << 30 : (size_t)left);
        if (w >= 0) done += w;
        else if (errno != EINTR) err = errno;
    }
    if (!err && sync && fsync(fd) != 0) err = errno;
    if (close(fd) != 0 && !err) err = errno;
    return err;
}

/* Writes the file whole: into a temporary file beside it, then renamed
 * over it, so a crash never leaves half a file (section 19.4). A link is
 * followed, and something that is not a file, such as /dev/stdout or a
 * named pipe, is written to as it is. A new file gets `mode`, less the
 * umask. Gives 0 or an errno. */
static int ppl_fs_replace(const char *c, ppl_str data, mode_t mode) {
    struct stat st, at;
    bool old = stat(c, &st) == 0;
    if (!old && errno != ENOENT) return errno;
    if (old && S_ISDIR(st.st_mode)) return EISDIR;
    char *target = ppl_fs_target(c);
    if (!target) return errno;
    /* Some links in /proc have a text that does not lead to their file. */
    int own = ppl_fs_own_fd(target);
    bool in_place = own >= 0 || (old && (!S_ISREG(st.st_mode) || lstat(target, &at) != 0 || at.st_dev != st.st_dev || at.st_ino != st.st_ino));
    char *tmp = NULL;
    if (in_place) fflush(stdout);
    int fd = own >= 0 ? fcntl(own, F_DUPFD_CLOEXEC, 3) : in_place ? open(c, O_WRONLY | O_TRUNC | O_CLOEXEC) : ppl_fs_tmp(target, old ? 0600 : mode, &tmp);
    int err = fd < 0 ? errno : 0;
    if (!err) {
        /* Keep the mode of a file that is replaced. */
        if (tmp && old) (void)!fchmod(fd, st.st_mode & 07777);
        err = ppl_fs_put(fd, data, tmp != NULL);
    }
    if (tmp && !err && rename(tmp, target) != 0) err = errno;
    if (tmp && err) unlink(tmp);
    free(tmp);
    free(target);
    return err;
}

PPL_UNUSED static void ppl_fs_write(ppl_str path, ppl_str data, bool append, mode_t mode) {
    ppl_os_ok();
    const char *what = append ? "cannot append to" : "cannot write";
    char *c = ppl_os_path(path, what);
    if (!c) return;
    int err = 0;
    if (append) {
        int fd = open(c, O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC, mode);
        err = fd < 0 ? errno : ppl_fs_put(fd, data, false);
    } else {
        err = ppl_fs_replace(c, data, mode);
    }
    if (err) ppl_os_fail(what, path, err);
    ppl_free(c);
}

PPL_UNUSED static void pplx_std_fs_write_c(ppl_str path, ppl_str data, bool append) { ppl_fs_write(path, data, append, 0666); }

/* For `copy`: a new file gets the mode of the one copied. */
PPL_UNUSED static void pplx_std_fs_write_like_c(ppl_str path, ppl_str data, ppl_str from) {
    struct stat st;
    char *c = ppl_os_path(from, "cannot read");
    if (!c) return;
    mode_t mode = stat(c, &st) == 0 ? st.st_mode & 0777 : 0600;
    ppl_free(c);
    ppl_fs_write(path, data, false, mode);
}

PPL_UNUSED static bool pplx_std_fs_exists(ppl_str path) {
    char *c = ppl_os_path(path, "cannot check");
    if (!c) return false;
    struct stat st;
    bool ok = stat(c, &st) == 0;
    ppl_free(c);
    return ok;
}

PPL_STATE _Thread_local struct stat ppl_fs_st;

PPL_UNUSED static void pplx_std_fs_stat_c(ppl_str path, bool follow) {
    ppl_os_ok();
    char *c = ppl_os_path(path, "cannot read the details of");
    if (!c) return;
    if ((follow ? stat(c, &ppl_fs_st) : lstat(c, &ppl_fs_st)) != 0) ppl_os_fail("cannot read the details of", path, errno);
    ppl_free(c);
}

PPL_UNUSED static bool pplx_std_fs_stat_is_link(void) { return S_ISLNK(ppl_fs_st.st_mode); }
PPL_UNUSED static bool pplx_std_fs_stat_is_socket(void) { return S_ISSOCK(ppl_fs_st.st_mode); }
/* The permission bits and the set-id and sticky bits, as chmod takes them. */
PPL_UNUSED static int64_t pplx_std_fs_stat_mode(void) { return (int64_t)(ppl_fs_st.st_mode & 07777); }
PPL_UNUSED static int64_t pplx_std_fs_stat_owner(void) { return (int64_t)ppl_fs_st.st_uid; }
PPL_UNUSED static int64_t pplx_std_fs_stat_group(void) { return (int64_t)ppl_fs_st.st_gid; }
PPL_UNUSED static int64_t pplx_std_fs_stat_device(void) { return (int64_t)ppl_fs_st.st_dev; }
PPL_UNUSED static int64_t pplx_std_fs_stat_inode(void) { return (int64_t)ppl_fs_st.st_ino; }
/* fs.set_umask: the old mask. */
PPL_UNUSED static int64_t pplx_std_fs_set_umask_c(int64_t mask) { return (int64_t)umask((mode_t)(mask & 0777)); }

PPL_UNUSED static int64_t pplx_std_fs_stat_size(void) { return (int64_t)ppl_fs_st.st_size; }
PPL_UNUSED static int64_t pplx_std_fs_stat_modified(void) {
#ifdef __APPLE__
    return (int64_t)ppl_fs_st.st_mtimespec.tv_sec * 1000000000 + ppl_fs_st.st_mtimespec.tv_nsec;
#else
    return (int64_t)ppl_fs_st.st_mtim.tv_sec * 1000000000 + ppl_fs_st.st_mtim.tv_nsec;
#endif
}
PPL_UNUSED static bool pplx_std_fs_stat_is_dir(void) { return S_ISDIR(ppl_fs_st.st_mode); }
PPL_UNUSED static bool pplx_std_fs_stat_is_file(void) { return S_ISREG(ppl_fs_st.st_mode); }

PPL_UNUSED static int ppl_fs_name_cmp(const void *a, const void *b) { return ppl_str_cmp(*(const ppl_str *)a, *(const ppl_str *)b); }

PPL_UNUSED static ppl_vec pplx_std_fs_list_c(ppl_str dir) {
    ppl_os_ok();
    ppl_s_list l = {{NULL}, 0};
    char *c = ppl_os_path(dir, "cannot list");
    if (!c) return l.v;
    DIR *d = opendir(c);
    ppl_free(c);
    if (!d) {
        ppl_os_fail("cannot list", dir, errno);
        return l.v;
    }
    struct dirent *e;
    while ((e = readdir(d))) {
        if (!strcmp(e->d_name, ".") || !strcmp(e->d_name, "..")) continue;
        ppl_s_list_add(&l, ppl_sys_str(e->d_name));
    }
    closedir(d);
    if (l.n > 1) qsort(l.v.h + 1, (size_t)l.n, sizeof(ppl_str), ppl_fs_name_cmp);
    return l.v;
}

PPL_UNUSED static void pplx_std_fs_make_dir_c(ppl_str path) {
    ppl_os_ok();
    char *c = ppl_os_path(path, "cannot make the folder");
    if (!c) return;
    /* Each missing parent, then the folder itself. */
    for (char *s = c + 1; ; s++) {
        bool end = *s == 0;
        if (*s == '/' || end) {
            char keep = *s;
            *s = 0;
            if (mkdir(c, 0777) != 0 && errno != EEXIST) {
                int err = errno;
                *s = keep;
                ppl_os_fail("cannot make the folder", path, err);
                ppl_free(c);
                return;
            }
            *s = keep;
        }
        if (end) break;
    }
    struct stat st;
    if (stat(c, &st) != 0 || !S_ISDIR(st.st_mode)) ppl_os_fail_text(3, "cannot make the folder", path, "a file is in the way");
    ppl_free(c);
}

PPL_UNUSED static void pplx_std_fs_remove_c(ppl_str path) {
    ppl_os_ok();
    char *c = ppl_os_path(path, "cannot remove");
    if (!c) return;
    struct stat st;
    int r = lstat(c, &st) != 0 ? -1 : S_ISDIR(st.st_mode) ? rmdir(c) : unlink(c);
    if (r != 0) ppl_os_fail("cannot remove", path, errno);
    ppl_free(c);
}

PPL_UNUSED static void pplx_std_fs_remove_all_c(ppl_str path) {
    ppl_os_ok();
    char *c = ppl_os_path(path, "cannot remove");
    if (!c) return;
    int err = ppl_rm_tree(c);
    if (err) ppl_os_fail("cannot remove", path, err);
    ppl_free(c);
}

PPL_UNUSED static void pplx_std_fs_rename_c(ppl_str from, ppl_str to) {
    ppl_os_ok();
    char *a = ppl_os_path(from, "cannot rename");
    char *b = a ? ppl_os_path(to, "cannot rename to") : NULL;
    if (a && b && rename(a, b) != 0) ppl_os_fail("cannot rename", from, errno);
    ppl_free(a);
    ppl_free(b);
}

/* std.path and std.process */

PPL_UNUSED static ppl_str ppl_cwd(void) {
    size_t n = 256;
    for (;;) {
        char *b = ppl_alloc(n);
        if (getcwd(b, n)) {
            ppl_str r = ppl_sys_str(b);
            ppl_free(b);
            return r;
        }
        ppl_free(b);
        if (errno != ERANGE) return ppl_cstr(".");
        n *= 2;
    }
}

PPL_UNUSED static ppl_str pplx_std_path_current_dir_c(void) { return ppl_cwd(); }

PPL_UNUSED static uint8_t ppl_b_at(ppl_str b, int64_t i, int64_t line) {
    if (i < 0 || i >= b.len) {
        char m[96];
        snprintf(m, sizeof m, "bytes index %" PRId64 " out of range for length %" PRId64, i, b.len);
        ppl_panic_c(line, m);
    }
    return (uint8_t)b.p[i];
}

/* std.env: the runtime's own copy of the environment (section 19.7). It is
 * made from the program's environment the first time it is used; `set`
 * and `remove` change the copy only, so C code sees the environment the
 * program started with. Entries are "NAME=value" strings from malloc,
 * kept for the whole run. The lock comes with threads. */

extern char **environ;
PPL_STATE char **ppl_env_v;
PPL_STATE int64_t ppl_env_n, ppl_env_cap;
PPL_STATE bool ppl_env_ready;
/* The environment table is shared by all threads. */
#ifdef PPL_THREADS
PPL_STATE pthread_mutex_t ppl_env_mu PPL_INIT(PTHREAD_MUTEX_INITIALIZER);
#define PPL_ENV_LOCK() pthread_mutex_lock(&ppl_env_mu)
#define PPL_ENV_UNLOCK() pthread_mutex_unlock(&ppl_env_mu)
#else
#define PPL_ENV_LOCK() ((void)0)
#define PPL_ENV_UNLOCK() ((void)0)
#endif

PPL_UNUSED static char *ppl_env_dup(const char *a, size_t an, const char *b, size_t bn) {
    char *s = malloc(an + bn + 2);
    if (!s) ppl_oom();
    memcpy(s, a, an);
    s[an] = '=';
    memcpy(s + an + 1, b, bn);
    s[an + bn + 1] = 0;
    return s;
}

PPL_UNUSED static void ppl_env_put(char *entry) {
    if (ppl_env_n == ppl_env_cap) {
        ppl_env_cap = ppl_env_cap ? ppl_env_cap * 2 : 64;
        ppl_env_v = realloc(ppl_env_v, sizeof(char *) * (size_t)ppl_env_cap);
        if (!ppl_env_v) ppl_oom();
    }
    ppl_env_v[ppl_env_n++] = entry;
}

PPL_UNUSED static void ppl_env_init(void) {
    if (ppl_env_ready) return;
    ppl_env_ready = true;
    for (char **e = environ; e && *e; e++) {
        const char *eq = strchr(*e, '=');
        if (!eq || eq == *e) continue;
        ppl_env_put(ppl_env_dup(*e, (size_t)(eq - *e), eq + 1, strlen(eq + 1)));
    }
}

/* The index of the entry for `name`, or -1. */
PPL_UNUSED static int64_t ppl_env_find(const char *name, size_t n) {
    ppl_env_init();
    for (int64_t i = 0; i < ppl_env_n; i++)
        if (strncmp(ppl_env_v[i], name, n) == 0 && ppl_env_v[i][n] == '=') return i;
    return -1;
}

PPL_UNUSED static const char *ppl_env_c(const char *name) {
    int64_t i = ppl_env_find(name, strlen(name));
    return i < 0 ? NULL : ppl_env_v[i] + strlen(name) + 1;
}

PPL_UNUSED static bool ppl_env_name_ok(ppl_str name) {
    return name.len > 0 && !memchr(name.p, '=', (size_t)name.len) && !memchr(name.p, 0, (size_t)name.len);
}

PPL_UNUSED static bool pplx_std_env_has(ppl_str name) {
    if (!ppl_env_name_ok(name)) return false;
    PPL_ENV_LOCK();
    bool r = ppl_env_find(name.p, (size_t)name.len) >= 0;
    PPL_ENV_UNLOCK();
    return r;
}

PPL_UNUSED static ppl_str pplx_std_env_value_c(ppl_str name) {
    if (!ppl_env_name_ok(name)) return (ppl_str){"", 0, NULL};
    PPL_ENV_LOCK();
    int64_t i = ppl_env_find(name.p, (size_t)name.len);
    ppl_str r = i < 0 ? (ppl_str){"", 0, NULL} : ppl_sys_str(ppl_env_v[i] + name.len + 1);
    PPL_ENV_UNLOCK();
    return r;
}

/* 0 when set, 1 for a bad name, 2 for a value holding a NUL byte. */
PPL_UNUSED static int64_t pplx_std_env_set_c(ppl_str name, ppl_str value) {
    if (!ppl_env_name_ok(name)) return 1;
    if (memchr(value.p, 0, (size_t)value.len)) return 2;
    char *e = ppl_env_dup(name.p, (size_t)name.len, value.p, (size_t)value.len);
    PPL_ENV_LOCK();
    int64_t i = ppl_env_find(name.p, (size_t)name.len);
    if (i < 0) {
        ppl_env_put(e);
    } else {
        free(ppl_env_v[i]);
        ppl_env_v[i] = e;
    }
    PPL_ENV_UNLOCK();
    return 0;
}

PPL_UNUSED static bool pplx_std_env_remove_c(ppl_str name) {
    if (!ppl_env_name_ok(name)) return false;
    PPL_ENV_LOCK();
    int64_t i = ppl_env_find(name.p, (size_t)name.len);
    if (i >= 0) {
        free(ppl_env_v[i]);
        ppl_env_v[i] = ppl_env_v[--ppl_env_n];
    }
    PPL_ENV_UNLOCK();
    return true;
}

PPL_UNUSED static ppl_vec pplx_std_env_all_c(void) {
    PPL_ENV_LOCK();
    ppl_env_init();
    ppl_s_list l = {{NULL}, 0};
    for (int64_t i = 0; i < ppl_env_n; i++) ppl_s_list_add(&l, ppl_sys_str(ppl_env_v[i]));
    PPL_ENV_UNLOCK();
    return l.v;
}

PPL_UNUSED static ppl_str pplx_std_env_home_dir(void) {
    PPL_ENV_LOCK();
    const char *h = ppl_env_c("HOME");
    ppl_str r = h && *h ? ppl_sys_str(h) : (ppl_str){NULL, 0, NULL};
    PPL_ENV_UNLOCK();
    if (r.p) return r;
    struct passwd *pw = getpwuid(getuid());
    return ppl_sys_str(pw && pw->pw_dir ? pw->pw_dir : "");
}

PPL_UNUSED static ppl_str pplx_std_env_temp_dir(void) {
    PPL_ENV_LOCK();
    const char *t = ppl_env_c("TMPDIR");
    ppl_str r = ppl_sys_str(t && *t ? t : "/tmp");
    PPL_ENV_UNLOCK();
    return r;
}

PPL_UNUSED static ppl_str pplx_std_fs_temp_dir(void) { return pplx_std_env_temp_dir(); }

PPL_UNUSED static int64_t pplx_std_env_os_c(void) {
#if defined(__linux__)
    return 0;
#elif defined(__APPLE__)
    return 1;
#elif defined(_WIN32)
    return 2;
#else
    return 3;
#endif
}

PPL_UNUSED static int64_t pplx_std_env_arch_c(void) {
#if defined(__x86_64__) || defined(_M_X64)
    return 0;
#elif defined(__aarch64__) || defined(_M_ARM64)
    return 1;
#else
    return 2;
#endif
}

/* std.process: this program. `ppl_argc` and `ppl_argv` are set by main. */

PPL_STATE int ppl_argc;
PPL_STATE char **ppl_argv;

PPL_UNUSED static ppl_vec pplx_std_process_args(void) {
    ppl_s_list l = {{NULL}, 0};
    for (int i = 0; i < ppl_argc; i++) ppl_s_list_add(&l, ppl_sys_str(ppl_argv[i]));
    return l.v;
}

PPL_UNUSED static void pplx_std_process_exit(int64_t code) {
    int status = ppl_finish(code);
    fflush(stderr);
    exit(status);
}

PPL_UNUSED static int64_t pplx_std_process_id(void) { return (int64_t)getpid(); }
PPL_UNUSED static ppl_str pplx_std_process_current_dir(void) { return ppl_cwd(); }
PPL_UNUSED static int64_t pplx_std_process_last_kind(void) { return ppl_os_kind; }
PPL_UNUSED static ppl_str pplx_std_process_last_message(void) { return ppl_sys_str(ppl_os_msg); }

PPL_UNUSED static void pplx_std_process_set_current_dir_c(ppl_str path) {
    ppl_os_ok();
    char *c = ppl_os_path(path, "cannot change to");
    if (c && chdir(c) != 0) ppl_os_fail("cannot change to", path, errno);
    ppl_free(c);
}

/* std.random: splitmix64. Each thread's default generator is seeded from
 * the system the first time it is used. Not for secrets. */

PPL_STATE _Thread_local uint64_t ppl_rand_s;
PPL_STATE _Thread_local bool ppl_rand_ready;

PPL_UNUSED static uint64_t ppl_rand_mix(uint64_t z) {
    z = (z ^ (z >> 30)) * UINT64_C(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)) * UINT64_C(0x94d049bb133111eb);
    return z ^ (z >> 31);
}

PPL_UNUSED static int64_t pplx_std_random_next_default(void) {
    if (!ppl_rand_ready) {
        uint64_t s = 0;
        FILE *f = fopen("/dev/urandom", "rbe");
        if (!f || fread(&s, sizeof s, 1, f) != 1) {
            s = (uint64_t)time(NULL) ^ ((uint64_t)getpid() << 32) ^ (uint64_t)(uintptr_t)&s;
        }
        if (f) fclose(f);
        ppl_rand_s = s;
        ppl_rand_ready = true;
    }
    ppl_rand_s += UINT64_C(0x9e3779b97f4a7c15);
    return (int64_t)ppl_rand_mix(ppl_rand_s);
}

PPL_UNUSED static int64_t pplx_std_random_advance(int64_t s) {
    return (int64_t)((uint64_t)s + UINT64_C(0x9e3779b97f4a7c15));
}

PPL_UNUSED static int64_t pplx_std_random_mix(int64_t s) { return (int64_t)ppl_rand_mix((uint64_t)s); }

/* A random value r spread over min..max, both ends included. */
PPL_UNUSED static int64_t pplx_std_random_range_c(int64_t r, int64_t min, int64_t max) {
    uint64_t span = (uint64_t)max - (uint64_t)min + 1;
    if (span == 0) return r;
    uint64_t hi = (uint64_t)(((unsigned __int128)(uint64_t)r * span) >> 64);
    return (int64_t)((uint64_t)min + hi);
}

PPL_UNUSED static double pplx_std_random_fraction_c(int64_t r) {
    return (double)((uint64_t)r >> 11) * 0x1.0p-53;
}

/* std.io: streams. A handle is 0, 1 or 2 for the standard streams, which
 * share C's buffers with `echo`, or a pointer to a ppl_fh for a file or a
 * pipe to a program. A ppl_fh is freed by `ppl_fh_free` (the file's
 * destructor); `closed` is set when it was closed earlier, as when
 * `child.wait()` closes the program's standard input. */

typedef struct {
    FILE *f;
    char *name;   /* for messages: "\"notes.txt\"" or "standard input of \"cat\"" */
    int last;     /* 1 after a read, 2 after a write */
    int can;      /* 1: may be read, 2: may be written, 3: both */
    bool closed;
    ppl_buf held; /* what `child.wait()` read ahead; it comes before the rest */
    int64_t used; /* how much of it was given out */
    int64_t *slot; /* where a ppl_ch keeps this handle, or NULL */
} ppl_fh;

PPL_STATE _Thread_local bool ppl_io_end;

PPL_UNUSED static const char *ppl_io_std_name(int64_t h) {
    return h == 0 ? "standard input" : h == 1 ? "standard output" : "standard error";
}

PPL_UNUSED static ppl_fh *ppl_fh_new(FILE *f, const char *name, int can) {
    ppl_fh *fh = malloc(sizeof *fh);
    char *n = malloc(strlen(name) + 1);
    if (!fh || !n) ppl_oom();
    strcpy(n, name);
    *fh = (ppl_fh){.f = f, .name = n, .can = can};
    return fh;
}

PPL_UNUSED static void ppl_io_fail(const char *what, const char *name, int err) {
    ppl_os_kind = err == ENOENT ? 1 : err == EACCES || err == EPERM ? 2 : 4;
    snprintf(ppl_os_msg, sizeof ppl_os_msg, "cannot %s %s: %s", what, name, err ? ppl_why(err) : "the stream is closed");
}

/* The FILE for handle h, ready for a read (op 1) or a write (op 2); NULL
 * with the error set when it cannot be used for that. */
PPL_UNUSED static FILE *ppl_io_get(int64_t h, int op, const char **name) {
    ppl_os_ok();
    ppl_io_end = false;
    const char *what = op == 1 ? "read" : "write to";
    if (h >= 0 && h <= 2) {
        *name = ppl_io_std_name(h);
        if ((h == 0) != (op == 1)) {
            ppl_os_kind = 4;
            snprintf(ppl_os_msg, sizeof ppl_os_msg, "cannot %s %s", op == 1 ? "read from" : "write to", *name);
            return NULL;
        }
        return h == 0 ? stdin : h == 1 ? stdout : stderr;
    }
    ppl_fh *fh = (ppl_fh *)(intptr_t)h;
    *name = fh->name;
    if (fh->closed) {
        ppl_io_fail(what, fh->name, 0);
        return NULL;
    }
    if (op && !(fh->can & op)) {
        ppl_os_kind = 4;
        snprintf(ppl_os_msg, sizeof ppl_os_msg, "cannot %s %s: it is open only for %s", what, fh->name, op == 1 ? "writing" : "reading");
        return NULL;
    }
    /* C needs a seek between reading and writing the same file. */
    if (op && fh->last && fh->last != op) fseek(fh->f, 0, SEEK_CUR);
    if (op) fh->last = op;
    return fh->f;
}

PPL_UNUSED static int64_t pplx_std_io_last_kind(void) { return ppl_os_kind; }
PPL_UNUSED static ppl_str pplx_std_io_last_message(void) { return ppl_sys_str(ppl_os_msg); }
PPL_UNUSED static bool pplx_std_io_at_end(void) { return ppl_io_end; }

/* `mode`: 0 read, 1 write, 2 append, 3 read_write, 4 create_new. Gives a
 * handle, or 0 with the error set. */
PPL_UNUSED static int64_t pplx_std_io_open_c(ppl_str path, int64_t mode) {
    ppl_os_ok();
    static const int flags[] = {
        O_RDONLY, O_WRONLY | O_CREAT | O_TRUNC, O_WRONLY | O_CREAT | O_APPEND,
        O_RDWR | O_CREAT, O_WRONLY | O_CREAT | O_EXCL,
    };
    static const char *const fmode[] = {"rb", "wb", "ab", "r+b", "wb"};
    if (mode < 0 || mode > 4) mode = 0;
    char *c = ppl_os_path(path, "cannot open");
    if (!c) return 0;
    int fd = open(c, flags[mode] | O_CLOEXEC, 0666);
    ppl_free(c);
    if (fd < 0) {
        ppl_os_fail("cannot open", path, errno);
        return 0;
    }
    struct stat st;
    if (mode == 0 && fstat(fd, &st) == 0 && S_ISDIR(st.st_mode)) {
        close(fd);
        ppl_os_fail("cannot open", path, EISDIR);
        return 0;
    }
    FILE *f = fdopen(fd, fmode[mode]);
    if (!f) {
        ppl_os_fail("cannot open", path, errno);
        close(fd);
        return 0;
    }
    size_t n = (size_t)ppl_cut(path, 300);
    char *name = ppl_alloc(n + 3);
    snprintf(name, n + 3, "\"%.*s\"", (int)n, path.p);
    ppl_fh *fh = ppl_fh_new(f, name, mode == 0 ? 1 : mode == 3 ? 3 : 2);
    ppl_free(name);
    return (int64_t)(intptr_t)fh;
}

/* The file's destructor: closes it if still open and frees the handle.
 * An error while closing is lost (section 19.4). */
PPL_UNUSED static void pplx_std_io_free_c(int64_t h) {
    if (h >= 0 && h <= 2) return;
    ppl_fh *fh = (ppl_fh *)(intptr_t)h;
    if (!fh->closed) fclose(fh->f);
    if (fh->slot) *fh->slot = 0;
    ppl_buf_free(&fh->held);
    free(fh->name);
    free(fh);
}

PPL_UNUSED static void ppl_fh_close(int64_t h) {
    if (h >= 0 && h <= 2) return;
    ppl_fh *fh = (ppl_fh *)(intptr_t)h;
    if (!fh->closed) {
        fclose(fh->f);
        fh->closed = true;
    }
}

PPL_UNUSED static void pplx_std_io_write_c(int64_t h, ppl_str data) {
    const char *name;
    FILE *f = ppl_io_get(h, 2, &name);
    if (f && data.len && fwrite(data.p, 1, (size_t)data.len, f) != (size_t)data.len) {
        int e = errno;
        if (h == 1 || h == 2) ppl_std_gone(e);
        ppl_io_fail("write to", name, e);
    }
}

PPL_UNUSED static void pplx_std_io_flush_c(int64_t h) {
    const char *name;
    if (h == 0) { ppl_os_ok(); return; }
    FILE *f = ppl_io_get(h, 0, &name);
    if (f && fflush(f) != 0) {
        int e = errno;
        if (h == 1 || h == 2) ppl_std_gone(e);
        ppl_io_fail("flush", name, e);
    }
}

/* Up to n bytes of what handle h holds read ahead. */
PPL_UNUSED static size_t ppl_io_held(int64_t h, char *p, size_t n) {
    if (h >= 0 && h <= 2) return 0;
    ppl_fh *fh = (ppl_fh *)(intptr_t)h;
    size_t left = (size_t)(fh->held.len - fh->used);
    if (n > left) n = left;
    if (n) memcpy(p, fh->held.p + fh->used, n);
    fh->used += (int64_t)n;
    return n;
}

/* A line without its \n or \r\n; at the end, "" with at_end set. */
PPL_UNUSED static ppl_str pplx_std_io_read_line_c(int64_t h) {
    const char *name;
    FILE *f = ppl_io_get(h, 1, &name);
    if (!f) return (ppl_str){"", 0, NULL};
    ppl_buf b = {0};
    int c = EOF;
    bool any = false;
    char held;
    while (c != '\n' && ppl_io_held(h, &held, 1)) {
        any = true;
        c = (unsigned char)held;
        if (c != '\n') ppl_buf_add(&b, &held, 1);
    }
    while (c != '\n' && (c = getc(f)) != EOF) {
        any = true;
        if (c == '\n') break;
        char ch = (char)c;
        ppl_buf_add(&b, &ch, 1);
    }
    if (c == EOF && ferror(f)) ppl_io_fail("read", name, errno);
    if (!any) ppl_io_end = true;
    ppl_str s = ppl_buf_done(&b);
    if (s.len && s.p[s.len - 1] == '\r') {
        ppl_str t = ppl_s_part(s, 0, s.len - 1);
        ppl_str_rl(s);
        s = t;
    }
    return s;
}

/* Up to `max` bytes; fewer at the end, and empty once it is reached. */
PPL_UNUSED static ppl_str pplx_std_io_read_c(int64_t h, int64_t max) {
    const char *name;
    FILE *f = ppl_io_get(h, 1, &name);
    if (!f || max <= 0) return (ppl_str){"", 0, NULL};
    if (max > (INT64_C(1) << 30)) max = INT64_C(1) << 30;
    char *p;
    ppl_str s = ppl_str_new(max, &p);
    size_t n = ppl_io_held(h, p, (size_t)max);
    if (n < (size_t)max) n += fread(p + n, 1, (size_t)max - n, f);
    if (n < (size_t)max && ferror(f)) ppl_io_fail("read", name, errno);
    ppl_str r = ppl_s_part(s, 0, (int64_t)n);
    ppl_str_rl(s);
    return r;
}

PPL_UNUSED static ppl_str pplx_std_io_read_all_c(int64_t h) {
    const char *name;
    FILE *f = ppl_io_get(h, 1, &name);
    if (!f) return (ppl_str){"", 0, NULL};
    ppl_buf b = {0};
    char tmp[4096];
    size_t n;
    while ((n = ppl_io_held(h, tmp, sizeof tmp)) > 0) ppl_buf_add(&b, tmp, (int64_t)n);
    while ((n = fread(tmp, 1, sizeof tmp, f)) > 0) ppl_buf_add(&b, tmp, (int64_t)n);
    if (ferror(f)) ppl_io_fail("read", name, errno);
    return ppl_buf_done(&b);
}

PPL_UNUSED static void pplx_std_io_seek_c(int64_t h, int64_t pos) {
    const char *name;
    FILE *f = ppl_io_get(h, 0, &name);
    if (!f) return;
    if (pos < 0) {
        ppl_os_kind = 4;
        snprintf(ppl_os_msg, sizeof ppl_os_msg, "cannot seek %s to a negative position", name);
        return;
    }
    if (fseeko(f, (off_t)pos, SEEK_SET) != 0) ppl_io_fail("seek", name, errno);
}

PPL_UNUSED static int64_t pplx_std_io_position_c(int64_t h) {
    const char *name;
    FILE *f = ppl_io_get(h, 0, &name);
    if (!f) return 0;
    off_t at = ftello(f);
    if (at < 0) ppl_io_fail("find the position in", name, errno);
    return (int64_t)at;
}

/* std.process: running programs. */

typedef struct {
    pid_t pid;
    bool done;
    int code;
    int64_t files[3];   /* the child's standard input, output and error; 0 once freed */
} ppl_ch;

PPL_STATE _Thread_local ppl_str ppl_run_out, ppl_run_err;

PPL_UNUSED static void ppl_proc_fail(int kind, ppl_str prog, const char *why) {
    ppl_os_kind = kind;
    snprintf(ppl_os_msg, sizeof ppl_os_msg, "cannot run \"%.*s\": %s", ppl_cut(prog, 200), prog.p, why);
}

PPL_UNUSED static char *ppl_c_str(ppl_str s) {
    char *c = malloc((size_t)s.len + 1);
    if (!c) ppl_oom();
    memcpy(c, s.p, (size_t)s.len);
    c[s.len] = 0;
    return c;
}

PPL_UNUSED static int ppl_exit_code(int status) {
    if (WIFEXITED(status)) return WEXITSTATUS(status);
    if (WIFSIGNALED(status)) return 128 + WTERMSIG(status);
    return 1;
}

/* A pipe whose ends close when a program is started, and which keeps clear
 * of 0, 1 and 2: those are free when this program was started with its
 * standard streams closed, and the child puts its own there. */
PPL_UNUSED static int ppl_pipe(int p[2]) {
#ifdef __linux__
    if (pipe2(p, O_CLOEXEC) != 0) return -1;
#else
    if (pipe(p) != 0) return -1;
    ppl_fd_cloexec(p[0]);
    ppl_fd_cloexec(p[1]);
#endif
    for (int i = 0; i < 2; i++) {
        if (p[i] > 2) continue;
        int up = fcntl(p[i], F_DUPFD_CLOEXEC, 3);
        int e = errno;
        close(p[i]);
        p[i] = up;
        if (up < 0) {
            close(p[!i]);
            p[!i] = -1;
            errno = e;
            return -1;
        }
    }
    return 0;
}

/* Starts cmd with pipes for the standard streams. Gives the pid, or -1
 * with the error set (kind 1: the program was not found; 4: anything
 * else). `fds` gets the parent's ends: child stdin (write), stdout and
 * stderr (read). */
PPL_UNUSED static pid_t ppl_spawn(ppl_vec cmd, ppl_str dir, bool has_dir, ppl_vec env, int fds[3]) {
    ppl_os_ok();
    int64_t n = ppl_vec_len(cmd);
    ppl_str *args = (ppl_str *)ppl_vdata(cmd);
    if (n == 0) {
        ppl_os_kind = 4;
        snprintf(ppl_os_msg, sizeof ppl_os_msg, "cannot run a program: the command is empty");
        return -1;
    }
    ppl_str prog = args[0];
    for (int64_t i = 0; i < n; i++) {
        if (memchr(args[i].p, 0, (size_t)args[i].len)) {
            ppl_proc_fail(4, prog, "an argument holds a 0 byte");
            return -1;
        }
    }
    for (int64_t i = 0; i < ppl_vec_len(env); i++) {
        ppl_str e = ((ppl_str *)ppl_vdata(env))[i];
        if (memchr(e.p, 0, (size_t)e.len)) {
            ppl_proc_fail(4, prog, "an environment variable holds a 0 byte");
            return -1;
        }
    }
    if (has_dir && dir.len && memchr(dir.p, 0, (size_t)dir.len)) {
        ppl_proc_fail(4, prog, "the folder to run it in holds a 0 byte");
        return -1;
    }
    if (prog.len == 0) {
        ppl_proc_fail(1, prog, "the program name is empty");
        return -1;
    }
    /* A program that stops reading must give an error, not end this one. */
    struct sigaction now;
    if (sigaction(SIGPIPE, NULL, &now) == 0 && now.sa_handler == SIG_DFL) {
        __atomic_store_n(&ppl_sigpipe_off, true, __ATOMIC_RELAXED);
        signal(SIGPIPE, SIG_IGN);
    }
    /* Everything the child needs is made before fork. */
    char **argv = calloc((size_t)n + 1, sizeof(char *));
    if (!argv) ppl_oom();
    for (int64_t i = 0; i < n; i++) argv[i] = ppl_c_str(args[i]);
    PPL_ENV_LOCK();
    ppl_env_init();
    int64_t en = ppl_vec_len(env);
    ppl_str *extra = (ppl_str *)ppl_vdata(env);
    char **envp = calloc((size_t)(ppl_env_n + en) + 1, sizeof(char *));
    if (!envp) ppl_oom();
    int64_t k = 0;
    for (int64_t i = 0; i < ppl_env_n; i++) {
        const char *eq = strchr(ppl_env_v[i], '=');
        bool over = false;
        for (int64_t j = 0; j < en && !over; j++) {
            const char *xe = memchr(extra[j].p, '=', (size_t)extra[j].len);
            over = xe && xe - extra[j].p == eq - ppl_env_v[i] && memcmp(extra[j].p, ppl_env_v[i], (size_t)(eq - ppl_env_v[i])) == 0;
        }
        if (!over) {
            envp[k] = strdup(ppl_env_v[i]);
            if (!envp[k++]) ppl_oom();
        }
    }
    char **owned = envp;
    for (int64_t j = 0; j < en; j++) envp[k++] = ppl_c_str(extra[j]);
    /* The places to look for the program, as execvp would, but in the
     * runtime's copy of PATH. */
    int64_t pn = 0;
    char **paths;
    if (memchr(prog.p, '/', (size_t)prog.len)) {
        paths = calloc(2, sizeof(char *));
        if (!paths) ppl_oom();
        paths[pn++] = ppl_c_str(prog);
    } else {
        const char *path = ppl_env_c("PATH");
        if (!path) path = "/usr/local/bin:/usr/bin:/bin";
        int64_t parts = 1;
        for (const char *q = path; *q; q++) parts += *q == ':';
        paths = calloc((size_t)parts + 1, sizeof(char *));
        if (!paths) ppl_oom();
        const char *q = path;
        for (;;) {
            const char *e = strchr(q, ':');
            size_t dl = e ? (size_t)(e - q) : strlen(q);
            char *full = malloc(dl + (size_t)prog.len + 2);
            if (!full) ppl_oom();
            if (dl == 0) {
                memcpy(full, prog.p, (size_t)prog.len);
                full[prog.len] = 0;
            } else {
                memcpy(full, q, dl);
                full[dl] = '/';
                memcpy(full + dl + 1, prog.p, (size_t)prog.len);
                full[dl + 1 + prog.len] = 0;
            }
            paths[pn++] = full;
            if (!e) break;
            q = e + 1;
        }
    }
    PPL_ENV_UNLOCK();
    char *cdir = has_dir ? ppl_c_str(dir) : NULL;
    int in[2] = {-1, -1}, out[2] = {-1, -1}, err[2] = {-1, -1}, rep[2] = {-1, -1};
    pid_t pid = -1;
    if (ppl_pipe(in) || ppl_pipe(out) || ppl_pipe(err) || ppl_pipe(rep)) {
        ppl_proc_fail(4, prog, ppl_why(errno));
        goto done;
    }
    fflush(stdout);
    fflush(stderr);
    pid = fork();
    if (pid < 0) {
        ppl_proc_fail(4, prog, ppl_why(errno));
        goto done;
    }
    if (pid == 0) {
        dup2(in[0], 0);
        dup2(out[1], 1);
        dup2(err[1], 2);
        signal(SIGPIPE, SIG_DFL);
        int e = 0;
        if (cdir && chdir(cdir) != 0) {
            e = errno;
            int tag = 1;
            if (write(rep[1], &tag, sizeof tag) < 0 || write(rep[1], &e, sizeof e) < 0) _exit(127);
            _exit(127);
        }
        int first = ENOENT;
        for (int64_t i = 0; i < pn; i++) {
            execve(paths[i], argv, envp);
            if (errno != ENOENT && errno != ENOTDIR && first == ENOENT) first = errno;
        }
        int tag = 2;
        if (write(rep[1], &tag, sizeof tag) < 0 || write(rep[1], &first, sizeof first) < 0) _exit(127);
        _exit(127);
    }
    close(rep[1]);
    rep[1] = -1;
    int msg[2];
    ssize_t got = read(rep[0], msg, sizeof msg);
    if (got == (ssize_t)sizeof msg) {
        int status;
        waitpid(pid, &status, 0);
        pid = -1;
        if (msg[0] == 1) {
            char why[400];
            snprintf(why, sizeof why, "cannot change to \"%.*s\": %s", ppl_cut(dir, 150), dir.p, ppl_why(msg[1]));
            ppl_proc_fail(msg[1] == ENOENT ? 1 : 4, prog, why);
            if (msg[1] == ENOENT) ppl_os_kind = 4;
        } else {
            ppl_proc_fail(msg[1] == ENOENT ? 1 : 4, prog, msg[1] == ENOENT ? "no such program" : ppl_why(msg[1]));
        }
        goto done;
    }
    fds[0] = in[1];
    fds[1] = out[0];
    fds[2] = err[0];
    in[1] = out[0] = err[0] = -1;
done:
    for (int i = 0; i < 2; i++) {
        if (in[i] >= 0) close(in[i]);
        if (out[i] >= 0) close(out[i]);
        if (err[i] >= 0) close(err[i]);
        if (rep[i] >= 0) close(rep[i]);
    }
    for (int64_t i = 0; i < n; i++) free(argv[i]);
    free(argv);
    for (char **o = owned; *o; o++) free(*o);
    free(envp);
    for (int64_t i = 0; i < pn; i++) free(paths[i]);
    free(paths);
    free(cdir);
    return pid;
}

/* Milliseconds left until `deadline` (monotonic ns), at least 0; -1 when
 * there is no deadline. */
PPL_UNUSED static int ppl_ms_left(int64_t deadline) {
    if (deadline < 0) return -1;
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    int64_t left = deadline - ((int64_t)ts.tv_sec * 1000000000 + ts.tv_nsec);
    if (left <= 0) return 0;
    int64_t ms = (left + 999999) / 1000000;
    return ms > 1000000000 ? 1000000000 : (int)ms;
}

#ifdef __linux__
/* The parent of process p, or -1 when there is no such process. */
static pid_t ppl_proc_parent(pid_t p) {
    char path[48], text[512];
    snprintf(path, sizeof path, "/proc/%ld/stat", (long)p);
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return -1;
    ssize_t n = read(fd, text, sizeof text - 1);
    close(fd);
    if (n <= 0) return -1;
    text[n] = 0;
    /* "pid (name) state parent", and the name may hold anything. */
    char *e = strrchr(text, ')');
    long parent;
    return e && sscanf(e + 1, " %*c %ld", &parent) == 1 ? (pid_t)parent : -1;
}

static bool ppl_pid_in(const pid_t *list, int64_t n, pid_t p) {
    for (int64_t i = 0; i < n; i++)
        if (list[i] == p) return true;
    return false;
}
#endif

/* Kills the program pid and the programs it started, such as the ones a
 * shell runs. Each is stopped when it is found, so it can start no more,
 * and the search goes on until it finds no new one. Only Linux has a list
 * to search; elsewhere pid alone is killed. */
PPL_UNUSED static void ppl_kill_tree(pid_t pid) {
#ifdef __linux__
    int64_t n = 0, cap = 64;
    pid_t *list = malloc(sizeof *list * (size_t)cap);
    if (!list) ppl_oom();
    if (kill(pid, SIGSTOP) == 0) list[n++] = pid;
    for (bool found = n > 0; found;) {
        found = false;
        DIR *d = opendir("/proc");
        struct dirent *e;
        while (d && (e = readdir(d))) {
            pid_t p = (pid_t)atol(e->d_name);
            if (p <= 0 || ppl_pid_in(list, n, p) || !ppl_pid_in(list, n, ppl_proc_parent(p))) continue;
            if (kill(p, SIGSTOP) != 0) continue;
            /* The number may have gone to another program just now. */
            if (!ppl_pid_in(list, n, ppl_proc_parent(p))) {
                kill(p, SIGCONT);
                continue;
            }
            if (n == cap) {
                cap *= 2;
                if (!(list = realloc(list, sizeof *list * (size_t)cap))) ppl_oom();
            }
            list[n++] = p;
            found = true;
        }
        if (d) closedir(d);
    }
    for (int64_t i = n; i-- > 1;) kill(list[i], SIGKILL);
    free(list);
#endif
    kill(pid, SIGKILL);
}

/* Runs cmd and waits for it, feeding it `input` and collecting what it
 * writes. Gives the exit code, or -2 when it was still running after
 * `timeout_ns` (if that is not negative) and was killed, with the programs
 * it had started; the output is in
 * ppl_run_out and ppl_run_err until `run_out`/`run_err` take it. */
PPL_UNUSED static int64_t pplx_std_process_run_c(ppl_vec cmd, ppl_str dir, bool has_dir, ppl_vec env, ppl_str input, int64_t timeout_ns) {
    int64_t deadline = -1;
    if (timeout_ns >= 0) {
        struct timespec ts;
        clock_gettime(CLOCK_MONOTONIC, &ts);
        deadline = (int64_t)ts.tv_sec * 1000000000 + ts.tv_nsec + timeout_ns;
    }
    bool timed_out = false;
    int fds[3];
    pid_t pid = ppl_spawn(cmd, dir, has_dir, env, fds);
    if (pid < 0) return -1;
    ppl_buf ob = {0}, eb = {0};
    int64_t sent = 0;
    if (input.len == 0) {
        close(fds[0]);
        fds[0] = -1;
    } else {
        fcntl(fds[0], F_SETFL, fcntl(fds[0], F_GETFL) | O_NONBLOCK);
    }
    while (fds[0] >= 0 || fds[1] >= 0 || fds[2] >= 0) {
        struct pollfd pf[3];
        int np = 0, map[3];
        for (int i = 0; i < 3; i++) {
            if (fds[i] < 0) continue;
            pf[np] = (struct pollfd){fds[i], i == 0 ? POLLOUT : POLLIN, 0};
            map[np++] = i;
        }
        int got = poll(pf, (nfds_t)np, ppl_ms_left(deadline));
        if (got < 0) {
            if (errno == EINTR) continue;
            break;
        }
        if (got == 0 && deadline >= 0 && ppl_ms_left(deadline) == 0) {
            timed_out = true;
            break;
        }
        for (int j = 0; j < np; j++) {
            int i = map[j];
            if (!pf[j].revents) continue;
            if (i == 0) {
                ssize_t w = write(fds[0], input.p + sent, (size_t)(input.len - sent));
                if (w > 0) sent += w;
                if (w < 0 && errno != EAGAIN && errno != EINTR) sent = input.len;
                if (sent >= input.len) {
                    close(fds[0]);
                    fds[0] = -1;
                }
            } else {
                char tmp[8192];
                ssize_t r = read(fds[i], tmp, sizeof tmp);
                if (r > 0) {
                    ppl_buf_add(i == 1 ? &ob : &eb, tmp, (int64_t)r);
                } else if (r == 0 || (errno != EINTR && errno != EAGAIN)) {
                    close(fds[i]);
                    fds[i] = -1;
                }
            }
        }
    }
    for (int i = 0; i < 3; i++)
        if (fds[i] >= 0) close(fds[i]);
    int status = 0;
    if (!timed_out && deadline >= 0) {
        /* The pipes are closed, but the program may still be running. */
        for (;;) {
            pid_t w = waitpid(pid, &status, WNOHANG);
            if (w == pid || (w < 0 && errno != EINTR)) break;
            if (w == 0 && ppl_ms_left(deadline) == 0) {
                timed_out = true;
                break;
            }
            struct timespec nap = {0, 2000000};
            nanosleep(&nap, NULL);
        }
        if (!timed_out) goto reaped;
    }
    if (timed_out) ppl_kill_tree(pid);
    while (waitpid(pid, &status, 0) < 0 && errno == EINTR) {}
reaped:
    ppl_str_rl(ppl_run_out);
    ppl_str_rl(ppl_run_err);
    ppl_run_out = ppl_buf_done(&ob);
    ppl_run_err = ppl_buf_done(&eb);
    return timed_out ? -2 : ppl_exit_code(status);
}

PPL_UNUSED static ppl_str ppl_run_take(ppl_str *s) {
    ppl_str r = *s;
    *s = (ppl_str){"", 0, NULL};
    return r;
}
PPL_UNUSED static ppl_str pplx_std_process_run_out(void) { return ppl_run_take(&ppl_run_out); }
PPL_UNUSED static ppl_str pplx_std_process_run_err(void) { return ppl_run_take(&ppl_run_err); }

/* Starts cmd and returns at once: a ppl_ch handle, or 0 with the error set. */
PPL_UNUSED static int64_t pplx_std_process_start_c(ppl_vec cmd, ppl_str dir, bool has_dir, ppl_vec env) {
    int fds[3];
    pid_t pid = ppl_spawn(cmd, dir, has_dir, env, fds);
    if (pid < 0) return 0;
    ppl_str prog = ((ppl_str *)ppl_vdata(cmd))[0];
    ppl_ch *ch = malloc(sizeof *ch);
    if (!ch) ppl_oom();
    ch->pid = pid;
    ch->done = false;
    ch->code = 0;
    static const char *const what[] = {"standard input", "standard output", "standard error"};
    for (int i = 0; i < 3; i++) {
        char name[300];
        snprintf(name, sizeof name, "the %s of \"%.*s\"", what[i], ppl_cut(prog, 200), prog.p);
        FILE *f = fdopen(fds[i], i == 0 ? "wb" : "rb");
        if (!f) ppl_oom();
        ppl_fh *fh = ppl_fh_new(f, name, i == 0 ? 2 : 1);
        ch->files[i] = (int64_t)(intptr_t)fh;
        fh->slot = &ch->files[i];
    }
    return (int64_t)(intptr_t)ch;
}

PPL_UNUSED static int64_t pplx_std_process_child_file(int64_t h, int64_t which) {
    return ((ppl_ch *)(intptr_t)h)->files[which];
}

PPL_UNUSED static int64_t pplx_std_process_child_pid(int64_t h) { return (int64_t)((ppl_ch *)(intptr_t)h)->pid; }

PPL_UNUSED static void ppl_ch_reap(ppl_ch *ch, bool block) {
    if (ch->done) return;
    int status;
    pid_t r;
    while ((r = waitpid(ch->pid, &status, block ? 0 : WNOHANG)) < 0 && errno == EINTR) {}
    if (r == ch->pid) {
        ch->done = true;
        ch->code = ppl_exit_code(status);
    }
}

/* Reads what the pipe of fh has now into fh->held. False when the pipe is
 * at its end. The first call empties C's buffer, so the order is kept. */
PPL_UNUSED static bool ppl_ch_read(ppl_fh *fh, bool first) {
    char tmp[8192];
    if (first) {
        size_t n;
        while ((n = fread(tmp, 1, sizeof tmp, fh->f)) > 0) ppl_buf_add(&fh->held, tmp, (int64_t)n);
        bool end = feof(fh->f);
        clearerr(fh->f);
        return !end;
    }
    ssize_t r = read(fileno(fh->f), tmp, sizeof tmp);
    if (r > 0) ppl_buf_add(&fh->held, tmp, (int64_t)r);
    return r > 0 || (r < 0 && (errno == EINTR || errno == EAGAIN));
}

/* Waits for the program to end while keeping what it writes, which can be
 * read afterwards. Without that, a program that fills a pipe would wait
 * for this one, and this one for it. */
PPL_UNUSED static void ppl_ch_wait(ppl_ch *ch) {
    ppl_fh *fh[2];
    int flags[2], nap = 1;
    for (int i = 0; i < 2; i++) {
        fh[i] = (ppl_fh *)(intptr_t)ch->files[i + 1];
        if (!fh[i] || fh[i]->closed) { fh[i] = NULL; continue; }
        flags[i] = fcntl(fileno(fh[i]->f), F_GETFL);
        fcntl(fileno(fh[i]->f), F_SETFL, flags[i] | O_NONBLOCK);
    }
    bool more[2];
    for (int i = 0; i < 2; i++) more[i] = fh[i] && ppl_ch_read(fh[i], true);
    while ((more[0] || more[1]) && !ch->done) {
        struct pollfd pf[2];
        for (int i = 0; i < 2; i++) pf[i] = (struct pollfd){more[i] ? fileno(fh[i]->f) : -1, POLLIN, 0};
        int got = poll(pf, 2, nap);
        for (int i = 0; i < 2 && got > 0; i++)
            if (pf[i].revents) more[i] = ppl_ch_read(fh[i], false);
        if (got > 0) continue;
        /* Quiet: it may have ended and left its pipe to another program. */
        ppl_ch_reap(ch, false);
        if (nap < 50) nap *= 2;
    }
    ppl_ch_reap(ch, true);
    for (int i = 0; i < 2; i++)
        if (fh[i]) fcntl(fileno(fh[i]->f), F_SETFL, flags[i]);
}

/* Closes the program's standard input, so it sees the end of its input,
 * and waits for it to end. */
PPL_UNUSED static int64_t pplx_std_process_wait_c(int64_t h) {
    ppl_ch *ch = (ppl_ch *)(intptr_t)h;
    ppl_os_ok();
    ppl_fh_close(ch->files[0]);
    if (!ch->done) ppl_ch_wait(ch);
    return ch->code;
}

PPL_UNUSED static void pplx_std_process_kill_c(int64_t h) {
    ppl_ch *ch = (ppl_ch *)(intptr_t)h;
    ppl_os_ok();
    ppl_ch_reap(ch, false);
    if (!ch->done && kill(ch->pid, SIGKILL) != 0) {
        ppl_os_kind = 4;
        snprintf(ppl_os_msg, sizeof ppl_os_msg, "cannot stop program %ld: %s", (long)ch->pid, ppl_why(errno));
    }
}

PPL_UNUSED static bool pplx_std_process_running_c(int64_t h) {
    ppl_ch *ch = (ppl_ch *)(intptr_t)h;
    ppl_ch_reap(ch, false);
    return !ch->done;
}

/* The child's destructor: a program still running is stopped and waited
 * for, so none is left behind. Its streams close after this. */
PPL_UNUSED static void pplx_std_process_free_c(int64_t h) {
    ppl_ch *ch = (ppl_ch *)(intptr_t)h;
    ppl_ch_reap(ch, false);
    if (!ch->done) {
        kill(ch->pid, SIGKILL);
        ppl_ch_reap(ch, true);
    }
    for (int i = 0; i < 3; i++)
        if (ch->files[i]) ((ppl_fh *)(intptr_t)ch->files[i])->slot = NULL;
    free(ch);
}

/* ------------------------------------------------------------ std.time (19.5)
 *
 * Clocks, sleeping, the calendar and time zones. A zone is a handle into
 * a table of loaded zones that lives as long as the program; handle 0 is
 * UTC. Zones are read from the system's TZif files (RFC 8536): the table
 * of transitions, then the POSIX TZ rule in the footer for times after
 * the last one. When threads come, the table needs a lock. */

PPL_UNUSED static int64_t pplx_std_time_now_c(void) {
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    return (int64_t)ts.tv_sec * 1000000000 + ts.tv_nsec;
}

PPL_UNUSED static int64_t pplx_std_time_monotonic_c(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (int64_t)ts.tv_sec * 1000000000 + ts.tv_nsec;
}

PPL_UNUSED static void pplx_std_time_sleep_c(int64_t ns) {
    if (ns <= 0) return;
    struct timespec ts = {(time_t)(ns / 1000000000), (long)(ns % 1000000000)};
    while (nanosleep(&ts, &ts) != 0 && errno == EINTR) {}
}

/* Days since 1970-01-01 for a date in the proleptic Gregorian calendar,
 * and back (Howard Hinnant's algorithms). */
PPL_UNUSED static int64_t ppl_days_from_civil(int64_t y, int64_t m, int64_t d) {
    y -= m <= 2;
    int64_t era = (y >= 0 ? y : y - 399) / 400;
    int64_t yoe = y - era * 400;
    int64_t doy = (153 * (m + (m > 2 ? -3 : 9)) + 2) / 5 + d - 1;
    int64_t doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    return era * 146097 + doe - 719468;
}

PPL_UNUSED static void ppl_civil_from_days(int64_t z, int64_t *y, int64_t *m, int64_t *d) {
    z += 719468;
    int64_t era = (z >= 0 ? z : z - 146096) / 146097;
    int64_t doe = z - era * 146097;
    int64_t yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    int64_t doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    int64_t mp = (5 * doy + 2) / 153;
    *d = doy - (153 * mp + 2) / 5 + 1;
    *m = mp < 10 ? mp + 3 : mp - 9;
    *y = yoe + era * 400 + (*m <= 2);
}

PPL_UNUSED static int64_t pplx_std_time_days_c(int64_t y, int64_t m, int64_t d) { return ppl_days_from_civil(y, m, d); }
PPL_UNUSED static int64_t pplx_std_time_year_of(int64_t days) { int64_t y, m, d; ppl_civil_from_days(days, &y, &m, &d); return y; }
PPL_UNUSED static int64_t pplx_std_time_month_of(int64_t days) { int64_t y, m, d; ppl_civil_from_days(days, &y, &m, &d); return m; }
PPL_UNUSED static int64_t pplx_std_time_day_of(int64_t days) { int64_t y, m, d; ppl_civil_from_days(days, &y, &m, &d); return d; }

PPL_UNUSED static int64_t ppl_floor_div(int64_t a, int64_t b) { return a / b - ((a % b != 0) && ((a < 0) != (b < 0))); }

/* One rule of a POSIX TZ string: Jn, n or Mm.w.d, and the local time in
 * seconds at which it applies. */
typedef struct {
    char kind; /* 'J', 'N' or 'M' */
    int n, m, w, d;
    int32_t secs;
} ppl_tzrule;

typedef struct {
    char *name;
    int64_t n;            /* transitions */
    int64_t *at;          /* unix seconds */
    uint8_t *type;        /* the type after each one */
    int32_t *off;         /* UTC offset of each type */
    uint8_t *dst;
    int ntypes;
    int32_t first_off;    /* before the first transition */
    bool has_rule;        /* the footer */
    int32_t std_off, dst_off;
    bool has_dst;
    ppl_tzrule start, end;
} ppl_zone;

PPL_STATE ppl_zone **ppl_zones;
PPL_STATE int64_t ppl_nzones, ppl_zones_cap;
/* Tables the list has grown out of, freed when the program ends. */
PPL_STATE ppl_zone ***ppl_zones_old;
PPL_STATE int64_t ppl_zones_nold;
#ifdef PPL_THREADS
PPL_STATE pthread_mutex_t ppl_zone_mu PPL_INIT(PTHREAD_MUTEX_INITIALIZER);
#endif

PPL_UNUSED static int64_t ppl_zone_add(ppl_zone *z) {
    if (ppl_nzones == ppl_zones_cap) {
        /* A new table: another thread may still be reading the old one,
         * which is kept. */
        int64_t cap = ppl_zones_cap ? ppl_zones_cap * 2 : 8;
        ppl_zone **t = malloc(sizeof *t * (size_t)cap);
        if (!t) ppl_oom();
        if (ppl_nzones) memcpy(t, ppl_zones, sizeof *t * (size_t)ppl_nzones);
        if (ppl_zones) {
            ppl_zone ***o = realloc(ppl_zones_old, sizeof *o * (size_t)(ppl_zones_nold + 1));
            if (!o) ppl_oom();
            ppl_zones_old = o;
            ppl_zones_old[ppl_zones_nold++] = ppl_zones;
        }
        __atomic_store_n(&ppl_zones, t, __ATOMIC_RELEASE);
        ppl_zones_cap = cap;
    }
    ppl_zones[ppl_nzones] = z;
    __atomic_store_n(&ppl_nzones, ppl_nzones + 1, __ATOMIC_RELEASE);
    return ppl_nzones - 1;
}

PPL_UNUSED static void ppl_zones_init(void) {
    if (ppl_nzones) return;
    ppl_zone *u = calloc(1, sizeof *u);
    if (!u) ppl_oom();
    u->name = strdup("UTC");
    ppl_zone_add(u);
}

PPL_UNUSED static const char *ppl_tz_name(const char *p) {
    if (*p == '<') {
        while (*p && *p != '>') p++;
        return *p ? p + 1 : NULL;
    }
    const char *s = p;
    while ((*p >= 'a' && *p <= 'z') || (*p >= 'A' && *p <= 'Z')) p++;
    return p - s >= 3 ? p : NULL;
}

/* A number of at most `max` at *p, which moves past it; -1 when there is
 * none or it is larger. */
PPL_UNUSED static int ppl_tz_num(const char **p, int max) {
    if (**p < '0' || **p > '9') return -1;
    int n = 0;
    while (**p >= '0' && **p <= '9') {
        n = n * 10 + (*(*p)++ - '0');
        if (n > max) return -1;
    }
    return n;
}

/* [+-]hh[:mm[:ss]], with hours up to 167 for rule times. */
PPL_UNUSED static const char *ppl_tz_secs(const char *p, int32_t *out) {
    int sign = 1;
    if (*p == '+' || *p == '-') sign = *p++ == '-' ? -1 : 1;
    int h = ppl_tz_num(&p, 167), mi = 0, s = 0;
    if (*p == ':') {
        p++;
        mi = ppl_tz_num(&p, 59);
        if (*p == ':') {
            p++;
            s = ppl_tz_num(&p, 59);
        }
    }
    if (h < 0 || mi < 0 || s < 0) return NULL;
    *out = sign * (h * 3600 + mi * 60 + s);
    return p;
}

PPL_UNUSED static const char *ppl_tz_rule(const char *p, ppl_tzrule *r) {
    memset(r, 0, sizeof *r);
    if (*p == 'J') {
        r->kind = 'J';
        p++;
        if ((r->n = ppl_tz_num(&p, 365)) < 1) return NULL;
    } else if (*p == 'M') {
        r->kind = 'M';
        p++;
        if ((r->m = ppl_tz_num(&p, 12)) < 1 || *p++ != '.') return NULL;
        if ((r->w = ppl_tz_num(&p, 5)) < 1 || *p++ != '.') return NULL;
        if ((r->d = ppl_tz_num(&p, 6)) < 0) return NULL;
    } else if (*p >= '0' && *p <= '9') {
        r->kind = 'N';
        if ((r->n = ppl_tz_num(&p, 365)) < 0) return NULL;
    } else {
        return NULL;
    }
    r->secs = 7200;
    if (*p == '/') {
        p = ppl_tz_secs(p + 1, &r->secs);
        if (!p) return NULL;
    }
    return p;
}

/* The footer: std offset [dst [offset] [,start,end]]. */
PPL_UNUSED static bool ppl_tz_parse(ppl_zone *z, const char *p) {
    int32_t o;
    if (!(p = ppl_tz_name(p)) || !(p = ppl_tz_secs(p, &o))) return false;
    z->std_off = -o;
    z->has_rule = true;
    if (!*p) return true;
    if (!(p = ppl_tz_name(p))) return false;
    z->has_dst = true;
    z->dst_off = z->std_off + 3600;
    if (*p && *p != ',') {
        if (!(p = ppl_tz_secs(p, &o))) return false;
        z->dst_off = -o;
    }
    if (*p != ',') {
        /* No rule: the US rules, as POSIX leaves it to the system. */
        z->start = (ppl_tzrule){'M', 0, 3, 2, 0, 7200};
        z->end = (ppl_tzrule){'M', 0, 11, 1, 0, 7200};
        return true;
    }
    if (!(p = ppl_tz_rule(p + 1, &z->start)) || *p != ',') return false;
    if (!(p = ppl_tz_rule(p + 1, &z->end))) return false;
    return true;
}

/* The day (since 1970) a rule falls on in year y. */
PPL_UNUSED static int64_t ppl_rule_day(const ppl_tzrule *r, int64_t y) {
    int64_t jan1 = ppl_days_from_civil(y, 1, 1);
    bool leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    switch (r->kind) {
    case 'J': return jan1 + r->n - 1 + (leap && r->n >= 60);
    case 'N': return jan1 + r->n;
    default: {
        int64_t first = ppl_days_from_civil(y, r->m, 1);
        int64_t wd = ((first + 4) % 7 + 7) % 7; /* 1970-01-01 was a Thursday */
        int64_t day = first + ((r->d - wd) % 7 + 7) % 7 + (r->w - 1) * 7;
        static const int len[] = {31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31};
        int64_t mlen = len[r->m - 1] + (r->m == 2 && leap);
        while (day >= first + mlen) day -= 7;
        return day;
    }
    }
}

PPL_UNUSED static int32_t ppl_rule_offset(const ppl_zone *z, int64_t t) {
    if (!z->has_dst) return z->std_off;
    int64_t y = pplx_std_time_year_of(ppl_floor_div(t + z->std_off, 86400));
    int64_t start = ppl_rule_day(&z->start, y) * 86400 + z->start.secs - z->std_off;
    int64_t end = ppl_rule_day(&z->end, y) * 86400 + z->end.secs - z->dst_off;
    bool in_dst = start < end ? (t >= start && t < end) : !(t >= end && t < start);
    return in_dst ? z->dst_off : z->std_off;
}

PPL_UNUSED static int32_t ppl_zone_offset(const ppl_zone *z, int64_t t) {
    if (z->n == 0 || t < z->at[0]) {
        if (z->n == 0 && z->has_rule) return ppl_rule_offset(z, t);
        return z->first_off;
    }
    if (t >= z->at[z->n - 1] && z->has_rule) return ppl_rule_offset(z, t);
    int64_t lo = 0, hi = z->n - 1;
    while (lo < hi) {
        int64_t mid = (lo + hi + 1) / 2;
        if (z->at[mid] <= t) lo = mid; else hi = mid - 1;
    }
    return z->off[z->type[lo]];
}

PPL_UNUSED static int64_t ppl_be(const unsigned char *p, int n) {
    uint64_t v = 0;
    for (int i = 0; i < n; i++) v = v << 8 | p[i];
    if (n == 4) return (int32_t)(uint32_t)v;
    return (int64_t)v;
}

/* Reads a TZif file's bytes; NULL when they are not one. */
PPL_UNUSED static ppl_zone *ppl_tzif(const unsigned char *b, size_t len) {
    if (len < 44 || memcmp(b, "TZif", 4) != 0) return NULL;
    int version = b[4] ? b[4] - '0' : 1;
    const unsigned char *p = b;
    int tsize = 4;
    for (int pass = 0; pass < 2; pass++) {
        if ((size_t)(p - b) + 44 > len) return NULL;
        int64_t isut = ppl_be(p + 20, 4), isstd = ppl_be(p + 24, 4), leap = ppl_be(p + 28, 4);
        int64_t timecnt = ppl_be(p + 32, 4), typecnt = ppl_be(p + 36, 4), charcnt = ppl_be(p + 40, 4);
        if (isut < 0 || isstd < 0 || leap < 0 || timecnt < 0 || typecnt <= 0 || typecnt > 255 || charcnt < 0) return NULL;
        size_t body = (size_t)(timecnt * tsize + timecnt + typecnt * 6 + charcnt + leap * (tsize + 4) + isstd + isut);
        if ((size_t)(p - b) + 44 + body > len) return NULL;
        if (version >= 2 && pass == 0) {
            p += 44 + body;
            tsize = 8;
            continue;
        }
        const unsigned char *q = p + 44;
        ppl_zone *z = calloc(1, sizeof *z);
        if (!z) ppl_oom();
        z->n = timecnt;
        z->ntypes = (int)typecnt;
        z->at = malloc(sizeof(int64_t) * (size_t)(timecnt ? timecnt : 1));
        z->type = malloc((size_t)(timecnt ? timecnt : 1));
        z->off = malloc(sizeof(int32_t) * (size_t)typecnt);
        z->dst = malloc((size_t)typecnt);
        if (!z->at || !z->type || !z->off || !z->dst) ppl_oom();
        for (int64_t i = 0; i < timecnt; i++) z->at[i] = ppl_be(q + i * tsize, tsize);
        q += timecnt * tsize;
        for (int64_t i = 0; i < timecnt; i++) {
            z->type[i] = q[i] < typecnt ? q[i] : 0;
        }
        q += timecnt;
        for (int64_t i = 0; i < typecnt; i++) {
            z->off[i] = (int32_t)ppl_be(q + i * 6, 4);
            z->dst[i] = q[i * 6 + 4];
        }
        z->first_off = z->off[0];
        q = p + 44 + body;
        if (version >= 2 && (size_t)(q - b) < len && *q == '\n') {
            const unsigned char *e = memchr(q + 1, '\n', len - (size_t)(q - b) - 1);
            if (e && e > q + 1) {
                char rule[128];
                size_t n = (size_t)(e - q - 1);
                if (n < sizeof rule) {
                    memcpy(rule, q + 1, n);
                    rule[n] = 0;
                    if (!ppl_tz_parse(z, rule)) z->has_rule = false;
                }
            }
        }
        return z;
    }
    return NULL;
}

PPL_UNUSED static ppl_zone *ppl_tzif_file(const char *path) {
    FILE *f = fopen(path, "rbe");
    if (!f) return NULL;
    size_t cap = 4096, len = 0;
    unsigned char *b = malloc(cap);
    if (!b) ppl_oom();
    size_t got;
    while ((got = fread(b + len, 1, cap - len, f)) > 0) {
        len += got;
        if (len == cap) {
            if (cap > (1u << 22)) break;
            cap *= 2;
            b = realloc(b, cap);
            if (!b) ppl_oom();
        }
    }
    fclose(f);
    ppl_zone *z = ppl_tzif(b, len);
    free(b);
    return z;
}

PPL_UNUSED static bool ppl_zone_name_ok(ppl_str name) {
    if (name.len == 0 || name.len > 200 || name.p[0] == '/' || name.p[0] == '.') return false;
    for (int64_t i = 0; i < name.len; i++) {
        char c = name.p[i];
        if (!((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '/' || c == '_' || c == '-' || c == '+')) return false;
        if (c == '/' && i + 1 < name.len && name.p[i + 1] == '.') return false;
    }
    return true;
}

/* The handle of zone `name`, or -1 when there is no such zone. */
PPL_UNUSED static int64_t ppl_time_load(ppl_str name);
PPL_UNUSED static int64_t pplx_std_time_load_c(ppl_str name) {
#ifdef PPL_THREADS
    pthread_mutex_lock(&ppl_zone_mu);
    int64_t r = ppl_time_load(name);
    pthread_mutex_unlock(&ppl_zone_mu);
    return r;
#else
    return ppl_time_load(name);
#endif
}

PPL_UNUSED static int64_t ppl_time_load(ppl_str name) {
    ppl_zones_init();
    if (!ppl_zone_name_ok(name)) return -1;
    for (int64_t i = 0; i < ppl_nzones; i++) {
        const char *n = ppl_zones[i]->name;
        if (strlen(n) == (size_t)name.len && memcmp(n, name.p, (size_t)name.len) == 0) return i;
    }
    char path[512];
    const char *dirs[] = {getenv("TZDIR"), "/usr/share/zoneinfo", "/usr/lib/zoneinfo", "/usr/share/lib/zoneinfo"};
    for (size_t k = 0; k < sizeof dirs / sizeof *dirs; k++) {
        if (!dirs[k] || !*dirs[k]) continue;
        snprintf(path, sizeof path, "%s/%.*s", dirs[k], (int)name.len, name.p);
        ppl_zone *z = ppl_tzif_file(path);
        if (z) {
            z->name = malloc((size_t)name.len + 1);
            if (!z->name) ppl_oom();
            memcpy(z->name, name.p, (size_t)name.len);
            z->name[name.len] = 0;
            return ppl_zone_add(z);
        }
    }
    return -1;
}

/* The zone this computer is set to: $TZ, else /etc/localtime, else UTC. */
PPL_UNUSED static int64_t ppl_time_local(void);
PPL_UNUSED static int64_t pplx_std_time_local_c(void) {
#ifdef PPL_THREADS
    pthread_mutex_lock(&ppl_zone_mu);
    int64_t r = ppl_time_local();
    pthread_mutex_unlock(&ppl_zone_mu);
    return r;
#else
    return ppl_time_local();
#endif
}

PPL_UNUSED static int64_t ppl_time_local(void) {
    ppl_zones_init();
    const char *tz = getenv("TZ");
    if (tz && *tz) {
        if (*tz == ':') tz++;
        int64_t h = ppl_time_load((ppl_str){tz, (int64_t)strlen(tz), NULL});
        if (h >= 0) return h;
        ppl_zone *z = calloc(1, sizeof *z);
        if (!z) ppl_oom();
        if (ppl_tz_parse(z, tz)) {
            z->name = strdup(tz);
            z->first_off = z->std_off;
            return ppl_zone_add(z);
        }
        free(z);
        return 0;
    }
    char link[512];
    ssize_t n = readlink("/etc/localtime", link, sizeof link - 1);
    if (n > 0) {
        link[n] = 0;
        const char *at = strstr(link, "zoneinfo/");
        if (at) {
            at += 9;
            int64_t h = ppl_time_load((ppl_str){at, (int64_t)strlen(at), NULL});
            if (h >= 0) return h;
        }
    }
    ppl_zone *z = ppl_tzif_file("/etc/localtime");
    if (z) {
        z->name = strdup("Local");
        return ppl_zone_add(z);
    }
    return 0;
}

PPL_UNUSED static ppl_str pplx_std_time_zone_name(int64_t h) {
    if (h < 0 || h >= ppl_nzones) return ppl_cstr("UTC");
    return ppl_sys_str(ppl_zones[h]->name);
}

/* The UTC offset in seconds of zone h at unix second t. */
PPL_UNUSED static int64_t pplx_std_time_offset_c(int64_t h, int64_t t) {
    if (h <= 0 || h >= ppl_nzones) return 0;
    return ppl_zone_offset(ppl_zones[h], t);
}

/* The unix second at which the wall clock of zone h reads `local`
 * (seconds since 1970 as if that clock were UTC). In a gap made by a
 * clock change it moves forward by the gap; a time that comes twice
 * takes the earlier (section 19.5). */
PPL_UNUSED static int64_t pplx_std_time_to_utc_c(int64_t h, int64_t local) {
    if (h <= 0) return local;
    int64_t before = pplx_std_time_offset_c(h, local - 86400);
    int64_t after = pplx_std_time_offset_c(h, local + 86400);
    int64_t u1 = local - before, u2 = local - after;
    bool ok1 = pplx_std_time_offset_c(h, u1) == before;
    bool ok2 = pplx_std_time_offset_c(h, u2) == after;
    if (ok1 && ok2) return u1 < u2 ? u1 : u2;
    if (ok1) return u1;
    if (ok2) return u2;
    return u1;
}

/* ------------------------------------------------------------ std.json (19.6)
 *
 * parse_c reads JSON text into a flat list of nodes, in document order:
 * "n" null, "t" true, "f" false, "#<number text>", "s<text>", "a<count>"
 * and "o<count>"; inside an object each value comes after "k<key>". On a
 * mistake it gives an empty list, and err_line, err_column and err_text
 * say where and what. */

PPL_STATE _Thread_local int64_t ppl_json_line, ppl_json_col;
PPL_STATE _Thread_local char ppl_json_msg[200];

typedef struct {
    const unsigned char *p, *end, *line_start;
    int64_t line;
    int depth, max_depth;
    bool failed;
    ppl_s_list out;
    ppl_buf tmp;
} ppl_jp;

PPL_UNUSED static void ppl_jp_fail(ppl_jp *j, const char *what) {
    if (j->failed) return;
    j->failed = true;
    ppl_json_line = j->line;
    /* Columns count characters, from 1. */
    int64_t col = 1;
    for (const unsigned char *c = j->line_start; c < j->p && c < j->end; c++)
        if ((*c & 0xC0) != 0x80) col++;
    ppl_json_col = col;
    snprintf(ppl_json_msg, sizeof ppl_json_msg, "%s", what);
}

PPL_UNUSED static void ppl_jp_ws(ppl_jp *j) {
    while (j->p < j->end) {
        unsigned char c = *j->p;
        if (c == '\n') {
            j->line++;
            j->p++;
            j->line_start = j->p;
        } else if (c == ' ' || c == '\t' || c == '\r') {
            j->p++;
        } else {
            break;
        }
    }
}

PPL_UNUSED static void ppl_jp_node(ppl_jp *j, char tag, const char *p, int64_t n) {
    ppl_buf b = {0};
    ppl_buf_add(&b, &tag, 1);
    if (n) ppl_buf_add(&b, p, n);
    ppl_s_list_add(&j->out, ppl_buf_done(&b));
}

PPL_UNUSED static int ppl_jp_hex(ppl_jp *j) {
    int v = 0;
    for (int i = 0; i < 4; i++) {
        if (j->p >= j->end) return -1;
        unsigned char c = *j->p++;
        v <<= 4;
        if (c >= '0' && c <= '9') v |= c - '0';
        else if (c >= 'a' && c <= 'f') v |= c - 'a' + 10;
        else if (c >= 'A' && c <= 'F') v |= c - 'A' + 10;
        else return -1;
    }
    return v;
}

PPL_UNUSED static void ppl_jp_utf8(ppl_buf *b, uint32_t cp) {
    char u[4];
    int n;
    if (cp < 0x80) { u[0] = (char)cp; n = 1; }
    else if (cp < 0x800) { u[0] = (char)(0xC0 | (cp >> 6)); u[1] = (char)(0x80 | (cp & 0x3F)); n = 2; }
    else if (cp < 0x10000) { u[0] = (char)(0xE0 | (cp >> 12)); u[1] = (char)(0x80 | ((cp >> 6) & 0x3F)); u[2] = (char)(0x80 | (cp & 0x3F)); n = 3; }
    else { u[0] = (char)(0xF0 | (cp >> 18)); u[1] = (char)(0x80 | ((cp >> 12) & 0x3F)); u[2] = (char)(0x80 | ((cp >> 6) & 0x3F)); u[3] = (char)(0x80 | (cp & 0x3F)); n = 4; }
    ppl_buf_add(b, u, n);
}

/* A string, after its opening quote; the text goes to j->tmp. */
PPL_UNUSED static bool ppl_jp_string(ppl_jp *j) {
    j->tmp.len = 0;
    for (;;) {
        if (j->p >= j->end) {
            ppl_jp_fail(j, "the text ends inside a string");
            return false;
        }
        unsigned char c = *j->p;
        if (c == '"') {
            j->p++;
            return true;
        }
        if (c < 0x20) {
            ppl_jp_fail(j, c == '\n' ? "a string runs past the end of the line" : "a control character inside a string must be escaped");
            return false;
        }
        if (c != '\\') {
            const unsigned char *s = j->p;
            while (j->p < j->end && *j->p != '"' && *j->p != '\\' && *j->p >= 0x20) j->p++;
            ppl_buf_add(&j->tmp, (const char *)s, j->p - s);
            continue;
        }
        j->p++;
        if (j->p >= j->end) continue;
        c = *j->p++;
        char e;
        switch (c) {
        case '"': e = '"'; break;
        case '\\': e = '\\'; break;
        case '/': e = '/'; break;
        case 'b': e = '\b'; break;
        case 'f': e = '\f'; break;
        case 'n': e = '\n'; break;
        case 'r': e = '\r'; break;
        case 't': e = '\t'; break;
        case 'u': {
            j->p -= 2;
            const unsigned char *at = j->p;
            j->p += 2;
            int v = ppl_jp_hex(j);
            if (v < 0) {
                j->p = at;
                ppl_jp_fail(j, "\\u must be followed by four hex digits");
                return false;
            }
            uint32_t cp = (uint32_t)v;
            if (cp >= 0xD800 && cp <= 0xDBFF) {
                if (j->p + 1 < j->end && j->p[0] == '\\' && j->p[1] == 'u') {
                    j->p += 2;
                    int lo = ppl_jp_hex(j);
                    if (lo >= 0xDC00 && lo <= 0xDFFF) {
                        cp = 0x10000 + ((cp - 0xD800) << 10) + ((uint32_t)lo - 0xDC00);
                        ppl_jp_utf8(&j->tmp, cp);
                        continue;
                    }
                }
                j->p = at;
                ppl_jp_fail(j, "a \\u escape gives half of a character with no other half");
                return false;
            }
            if (cp >= 0xDC00 && cp <= 0xDFFF) {
                j->p = at;
                ppl_jp_fail(j, "a \\u escape gives half of a character with no other half");
                return false;
            }
            ppl_jp_utf8(&j->tmp, cp);
            continue;
        }
        default:
            j->p -= 2;
            ppl_jp_fail(j, "unknown escape in a string");
            return false;
        }
        ppl_buf_add(&j->tmp, &e, 1);
    }
}

PPL_UNUSED static bool ppl_jp_digit(ppl_jp *j) { return j->p < j->end && *j->p >= '0' && *j->p <= '9'; }

PPL_UNUSED static void ppl_jp_value(ppl_jp *j) {
    ppl_jp_ws(j);
    if (j->p >= j->end) {
        ppl_jp_fail(j, "expected a value, found the end of the text");
        return;
    }
    unsigned char c = *j->p;
    if (c == '{' || c == '[') {
        if (++j->depth > j->max_depth) {
            char m[80];
            snprintf(m, sizeof m, "the document is nested more than %d levels deep", j->max_depth);
            ppl_jp_fail(j, m);
            return;
        }
        bool obj = c == '{';
        j->p++;
        int64_t at = j->out.n;
        ppl_jp_node(j, obj ? 'o' : 'a', NULL, 0);
        int64_t count = 0;
        ppl_jp_ws(j);
        if (j->p < j->end && *j->p == (obj ? '}' : ']')) {
            j->p++;
        } else {
            for (;;) {
                if (obj) {
                    ppl_jp_ws(j);
                    if (j->p >= j->end || *j->p != '"') {
                        ppl_jp_fail(j, j->p >= j->end ? "the text ends inside an object" : "expected a key in double quotes");
                        return;
                    }
                    j->p++;
                    if (!ppl_jp_string(j)) return;
                    ppl_jp_node(j, 'k', j->tmp.p, j->tmp.len);
                    ppl_jp_ws(j);
                    if (j->p >= j->end || *j->p != ':') {
                        ppl_jp_fail(j, "expected `:` after the key");
                        return;
                    }
                    j->p++;
                }
                ppl_jp_value(j);
                if (j->failed) return;
                count++;
                ppl_jp_ws(j);
                if (j->p < j->end && *j->p == ',') {
                    j->p++;
                    continue;
                }
                if (j->p < j->end && *j->p == (obj ? '}' : ']')) {
                    j->p++;
                    break;
                }
                ppl_jp_fail(j, j->p >= j->end ? (obj ? "the text ends inside an object" : "the text ends inside an array")
                                              : (obj ? "expected `,` or `}`" : "expected `,` or `]`"));
                return;
            }
        }
        j->depth--;
        char num[32];
        int n = snprintf(num, sizeof num, "%c%lld", obj ? 'o' : 'a', (long long)count);
        ppl_str *slot = &((ppl_str *)(j->out.v.h + 1))[at];
        ppl_str_rl(*slot);
        ppl_buf nb = {0};
        ppl_buf_add(&nb, num, n);
        *slot = ppl_buf_done(&nb);
        return;
    }
    if (c == '"') {
        j->p++;
        if (ppl_jp_string(j)) ppl_jp_node(j, 's', j->tmp.p, j->tmp.len);
        return;
    }
    if (c == '-' || (c >= '0' && c <= '9')) {
        const unsigned char *s = j->p;
        if (*j->p == '-') j->p++;
        if (!ppl_jp_digit(j)) {
            ppl_jp_fail(j, "expected a digit");
            return;
        }
        if (*j->p == '0') {
            j->p++;
            if (ppl_jp_digit(j)) {
                ppl_jp_fail(j, "a number cannot start with 0");
                return;
            }
        } else {
            while (ppl_jp_digit(j)) j->p++;
        }
        if (j->p < j->end && *j->p == '.') {
            j->p++;
            if (!ppl_jp_digit(j)) {
                ppl_jp_fail(j, "expected a digit after `.`");
                return;
            }
            while (ppl_jp_digit(j)) j->p++;
        }
        if (j->p < j->end && (*j->p == 'e' || *j->p == 'E')) {
            j->p++;
            if (j->p < j->end && (*j->p == '+' || *j->p == '-')) j->p++;
            if (!ppl_jp_digit(j)) {
                ppl_jp_fail(j, "expected a digit in the exponent");
                return;
            }
            while (ppl_jp_digit(j)) j->p++;
        }
        ppl_jp_node(j, '#', (const char *)s, j->p - s);
        return;
    }
    static const char *const words[] = {"null", "true", "false"};
    static const char tags[] = {'n', 't', 'f'};
    for (int i = 0; i < 3; i++) {
        size_t n = strlen(words[i]);
        if ((size_t)(j->end - j->p) >= n && memcmp(j->p, words[i], n) == 0) {
            j->p += n;
            ppl_jp_node(j, tags[i], NULL, 0);
            return;
        }
    }
    ppl_jp_fail(j, c == '\'' ? "strings take double quotes" : c == '}' || c == ']' ? "expected a value; a `,` before a closing bracket is not allowed" : "expected a value");
}

PPL_UNUSED static ppl_vec pplx_std_json_parse_c(ppl_str text, int64_t max_depth) {
    ppl_jp j = {(const unsigned char *)text.p, (const unsigned char *)text.p + text.len,
                (const unsigned char *)text.p, 1, 0, (int)max_depth, false, {{NULL}, 0}, {0}};
    /* A byte order mark at the start is passed over. */
    if (text.len >= 3 && memcmp(text.p, "\xEF\xBB\xBF", 3) == 0) j.p += 3, j.line_start = j.p;
    ppl_jp_value(&j);
    if (!j.failed) {
        ppl_jp_ws(&j);
        if (j.p < j.end) ppl_jp_fail(&j, "expected the end of the text after the value");
    }
    ppl_buf_free(&j.tmp);
    if (j.failed) {
        ppl_vec_rl(&j.out.v, (int64_t)sizeof(ppl_str), ppl_rl_str);
        return (ppl_vec){NULL};
    }
    return j.out.v;
}

PPL_UNUSED static int64_t pplx_std_json_err_line(void) { return ppl_json_line; }
PPL_UNUSED static int64_t pplx_std_json_err_column(void) { return ppl_json_col; }
PPL_UNUSED static ppl_str pplx_std_json_err_text(void) { return ppl_cstr(ppl_json_msg); }

/* A string in double quotes, with `"`, `\` and control characters escaped. */
PPL_UNUSED static ppl_str pplx_std_json_quote(ppl_str s) {
    ppl_buf b = {0};
    ppl_buf_add(&b, "\"", 1);
    int64_t from = 0;
    for (int64_t i = 0; i < s.len; i++) {
        unsigned char c = (unsigned char)s.p[i];
        if (c >= 0x20 && c != '"' && c != '\\') continue;
        ppl_buf_add(&b, s.p + from, i - from);
        from = i + 1;
        char e[8];
        switch (c) {
        case '"': ppl_buf_add(&b, "\\\"", 2); break;
        case '\\': ppl_buf_add(&b, "\\\\", 2); break;
        case '\n': ppl_buf_add(&b, "\\n", 2); break;
        case '\r': ppl_buf_add(&b, "\\r", 2); break;
        case '\t': ppl_buf_add(&b, "\\t", 2); break;
        case '\b': ppl_buf_add(&b, "\\b", 2); break;
        case '\f': ppl_buf_add(&b, "\\f", 2); break;
        default:
            snprintf(e, sizeof e, "\\u%04x", c);
            ppl_buf_add(&b, e, 6);
        }
    }
    ppl_buf_add(&b, s.p + from, s.len - from);
    ppl_buf_add(&b, "\"", 1);
    return ppl_buf_done(&b);
}

PPL_UNUSED static const char ppl_b64[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

PPL_UNUSED static ppl_str pplx_std_json_base64(ppl_str s) {
    ppl_buf b = {0};
    const unsigned char *p = (const unsigned char *)s.p;
    int64_t i = 0;
    for (; i + 2 < s.len; i += 3) {
        char o[4] = {ppl_b64[p[i] >> 2], ppl_b64[((p[i] & 3) << 4) | (p[i + 1] >> 4)],
                     ppl_b64[((p[i + 1] & 15) << 2) | (p[i + 2] >> 6)], ppl_b64[p[i + 2] & 63]};
        ppl_buf_add(&b, o, 4);
    }
    if (s.len - i == 1) {
        char o[4] = {ppl_b64[p[i] >> 2], ppl_b64[(p[i] & 3) << 4], '=', '='};
        ppl_buf_add(&b, o, 4);
    } else if (s.len - i == 2) {
        char o[4] = {ppl_b64[p[i] >> 2], ppl_b64[((p[i] & 3) << 4) | (p[i + 1] >> 4)], ppl_b64[(p[i + 1] & 15) << 2], '='};
        ppl_buf_add(&b, o, 4);
    }
    if (!b.p) return ppl_cstr("");
    return ppl_buf_done(&b);
}

PPL_STATE _Thread_local bool ppl_json_bad;

/* Base64 text back to bytes; `bad()` tells whether the text was not base64. */
PPL_UNUSED static ppl_str pplx_std_json_unbase64(ppl_str s) {
    ppl_json_bad = false;
    ppl_buf b = {0};
    uint32_t acc = 0;
    int bits = 0, pad = 0;
    for (int64_t i = 0; i < s.len; i++) {
        unsigned char c = (unsigned char)s.p[i];
        int v;
        if (c >= 'A' && c <= 'Z') v = c - 'A';
        else if (c >= 'a' && c <= 'z') v = c - 'a' + 26;
        else if (c >= '0' && c <= '9') v = c - '0' + 52;
        else if (c == '+' || c == '-') v = 62;
        else if (c == '/' || c == '_') v = 63;
        else if (c == '=') { pad++; continue; }
        else { ppl_json_bad = true; break; }
        if (pad) { ppl_json_bad = true; break; }
        acc = (acc << 6) | (uint32_t)v;
        bits += 6;
        if (bits >= 8) {
            bits -= 8;
            char o = (char)((acc >> bits) & 0xFF);
            ppl_buf_add(&b, &o, 1);
        }
    }
    if (pad > 2 || bits >= 6) ppl_json_bad = true;
    if (ppl_json_bad || !b.p) {
        ppl_buf_free(&b);
        return ppl_cstr("");
    }
    return ppl_buf_done(&b);
}

PPL_UNUSED static bool pplx_std_json_bad(void) { return ppl_json_bad; }

/* The text of a duration, as `to_string()` writes it (`1h30m`, `250ms`,
 * `-2s`), back to nanoseconds; `bad()` tells whether it was not one. */
PPL_UNUSED static int64_t pplx_std_json_duration_c(ppl_str s) {
    ppl_json_bad = false;
    int64_t i = 0, total = 0;
    bool neg = false;
    if (i < s.len && s.p[i] == '-') neg = true, i++;
    if (i >= s.len) { ppl_json_bad = true; return 0; }
    while (i < s.len) {
        if (s.p[i] < '0' || s.p[i] > '9') { ppl_json_bad = true; return 0; }
        int64_t n = 0;
        while (i < s.len && s.p[i] >= '0' && s.p[i] <= '9') {
            if (__builtin_mul_overflow(n, 10, &n) || __builtin_add_overflow(n, s.p[i] - '0', &n)) { ppl_json_bad = true; return 0; }
            i++;
        }
        int64_t unit;
        if (i + 1 < s.len && s.p[i] == 'm' && s.p[i + 1] == 's') unit = 1000000, i += 2;
        else if (i + 1 < s.len && s.p[i] == 'u' && s.p[i + 1] == 's') unit = 1000, i += 2;
        else if (i + 1 < s.len && s.p[i] == 'n' && s.p[i + 1] == 's') unit = 1, i += 2;
        else if (i < s.len && s.p[i] == 'h') unit = 3600000000000LL, i++;
        else if (i < s.len && s.p[i] == 'm') unit = 60000000000LL, i++;
        else if (i < s.len && s.p[i] == 's') unit = 1000000000LL, i++;
        else if (i + 1 < s.len && (unsigned char)s.p[i] == 0xC2 && (unsigned char)s.p[i + 1] == 0xB5 && i + 2 < s.len && s.p[i + 2] == 's') unit = 1000, i += 3;
        else { ppl_json_bad = true; return 0; }
        if (__builtin_mul_overflow(n, unit, &n) || __builtin_add_overflow(total, n, &total)) { ppl_json_bad = true; return 0; }
    }
    return neg ? -total : total;
}

/* json.reader: finding where one value ends without parsing it. The state
 * of an unfinished scan is kept in an int so the scan can go on after more
 * of the stream is read: bit 0 started, bit 1 after `\`, bit 2 inside a
 * string, bit 3 inside a number or a word, and the nesting depth above. */
PPL_STATE _Thread_local int64_t ppl_json_scan_st;

PPL_UNUSED static bool ppl_json_tok(unsigned char c) {
    return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '-' || c == '+' || c == '.';
}

/* The end of the value at `start`: -1 when the text stops first (call
 * again from where it stopped with `scan_state()`), -2 when no value
 * starts there. Only the brackets and strings are followed; the parser
 * checks the rest. */
PPL_UNUSED static int64_t pplx_std_json_scan_c(ppl_str b, int64_t start, int64_t state, bool eof) {
    const unsigned char *p = (const unsigned char *)b.p;
    int64_t n = b.len, i = start;
    int64_t depth = state >> 4;
    int started = state & 1, esc = (state >> 1) & 1, ins = (state >> 2) & 1, bare = (state >> 3) & 1;
    if (!started) {
        if (i >= n) { ppl_json_scan_st = 0; return eof ? -2 : -1; }
        unsigned char c = p[i];
        started = 1;
        if (c == '{' || c == '[') depth = 1, i++;
        else if (c == '"') ins = 1, i++;
        else if (ppl_json_tok(c)) bare = 1;
        else return -2;
    }
    for (; i < n; i++) {
        unsigned char c = p[i];
        if (ins) {
            if (esc) esc = 0;
            else if (c == '\\') esc = 1;
            else if (c == '"') { ins = 0; if (depth == 0) return i + 1; }
            continue;
        }
        if (bare) {
            if (ppl_json_tok(c)) continue;
            return i;
        }
        if (c == '"') ins = 1;
        else if (c == '{' || c == '[') depth++;
        else if (c == '}' || c == ']') { if (--depth == 0) return i + 1; }
    }
    if (bare && eof) return n;
    ppl_json_scan_st = (depth << 4) | (bare << 3) | (ins << 2) | (esc << 1) | started;
    return -1;
}

PPL_UNUSED static int64_t pplx_std_json_scan_state(void) { return ppl_json_scan_st; }

/* The first byte at or after `start` that is not JSON white space. */
PPL_UNUSED static int64_t pplx_std_json_skip_ws_c(ppl_str b, int64_t start) {
    int64_t i = start < 0 ? 0 : start;
    while (i < b.len && (b.p[i] == ' ' || b.p[i] == '\t' || b.p[i] == '\n' || b.p[i] == '\r')) i++;
    return i;
}

PPL_UNUSED static int64_t pplx_std_json_byte_c(ppl_str b, int64_t i) {
    return i >= 0 && i < b.len ? (unsigned char)b.p[i] : -1;
}

PPL_UNUSED static int64_t pplx_std_json_newlines_c(ppl_str b, int64_t from, int64_t to) {
    int64_t k = 0;
    if (to > b.len) to = b.len;
    for (int64_t i = from < 0 ? 0 : from; i < to; i++) k += b.p[i] == '\n';
    return k;
}

/* The column after the bytes from `from` to `to`, counting characters,
 * when the first of them is at column `col`. */
PPL_UNUSED static int64_t pplx_std_json_column_c(ppl_str b, int64_t from, int64_t to, int64_t col) {
    if (to > b.len) to = b.len;
    for (int64_t i = from < 0 ? 0 : from; i < to; i++) {
        unsigned char c = (unsigned char)b.p[i];
        if (c == '\n') col = 1;
        else if ((c & 0xC0) != 0x80) col++;
    }
    return col;
}

/* ------------------------------------------------------------ std.net (19.11)
 *
 * Sockets. A listener or a connection is a pointer to a struct here. A
 * connection reads with recv into its own buffer, so `read` gives what has
 * come so far and `read_line` can look ahead; writes go straight out with
 * send. Timeouts wait with poll. Errors set ppl_os_kind: 1 refused or no
 * such socket, 3 address in use, 4 other, 5 timed out, 6 closed before
 * the bytes asked for came, 7 unknown host. */

#include <sys/socket.h>
#include <sys/un.h>
#include <netinet/in.h>
#include <arpa/inet.h>
#include <netdb.h>

PPL_UNUSED static int64_t ppl_mono_ns(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}

typedef struct {
    int fd;
    int64_t port;      /* TCP: the port it listens on; Unix: 0 */
    char *path;        /* Unix: the socket file, removed on close if still ours */
    dev_t dev;
    ino_t ino;
    char name[160];
} ppl_lsn;

typedef struct {
    int fd;
    int64_t timeout;   /* nanoseconds, or -1 for none */
    char *buf;
    int64_t pos, len, cap;
    char name[160];
} ppl_conn;

PPL_UNUSED static void ppl_net_fail(int kind, const char *what, const char *name, const char *why) {
    ppl_os_kind = kind;
    snprintf(ppl_os_msg, sizeof ppl_os_msg, "%s %s: %s", what, name, why);
}

PPL_UNUSED static void ppl_net_errno(const char *what, const char *name, int err) {
    int kind = err == ECONNREFUSED || err == ENOENT ? 1 : err == EADDRINUSE ? 3 : err == ETIMEDOUT ? 5 : 4;
    ppl_net_fail(kind, what, name, ppl_why(err));
}

/* A host name as a C string; NULL with the error set when it holds a 0. */
PPL_UNUSED static char *ppl_net_cstr(ppl_str s, const char *what, const char *name) {
    if (memchr(s.p, 0, (size_t)s.len)) {
        ppl_net_fail(7, what, name, "the host name holds a 0 byte");
        return NULL;
    }
    char *p = malloc((size_t)s.len + 1);
    if (!p) ppl_oom();
    memcpy(p, s.p, (size_t)s.len);
    p[s.len] = 0;
    return p;
}

PPL_UNUSED static int ppl_net_socket(int family, int type, int protocol) {
#ifdef __linux__
    return socket(family, type | SOCK_CLOEXEC, protocol);
#else
    int fd = socket(family, type, protocol);
    if (fd >= 0) ppl_fd_cloexec(fd);
    return fd;
#endif
}

/* Waits until fd can be read (ev POLLIN) or written (POLLOUT), up to
 * timeout ns (-1: no limit). 1 ready, 0 timed out, -1 error. */
PPL_UNUSED static int ppl_net_wait(int fd, short ev, int64_t timeout) {
    if (timeout < 0) return 1;
    int64_t end = ppl_mono_ns() + timeout;
    for (;;) {
        int64_t left = end - ppl_mono_ns();
        if (left < 0) left = 0;
        int ms = (int)((left + 999999) / 1000000);
        if (left > INT64_C(2000000000) * 1000000) ms = 2000000000;
        struct pollfd p = {fd, ev, 0};
        int r = poll(&p, 1, ms);
        if (r > 0) return 1;
        if (r == 0) {
            if (ppl_mono_ns() < end) continue;
            return 0;
        }
        if (errno != EINTR) return -1;
    }
}

PPL_UNUSED static ppl_str pplx_std_net_last_message(void) { return ppl_sys_str(ppl_os_msg); }
PPL_UNUSED static int64_t pplx_std_net_last_kind(void) { return ppl_os_kind; }
PPL_UNUSED static bool pplx_std_net_at_end(void) { return ppl_io_end; }

/* ---- listening */

PPL_UNUSED static int64_t ppl_lsn_wrap(int fd, int64_t port, const char *path, const char *name) {
    ppl_lsn *l = calloc(1, sizeof *l);
    if (!l) ppl_oom();
    l->fd = fd;
    l->port = port;
    snprintf(l->name, sizeof l->name, "%s", name);
    if (path) {
        l->path = malloc(strlen(path) + 1);
        if (!l->path) ppl_oom();
        strcpy(l->path, path);
        struct stat st;
        if (stat(path, &st) == 0) {
            l->dev = st.st_dev;
            l->ino = st.st_ino;
        }
    }
    ppl_os_ok();
    return (int64_t)(intptr_t)l;
}

/* A quoted name for messages: "\"/run/a.sock\"" or "\"host:port\"". */
PPL_UNUSED static void ppl_net_quote(char *out, size_t n, ppl_str a, const char *suffix) {
    snprintf(out, n, "\"%.*s%s\"", ppl_cut(a, 120), a.p, suffix ? suffix : "");
}

PPL_UNUSED static bool ppl_net_unix_addr(ppl_str path, struct sockaddr_un *sa, socklen_t *len, const char *what, const char *name) {
    memset(sa, 0, sizeof *sa);
    sa->sun_family = AF_UNIX;
    if (path.len == 0 || (size_t)path.len >= sizeof sa->sun_path || memchr(path.p, 0, (size_t)path.len)) {
        ppl_net_fail(4, what, name, path.len == 0 ? "the path is empty" : "the path is too long for a Unix socket (at most 107 bytes)");
        return false;
    }
    memcpy(sa->sun_path, path.p, (size_t)path.len);
    *len = (socklen_t)(offsetof(struct sockaddr_un, sun_path) + (size_t)path.len + 1);
    return true;
}

PPL_UNUSED static int64_t pplx_std_net_listen_unix_c(ppl_str path, bool replace, int64_t backlog) {
    char name[160];
    ppl_net_quote(name, sizeof name, path, NULL);
    struct sockaddr_un sa;
    socklen_t sl;
    if (!ppl_net_unix_addr(path, &sa, &sl, "cannot listen on", name)) return 0;
    if (replace) {
        struct stat st;
        if (lstat(sa.sun_path, &st) == 0) {
            if (!S_ISSOCK(st.st_mode)) {
                ppl_net_fail(3, "cannot listen on", name, "a file that is not a socket is in the way");
                return 0;
            }
            unlink(sa.sun_path);
        }
    }
    int fd = ppl_net_socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) {
        ppl_net_errno("cannot listen on", name, errno);
        return 0;
    }
    if (bind(fd, (struct sockaddr *)&sa, sl) != 0 || listen(fd, (int)backlog) != 0) {
        int e = errno;
        close(fd);
        ppl_net_errno("cannot listen on", name, e);
        return 0;
    }
    return ppl_lsn_wrap(fd, 0, sa.sun_path, name);
}

PPL_UNUSED static int64_t pplx_std_net_listen_tcp_c(ppl_str host, int64_t port, int64_t backlog) {
    char name[160], ps[16];
    snprintf(ps, sizeof ps, ":%d", (int)port);
    ppl_net_quote(name, sizeof name, host, ps);
    if (port < 0 || port > 65535) {
        ppl_net_fail(4, "cannot listen on", name, "the port must be from 0 to 65535");
        return 0;
    }
    char *h = NULL;
    if (host.len && !(h = ppl_net_cstr(host, "cannot listen on", name))) return 0;
    char pbuf[16];
    snprintf(pbuf, sizeof pbuf, "%d", (int)port);
    struct addrinfo hints = {0}, *res = NULL;
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_flags = AI_PASSIVE;
    int g = getaddrinfo(h, pbuf, &hints, &res);
    free(h);
    if (g != 0) {
        ppl_net_fail(7, "cannot listen on", name, ppl_lower(gai_strerror(g)));
        return 0;
    }
    int err = 0;
    for (struct addrinfo *a = res; a; a = a->ai_next) {
        int fd = ppl_net_socket(a->ai_family, a->ai_socktype, a->ai_protocol);
        if (fd < 0) { err = errno; continue; }
        int one = 1;
        setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
        if (bind(fd, a->ai_addr, a->ai_addrlen) == 0 && listen(fd, (int)backlog) == 0) {
            struct sockaddr_storage ss;
            socklen_t sl = sizeof ss;
            int64_t got = port;
            if (getsockname(fd, (struct sockaddr *)&ss, &sl) == 0)
                got = ss.ss_family == AF_INET6 ? ntohs(((struct sockaddr_in6 *)&ss)->sin6_port)
                                               : ntohs(((struct sockaddr_in *)&ss)->sin_port);
            freeaddrinfo(res);
            return ppl_lsn_wrap(fd, got, NULL, name);
        }
        err = errno;
        close(fd);
    }
    freeaddrinfo(res);
    ppl_net_errno("cannot listen on", name, err ? err : EADDRNOTAVAIL);
    return 0;
}

PPL_UNUSED static int64_t pplx_std_net_listener_port_c(int64_t h) { return ((ppl_lsn *)(intptr_t)h)->port; }
PPL_UNUSED static int64_t pplx_std_net_listener_fd_c(int64_t h) { return ((ppl_lsn *)(intptr_t)h)->fd; }

PPL_UNUSED static void pplx_std_net_listener_free_c(int64_t h) {
    ppl_lsn *l = (ppl_lsn *)(intptr_t)h;
    if (!l) return;
    close(l->fd);
    if (l->path) {
        struct stat st;
        if (lstat(l->path, &st) == 0 && st.st_dev == l->dev && st.st_ino == l->ino) unlink(l->path);
        free(l->path);
    }
    free(l);
}

/* ---- connections */

PPL_UNUSED static int64_t ppl_conn_wrap(int fd, const char *name, ppl_str buffered) {
    ppl_conn *c = calloc(1, sizeof *c);
    if (!c) ppl_oom();
    c->fd = fd;
    c->timeout = -1;
    snprintf(c->name, sizeof c->name, "%s", name);
    if (buffered.len > 0) {
        c->buf = malloc((size_t)buffered.len);
        if (!c->buf) ppl_oom();
        memcpy(c->buf, buffered.p, (size_t)buffered.len);
        c->len = c->cap = buffered.len;
    }
    ppl_os_ok();
    return (int64_t)(intptr_t)c;
}

PPL_UNUSED static void ppl_net_peer_name(int fd, char *out, size_t n) {
    struct sockaddr_storage ss;
    socklen_t sl = sizeof ss;
    char host[INET6_ADDRSTRLEN] = "";
    if (getpeername(fd, (struct sockaddr *)&ss, &sl) != 0) {
        snprintf(out, n, "\"a closed socket\"");
        return;
    }
    if (ss.ss_family == AF_INET) {
        struct sockaddr_in *s = (struct sockaddr_in *)&ss;
        inet_ntop(AF_INET, &s->sin_addr, host, sizeof host);
        snprintf(out, n, "\"%s:%d\"", host, ntohs(s->sin_port));
    } else if (ss.ss_family == AF_INET6) {
        struct sockaddr_in6 *s = (struct sockaddr_in6 *)&ss;
        inet_ntop(AF_INET6, &s->sin6_addr, host, sizeof host);
        snprintf(out, n, "\"[%s]:%d\"", host, ntohs(s->sin6_port));
    } else {
        snprintf(out, n, "\"a Unix socket\"");
    }
}

PPL_UNUSED static int64_t pplx_std_net_accept_c(int64_t h, int64_t timeout) {
    ppl_lsn *l = (ppl_lsn *)(intptr_t)h;
    for (;;) {
        int w = ppl_net_wait(l->fd, POLLIN, timeout);
        if (w == 0) {
            ppl_net_fail(5, "no connection came to", l->name, "the time ran out");
            return 0;
        }
        if (w < 0) {
            ppl_net_errno("cannot accept a connection on", l->name, errno);
            return 0;
        }
#ifdef __linux__
        int fd = accept4(l->fd, NULL, NULL, SOCK_CLOEXEC);
#else
        int fd = accept(l->fd, NULL, NULL);
        if (fd >= 0) ppl_fd_cloexec(fd);
#endif
        if (fd < 0) {
            /* The client may have gone between poll and accept. */
            if (errno == EINTR || errno == ECONNABORTED || errno == EAGAIN) continue;
            ppl_net_errno("cannot accept a connection on", l->name, errno);
            return 0;
        }
        char name[160];
        ppl_net_peer_name(fd, name, sizeof name);
        return ppl_conn_wrap(fd, name, (ppl_str){"", 0, NULL});
    }
}

/* connect() with a time limit: nonblocking, then poll. */
PPL_UNUSED static int ppl_net_connect(int fd, const struct sockaddr *sa, socklen_t sl, int64_t timeout) {
    if (timeout < 0) {
        int r;
        while ((r = connect(fd, sa, sl)) != 0 && errno == EINTR) {}
        return r == 0 ? 0 : errno;
    }
    int fl = fcntl(fd, F_GETFL);
    fcntl(fd, F_SETFL, fl | O_NONBLOCK);
    int r = connect(fd, sa, sl);
    int err = r == 0 ? 0 : errno;
    if (err == EINPROGRESS || err == EAGAIN || err == EINTR) {
        int w = ppl_net_wait(fd, POLLOUT, timeout);
        if (w == 0) err = ETIMEDOUT;
        else if (w < 0) err = errno;
        else {
            socklen_t el = sizeof err;
            if (getsockopt(fd, SOL_SOCKET, SO_ERROR, &err, &el) != 0) err = errno;
        }
    }
    fcntl(fd, F_SETFL, fl);
    return err;
}

PPL_UNUSED static int64_t pplx_std_net_connect_unix_c(ppl_str path, int64_t timeout) {
    char name[160];
    ppl_net_quote(name, sizeof name, path, NULL);
    struct sockaddr_un sa;
    socklen_t sl;
    if (!ppl_net_unix_addr(path, &sa, &sl, "cannot connect to", name)) return 0;
    int fd = ppl_net_socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) {
        ppl_net_errno("cannot connect to", name, errno);
        return 0;
    }
    int err = ppl_net_connect(fd, (struct sockaddr *)&sa, sl, timeout);
    if (err) {
        close(fd);
        if (err == ETIMEDOUT) ppl_net_fail(5, "cannot connect to", name, "the time ran out");
        else ppl_net_errno("cannot connect to", name, err);
        return 0;
    }
    return ppl_conn_wrap(fd, name, (ppl_str){"", 0, NULL});
}

PPL_UNUSED static int64_t pplx_std_net_connect_tcp_c(ppl_str host, int64_t port, int64_t timeout) {
    char name[160], ps[16];
    snprintf(ps, sizeof ps, ":%d", (int)port);
    ppl_net_quote(name, sizeof name, host, ps);
    if (port < 1 || port > 65535) {
        ppl_net_fail(4, "cannot connect to", name, "the port must be from 1 to 65535");
        return 0;
    }
    if (host.len == 0) {
        ppl_net_fail(7, "cannot connect to", name, "the host name is empty");
        return 0;
    }
    char *h = ppl_net_cstr(host, "cannot connect to", name);
    if (!h) return 0;
    char pbuf[16];
    snprintf(pbuf, sizeof pbuf, "%d", (int)port);
    struct addrinfo hints = {0}, *res = NULL;
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    int64_t end = timeout >= 0 ? ppl_mono_ns() + timeout : -1;
    int g = getaddrinfo(h, pbuf, &hints, &res);
    free(h);
    if (g != 0) {
        ppl_net_fail(7, "cannot connect to", name, g == EAI_NONAME ? "no such host" : ppl_lower(gai_strerror(g)));
        return 0;
    }
    int err = 0;
    for (struct addrinfo *a = res; a; a = a->ai_next) {
        int64_t left = -1;
        if (end >= 0) {
            left = end - ppl_mono_ns();
            if (left <= 0) { err = ETIMEDOUT; break; }
        }
        int fd = ppl_net_socket(a->ai_family, a->ai_socktype, a->ai_protocol);
        if (fd < 0) { err = errno; continue; }
        err = ppl_net_connect(fd, a->ai_addr, a->ai_addrlen, left);
        if (!err) {
            freeaddrinfo(res);
            return ppl_conn_wrap(fd, name, (ppl_str){"", 0, NULL});
        }
        close(fd);
    }
    freeaddrinfo(res);
    if (err == ETIMEDOUT) ppl_net_fail(5, "cannot connect to", name, "the time ran out");
    else ppl_net_errno("cannot connect to", name, err ? err : ECONNREFUSED);
    return 0;
}

#define PPL_CONN(h) ((ppl_conn *)(intptr_t)(h))

/* Reads once more into the buffer. 1 got bytes, 0 end, -1 error (set). */
PPL_UNUSED static int ppl_conn_fill(ppl_conn *c) {
    if (c->fd < 0) {
        ppl_net_fail(4, "cannot read from", c->name, "the connection was handed over");
        return -1;
    }
    if (c->pos > 0 && c->pos == c->len) c->pos = c->len = 0;
    if (c->cap - c->len < 4096) {
        if (c->pos > 0) {
            memmove(c->buf, c->buf + c->pos, (size_t)(c->len - c->pos));
            c->len -= c->pos;
            c->pos = 0;
        }
        if (c->cap - c->len < 4096) {
            int64_t cap = c->cap ? c->cap * 2 : 16384;
            char *b = realloc(c->buf, (size_t)cap);
            if (!b) ppl_oom();
            c->buf = b;
            c->cap = cap;
        }
    }
    for (;;) {
        int w = ppl_net_wait(c->fd, POLLIN, c->timeout);
        if (w == 0) {
            ppl_net_fail(5, "cannot read from", c->name, "the time ran out");
            return -1;
        }
        ssize_t r = w < 0 ? -1 : recv(c->fd, c->buf + c->len, (size_t)(c->cap - c->len), 0);
        if (r > 0) {
            c->len += r;
            return 1;
        }
        if (r == 0) return 0;
        if (errno == EINTR) continue;
        if (errno == ECONNRESET) {
            /* Bytes may be lost, so this is not the end of the data. */
            ppl_net_fail(6, "cannot read from", c->name, "the other side broke off the connection");
            return -1;
        }
        ppl_net_errno("cannot read from", c->name, errno);
        return -1;
    }
}

PPL_UNUSED static ppl_str ppl_conn_take(ppl_conn *c, int64_t n) {
    char *p;
    ppl_str s = ppl_str_new(n, &p);
    if (n > 0) memcpy(p, c->buf + c->pos, (size_t)n);
    c->pos += n;
    return s;
}

/* What has come, up to max; waits for at least one byte. Empty at the end. */
PPL_UNUSED static ppl_str pplx_std_net_read_c(int64_t h, int64_t max) {
    ppl_conn *c = PPL_CONN(h);
    ppl_os_ok();
    ppl_io_end = false;
    if (max <= 0) return (ppl_str){"", 0, NULL};
    if (c->pos == c->len) {
        int r = ppl_conn_fill(c);
        if (r <= 0) {
            if (r == 0) ppl_io_end = true;
            return (ppl_str){"", 0, NULL};
        }
    }
    int64_t n = c->len - c->pos;
    return ppl_conn_take(c, n < max ? n : max);
}

/* Exactly n bytes; kind 6 when the connection ends first (what came stays
 * in the buffer). */
PPL_UNUSED static ppl_str pplx_std_net_read_exactly_c(int64_t h, int64_t n) {
    ppl_conn *c = PPL_CONN(h);
    ppl_os_ok();
    while (c->len - c->pos < n) {
        int r = ppl_conn_fill(c);
        if (r < 0) return (ppl_str){"", 0, NULL};
        if (r == 0) {
            char why[96];
            snprintf(why, sizeof why, "it ended after %" PRId64 " of %" PRId64 " bytes", c->len - c->pos, n);
            ppl_net_fail(6, "cannot read from", c->name, why);
            return (ppl_str){"", 0, NULL};
        }
    }
    return ppl_conn_take(c, n);
}

/* A line without \n or \r\n. At the end with nothing left, "" and at_end.
 * Longer than limit bytes: kind 4, and nothing is taken. */
PPL_UNUSED static ppl_str pplx_std_net_read_line_c(int64_t h, int64_t limit) {
    ppl_conn *c = PPL_CONN(h);
    ppl_os_ok();
    ppl_io_end = false;
    int64_t from = 0;
    for (;;) {
        int64_t new = c->len - c->pos - from;
        char *nl = new > 0 ? memchr(c->buf + c->pos + from, '\n', (size_t)new) : NULL;
        if (nl) {
            int64_t n = nl - (c->buf + c->pos);
            if (n > limit) break;
            ppl_str s = ppl_conn_take(c, n);
            c->pos++;
            if (s.len && s.p[s.len - 1] == '\r') {
                ppl_str t = ppl_s_part(s, 0, s.len - 1);
                ppl_str_rl(s);
                s = t;
            }
            return s;
        }
        from = c->len - c->pos;
        if (from > limit) break;
        int r = ppl_conn_fill(c);
        if (r < 0) return (ppl_str){"", 0, NULL};
        if (r == 0) {
            if (c->len == c->pos) {
                ppl_io_end = true;
                return (ppl_str){"", 0, NULL};
            }
            return ppl_conn_take(c, c->len - c->pos);
        }
    }
    char why[96];
    snprintf(why, sizeof why, "a line is longer than %" PRId64 " bytes", limit);
    ppl_net_fail(4, "cannot read a line from", c->name, why);
    return (ppl_str){"", 0, NULL};
}

PPL_UNUSED static void pplx_std_net_write_c(int64_t h, ppl_str data) {
    ppl_conn *c = PPL_CONN(h);
    ppl_os_ok();
    if (c->fd < 0) {
        ppl_net_fail(4, "cannot write to", c->name, "the connection was handed over");
        return;
    }
    int64_t done = 0;
    while (done < data.len) {
        int w = ppl_net_wait(c->fd, POLLOUT, c->timeout);
        if (w == 0) {
            ppl_net_fail(5, "cannot write to", c->name, "the time ran out");
            return;
        }
        /* With a time limit, only what fits now is sent: a send that waits
         * for room would wait past the limit. */
        int flags = MSG_NOSIGNAL | (c->timeout >= 0 ? MSG_DONTWAIT : 0);
        ssize_t r = w < 0 ? -1 : send(c->fd, data.p + done, (size_t)(data.len - done), flags);
        if (r > 0) { done += r; continue; }
        if (r < 0 && (errno == EINTR || (c->timeout >= 0 && (errno == EAGAIN || errno == EWOULDBLOCK)))) continue;
        if (r < 0 && (errno == EPIPE || errno == ECONNRESET)) {
            ppl_net_fail(6, "cannot write to", c->name, "the other side closed the connection");
            return;
        }
        ppl_net_errno("cannot write to", c->name, r < 0 ? errno : EIO);
        return;
    }
}

PPL_UNUSED static void pplx_std_net_set_timeout_c(int64_t h, int64_t ns) { PPL_CONN(h)->timeout = ns; }
PPL_UNUSED static int64_t pplx_std_net_conn_fd_c(int64_t h) { return PPL_CONN(h)->fd; }
PPL_UNUSED static ppl_str pplx_std_net_peer_c(int64_t h) {
    ppl_str s = ppl_cstr(PPL_CONN(h)->name);
    /* Without the quotes used in messages. */
    if (s.len >= 2) {
        ppl_str t = ppl_s_part(s, 1, s.len - 1);
        ppl_str_rl(s);
        return t;
    }
    return s;
}

PPL_UNUSED static void pplx_std_net_close_write_c(int64_t h) {
    ppl_conn *c = PPL_CONN(h);
    ppl_os_ok();
    if (c->fd >= 0 && shutdown(c->fd, SHUT_WR) != 0) ppl_net_errno("cannot close the writing side of", c->name, errno);
}

PPL_UNUSED static int64_t pplx_std_net_buffered_c(int64_t h) { return PPL_CONN(h)->len - PPL_CONN(h)->pos; }

/* Hands the descriptor and the bytes read but not used to the caller; the
 * connection keeps nothing. */
PPL_UNUSED static ppl_str pplx_std_net_take_buffer_c(int64_t h) {
    ppl_conn *c = PPL_CONN(h);
    return ppl_conn_take(c, c->len - c->pos);
}
PPL_UNUSED static int64_t pplx_std_net_detach_c(int64_t h) {
    ppl_conn *c = PPL_CONN(h);
    int fd = c->fd;
    c->fd = -1;
    return fd;
}

PPL_UNUSED static int64_t pplx_std_net_adopt_c(int64_t fd, ppl_str buffered) {
    char name[160];
    ppl_net_peer_name((int)fd, name, sizeof name);
    return ppl_conn_wrap((int)fd, name, buffered);
}

PPL_UNUSED static int64_t pplx_std_net_adopt_listener_c(int64_t fd) {
    struct sockaddr_storage ss;
    socklen_t sl = sizeof ss;
    int64_t port = 0;
    if (getsockname((int)fd, (struct sockaddr *)&ss, &sl) == 0) {
        if (ss.ss_family == AF_INET6) port = ntohs(((struct sockaddr_in6 *)&ss)->sin6_port);
        else if (ss.ss_family == AF_INET) port = ntohs(((struct sockaddr_in *)&ss)->sin_port);
    }
    return ppl_lsn_wrap((int)fd, port, NULL, "\"a listener handed over\"");
}

PPL_UNUSED static void pplx_std_net_conn_free_c(int64_t h) {
    ppl_conn *c = PPL_CONN(h);
    if (!c) return;
    if (c->fd >= 0) close(c->fd);
    free(c->buf);
    free(c);
}
/* ------------------------------------------------------------ std.shm (19.10)
 *
 * A block is a memfd mapped MAP_SHARED, so forked children and processes
 * the descriptor is sent to see the same bytes. Links are Unix stream
 * sockets that carry one descriptor per byte (SCM_RIGHTS). Errors set
 * ppl_os_kind and ppl_os_msg; bounds are checked by std/shm.ppl, so the
 * functions here trust their arguments. Linux only for now. */

#if defined(__linux__)
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#ifndef MFD_CLOEXEC
#define MFD_CLOEXEC 0x0001U
#endif
#ifndef MFD_ALLOW_SEALING
#define MFD_ALLOW_SEALING 0x0002U
#endif
#ifndef F_ADD_SEALS
#define F_ADD_SEALS 1033
#define F_GET_SEALS 1034
#endif
#ifndef F_SEAL_SEAL
#define F_SEAL_SEAL 0x0001
#define F_SEAL_SHRINK 0x0002
#define F_SEAL_GROW 0x0004
#define F_SEAL_WRITE 0x0008
#endif
#ifndef MSG_CMSG_CLOEXEC
#define MSG_CMSG_CLOEXEC 0x40000000
#endif
#define PPL_SHM 1
#endif

typedef struct {
    int fd;
    bool writable;
    char *p;
    int64_t size;
} ppl_shm;

PPL_STATE _Thread_local bool ppl_shm_ovf;
PPL_UNUSED static int64_t pplx_std_shm_last_kind(void) { return ppl_os_kind; }
PPL_UNUSED static ppl_str pplx_std_shm_last_message(void) { return ppl_sys_str(ppl_os_msg); }
PPL_STATE _Thread_local int ppl_shm_pair[2];

PPL_UNUSED static void ppl_shm_fail(const char *what, int err) {
    ppl_os_kind = 4;
    snprintf(ppl_os_msg, sizeof ppl_os_msg, "%s: %s", what, ppl_why(err));
}

PPL_UNUSED static void ppl_shm_fail_text(const char *msg) {
    ppl_os_kind = 4;
    snprintf(ppl_os_msg, sizeof ppl_os_msg, "%s", msg);
}

#ifdef PPL_SHM
/* Maps fd (size bytes) and wraps it; closes fd on failure. */
PPL_UNUSED static int64_t ppl_shm_wrap(int fd, int64_t size, bool writable) {
    char *p = NULL;
    if (size > 0) {
        p = mmap(NULL, (size_t)size, PROT_READ | (writable ? PROT_WRITE : 0), MAP_SHARED, fd, 0);
        if (p == MAP_FAILED) {
            int e = errno;
            close(fd);
            ppl_shm_fail("cannot map the shared block", e);
            return 0;
        }
    }
    ppl_shm *b = malloc(sizeof *b);
    if (!b) {
        if (p) munmap(p, (size_t)size);
        close(fd);
        ppl_shm_fail_text("cannot make the shared block: out of memory");
        return 0;
    }
    b->fd = fd;
    b->writable = writable;
    b->p = p;
    b->size = size;
    ppl_os_ok();
    return (int64_t)(intptr_t)b;
}
#endif

PPL_UNUSED static int64_t pplx_std_shm_create_c(int64_t size) {
#ifdef PPL_SHM
    if ((uint64_t)size > (uint64_t)SIZE_MAX / 2) {
        ppl_shm_fail_text("cannot make the shared block: the size is too large");
        return 0;
    }
    int fd = (int)syscall(SYS_memfd_create, "ppl-shm", MFD_CLOEXEC | MFD_ALLOW_SEALING);
    if (fd < 0) {
        ppl_shm_fail("cannot make the shared block", errno);
        return 0;
    }
    if (ftruncate(fd, (off_t)size) != 0) {
        int e = errno;
        close(fd);
        ppl_shm_fail("cannot make the shared block", e);
        return 0;
    }
    return ppl_shm_wrap(fd, size, true);
#else
    (void)size;
    ppl_shm_fail_text("shared blocks are only supported on Linux for now");
    return 0;
#endif
}

#define PPL_SHM_B(h) ((ppl_shm *)(intptr_t)(h))

PPL_UNUSED static int64_t pplx_std_shm_size_c(int64_t h) { return PPL_SHM_B(h)->size; }
PPL_UNUSED static bool pplx_std_shm_writable_c(int64_t h) { return PPL_SHM_B(h)->writable; }
PPL_UNUSED static int64_t pplx_std_shm_fd_c(int64_t h) { return PPL_SHM_B(h)->fd; }

PPL_UNUSED static ppl_str pplx_std_shm_read_c(int64_t h, int64_t at, int64_t n) {
    char *out;
    ppl_str s = ppl_str_new(n, &out);
    if (n > 0) memcpy(out, PPL_SHM_B(h)->p + at, (size_t)n);
    return s;
}

PPL_UNUSED static void pplx_std_shm_write_c(int64_t h, int64_t at, ppl_str data) {
    if (data.len > 0) memcpy(PPL_SHM_B(h)->p + at, data.p, (size_t)data.len);
}

#define PPL_SHM_SLOT(h, i) ((int64_t *)(void *)(PPL_SHM_B(h)->p + (i) * 8))

/* The new value; on overflow nothing changes and ppl_shm_ovf is set. */
PPL_UNUSED static int64_t pplx_std_shm_add_c(int64_t h, int64_t i, int64_t d) {
    int64_t *p = PPL_SHM_SLOT(h, i);
    int64_t o = __atomic_load_n(p, __ATOMIC_SEQ_CST), n;
    do {
        if (__builtin_add_overflow(o, d, &n)) {
            ppl_shm_ovf = true;
            return o;
        }
    } while (!__atomic_compare_exchange_n(p, &o, n, false, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST));
    ppl_shm_ovf = false;
    return n;
}
PPL_UNUSED static bool pplx_std_shm_overflowed_c(void) { return ppl_shm_ovf; }

PPL_UNUSED static int64_t pplx_std_shm_load_c(int64_t h, int64_t i) {
    return __atomic_load_n(PPL_SHM_SLOT(h, i), __ATOMIC_SEQ_CST);
}
PPL_UNUSED static void pplx_std_shm_store_c(int64_t h, int64_t i, int64_t v) {
    __atomic_store_n(PPL_SHM_SLOT(h, i), v, __ATOMIC_SEQ_CST);
}
PPL_UNUSED static bool pplx_std_shm_cas_c(int64_t h, int64_t i, int64_t old, int64_t now) {
    return __atomic_compare_exchange_n(PPL_SHM_SLOT(h, i), &old, now, false, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST);
}

/* Seals the block against writes, growing and shrinking. The kernel
 * refuses the write seal while any shared mapping of a writable
 * descriptor exists, so this view is first swapped, in place, for a
 * private read-only mapping, which shows the same pages as long as nobody
 * writes, and after the seal nobody can. If the seal fails the shared
 * writable mapping comes back. */
PPL_UNUSED static bool pplx_std_shm_seal_c(int64_t h) {
#ifdef PPL_SHM
    ppl_shm *b = PPL_SHM_B(h);
    bool was = b->writable;
    if (was && b->size > 0) {
        void *p = mmap(b->p, (size_t)b->size, PROT_READ, MAP_PRIVATE | MAP_FIXED, b->fd, 0);
        if (p == MAP_FAILED) {
            ppl_shm_fail("cannot seal the shared block", errno);
            return false;
        }
    }
    b->writable = false;
    if (fcntl(b->fd, F_ADD_SEALS, F_SEAL_WRITE | F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_SEAL) != 0) {
        int e = errno;
        if (was && b->size > 0 &&
            mmap(b->p, (size_t)b->size, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_FIXED, b->fd, 0) != MAP_FAILED)
            b->writable = true;
        if (e == EBUSY)
            ppl_shm_fail_text("cannot seal the shared block: another holder can still write to it");
        else if (e == EPERM)
            ppl_shm_fail_text("cannot seal the shared block: it is already sealed");
        else
            ppl_shm_fail("cannot seal the shared block", e);
        return false;
    }
    ppl_os_ok();
    return true;
#else
    (void)h;
    ppl_shm_fail_text("shared blocks are only supported on Linux for now");
    return false;
#endif
}

PPL_UNUSED static bool pplx_std_shm_sealed_c(int64_t h) {
#ifdef PPL_SHM
    int s = fcntl(PPL_SHM_B(h)->fd, F_GET_SEALS);
    return s > 0 && (s & F_SEAL_WRITE);
#else
    (void)h;
    return false;
#endif
}

/* A new read-only view with its own read-only descriptor, opened again
 * through /proc, so whoever it is sent to cannot map it for writing. */
PPL_UNUSED static int64_t pplx_std_shm_read_only_c(int64_t h) {
#ifdef PPL_SHM
    ppl_shm *b = PPL_SHM_B(h);
    char path[64];
    snprintf(path, sizeof path, "/proc/self/fd/%d", b->fd);
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) {
        ppl_shm_fail("cannot make a read-only view of the shared block", errno);
        return 0;
    }
    return ppl_shm_wrap(fd, b->size, false);
#else
    (void)h;
    ppl_shm_fail_text("shared blocks are only supported on Linux for now");
    return 0;
#endif
}

PPL_UNUSED static void pplx_std_shm_free_c(int64_t h) {
    ppl_shm *b = PPL_SHM_B(h);
    if (!b) return;
#ifdef PPL_SHM
    if (b->p) munmap(b->p, (size_t)b->size);
#endif
    close(b->fd);
    free(b);
}

/* ---- links */

PPL_UNUSED static bool pplx_std_shm_pair_c(void) {
#ifdef PPL_SHM
    if (socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, ppl_shm_pair) != 0) {
        ppl_shm_fail("cannot make a link", errno);
        return false;
    }
    ppl_os_ok();
    return true;
#else
    ppl_shm_fail_text("links are only supported on Linux for now");
    return false;
#endif
}
PPL_UNUSED static int64_t pplx_std_shm_pair_fd_c(int64_t which) { return ppl_shm_pair[which ? 1 : 0]; }

PPL_UNUSED static void pplx_std_shm_close_c(int64_t fd) {
    if (fd >= 0) close((int)fd);
}

/* A message on a link: a tag byte ('B' block, 'C' connection, 'L'
 * listener), then 8 bytes of length, little end first, then that many
 * bytes (a connection's bytes read but not used). The descriptor rides on
 * the first byte (SCM_RIGHTS). */
PPL_STATE _Thread_local int ppl_shm_tag;
PPL_STATE _Thread_local ppl_str ppl_shm_extra;

PPL_UNUSED static bool pplx_std_shm_send_c(int64_t sock, int64_t fd, int64_t tag, ppl_str extra) {
#ifdef PPL_SHM
    unsigned char head[9];
    head[0] = (unsigned char)tag;
    uint64_t n = (uint64_t)extra.len;
    for (int i = 0; i < 8; i++) head[1 + i] = (unsigned char)(n >> (8 * i));
    struct iovec io[2] = {{head, 9}, {(void *)extra.p, (size_t)extra.len}};
    union {
        char buf[CMSG_SPACE(sizeof(int))];
        struct cmsghdr align;
    } u;
    memset(&u, 0, sizeof u);
    struct msghdr m = {0};
    m.msg_iov = io;
    m.msg_iovlen = extra.len > 0 ? 2 : 1;
    m.msg_control = u.buf;
    m.msg_controllen = sizeof u.buf;
    struct cmsghdr *c = CMSG_FIRSTHDR(&m);
    c->cmsg_level = SOL_SOCKET;
    c->cmsg_type = SCM_RIGHTS;
    c->cmsg_len = CMSG_LEN(sizeof(int));
    int f = (int)fd;
    memcpy(CMSG_DATA(c), &f, sizeof f);
    int64_t total = 9 + extra.len, sent = 0;
    ssize_t r;
    while ((r = sendmsg((int)sock, &m, MSG_NOSIGNAL)) < 0 && errno == EINTR) {}
    if (r > 0) sent = r;
    /* The rest, if the kernel took only part, without the descriptor. */
    while (r > 0 && sent < total) {
        const char *p;
        size_t left;
        if (sent < 9) { p = (const char *)head + sent; left = (size_t)(9 - sent); }
        else { p = extra.p + (sent - 9); left = (size_t)(total - sent); }
        r = send((int)sock, p, left, MSG_NOSIGNAL);
        if (r < 0 && errno == EINTR) { r = 1; continue; }
        if (r > 0) sent += r;
    }
    if (sent < total) {
        if (r < 0 && (errno == EPIPE || errno == ECONNRESET))
            ppl_shm_fail_text("cannot send on the link: the other end is closed");
        else
            ppl_shm_fail("cannot send on the link", r < 0 ? errno : EIO);
        return false;
    }
    ppl_os_ok();
    return true;
#else
    (void)sock; (void)fd; (void)tag; (void)extra;
    ppl_shm_fail_text("links are only supported on Linux for now");
    return false;
#endif
}

#ifdef PPL_SHM
/* recvmsg into p (n bytes), keeping the first descriptor that comes in
 * *fd and closing any other. The count, 0 at the end, -1 on error. */
static ssize_t ppl_shm_recv(int sock, char *p, size_t n, int *fd, bool *trunc) {
    struct iovec io = {p, n};
    union {
        char buf[CMSG_SPACE(sizeof(int) * 8)];
        struct cmsghdr align;
    } u;
    struct msghdr m = {0};
    m.msg_iov = &io;
    m.msg_iovlen = 1;
    m.msg_control = u.buf;
    m.msg_controllen = sizeof u.buf;
    ssize_t r;
    while ((r = recvmsg(sock, &m, MSG_CMSG_CLOEXEC)) < 0 && errno == EINTR) {}
    if (r < 0) return r;
    if (m.msg_flags & MSG_CTRUNC) *trunc = true;
    for (struct cmsghdr *c = CMSG_FIRSTHDR(&m); c; c = CMSG_NXTHDR(&m, c)) {
        if (c->cmsg_level != SOL_SOCKET || c->cmsg_type != SCM_RIGHTS) continue;
        size_t k = (c->cmsg_len - CMSG_LEN(0)) / sizeof(int);
        for (size_t i = 0; i < k; i++) {
            int got;
            memcpy(&got, CMSG_DATA(c) + i * sizeof(int), sizeof got);
            if (*fd < 0) *fd = got;
            else close(got);
        }
    }
    return r;
}
#endif

/* Waits for one message. Gives its descriptor, with the tag and the extra
 * bytes kept for pplx_std_shm_tag_c and _extra_c; -1 with ppl_os_kind 1
 * when the other end closed the link, -1 with kind 4 on an error. */
PPL_UNUSED static int64_t pplx_std_shm_receive_c(int64_t sock) {
#ifdef PPL_SHM
    unsigned char head[9];
    int fd = -1;
    bool trunc = false;
    size_t got = 0;
    while (got < 9) {
        ssize_t r = ppl_shm_recv((int)sock, (char *)head + got, 9 - got, &fd, &trunc);
        if (r < 0) {
            if (fd >= 0) close(fd);
            ppl_shm_fail("cannot receive on the link", errno);
            return -1;
        }
        if (r == 0) {
            if (fd >= 0) close(fd);
            if (got == 0) {
                ppl_os_kind = 1;
                snprintf(ppl_os_msg, sizeof ppl_os_msg, "the other end of the link is closed");
            } else {
                ppl_shm_fail_text("cannot receive on the link: it closed in the middle of a message");
            }
            return -1;
        }
        got += (size_t)r;
    }
    uint64_t n = 0;
    for (int i = 0; i < 8; i++) n |= (uint64_t)head[1 + i] << (8 * i);
    if (fd < 0 || trunc || (head[0] != 'B' && head[0] != 'C' && head[0] != 'L') || n > (UINT64_C(1) << 26)) {
        if (fd >= 0) close(fd);
        ppl_shm_fail_text("cannot receive on the link: the message is not one a link sends");
        return -1;
    }
    char *p;
    ppl_str extra = ppl_str_new((int64_t)n, &p);
    size_t have = 0;
    while (have < n) {
        int extra_fd = -1;
        ssize_t r = ppl_shm_recv((int)sock, p + have, (size_t)n - have, &extra_fd, &trunc);
        if (extra_fd >= 0) close(extra_fd);
        if (r <= 0) {
            close(fd);
            ppl_str_rl(extra);
            if (r < 0) ppl_shm_fail("cannot receive on the link", errno);
            else ppl_shm_fail_text("cannot receive on the link: it closed in the middle of a message");
            return -1;
        }
        have += (size_t)r;
    }
    ppl_str_rl(ppl_shm_extra);
    ppl_shm_extra = extra;
    ppl_shm_tag = head[0];
    ppl_os_ok();
    return fd;
#else
    (void)sock;
    ppl_shm_fail_text("links are only supported on Linux for now");
    return -1;
#endif
}

PPL_UNUSED static int64_t pplx_std_shm_tag_c(void) { return ppl_shm_tag; }
PPL_UNUSED static ppl_str pplx_std_shm_extra_c(void) {
    ppl_str r = ppl_shm_extra;
    ppl_shm_extra = (ppl_str){"", 0, NULL};
    return r;
}

/* Maps a descriptor that came on a link as a block: writable only when it
 * was opened for writing and is not sealed. 0 with the error set when it
 * is not a block (and then it is closed). */
PPL_UNUSED static int64_t pplx_std_shm_block_from_c(int64_t fd64) {
#ifdef PPL_SHM
    int fd = (int)fd64;
    struct stat st;
    if (fstat(fd, &st) != 0 || !S_ISREG(st.st_mode)) {
        close(fd);
        ppl_shm_fail_text("cannot receive a shared block: what came is not a shared block");
        return 0;
    }
    int mode = fcntl(fd, F_GETFL) & O_ACCMODE;
    int seals = fcntl(fd, F_GET_SEALS);
    bool writable = mode == O_RDWR && !(seals > 0 && (seals & F_SEAL_WRITE));
    return ppl_shm_wrap(fd, (int64_t)st.st_size, writable);
#else
    (void)fd64;
    return 0;
#endif
}

/* ------------------------------------------------------------ C interop */

/* A string passed to a `readonly cstring` parameter: a copy that ends in a
 * NUL byte, freed after the call (section 15.6). */
PPL_UNUSED static char *ppl_cstr_tmp(ppl_str s, int64_t line) {
    if (s.len > 0 && memchr(s.p, 0, (size_t)s.len))
        ppl_panic_c(line, "a string passed to C holds a NUL byte");
    char *p = malloc((size_t)s.len + 1);
    if (!p) ppl_panic_c(line, "out of memory");
    if (s.len > 0) memcpy(p, s.p, (size_t)s.len);
    p[s.len] = 0;
    return p;
}

/* `string(cs)`: a copy of a C string's text. */
PPL_UNUSED static ppl_str ppl_cstr_to_str(const char *c, int64_t line) {
    if (!c) ppl_panic_c(line, "string(…) got a null C string");
    int64_t n = (int64_t)strlen(c);
    if (!ppl_utf8_valid(c, n)) ppl_panic_c(line, "string(…) got a C string that is not valid UTF-8");
    char *out;
    ppl_str s = ppl_str_new(n, &out);
    if (n > 0) memcpy(out, c, (size_t)n);
    return s;
}

/* The runtime's own tables and scratch lists, freed when main returns so
 * a memory checker finds nothing left: objects whose free the cycle check
 * put off, the time zones read, the copy of the environment, and the
 * output of the last program run. A program that ends by exit() or a
 * panic keeps them, as it keeps its other values. */
PPL_UNUSED static void ppl_rt_end(void) {
    ppl_stack_unwatch();
#ifdef PPL_THREADS
    if (PPL_GET(ppl_threads_live) > 0) return;
#endif
    if (ppl_cc_n) ppl_cc_collect();
    free(ppl_cc_roots);
    ppl_cc_roots = NULL;
    ppl_cc_cap = 0;
    free(ppl_cc_stk);
    ppl_cc_stk = NULL;
    ppl_cc_cs = 0;
    free(ppl_cc_white);
    ppl_cc_white = NULL;
    ppl_cc_cw = 0;
    free(ppl_dead);
    ppl_dead = NULL;
    ppl_cdead = 0;
    free(ppl_wfree);
    ppl_wfree = NULL;
    ppl_cwfree = 0;
#ifdef PPL_THREADS
    free(ppl_held);
    ppl_held = NULL;
    ppl_cheld = 0;
#endif
    ppl_str_rl(ppl_run_out);
    ppl_str_rl(ppl_run_err);
    ppl_run_out = ppl_run_err = (ppl_str){"", 0, NULL};
    ppl_str_rl(ppl_shm_extra);
    ppl_shm_extra = (ppl_str){"", 0, NULL};
    for (int64_t i = 0; i < ppl_env_n; i++) free(ppl_env_v[i]);
    free(ppl_env_v);
    ppl_env_v = NULL;
    ppl_env_n = ppl_env_cap = 0;
    ppl_env_ready = false;
    for (int64_t i = 0; i < ppl_nzones; i++) {
        ppl_zone *z = ppl_zones[i];
        free(z->name);
        free(z->at);
        free(z->type);
        free(z->off);
        free(z->dst);
        free(z);
    }
    free(ppl_zones);
    for (int64_t i = 0; i < ppl_zones_nold; i++) free(ppl_zones_old[i]);
    free(ppl_zones_old);
    ppl_zones = NULL;
    ppl_zones_old = NULL;
    ppl_nzones = ppl_zones_cap = ppl_zones_nold = 0;
}
