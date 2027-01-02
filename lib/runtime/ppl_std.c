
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
    /* memchr finds each place where x could start, many bytes at a time:
     * a text that x is not in costs one pass of it. */
    const char *p = s.p + from;
    const char *end = s.p + s.len - x.len + 1;
    while (p < end) {
        p = memchr(p, x.p[0], (size_t)(end - p));
        if (!p) return -1;
        if (x.len == 1 || memcmp(p + 1, x.p + 1, (size_t)x.len - 1) == 0) return p - s.p;
        p++;
    }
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

/* The same for the size of an `int128` or a `uint128`. */
PPL_UNUSED static ppl_str ppl_n_to_base_wide(ppl_u128 mag, bool neg, int64_t base, int64_t line) {
    if (base < 2 || base > 36) {
        char m[80];
        snprintf(m, sizeof m, "to_base: the base %" PRId64 " is not from 2 to 36", base);
        ppl_panic_c(line, m);
    }
    char buf[136];
    int i = (int)sizeof buf;
    do {
        buf[--i] = "0123456789abcdefghijklmnopqrstuvwxyz"[(int)(mag % (ppl_u128)base)];
        mag /= (ppl_u128)base;
    } while (mag);
    if (neg) buf[--i] = '-';
    char *p;
    ppl_str r = ppl_str_new((int64_t)sizeof buf - i, &p);
    memcpy(p, buf + i, sizeof buf - (size_t)i);
    return r;
}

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
    /* To a whole number the decimal digits and the value itself say the same. */
    if (digits == 0) return round(x);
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

/* What this file keeps for each thread. A light thread has a block of its
 * own, which the runtime puts in ppl_std_cur whenever it runs, so
 * that what one light thread left here is not read by another. The names
 * below are defined where each value belongs. */
typedef struct {
    int os_kind;
    char os_msg[512];
    int64_t dl_at;
    bool dl_hit;
    struct stat fs_st;
    uint64_t rand_s;
    bool rand_ready;
    bool io_end;
    ppl_str run_out;
    ppl_str run_err;
    int64_t json_line;
    int64_t json_col;
    char json_msg[200];
    bool json_bad;
    int64_t json_scan_st;
    int64_t net_port;
    int64_t net_cred[3];
    bool shm_ovf;
    int shm_pair[2];
    int shm_tag;
    ppl_str shm_extra;
    int msg_fds[33];
    int msg_nfds;
    int64_t sqlite_pool_watch;
    bool enc_bad;
    int64_t enc_at;
    int64_t site_cur;
    struct { void *all; int64_t n, cap; } page_lists[7];
    int64_t page_status_code;
    int64_t page_resp;
    bool page_streaming;
} ppl_std_local;

/* poll() that parks a light thread; the arguments in one pair
 * of brackets. `PPL_ON_LIGHT` is whether this is a light thread on its
 * carrier: a call on a descriptor that is ready is then made at once and
 * told not to wait, where an OS thread makes it under PPL_STILL. */
#ifdef PPL_LIGHT
#define PPL_POLL_FD(args) __extension__({ ppl_still_in(); int ppl_pr_ = ppl_lt_poll args; ppl_still_out(); ppl_pr_; })
#define PPL_ON_LIGHT (ppl_lt_cur != NULL && !ppl_lt_cur->away)
#else
#define PPL_POLL_FD(args) PPL_STILL(poll args)
#define PPL_ON_LIGHT false
#endif

#ifndef PPL_THREADS
/* With threads the runtime has it, beside what else it keeps per thread. */
PPL_STATE _Thread_local void *ppl_std_cur;
#endif

/* An OS thread's own block; a light thread's is made when it first needs
 * one, and freed with it. */
PPL_STATE _Thread_local ppl_std_local ppl_std_own;

PPL_APART static ppl_std_local *ppl_stdl_make(void) {
    ppl_std_local *l = &ppl_std_own;
#ifdef PPL_LIGHT
    if (ppl_lt_cur) {
        l = calloc(1, sizeof *l);
        if (!l) ppl_oom();
    }
#endif
    ppl_std_cur = l;
    return l;
}

PPL_UNUSED static inline ppl_std_local *ppl_stdl(void) {
    ppl_std_local *l = ppl_std_cur;
    return __builtin_expect(l != NULL, 1) ? l : ppl_stdl_make();
}

#define ppl_os_kind (ppl_stdl()->os_kind)
#define ppl_os_msg (ppl_stdl()->os_msg)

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

/* ------------------------------------------------------------ the thread's deadline (19.5)
 *
 * A time on the monotonic clock, in nanoseconds, after which a call that
 * waits and can fail gives up with kind 8, which the std modules turn into
 * time.cancelled; 0 for none. time.within() sets it around a call, and a
 * server sets it for each request. Waits that are part of the language
 * (lock, channels, wait, select) cannot fail and do not look at it. */

#define ppl_dl_at (ppl_stdl()->dl_at)
/* Set when the last wait of ppl_net_wait ended at the deadline. */
#define ppl_dl_hit (ppl_stdl()->dl_hit)

PPL_UNUSED static int64_t ppl_dl_mono(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}

/* The limit for a wait: the smaller of `timeout` (ns, -1 for none) and
 * what is left before the deadline, at least 0. *by tells whether the
 * deadline is the limit. */
PPL_UNUSED static int64_t ppl_dl_limit(int64_t timeout, bool *by) {
    *by = false;
    if (!ppl_dl_at) return timeout;
    int64_t left = ppl_dl_at - ppl_dl_mono();
    if (left < 0) left = 0;
    if (timeout < 0 || left <= timeout) {
        *by = true;
        return left;
    }
    return timeout;
}

/* Whether this thread's deadline has passed. */
PPL_UNUSED static bool ppl_dl_passed(void) { return ppl_dl_at && ppl_dl_mono() >= ppl_dl_at; }

PPL_UNUSED static void ppl_dl_fail(const char *what, const char *name) {
    ppl_os_kind = 8;
    snprintf(ppl_os_msg, sizeof ppl_os_msg, "%s %s: the deadline passed", what, name);
}

/* Milliseconds for poll() from nanoseconds (-1: no limit), rounded up. */
PPL_UNUSED static int ppl_dl_ms(int64_t ns) {
    if (ns < 0) return -1;
    int64_t ms = (ns + 999999) / 1000000;
    return ms > 1000000000 ? 1000000000 : (int)ms;
}

/* Waits until fd can be read, up to the deadline: 1 ready (or no
 * deadline), 0 when the deadline passed first, -1 for an error (errno). */
PPL_UNUSED static int ppl_dl_wait_fd(int fd, short ev) {
    for (;;) {
        bool by;
        int64_t left = ppl_dl_limit(-1, &by);
        if (left < 0) return 1;
        struct pollfd p = {fd, ev, 0};
        int r = PPL_POLL_FD((&p, 1, ppl_dl_ms(left)));
        if (r > 0) return 1;
        if (r == 0) {
            if (ppl_dl_passed()) return 0;
            continue;
        }
        if (errno != EINTR) return -1;
    }
}

PPL_UNUSED static int64_t pplx_std_time_deadline_c(void) { return ppl_dl_at; }
PPL_UNUSED static void pplx_std_time_set_deadline_c(int64_t at) { ppl_dl_at = at < 0 ? 0 : at; }
PPL_UNUSED static bool pplx_std_time_deadline_passed_c(void) { return ppl_dl_passed(); }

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
#ifdef _WIN32
    /* Both are read, and what follows looks only for `/` (section 19.4). */
    for (char *s = c; *s; s++)
        if (*s == '\\') *s = '/';
#endif
    ppl_test_note('f', c, (size_t)p.len);
    return c;
}

PPL_UNUSED static void pplx_std_sql_sqlite_note_c(ppl_str path) { ppl_test_note('f', path.p, (size_t)path.len); }
PPL_UNUSED static void pplx_std_ui_platform_note_c(ppl_str program) { ppl_test_note('p', program.p, (size_t)program.len); }

/* Whether a path starts at the root and not from a folder. */
#ifdef _WIN32
#define PPL_FROM_ROOT(p) ((p)[0] == '/' || ((p)[0] && (p)[1] == ':'))
#else
#define PPL_FROM_ROOT(p) ((p)[0] == '/')
#endif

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
    while ((n = PPL_STILL(fread(chunk, 1, sizeof chunk, f))) > 0) ppl_buf_add(&b, chunk, (int64_t)n);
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
        const char *slash = PPL_FROM_ROOT(to) ? NULL : strrchr(at, '/');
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
    if (!err && sync && PPL_STILL(fsync(fd)) != 0) err = errno;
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

#define ppl_fs_st (ppl_stdl()->fs_st)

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

/* std.fs.notify: inotify where there is one, and on Windows what ppl_win.c says in
 * its form; the number is then a pointer and no descriptor. Everywhere else it says
 * that there is nothing, and the module compares the files itself. */

#if defined(__linux__)
#include <sys/inotify.h>
#include <sys/vfs.h>
#endif

PPL_UNUSED static int64_t pplx_std_fs_notify_open_c(void) {
#if defined(__linux__)
    return inotify_init1(IN_NONBLOCK | IN_CLOEXEC);
#elif defined(_WIN32)
    void *w = ppl_w_watch();
    return w ? (int64_t)(intptr_t)w : -1;
#else
    return -1;
#endif
}

PPL_UNUSED static int64_t pplx_std_fs_notify_add_c(int64_t fd, ppl_str path, bool follow, bool names) {
#if defined(__linux__)
    ppl_os_ok();
    char *c = ppl_os_path(path, "cannot watch");
    if (!c) return -1;
    uint32_t mask = IN_MOVED_FROM | IN_MOVED_TO | IN_CREATE | IN_DELETE | IN_DELETE_SELF;
    /* One folder has one watch: what it had to tell before, it still does. */
    mask |= names ? IN_MASK_ADD : IN_ATTRIB | IN_MODIFY;
    int wd = inotify_add_watch((int)fd, c, mask | (follow ? 0 : IN_DONT_FOLLOW | IN_ONLYDIR));
    int e = errno;
    ppl_free(c);
    return wd >= 0 ? wd : e == ENOSPC || e == ENOMEM ? -2 : -1;
#elif defined(_WIN32)
    /* The path that was given is watched with all below it, and the folder that
     * holds it (`names`) alone. The folders in it are not watched on their own. */
    if (!follow) return -1;
    ppl_os_ok();
    char *c = ppl_os_path(path, "cannot watch");
    if (!c) return -1;
    int wd = ppl_w_watch_add((void *)(intptr_t)fd, c, !names);
    ppl_free(c);
    return wd;
#else
    (void)fd, (void)path, (void)follow, (void)names;
    return -1;
#endif
}

PPL_UNUSED static void pplx_std_fs_notify_remove_c(int64_t fd, int64_t wd) {
#if defined(__linux__)
    inotify_rm_watch((int)fd, (int)wd);
#elif defined(_WIN32)
    ppl_w_watch_remove((void *)(intptr_t)fd, (int)wd);
#else
    (void)fd, (void)wd;
#endif
}

/* Whether the number is a descriptor, for `io.wait_any`. */
PPL_UNUSED static bool pplx_std_fs_notify_is_fd_c(void) {
#ifdef _WIN32
    return false;
#else
    return true;
#endif
}

/* For a number that is none: waits until something came, `ms` at most. */
PPL_UNUSED static void pplx_std_fs_notify_wait_c(int64_t fd, int64_t ms) {
#ifdef _WIN32
    PPL_STILL((ppl_w_watch_wait((void *)(intptr_t)fd, (uint32_t)ms), 0));
#else
    (void)fd, (void)ms;
#endif
}

PPL_UNUSED static ppl_str pplx_std_fs_notify_read_c(int64_t fd) {
#ifdef _WIN32
    size_t got = 0;
    char *text = ppl_w_watch_read((void *)(intptr_t)fd, &got);
    if (!text) return (ppl_str){"", 0, NULL};
    char *to;
    ppl_str all = ppl_str_new((int64_t)got, &to);
    memcpy(to, text, got);
    free(text);
    return all;
#else
    _Alignas(8) char buf[32768];
    ssize_t n;
    do {
        n = read((int)fd, buf, sizeof buf);
    } while (n < 0 && errno == EINTR);
    if (n <= 0) return (ppl_str){"", 0, NULL};
    char *p;
    ppl_str out = ppl_str_new((int64_t)n, &p);
    memcpy(p, buf, (size_t)n);
    return out;
#endif
}

PPL_UNUSED static void pplx_std_fs_notify_close_c(int64_t fd) {
#ifdef _WIN32
    if (fd >= 0) ppl_w_watch_end((void *)(intptr_t)fd);
#else
    if (fd >= 0) close((int)fd);
#endif
}

PPL_UNUSED static bool pplx_std_fs_notify_remote_c(ppl_str path) {
#if defined(__linux__)
    ppl_os_ok();
    char *c = ppl_os_path(path, "cannot watch");
    if (!c) return false;
    struct statfs st;
    int r = statfs(c, &st);
    ppl_free(c);
    if (r != 0) return false;
    switch ((uint32_t)st.f_type) {
    case 0x6969u:     /* NFS */
    case 0x517Bu:     /* SMB */
    case 0xFF534D42u: /* CIFS */
    case 0xFE534D42u: /* SMB2 */
    case 0x01021997u: /* 9p, as the drives of Windows in WSL 2 */
    case 0x65735546u: /* FUSE, as sshfs */
    case 0x00C36400u: /* Ceph */
    case 0x5346414Fu: /* AFS */
        return true;
    }
    return false;
#else
    (void)path;
    return false;
#endif
}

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

/* A new folder or empty file that only this user can use. */
PPL_UNUSED static void pplx_std_fs_make_private_c(ppl_str path, bool folder) {
    ppl_os_ok();
    const char *what = folder ? "cannot make the folder" : "cannot make";
    char *c = ppl_os_path(path, what);
    if (!c) return;
    int r = folder ? mkdir(c, 0700) : open(c, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0600);
    if (r < 0) ppl_os_fail(what, path, errno);
    else if (!folder) close(r);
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
PPL_UNUSED static bool pplx_std_path_has_drives(void) {
#ifdef _WIN32
    return true;
#else
    return false;
#endif
}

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

#ifdef _WIN32
#define environ ppl_w_environ()
#define PPL_ENV_CMP(a, b, n) (!ppl_w_same_name(a, b, n))
#else
extern char **environ;
#define PPL_ENV_CMP(a, b, n) strncmp(a, b, n)
#endif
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
        if (PPL_ENV_CMP(ppl_env_v[i], name, n) == 0 && ppl_env_v[i][n] == '=') return i;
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
    ppl_test_note('e', name.p, (size_t)name.len);
    if (!ppl_env_name_ok(name)) return false;
    PPL_ENV_LOCK();
    bool r = ppl_env_find(name.p, (size_t)name.len) >= 0;
    PPL_ENV_UNLOCK();
    return r;
}

PPL_UNUSED static ppl_str pplx_std_env_value_c(ppl_str name) {
    ppl_test_note('e', name.p, (size_t)name.len);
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

#ifdef _WIN32
/* The variables of the program's own copy first, as elsewhere. */
PPL_UNUSED static ppl_str ppl_w_dir_of(const char *a, const char *b, bool home) {
    PPL_ENV_LOCK();
    const char *v = ppl_env_c(a);
    if ((!v || !*v) && b) v = ppl_env_c(b);
    char *own = v && *v ? strdup(v) : ppl_w_folder(home);
    PPL_ENV_UNLOCK();
    if (!own) ppl_oom();
    size_t n = strlen(own);
    for (size_t i = 0; i < n; i++)
        if (own[i] == '\\') own[i] = '/';
    while (n > 3 && own[n - 1] == '/') own[--n] = 0;
    ppl_str r = ppl_sys_str(own);
    free(own);
    return r;
}

PPL_UNUSED static ppl_str pplx_std_env_home_dir(void) { return ppl_w_dir_of("USERPROFILE", NULL, true); }
PPL_UNUSED static ppl_str pplx_std_env_temp_dir(void) { return ppl_w_dir_of("TMP", "TEMP", false); }
#else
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
#endif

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
/* What main was given; Windows gives it in a charset of the country. */
#ifdef _WIN32
#define ppl_os_args(argv) ppl_w_args(&ppl_argc)
#else
#define ppl_os_args(argv) (argv)
#endif

/* A program of std.ui with `screen = both` in its project.ini: `-terminal` or
 * `-desktop` before any `--` says which, for lib/std/ui/ui_sys.c. The program
 * does not see it. */
#if defined(PPL_MAIN_TU) && defined(PPL_SCREEN) && PPL_SCREEN == 3
int ppl_screen_asked; /* 1 windows, 2 a terminal, 0 neither */

static void ppl_take_screen(void) {
    int to = 1;
    bool more = true;
    for (int i = 1; i < ppl_argc; i++) {
        const char *a = ppl_argv[i];
        more = more && strcmp(a, "--") != 0;
        const char *word = more && a[0] == '-' ? a + 1 + (a[1] == '-') : "";
        if (strcmp(word, "terminal") == 0) {
            ppl_screen_asked = 2;
        } else if (strcmp(word, "desktop") == 0) {
            ppl_screen_asked = 1;
        } else {
            ppl_argv[to++] = ppl_argv[i];
        }
    }
    if (ppl_argc > 0) {
        ppl_argv[to] = NULL;
        ppl_argc = to;
    }
}
#else
#define ppl_take_screen() ((void)0)
#endif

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

#define ppl_rand_s (ppl_stdl()->rand_s)
#define ppl_rand_ready (ppl_stdl()->rand_ready)

PPL_UNUSED static uint64_t ppl_rand_mix(uint64_t z) {
    z = (z ^ (z >> 30)) * UINT64_C(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)) * UINT64_C(0x94d049bb133111eb);
    return z ^ (z >> 31);
}

static uint64_t ppl_system_random(const char *what);

PPL_UNUSED static int64_t pplx_std_random_next_default(void) {
    if (!ppl_rand_ready) {
        /* From the system, as random.token is; a seed made from the time
         * and the process id would be easy to guess. */
        ppl_rand_s = ppl_system_random("random: the system gives no random bytes for the seed");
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

/* 64 bits that cannot be guessed, straight from the system and not from
 * the generator above: for tokens such as the id of a session. The program
 * stops when the system gives none, because a guessable token would be
 * worse than no answer. */
#if defined(__linux__)
#include <sys/random.h>
#endif
/* 64 bits from the system: getrandom, else /dev/urandom; the program
 * stops with `what` when neither gives any. */
static uint64_t ppl_system_random(const char *what) {
    uint64_t v = 0;
    size_t have = 0;
#if defined(__linux__)
    while (have < sizeof v) {
        ssize_t n = getrandom((char *)&v + have, sizeof v - have, 0);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) break;
        have += (size_t)n;
    }
#elif defined(_WIN32)
    have = ppl_w_random(&v, sizeof v) ? sizeof v : 0;
#else
    FILE *f = fopen("/dev/urandom", "rbe");
    have = f && fread(&v, sizeof v, 1, f) == 1 ? sizeof v : 0;
    if (f) fclose(f);
#endif
    if (have < sizeof v) ppl_panic_c(0, what);
    return v;
}

PPL_UNUSED static int64_t pplx_std_random_secret_c(void) {
    return (int64_t)ppl_system_random("random.token: the system gives no random bytes");
}

PPL_UNUSED static ppl_str pplx_std_random_secret_bytes_c(int64_t n) {
    char *o;
    ppl_str r = ppl_str_new(n, &o);
    for (int64_t i = 0; i < n; i += 8) {
        uint64_t w = ppl_system_random("random.secret: the system gives no random bytes");
        memcpy(o + i, &w, (size_t)(n - i < 8 ? n - i : 8));
    }
    return r;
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

#define ppl_io_end (ppl_stdl()->io_end)

PPL_UNUSED static const char *ppl_io_std_name(int64_t h) {
    return h == 0 ? "standard input" : h == 1 ? "standard output" : "standard error";
}

PPL_UNUSED static ppl_fh *ppl_fh_new(FILE *f, const char *name, int can) {
    ppl_fh *fh = malloc(sizeof *fh);
    char *n = malloc(strlen(name) + 1);
    if (!fh || !n) ppl_oom();
    strcpy(n, name);
    *fh = (ppl_fh){.f = f, .name = n, .can = can};
#if defined(__GLIBC__)
    /* One thread has the file at a time, so it needs no lock of its own;
     * with one, a program could not end while a thread waits in a read:
     * `exit` takes the lock of every file. */
    if (f) __fsetlocking(f, FSETLOCKING_BYCALLER);
#endif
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
    if (f && data.len && PPL_STILL(fwrite(data.p, 1, (size_t)data.len, f)) != (size_t)data.len) {
        int e = errno;
        if (h == 1 || h == 2) ppl_std_gone(e);
        ppl_io_fail("write to", name, e);
    }
}

PPL_UNUSED static void pplx_std_io_flush_c(int64_t h) {
    const char *name;
    if (h == 0) { ppl_os_ok(); return; }
    FILE *f = ppl_io_get(h, 0, &name);
    if (f && PPL_STILL(fflush(f)) != 0) {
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

#if defined(__linux__) && !defined(__GLIBC__) && !defined(__ANDROID__) && !defined(PPL_NO_FREADAHEAD)
/* musl tells with this (stdio_ext.h). Not weak: a weak name does not bring
 * its code out of a static C library, and would be NULL there. For another
 * C library of Linux that has none, compile with -DPPL_NO_FREADAHEAD. */
extern size_t __freadahead(FILE *);
/* Such a C library locks a FILE for each read, and `exit` takes the lock of
 * every FILE: a program could not end while a thread waits in a read. So
 * here a read waits for its descriptor first, without the lock
 * (ppl_file_more). glibc is told to leave the locks out (ppl_fh_new). */
#define PPL_FILE_LOCKS 1
#endif

/* How many bytes the FILE holds read ahead, or -1 when this C library
 * does not tell. */
PPL_UNUSED static int64_t ppl_file_ahead(FILE *f) {
#if defined(__GLIBC__)
    return (int64_t)(f->_IO_read_end - f->_IO_read_ptr);
#elif defined(_WIN32)
    return ppl_w_ahead(f);
#elif defined(PPL_FILE_LOCKS)
    return (int64_t)__freadahead(f);
#else
    (void)f;
    return -1;
#endif
}

/* Whether reads from f may wait for a writer: a pipe, a socket or a
 * terminal, not a regular file. */
PPL_UNUSED static bool ppl_file_waits(FILE *f) {
    struct stat st;
    return fstat(fileno(f), &st) != 0 || !S_ISREG(st.st_mode);
}

/* fread for a loop that reads until it has enough or the end comes: it gives
 * what there is, and waits only while there is nothing. Where the FILE is
 * locked for a read, it waits before that: once the descriptor has
 * something, one getc takes it into the FILE without waiting. */
PPL_UNUSED static size_t ppl_file_more(FILE *f, char *p, size_t n) {
#ifdef PPL_FILE_LOCKS
    int64_t ahead = ppl_file_ahead(f);
    if (ahead == 0 && n > 0 && ppl_file_waits(f)) {
        struct pollfd w = {fileno(f), POLLIN, 0};
        while (PPL_POLL_FD((&w, 1, -1)) < 0 && errno == EINTR) {}
        int c = getc(f);
        if (c == EOF) return 0;
        p[0] = (char)c;
        ahead = ppl_file_ahead(f);
        if (ahead <= 0 || n == 1) return 1;
        return 1 + fread(p + 1, 1, (size_t)ahead < n - 1 ? (size_t)ahead : n - 1, f);
    }
    if (ahead > 0) return fread(p, 1, (size_t)ahead < n ? (size_t)ahead : n, f);
#endif
    return PPL_STILL(fread(p, 1, n, f));
}

/* One read of what has come, up to n bytes: from what the FILE holds,
 * else one read() of the descriptor, which returns as soon as there are
 * bytes. It waits while nothing has come, up to the thread's deadline
 * when there is one. Gives the count, 0 at the end, -1 for an error
 * (errno) and -2 when the deadline passed. When the C library does not
 * tell what the FILE holds, it reads with fread. */
PPL_UNUSED static int64_t ppl_file_some(FILE *f, char *p, size_t n) {
    int64_t ahead = ppl_file_ahead(f);
    if (ahead > 0) return (int64_t)fread(p, 1, n < (size_t)ahead ? n : (size_t)ahead, f);
    if (ahead < 0) {
        size_t got = PPL_STILL(fread(p, 1, n, f));
        return got > 0 || !ferror(f) ? (int64_t)got : -1;
    }
    if (ppl_dl_at && ppl_file_waits(f)) {
        int w = ppl_dl_wait_fd(fileno(f), POLLIN);
        if (w == 0) return -2;
        if (w < 0) return -1;
    }
    for (;;) {
        ssize_t r = PPL_STILL(read(fileno(f), p, n));
        if (r >= 0) return (int64_t)r;
        if (errno != EINTR) return -1;
    }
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
    bool late = false;
    /* Where the C library does not say what the FILE holds. */
    int waits = -1;
    for (;;) {
        if (c == '\n') break;
        /* With a deadline, wait for more only until then. */
        if (ppl_dl_at && ppl_file_ahead(f) == 0 && ppl_file_waits(f) && ppl_dl_wait_fd(fileno(f), POLLIN) == 0) {
            late = true;
            break;
        }
        /* Only what the FILE does not hold yet may wait. A light thread then
         * waits on a helper: with the call here on its carrier, the other
         * light threads of that carrier would wait with it. */
        int64_t ahead = ppl_file_ahead(f);
        if (ahead < 0 && waits < 0) waits = ppl_file_waits(f);
#ifdef PPL_FILE_LOCKS
        if (ahead == 0) {
            char one;
            c = ppl_file_more(f, &one, 1) == 1 ? (unsigned char)one : EOF;
        } else
#endif
            c = ahead > 0 || (ahead < 0 && !waits) ? getc(f) : PPL_STILL(getc(f));
        if (c == EOF) break;
        any = true;
        if (c == '\n') break;
        char ch = (char)c;
        ppl_buf_add(&b, &ch, 1);
    }
    if (late) {
        /* What came of the line is lost. */
        ppl_dl_fail("cannot read", name);
        ppl_buf_free(&b);
        return (ppl_str){"", 0, NULL};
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
    if (n < (size_t)max && ppl_dl_at && ppl_file_waits(f)) {
        /* Read what comes, until max or the end, up to the deadline. */
        while (n < (size_t)max) {
            int64_t r = ppl_file_some(f, p + n, (size_t)max - n);
            if (r == 0) break;
            if (r == -2) {
                ppl_dl_fail("cannot read", name);
                break;
            }
            if (r < 0) {
                ppl_io_fail("read", name, errno);
                break;
            }
            n += (size_t)r;
        }
    } else {
        /* Not once more after the end: a terminal would wait again. */
        while (n < (size_t)max) {
            size_t got = ppl_file_more(f, p + n, (size_t)max - n);
            n += got;
            if (got == 0 || feof(f) || ferror(f)) break;
        }
        if (n < (size_t)max && ferror(f)) ppl_io_fail("read", name, errno);
    }
    ppl_str r = ppl_s_part(s, 0, (int64_t)n);
    ppl_str_rl(s);
    return r;
}

/* What has come, up to max: what is held and what the FILE holds, else one
 * read of the descriptor, waiting only while nothing has come (and no
 * longer than the deadline). Empty with at_end at the end. */
PPL_UNUSED static ppl_str pplx_std_io_read_some_c(int64_t h, int64_t max) {
    const char *name;
    FILE *f = ppl_io_get(h, 1, &name);
    if (!f || max <= 0) return (ppl_str){"", 0, NULL};
    if (max > (INT64_C(1) << 30)) max = INT64_C(1) << 30;
    char *p;
    ppl_str s = ppl_str_new(max, &p);
    int64_t n = (int64_t)ppl_io_held(h, p, (size_t)max);
    if (n == 0) {
        n = ppl_file_some(f, p, (size_t)max);
        if (n == -2) ppl_dl_fail("cannot read", name);
        else if (n < 0) ppl_io_fail("read", name, errno);
        else if (n == 0) ppl_io_end = true;
        if (n < 0) n = 0;
    }
    ppl_str r = ppl_s_part(s, 0, n);
    ppl_str_rl(s);
    return r;
}

/* The descriptor of handle h, or -1 when it is closed. */
PPL_UNUSED static int64_t pplx_std_io_fd_c(int64_t h) {
    if (h >= 0 && h <= 2) return h;
    ppl_fh *fh = (ppl_fh *)(intptr_t)h;
    return fh->closed ? -1 : fileno(fh->f);
}

/* A ppl_fh for a descriptor opened for reading and writing, named `name`. */
PPL_UNUSED static int64_t ppl_io_wrap_fd(int fd, const char *fmode, int can, const char *name) {
    FILE *f = fdopen(fd, fmode);
    if (!f) {
        int e = errno;
        close(fd);
        ppl_io_fail("open", name, e);
        return 0;
    }
    return (int64_t)(intptr_t)ppl_fh_new(f, name, can);
}

#if defined(__linux__)
/* C libraries declare these only for _GNU_SOURCE; the values are those of
 * Linux on x86 and Arm. */
#ifndef O_PATH
#define O_PATH 010000000
#endif
#ifndef O_TMPFILE
#define O_TMPFILE (020000000 | O_DIRECTORY)
#endif
#endif

/* A file that came over a link (std.shm): its descriptor, open for what
 * the descriptor allows, named `name` in errors. */
PPL_UNUSED static int64_t pplx_std_io_adopt_fd_c(int64_t fd, ppl_str name) {
    ppl_os_ok();
    int fl = fcntl((int)fd, F_GETFL);
    char shown[400];
    snprintf(shown, sizeof shown, "\"%.*s\"", ppl_cut(name, 300), name.p);
    if (fl < 0) {
        ppl_io_fail("open", shown, errno);
        return 0;
    }
    int acc = fl & O_ACCMODE;
    const char *mode = acc == O_RDONLY ? "rb" : acc == O_WRONLY ? ((fl & O_APPEND) ? "ab" : "wb") : "r+b";
    return ppl_io_wrap_fd((int)fd, mode, acc == O_RDONLY ? 1 : acc == O_WRONLY ? 2 : 3, shown);
}

/* file.open_unnamed: a file with no name in dir, for reading and writing,
 * that only its descriptor reaches (O_TMPFILE, Linux 3.11). */
PPL_UNUSED static int64_t pplx_std_io_open_unnamed_c(ppl_str dir) {
    ppl_os_ok();
    char *c = ppl_os_path(dir, "cannot make an unnamed file in");
    if (!c) return 0;
#if defined(__linux__)
    int fd = open(c, O_TMPFILE | O_RDWR | O_CLOEXEC, 0600);
    ppl_free(c);
    if (fd < 0) {
        int e = errno;
        if (e == EOPNOTSUPP || e == EISDIR) {
            ppl_os_fail_text(4, "cannot make an unnamed file in", dir, "the file system there cannot hold one");
        } else {
            ppl_os_fail("cannot make an unnamed file in", dir, e);
        }
        return 0;
    }
    char name[400];
    snprintf(name, sizeof name, "an unnamed file in \"%.*s\"", ppl_cut(dir, 300), dir.p);
    return ppl_io_wrap_fd(fd, "w+b", 3, name);
#else
    ppl_free(c);
    ppl_os_fail_text(4, "cannot make an unnamed file in", dir, "this system has no unnamed files");
    return 0;
#endif
}

#if defined(__linux__)
#include <sys/syscall.h>
#ifndef SYS_openat2
#define SYS_openat2 437
#endif
#endif

/* file.open_beneath: path inside root, with no link on the way and no
 * part that leaves root (openat2 with RESOLVE_BENEATH, Linux 5.6). A link,
 * a missing file and a path that leaves root are all "not found" (kind 1). */
PPL_UNUSED static int64_t pplx_std_io_open_beneath_c(ppl_str root, ppl_str path, int64_t mode) {
    ppl_os_ok();
    static const int flags[] = {
        O_RDONLY, O_WRONLY | O_CREAT | O_TRUNC, O_WRONLY | O_CREAT | O_APPEND,
        O_RDWR | O_CREAT, O_WRONLY | O_CREAT | O_EXCL,
    };
    static const char *const fmode[] = {"rb", "wb", "ab", "r+b", "wb"};
    if (mode < 0 || mode > 4) mode = 0;
    char *r = ppl_os_path(root, "cannot open");
    if (!r) return 0;
    char *c = ppl_os_path(path, "cannot open");
    if (!c) {
        ppl_free(r);
        return 0;
    }
#if defined(__linux__)
    int dfd = open(r, O_PATH | O_DIRECTORY | O_CLOEXEC);
    ppl_free(r);
    if (dfd < 0) {
        ppl_free(c);
        ppl_os_fail("cannot open", root, errno);
        return 0;
    }
    struct {
        uint64_t flags, mode, resolve;
    } how = {(uint64_t)(flags[mode] | O_CLOEXEC), (flags[mode] & O_CREAT) ? 0666 : 0, 0x08 | 0x04 | 0x02};
    /* RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS; a mode
     * only with O_CREAT, or openat2 refuses it. */
    int fd = (int)syscall(SYS_openat2, dfd, c, &how, sizeof how);
    int e = errno;
    close(dfd);
    ppl_free(c);
    if (fd < 0) {
        if (e == ENOSYS) {
            ppl_os_fail_text(4, "cannot open", path, "the system is older than Linux 5.6, which has openat2");
        } else if (e == ELOOP || e == EXDEV || e == ENOENT || e == ENOTDIR) {
            ppl_os_fail_text(1, "cannot open", path, e == ELOOP ? "a part of the path is a link" : e == EXDEV ? "the path leaves the folder" : "no such file");
        } else {
            ppl_os_fail("cannot open", path, e);
        }
        return 0;
    }
    struct stat st;
    if (mode == 0 && fstat(fd, &st) == 0 && S_ISDIR(st.st_mode)) {
        close(fd);
        ppl_os_fail("cannot open", path, EISDIR);
        return 0;
    }
    char name[400];
    snprintf(name, sizeof name, "\"%.*s\"", ppl_cut(path, 300), path.p);
    return ppl_io_wrap_fd(fd, fmode[mode], mode == 0 ? 1 : mode == 3 ? 3 : 2, name);
#else
    ppl_free(r);
    ppl_free(c);
    ppl_os_fail_text(4, "cannot open", path, "only Linux can open a file beneath a folder");
    return 0;
#endif
}

/* What is left of file `from`, from its position, to the end of `to`,
 * without bringing it into the program where the system can
 * (copy_file_range); gives the count, with the error set when it failed. */
PPL_UNUSED static int64_t pplx_std_io_copy_c(int64_t from, int64_t to) {
    const char *fname, *tname;
    FILE *f = ppl_io_get(from, 1, &fname);
    if (!f) return 0;
    FILE *t = ppl_io_get(to, 2, &tname);
    if (!t) return 0;
    int64_t total = 0;
    char buf[65536];
    /* What C holds read ahead or not yet written goes first. */
    size_t n;
    int64_t ahead = ppl_file_ahead(f);
    while (ahead != 0 && (n = fread(buf, 1, ahead > 0 && (size_t)ahead < sizeof buf ? (size_t)ahead : sizeof buf, f)) > 0) {
        if (fwrite(buf, 1, n, t) != n) {
            ppl_io_fail("write to", tname, errno);
            return total;
        }
        total += (int64_t)n;
        if (ahead > 0) {
            ahead -= (int64_t)n;
            if (ahead <= 0) break;
        }
    }
    if (fflush(t) != 0) {
        ppl_io_fail("write to", tname, errno);
        return total;
    }
#if defined(__linux__) && defined(SYS_copy_file_range)
    for (;;) {
        ssize_t r = syscall(SYS_copy_file_range, fileno(f), NULL, fileno(t), NULL, (size_t)1 << 30, 0);
        if (r > 0) {
            total += r;
            continue;
        }
        if (r == 0) return total;
        if (errno == EINTR) continue;
        if (errno != EXDEV && errno != EINVAL && errno != ENOSYS && errno != EOPNOTSUPP && errno != EBADF) {
            ppl_io_fail("copy to", tname, errno);
            return total;
        }
        break;
    }
#endif
    while ((n = ppl_file_more(f, buf, sizeof buf)) > 0) {
        if (fwrite(buf, 1, n, t) != n) {
            ppl_io_fail("write to", tname, errno);
            return total;
        }
        total += (int64_t)n;
    }
    if (ferror(f)) ppl_io_fail("read", fname, errno);
    else if (fflush(t) != 0) ppl_io_fail("write to", tname, errno);
    return total;
}

/* io.wait_any: poll over the descriptors, `events` 1 read, 2 write, 3 both.
 * Gives one byte for each descriptor: 1 ready to read, 2 to write, 4
 * closed or failed; all 0 when the time ran out, and empty with the error
 * set when the wait failed or the deadline passed. */
PPL_UNUSED static ppl_str pplx_std_io_wait_c(ppl_vec fds, ppl_vec events, int64_t timeout) {
    ppl_os_ok();
    int64_t n = ppl_vec_len(fds);
    struct pollfd *pf = calloc((size_t)(n ? n : 1), sizeof *pf);
    if (!pf) ppl_oom();
    const int64_t *fv = (const int64_t *)ppl_vdata(fds), *ev = (const int64_t *)ppl_vdata(events);
    for (int64_t i = 0; i < n; i++) {
        pf[i].fd = (int)fv[i];
        pf[i].events = (short)(((ev[i] & 1) ? POLLIN : 0) | ((ev[i] & 2) ? POLLOUT : 0));
    }
    int64_t end = timeout >= 0 ? ppl_dl_mono() + timeout : -1;
    int r;
    bool by = false;
    for (;;) {
        int64_t left = end >= 0 ? end - ppl_dl_mono() : -1;
        if (end >= 0 && left < 0) left = 0;
        left = ppl_dl_limit(left, &by);
        r = PPL_POLL_FD((pf, (nfds_t)n, ppl_dl_ms(left)));
        if (r < 0 && errno == EINTR) continue;
        if (r == 0 && left > 0 && ppl_dl_mono() < (by ? ppl_dl_at : end)) continue;
        break;
    }
    if (r < 0 || (r == 0 && by)) {
        if (r < 0) {
            ppl_os_kind = 4;
            snprintf(ppl_os_msg, sizeof ppl_os_msg, "cannot wait for descriptors: %s", ppl_why(errno));
        } else {
            ppl_dl_fail("cannot wait for", "descriptors");
        }
        free(pf);
        return (ppl_str){"", 0, NULL};
    }
    char *p;
    ppl_str out = ppl_str_new(n, &p);
    for (int64_t i = 0; i < n; i++) {
        short v = pf[i].revents;
        p[i] = (char)(((v & POLLIN) ? 1 : 0) | ((v & POLLOUT) ? 2 : 0) | ((v & (POLLHUP | POLLERR | POLLNVAL)) ? 4 : 0));
    }
    free(pf);
    return out;
}

PPL_UNUSED static ppl_str pplx_std_io_read_all_c(int64_t h) {
    const char *name;
    FILE *f = ppl_io_get(h, 1, &name);
    if (!f) return (ppl_str){"", 0, NULL};
    ppl_buf b = {0};
    char tmp[4096];
    size_t n;
    while ((n = ppl_io_held(h, tmp, sizeof tmp)) > 0) ppl_buf_add(&b, tmp, (int64_t)n);
    if (ppl_dl_at && ppl_file_waits(f)) {
        for (;;) {
            int64_t r = ppl_file_some(f, tmp, sizeof tmp);
            if (r > 0) {
                ppl_buf_add(&b, tmp, r);
                continue;
            }
            if (r == -2) ppl_dl_fail("cannot read", name);
            else if (r < 0) ppl_io_fail("read", name, errno);
            break;
        }
        return ppl_buf_done(&b);
    }
    while ((n = ppl_file_more(f, tmp, sizeof tmp)) > 0) ppl_buf_add(&b, tmp, (int64_t)n);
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

#define ppl_run_out (ppl_stdl()->run_out)
#define ppl_run_err (ppl_stdl()->run_err)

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
/* The descriptor of an io handle (0 to 2 for the standard streams). */
PPL_UNUSED static int64_t ppl_io_fd_of(int64_t h) {
    if (h >= 0 && h <= 2) return h;
    ppl_fh *fh = (ppl_fh *)(intptr_t)h;
    return fh->closed || !fh->f ? -1 : fileno(fh->f);
}

/* What std.process asks of a program it starts beyond its command
 * (section 19.7): `env` is the whole environment when clean_env is set;
 * stdin_fd, when not -1, is its standard input in place of a pipe;
 * session gives it a session of its own (setsid); umask, when not -1, is
 * its file mode creation mask. */
typedef struct {
    bool clean_env;
    int stdin_fd;
    bool session;
    int umask;
} ppl_spawn_opt;

#define PPL_SPAWN_PLAIN ((ppl_spawn_opt){false, -1, false, -1})

/* Gives the pid, and the parent's ends of the pipes in fds; fds[0] is -1
 * when opt.stdin_fd is the program's standard input. */
PPL_UNUSED static pid_t ppl_spawn(ppl_vec cmd, ppl_str dir, bool has_dir, ppl_vec env, int fds[3], ppl_spawn_opt opt) {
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
    for (int64_t i = 0; i < (opt.clean_env ? 0 : ppl_env_n); i++) {
        const char *eq = strchr(ppl_env_v[i], '=');
        bool over = false;
        for (int64_t j = 0; j < en && !over; j++) {
            const char *xe = memchr(extra[j].p, '=', (size_t)extra[j].len);
            over = xe && xe - extra[j].p == eq - ppl_env_v[i] && PPL_ENV_CMP(extra[j].p, ppl_env_v[i], (size_t)(eq - ppl_env_v[i])) == 0;
        }
        if (!over) {
            envp[k] = strdup(ppl_env_v[i]);
            if (!envp[k++]) ppl_oom();
        }
    }
    char **owned = envp;
    ppl_test_note('p', prog.p, (size_t)prog.len);
    for (int64_t j = 0; j < en; j++) envp[k++] = ppl_c_str(extra[j]);
    /* The places to look for the program, as execvp would, but in the
     * runtime's copy of PATH. */
    int64_t pn = 0;
    char **paths;
#ifdef _WIN32
    /* ppl_w_spawn looks for it, by the rules of the system. */
    if (true) {
#else
    if (memchr(prog.p, '/', (size_t)prog.len)) {
#endif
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
#ifdef _WIN32
    int bad;
    pid = ppl_w_spawn(argv, envp, cdir, opt.stdin_fd >= 0 ? opt.stdin_fd : in[0], out[1], err[1], opt.session, &bad);
    if (pid < 0) {
        int e = errno;
        if (bad == PPL_W_BAD_DIR) {
            char why[400];
            snprintf(why, sizeof why, "cannot change to \"%.*s\": %s", ppl_cut(dir, 150), dir.p, ppl_why(e));
            ppl_proc_fail(4, prog, why);
        } else if (bad == PPL_W_BAD_BATCH) {
            ppl_proc_fail(4, prog, "it is a batch file, whose arguments cannot hold any of \" % ! ^ & | < > ( ) or a line end");
        } else {
            ppl_proc_fail(e == ENOENT ? 1 : 4, prog, e == ENOENT ? "no such program" : ppl_why(e));
        }
        goto done;
    }
#else
    pid = fork();
    if (pid < 0) {
        ppl_proc_fail(4, prog, ppl_why(errno));
        goto done;
    }
    if (pid == 0) {
        /* A process group of its own, which a time limit stops whole, also
         * where there is no /proc to find the programs it started. */
        if (opt.session) setsid();
        else setpgid(0, 0);
        if (opt.umask >= 0) umask((mode_t)opt.umask);
        dup2(opt.stdin_fd >= 0 ? opt.stdin_fd : in[0], 0);
        dup2(out[1], 1);
        dup2(err[1], 2);
        signal(SIGPIPE, SIG_DFL);
        int e = 0;
        if (cdir && chdir(cdir) != 0) {
            e = errno;
            /* One write, so the parent never reads half of it. */
            int what[2] = {1, e};
            if (write(rep[1], what, sizeof what) < 0) _exit(127);
            _exit(127);
        }
        int first = ENOENT;
        for (int64_t i = 0; i < pn; i++) {
            execve(paths[i], argv, envp);
            if (errno != ENOENT && errno != ENOTDIR && first == ENOENT) first = errno;
        }
        int what[2] = {2, first};
        if (write(rep[1], what, sizeof what) < 0) _exit(127);
        _exit(127);
    }
    /* Also here, so the group is there before this returns; one of the two
     * calls fails once the other has made it, or the program has run. */
    if (!opt.session) setpgid(pid, pid);
    close(rep[1]);
    rep[1] = -1;
    int msg[2];
    ssize_t got;
    while ((got = PPL_STILL(read(rep[0], msg, sizeof msg))) < 0 && errno == EINTR) {}
    if (got == (ssize_t)sizeof msg) {
        int status;
        PPL_STILL(waitpid(pid, &status, 0));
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
#endif
    fds[0] = opt.stdin_fd >= 0 ? -1 : in[1];
    fds[1] = out[0];
    fds[2] = err[0];
    if (opt.stdin_fd < 0) in[1] = -1;
    out[0] = err[0] = -1;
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

/* process.on_stop (section 19.7): SIGINT and SIGTERM write to a pipe, and
 * a thread of the runtime that waits on it calls the handlers, in the
 * order given, then ends the program with 0. The runtime holds the
 * handlers, each counted once more, and lets go of them when main
 * returns. */
PPL_STATE int ppl_stop_pipe[2];
PPL_STATE bool ppl_stop_on;
PPL_STATE ppl_fn *ppl_stop_fns;
PPL_STATE int64_t ppl_stop_n;
#ifdef PPL_THREADS
PPL_STATE pthread_mutex_t ppl_stop_mu PPL_INIT(PTHREAD_MUTEX_INITIALIZER);
#define PPL_STOP_LOCK() pthread_mutex_lock(&ppl_stop_mu)
#define PPL_STOP_UNLOCK() pthread_mutex_unlock(&ppl_stop_mu)
#else
#define PPL_STOP_LOCK() (void)0
#define PPL_STOP_UNLOCK() (void)0
#endif

PPL_UNUSED static void ppl_stop_signal(int sig) {
    int e = errno;
    char c = (char)sig;
    (void)!write(ppl_stop_pipe[1], &c, 1);
    errno = e;
}

PPL_UNUSED static void *ppl_stop_watch(void *arg) {
    (void)arg;
    char c;
    while (read(ppl_stop_pipe[0], &c, 1) < 0 && errno == EINTR) {}
#ifdef PPL_THREADS
    /* The program is built with threads when it calls on_stop. */
    (void)ppl_enter();
#endif
    PPL_STOP_LOCK();
    int64_t n = ppl_stop_n;
    PPL_STOP_UNLOCK();
    for (int64_t i = 0; i < n; i++) ((void (*)(void *))ppl_stop_fns[i].fn)(ppl_stop_fns[i].env);
    fflush(stdout);
    fflush(stderr);
    _exit(0);
}

PPL_UNUSED static void ppl_stop_end(void) {
    PPL_STOP_LOCK();
    for (int64_t i = 0; i < ppl_stop_n; i++) ppl_fn_rl(ppl_stop_fns[i]);
    free(ppl_stop_fns);
    ppl_stop_fns = NULL;
    ppl_stop_n = 0;
    PPL_STOP_UNLOCK();
}

PPL_UNUSED static void pplx_std_process_on_stop_c(ppl_fn handler) {
    PPL_STOP_LOCK();
    ppl_fn *more = realloc(ppl_stop_fns, sizeof *more * (size_t)(ppl_stop_n + 1));
    if (!more) ppl_oom();
    ppl_stop_fns = more;
    ppl_stop_fns[ppl_stop_n++] = ppl_fn_rt(handler);
    bool first = !ppl_stop_on;
    ppl_stop_on = true;
    PPL_STOP_UNLOCK();
    if (!first) return;
    if (ppl_pipe(ppl_stop_pipe) != 0) ppl_panic_c(0, "process.on_stop: cannot make a pipe");
    struct sigaction act = {0};
    act.sa_handler = ppl_stop_signal;
    act.sa_flags = SA_RESTART;
    sigemptyset(&act.sa_mask);
    sigaction(SIGINT, &act, NULL);
    sigaction(SIGTERM, &act, NULL);
#ifdef PPL_THREADS
    pthread_t t;
    if (pthread_create(&t, NULL, ppl_stop_watch, NULL) != 0) ppl_panic_c(0, "process.on_stop: cannot start a thread");
    pthread_detach(t);
#else
    /* The compiler builds a program that calls on_stop with threads. */
    ppl_panic_c(0, "process.on_stop: the program was built without threads");
#endif
}

/* Kills the program pid and the programs it started, such as the ones a
 * shell runs. ppl_spawn put it in a process group of its own, which its
 * programs are in too unless they left it: the group is stopped first, so
 * none can start more. Then, where /proc is there, the programs that left
 * the group are found by their parents: each is stopped when it is found,
 * and the search goes on until it finds no new one. Last, all are
 * killed. Without /proc, the group is what is killed. */
PPL_UNUSED static void ppl_kill_tree(pid_t pid) {
    bool group = getpgid(pid) == pid;
    if (group) kill(-pid, SIGSTOP);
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
    if (group) kill(-pid, SIGKILL);
    kill(pid, SIGKILL);
}

/* Runs cmd and waits for it, feeding it `input` and collecting what it
 * writes. Gives the exit code, or -2 when it was still running after
 * `timeout_ns` (if that is not negative) and was killed, with the programs
 * it had started; the output is in
 * ppl_run_out and ppl_run_err until `run_out`/`run_err` take it. */
PPL_UNUSED static int64_t pplx_std_process_run_c(ppl_vec cmd, ppl_str dir, bool has_dir, ppl_vec env, ppl_str input, int64_t timeout_ns, bool clean_env, int64_t stdin_h, bool session, int64_t mask) {
    int64_t deadline = -1;
    if (timeout_ns >= 0) {
        struct timespec ts;
        clock_gettime(CLOCK_MONOTONIC, &ts);
        deadline = (int64_t)ts.tv_sec * 1000000000 + ts.tv_nsec + timeout_ns;
    }
    /* The thread's deadline stops the program too, as a time-out does. */
    bool by_dl = false;
    if (ppl_dl_at && (deadline < 0 || ppl_dl_at <= deadline)) {
        deadline = ppl_dl_at;
        by_dl = true;
    }
    bool timed_out = false;
    int fds[3];
    ppl_spawn_opt opt = {clean_env, stdin_h ? (int)ppl_io_fd_of(stdin_h) : -1, session, (int)mask};
    pid_t pid = ppl_spawn(cmd, dir, has_dir, env, fds, opt);
    if (pid < 0) return -1;
    ppl_buf ob = {0}, eb = {0};
    int64_t sent = 0;
    if (input.len == 0 || fds[0] < 0) {
        if (fds[0] >= 0) close(fds[0]);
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
        int got = PPL_POLL_FD((pf, (nfds_t)np, ppl_ms_left(deadline)));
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
            PPL_STILL(nanosleep(&nap, NULL));
        }
        if (!timed_out) goto reaped;
    }
    if (timed_out) ppl_kill_tree(pid);
    while (PPL_STILL(waitpid(pid, &status, 0)) < 0 && errno == EINTR) {}
reaped:
    ppl_str_rl(ppl_run_out);
    ppl_str_rl(ppl_run_err);
    ppl_run_out = ppl_buf_done(&ob);
    ppl_run_err = ppl_buf_done(&eb);
    return timed_out ? (by_dl ? -3 : -2) : ppl_exit_code(status);
}

PPL_UNUSED static ppl_str ppl_run_take(ppl_str *s) {
    ppl_str r = *s;
    *s = (ppl_str){"", 0, NULL};
    return r;
}
PPL_UNUSED static ppl_str pplx_std_process_run_out(void) { return ppl_run_take(&ppl_run_out); }
PPL_UNUSED static ppl_str pplx_std_process_run_err(void) { return ppl_run_take(&ppl_run_err); }

/* Starts cmd and returns at once: a ppl_ch handle, or 0 with the error set. */
PPL_UNUSED static int64_t pplx_std_process_start_c(ppl_vec cmd, ppl_str dir, bool has_dir, ppl_vec env, bool clean_env, int64_t stdin_h, bool session, int64_t mask) {
    int fds[3];
    ppl_spawn_opt opt = {clean_env, stdin_h ? (int)ppl_io_fd_of(stdin_h) : -1, session, (int)mask};
    pid_t pid = ppl_spawn(cmd, dir, has_dir, env, fds, opt);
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
        FILE *f = fds[i] < 0 ? NULL : fdopen(fds[i], i == 0 ? "wb" : "rb");
        if (!f && fds[i] >= 0) ppl_oom();
        ppl_fh *fh = ppl_fh_new(f, name, i == 0 ? 2 : 1);
        /* Its standard input is a file of this program's. */
        if (!f) fh->closed = true;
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
    while ((r = PPL_STILL(waitpid(ch->pid, &status, block ? 0 : WNOHANG))) < 0 && errno == EINTR) {}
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
#ifdef _WIN32
        /* The C library there would wait for more. */
        while ((n = (size_t)ppl_file_ahead(fh->f)) > 0) {
            n = fread(tmp, 1, n < sizeof tmp ? n : sizeof tmp, fh->f);
            ppl_buf_add(&fh->held, tmp, (int64_t)n);
        }
#else
        while ((n = fread(tmp, 1, sizeof tmp, fh->f)) > 0) ppl_buf_add(&fh->held, tmp, (int64_t)n);
#endif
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
    while ((more[0] || more[1]) && !ch->done && !ppl_dl_passed()) {
        struct pollfd pf[2];
        for (int i = 0; i < 2; i++) pf[i] = (struct pollfd){more[i] ? fileno(fh[i]->f) : -1, POLLIN, 0};
        int got = PPL_POLL_FD((pf, 2, nap));
        for (int i = 0; i < 2 && got > 0; i++)
            if (pf[i].revents) more[i] = ppl_ch_read(fh[i], false);
        if (got > 0) continue;
        /* Quiet: it may have ended and left its pipe to another program. */
        ppl_ch_reap(ch, false);
        if (nap < 50) nap *= 2;
    }
    if (ppl_dl_at) {
        /* Up to the deadline only; the program goes on running. */
        nap = 1;
        while (!ch->done) {
            ppl_ch_reap(ch, false);
            if (ch->done || ppl_dl_passed()) break;
            struct timespec t = {0, (long)nap * 1000000};
            PPL_STILL(nanosleep(&t, NULL));
            if (nap < 50) nap *= 2;
        }
    } else {
        ppl_ch_reap(ch, true);
    }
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
    if (!ch->done) {
        char name[64];
        snprintf(name, sizeof name, "program %ld", (long)ch->pid);
        ppl_dl_fail("cannot wait for", name);
        return -1;
    }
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

/* child.signal and child.kill_group: `sig` to the program, or to its
 * process group (made by ppl_spawn), with no need of /proc. */
PPL_UNUSED static void pplx_std_process_signal_c(int64_t h, int64_t sig, bool group) {
    ppl_ch *ch = (ppl_ch *)(intptr_t)h;
    ppl_os_ok();
    ppl_ch_reap(ch, false);
    if (ch->done && !group) return;
    if (kill(group ? -ch->pid : ch->pid, (int)sig) != 0 && !(errno == ESRCH && (ch->done || group))) {
        ppl_os_kind = 4;
        snprintf(ppl_os_msg, sizeof ppl_os_msg, "cannot signal %s %ld: %s", group ? "the group of program" : "program", (long)ch->pid, ppl_why(errno));
    }
}

/* child.take_stdout and take_stderr: a new handle for the pipe, which
 * the child's own file no longer has. */
PPL_UNUSED static int64_t pplx_std_process_take_c(int64_t h, int64_t which) {
    ppl_ch *ch = (ppl_ch *)(intptr_t)h;
    ppl_fh *old = (ppl_fh *)(intptr_t)ch->files[which];
    ppl_fh *fh = ppl_fh_new(old->f, old->name, old->can);
    fh->closed = old->closed;
    fh->held = old->held;
    fh->used = old->used;
    old->held = (ppl_buf){0};
    old->used = 0;
    old->f = NULL;
    old->closed = true;
    return (int64_t)(intptr_t)fh;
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
    bool by;
    ns = ppl_dl_limit(ns, &by);
    if (ns <= 0) return;
#ifdef PPL_LIGHT
    if (PPL_ON_LIGHT) {
        ppl_still_in();
        ppl_lt_sleep(ns);
        ppl_still_out();
        return;
    }
#endif
    struct timespec ts = {(time_t)(ns / 1000000000), (long)(ns % 1000000000)};
    while (PPL_STILL(nanosleep(&ts, &ts)) != 0 && errno == EINTR) {}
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
#ifdef _WIN32
    char known[201];
    snprintf(known, sizeof known, "%.*s", (int)name.len, name.p);
    size_t size;
    const char *data = ppl_w_zone_data(known, &size);
    ppl_zone *own = data ? ppl_tzif((const unsigned char *)data, size) : NULL;
    if (own) {
        own->name = strdup(known);
        return ppl_zone_add(own);
    }
#endif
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
#ifdef _WIN32
    int32_t off;
    const char *here = ppl_w_zone(&off);
    int64_t h = here ? ppl_time_load((ppl_str){here, (int64_t)strlen(here), NULL}) : -1;
    if (h >= 0) return h;
    /* One that the database does not know: what its clock shows now. */
    ppl_zone *fixed = calloc(1, sizeof *fixed);
    if (!fixed) ppl_oom();
    fixed->name = strdup("Local");
    fixed->first_off = fixed->std_off = off;
    fixed->has_rule = true;
    return ppl_zone_add(fixed);
#else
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
#endif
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

#define ppl_json_line (ppl_stdl()->json_line)
#define ppl_json_col (ppl_stdl()->json_col)
#define ppl_json_msg (ppl_stdl()->json_msg)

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

#define ppl_json_bad (ppl_stdl()->json_bad)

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
#define ppl_json_scan_st (ppl_stdl()->json_scan_st)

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

/* A program for Windows has this only when it uses std.net (pplc defines
 * PPL_W_NET then), as what it calls there is linked only then. */
#if !defined(_WIN32) || defined(PPL_W_NET)
/* ------------------------------------------------------------ std.net (19.11)
 *
 * Sockets. A listener or a connection is a pointer to a struct here. A
 * connection reads with recv into its own buffer, so `read` gives what has
 * come so far and `read_line` can look ahead; writes go straight out with
 * send. Timeouts wait with poll. Errors set ppl_os_kind: 1 refused or no
 * such socket, 3 address in use, 4 other, 5 timed out, 6 closed before
 * the bytes asked for came, 7 unknown host. */

#ifdef _WIN32
#include "ppl_win_net.h"
#else
#include <sys/socket.h>
#include <sys/un.h>
#include <netinet/in.h>
#include <arpa/inet.h>
#include <netdb.h>
#include <net/if.h>
#include <ifaddrs.h>
#endif

PPL_UNUSED static int64_t ppl_mono_ns(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}

typedef struct {
    int fd;
    int64_t port;      /* TCP: the port it listens on; Unix: 0 */
    char *path;        /* Unix: the socket file, removed on close if still ours */
    uint64_t dev, ino; /* ino_t has two bytes in the C library of Windows */
    char name[160];
} ppl_lsn;

typedef struct {
    int fd;
    int64_t timeout;   /* nanoseconds, or -1 for none */
    char *buf;
    int64_t pos, len, cap;
    int64_t other;     /* net.pair: the second end, until it is asked for */
    char name[160];
} ppl_conn;

PPL_UNUSED static void ppl_net_fail(int kind, const char *what, const char *name, const char *why) {
    if (kind == 5 && ppl_dl_hit) {
        /* The wait ended at the thread's deadline, not at the connection's
         * own time limit. */
        kind = 8;
        why = "the deadline passed";
    }
    ppl_dl_hit = false;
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
    bool by;
    ppl_dl_hit = false;
    timeout = ppl_dl_limit(timeout, &by);
    if (timeout < 0) {
        /* No limit: an OS thread lets the call itself wait. A light thread
         * waits here, parked, and then makes a call that does not wait. */
        if (!PPL_ON_LIGHT) return 1;
        for (;;) {
            struct pollfd p = {fd, ev, 0};
            int r = PPL_POLL_FD((&p, 1, -1));
            if (r > 0) return 1;
            if (r < 0 && errno != EINTR) return -1;
        }
    }
    int64_t end = ppl_mono_ns() + timeout;
    for (;;) {
        int64_t left = end - ppl_mono_ns();
        if (left < 0) left = 0;
        int ms = (int)((left + 999999) / 1000000);
        if (left > INT64_C(2000000000) * 1000000) ms = 2000000000;
        struct pollfd p = {fd, ev, 0};
        int r = PPL_POLL_FD((&p, 1, ms));
        if (r > 0) return 1;
        if (r == 0) {
            if (ppl_mono_ns() < end) continue;
            ppl_dl_hit = by;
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
    if (ppl_test_notes) {
        char at[160];
        if (path) snprintf(at, sizeof at, "%s", path);
        else snprintf(at, sizeof at, "%" PRId64, port);
        ppl_test_note('l', at, strlen(at));
    }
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
    int g = PPL_STILL(getaddrinfo(h, pbuf, &hints, &res));
    free(h);
    if (g != 0) {
        ppl_net_fail(7, "cannot listen on", name, ppl_lower(gai_strerror(g)));
        return 0;
    }
    int err = 0;
    for (struct addrinfo *a = res; a; a = a->ai_next) {
        int fd = ppl_net_socket(a->ai_family, a->ai_socktype, a->ai_protocol);
        if (fd < 0) { err = errno; continue; }
#ifdef _WIN32
        ppl_w_listen_alone(fd, a->ai_family);
#else
        int one = 1;
        setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
#endif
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
        bool light = PPL_ON_LIGHT;
        /* Several light threads may wait for one listener, and only one of
         * them gets the connection: the others must not wait in accept,
         * which would hold their carrier. So the listener no longer waits. */
        if (light) {
            int fl = fcntl(l->fd, F_GETFL);
            if (fl >= 0 && !(fl & O_NONBLOCK)) fcntl(l->fd, F_SETFL, fl | O_NONBLOCK);
        }
        int fd = light ? accept4(l->fd, NULL, NULL, SOCK_CLOEXEC) : PPL_STILL(accept4(l->fd, NULL, NULL, SOCK_CLOEXEC));
        if (fd < 0 && !light && (errno == EAGAIN || errno == EWOULDBLOCK)) {
            /* An OS thread on a listener that a light thread uses too. */
            struct pollfd p = {l->fd, POLLIN, 0};
            (void)PPL_STILL(poll(&p, 1, 100));
            errno = EAGAIN;
        }
#else
        int fd = PPL_STILL(accept(l->fd, NULL, NULL));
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

/* A socket's address for `ppl_test_note`: `127.0.0.1 8080` or a path. */
PPL_UNUSED static void ppl_net_note(const struct sockaddr *sa, char *out, size_t n) {
    char host[INET6_ADDRSTRLEN + 1] = "";
    int port = 0;
    if (sa->sa_family == AF_UNIX) {
        snprintf(out, n, "%s", ((const struct sockaddr_un *)sa)->sun_path);
        return;
    }
    if (sa->sa_family == AF_INET) {
        inet_ntop(AF_INET, &((const struct sockaddr_in *)sa)->sin_addr, host, sizeof host);
        port = ntohs(((const struct sockaddr_in *)sa)->sin_port);
    } else if (sa->sa_family == AF_INET6) {
        inet_ntop(AF_INET6, &((const struct sockaddr_in6 *)sa)->sin6_addr, host, sizeof host);
        port = ntohs(((const struct sockaddr_in6 *)sa)->sin6_port);
    }
    snprintf(out, n, "%s %d", host, port);
}

/* connect() with a time limit: nonblocking, then poll. */
PPL_UNUSED static int ppl_net_connect(int fd, const struct sockaddr *sa, socklen_t sl, int64_t timeout) {
    if (ppl_test_notes) {
        char at[160];
        ppl_net_note(sa, at, sizeof at);
        ppl_test_note('n', at, strlen(at));
    }
    if (timeout < 0 && !ppl_dl_at) {
        int r;
        while ((r = PPL_STILL(connect(fd, sa, sl))) != 0 && errno == EINTR) {}
        return r == 0 ? 0 : errno;
    }
    int fl = fcntl(fd, F_GETFL);
    fcntl(fd, F_SETFL, fl | O_NONBLOCK);
#ifdef _WIN32
    int r = ppl_w_connect_start(fd, sa, sl);
#else
    int r = PPL_STILL(connect(fd, sa, sl));
#endif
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
    int g = PPL_STILL(getaddrinfo(h, pbuf, &hints, &res));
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
        if (ppl_dl_passed()) {
            ppl_dl_hit = true;
            err = ETIMEDOUT;
            break;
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
        bool light = PPL_ON_LIGHT;
        ssize_t r = w < 0 ? -1
                  : light ? recv(c->fd, c->buf + c->len, (size_t)(c->cap - c->len), MSG_DONTWAIT)
                          : PPL_STILL(recv(c->fd, c->buf + c->len, (size_t)(c->cap - c->len), 0));
        if (r > 0) {
            c->len += r;
            return 1;
        }
        if (r == 0) return 0;
        if (errno == EINTR) continue;
        if (w >= 0 && light && (errno == EAGAIN || errno == EWOULDBLOCK)) continue;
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

/* Sends `n` bytes within the connection's time limit. False with the error
 * set when they could not all be sent. */
PPL_UNUSED static bool ppl_conn_send(ppl_conn *c, const char *p, int64_t n) {
    int64_t done = 0;
    while (done < n) {
        int w = ppl_net_wait(c->fd, POLLOUT, c->timeout);
        if (w == 0) {
            ppl_net_fail(5, "cannot write to", c->name, "the time ran out");
            return false;
        }
        /* With a time limit, only what fits now is sent: a send that waits
         * for room would wait past the limit. */
        bool light = PPL_ON_LIGHT;
        bool limited = c->timeout >= 0 || ppl_dl_at || light;
        int flags = MSG_NOSIGNAL | (limited ? MSG_DONTWAIT : 0);
        ssize_t r = w < 0 ? -1
                  : light ? send(c->fd, p + done, (size_t)(n - done), flags)
                          : PPL_STILL(send(c->fd, p + done, (size_t)(n - done), flags));
        if (r > 0) { done += r; continue; }
        if (r < 0 && (errno == EINTR || (limited && (errno == EAGAIN || errno == EWOULDBLOCK)))) continue;
        if (r < 0 && (errno == EPIPE || errno == ECONNRESET)) {
            ppl_net_fail(6, "cannot write to", c->name, "the other side closed the connection");
            return false;
        }
        ppl_net_errno("cannot write to", c->name, r < 0 ? errno : EIO);
        return false;
    }
    return true;
}

PPL_UNUSED static void pplx_std_net_write_c(int64_t h, ppl_str data) {
    ppl_conn *c = PPL_CONN(h);
    ppl_os_ok();
    if (c->fd < 0) {
        ppl_net_fail(4, "cannot write to", c->name, "the connection was handed over");
        return;
    }
    ppl_conn_send(c, data.p, data.len);
}

#ifdef __linux__
#include <sys/sendfile.h>

/* One sendfile call that keeps the connection's time limit and does not
 * end the program with SIGPIPE when the other side has closed: the socket
 * does not wait while there is a limit, and the signal is taken away. */
PPL_UNUSED static ssize_t ppl_conn_sendfile(ppl_conn *c, int fd, off_t *at, size_t want) {
    sigset_t set, old, pending;
    sigemptyset(&set);
    sigaddset(&set, SIGPIPE);
    sigpending(&pending);
    bool was = sigismember(&pending, SIGPIPE) == 1;
    pthread_sigmask(SIG_BLOCK, &set, &old);
    int fl = c->timeout >= 0 || ppl_dl_at ? fcntl(c->fd, F_GETFL) : -1;
    bool flip = fl >= 0 && !(fl & O_NONBLOCK);
    if (flip) fcntl(c->fd, F_SETFL, fl | O_NONBLOCK);
    ssize_t r = PPL_STILL(sendfile(c->fd, fd, at, want));
    int e = errno;
    if (flip) fcntl(c->fd, F_SETFL, fl);
    /* The signal can come with a part sent too, not only with EPIPE. */
    if (!was && sigpending(&pending) == 0 && sigismember(&pending, SIGPIPE) == 1) {
        struct timespec zero = {0, 0};
        while (sigtimedwait(&set, NULL, &zero) < 0 && errno == EINTR) {}
    }
    pthread_sigmask(SIG_SETMASK, &old, NULL);
    errno = e;
    return r;
}
#endif

/* connection.send_file: `count` bytes of an open file from `offset`, or
 * with count -1 all that follow it. The file's own position does not move.
 * Nothing is sent when the file does not hold what was asked for. */
PPL_UNUSED static void pplx_std_net_send_file_c(int64_t h, int64_t file, int64_t offset, int64_t count) {
    ppl_conn *c = PPL_CONN(h);
    const char *fname;
    FILE *f = ppl_io_get(file, 1, &fname);
    if (!f) return;
    char what[400];
    snprintf(what, sizeof what, "cannot send %s to", fname);
    if (c->fd < 0) {
        ppl_net_fail(4, what, c->name, "the connection was handed over");
        return;
    }
    if (((ppl_fh *)(intptr_t)file)->can & 2) fflush(f);
    int fd = fileno(f);
    struct stat st;
    if (fstat(fd, &st) != 0) {
        ppl_net_fail(4, what, c->name, ppl_why(errno));
        return;
    }
    if (!S_ISREG(st.st_mode)) {
        ppl_net_fail(4, what, c->name, "it is not a regular file");
        return;
    }
    char why[96];
    if (offset < 0 || count < -1) {
        ppl_net_fail(4, what, c->name, offset < 0 ? "the offset is negative" : "the length is negative");
        return;
    }
    if (offset > st.st_size || (count >= 0 && count > st.st_size - offset)) {
        snprintf(why, sizeof why, "the file has only %" PRId64 " bytes", (int64_t)st.st_size);
        ppl_net_fail(4, what, c->name, why);
        return;
    }
    int64_t left = count < 0 ? (int64_t)st.st_size - offset : count;
    off_t at = (off_t)offset;
    char *buf = NULL;
#ifdef __linux__
    bool plain = false; /* sendfile cannot take this file: copy through a buffer */
#endif
    while (left > 0) {
#ifdef __linux__
        if (!plain) {
            int w = ppl_net_wait(c->fd, POLLOUT, c->timeout);
            if (w == 0) {
                ppl_net_fail(5, what, c->name, "the time ran out");
                break;
            }
            if (w < 0) {
                ppl_net_errno(what, c->name, errno);
                break;
            }
            ssize_t r = ppl_conn_sendfile(c, fd, &at, left > (1 << 30) ? (size_t)(1 << 30) : (size_t)left);
            if (r > 0) { left -= r; continue; }
            if (r == 0) {
                ppl_net_fail(4, what, c->name, "the file became shorter while it was sent");
                break;
            }
            if (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK) continue;
            if (errno == EINVAL || errno == ENOSYS) { plain = true; continue; }
            if (errno == EPIPE || errno == ECONNRESET) ppl_net_fail(6, what, c->name, "the other side closed the connection");
            else ppl_net_errno(what, c->name, errno);
            break;
        }
#endif
        if (!buf) buf = ppl_alloc(65536);
        ssize_t n = PPL_STILL(pread(fd, buf, left > 65536 ? 65536 : (size_t)left, at));
        if (n < 0 && errno == EINTR) continue;
        if (n < 0) {
            ppl_net_fail(4, what, c->name, ppl_why(errno));
            break;
        }
        if (n == 0) {
            ppl_net_fail(4, what, c->name, "the file became shorter while it was sent");
            break;
        }
        if (!ppl_conn_send(c, buf, n)) break;
        at += n;
        left -= n;
    }
    if (buf) ppl_free(buf);
}

PPL_UNUSED static void pplx_std_net_set_timeout_c(int64_t h, int64_t ns) { PPL_CONN(h)->timeout = ns; }
PPL_UNUSED static int64_t pplx_std_net_conn_fd_c(int64_t h) { return PPL_CONN(h)->fd; }

/* connection.local_address and peer_address: the host as text, and the
 * port in ppl_net_port (0 for a Unix socket, whose host is its path, or
 * "" when it has none). Empty with the error set when the system cannot
 * tell, as after the connection was handed over. */
#define ppl_net_port (ppl_stdl()->net_port)

PPL_UNUSED static ppl_str pplx_std_net_address_c(int64_t h, bool local) {
    ppl_conn *c = PPL_CONN(h);
    ppl_os_ok();
    ppl_net_port = 0;
    struct sockaddr_storage ss;
    socklen_t sl = sizeof ss;
    memset(&ss, 0, sizeof ss);
    int r = c->fd < 0 ? -1 : local ? getsockname(c->fd, (struct sockaddr *)&ss, &sl) : getpeername(c->fd, (struct sockaddr *)&ss, &sl);
    if (r != 0) {
        ppl_net_fail(4, local ? "cannot tell the local address of" : "cannot tell the peer of", c->name, c->fd < 0 ? "the connection was handed over" : ppl_why(errno));
        return (ppl_str){"", 0, NULL};
    }
    char host[INET6_ADDRSTRLEN + 1] = "";
    if (ss.ss_family == AF_INET) {
        struct sockaddr_in *a = (struct sockaddr_in *)&ss;
        inet_ntop(AF_INET, &a->sin_addr, host, sizeof host);
        ppl_net_port = ntohs(a->sin_port);
    } else if (ss.ss_family == AF_INET6) {
        struct sockaddr_in6 *a = (struct sockaddr_in6 *)&ss;
        inet_ntop(AF_INET6, &a->sin6_addr, host, sizeof host);
        ppl_net_port = ntohs(a->sin6_port);
    } else if (ss.ss_family == AF_UNIX) {
        struct sockaddr_un *a = (struct sockaddr_un *)&ss;
        size_t n = sl > offsetof(struct sockaddr_un, sun_path) ? sl - offsetof(struct sockaddr_un, sun_path) : 0;
        if (n > 0 && a->sun_path[0]) return ppl_sys_str(a->sun_path);
        return (ppl_str){"", 0, NULL};
    }
    return ppl_cstr(host);
}

PPL_UNUSED static int64_t pplx_std_net_address_port(void) { return ppl_net_port; }

/* connection.peer_credentials: SO_PEERCRED of a Unix socket, in
 * ppl_net_cred: the pid, user and group of the process at the other end
 * when it connected. */
#define ppl_net_cred (ppl_stdl()->net_cred)

PPL_UNUSED static void pplx_std_net_credentials_c(int64_t h) {
    ppl_conn *c = PPL_CONN(h);
    ppl_os_ok();
#if defined(__linux__)
    /* struct ucred, which C libraries declare only for _GNU_SOURCE. */
    struct {
        pid_t pid;
        uid_t uid;
        gid_t gid;
    } cred;
    socklen_t n = sizeof cred;
#ifndef SO_PEERCRED
#define SO_PEERCRED 17
#endif
    if (c->fd < 0 || getsockopt(c->fd, SOL_SOCKET, SO_PEERCRED, &cred, &n) != 0) {
        ppl_net_fail(4, "cannot tell who is at the other end of", c->name, c->fd < 0 ? "the connection was handed over" : errno == ENOPROTOOPT || errno == EOPNOTSUPP ? "it is not a Unix socket" : ppl_why(errno));
        return;
    }
    struct sockaddr_storage ss;
    socklen_t sl = sizeof ss;
    if (getsockname(c->fd, (struct sockaddr *)&ss, &sl) != 0 || ss.ss_family != AF_UNIX) {
        ppl_net_fail(4, "cannot tell who is at the other end of", c->name, "it is not a Unix socket");
        return;
    }
    ppl_net_cred[0] = cred.pid;
    ppl_net_cred[1] = cred.uid;
    ppl_net_cred[2] = cred.gid;
#else
    ppl_net_fail(4, "cannot tell who is at the other end of", c->name, "only Linux tells that");
#endif
}

PPL_UNUSED static int64_t pplx_std_net_credential(int64_t i) { return i >= 0 && i < 3 ? ppl_net_cred[i] : 0; }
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

/* ---- sockets of a program's own C code (net.socket_handle)
 *
 * What the system calls a socket: its descriptor, and on Windows its SOCKET,
 * which a descriptor of this runtime is not there (ppl_win_net.h). */
PPL_UNUSED static int64_t ppl_net_own_number(int fd) {
#ifdef _WIN32
    return fd < 0 ? -1 : ppl_w_socket_of(fd);
#else
    return fd;
#endif
}

PPL_UNUSED static int64_t pplx_std_net_conn_socket_c(int64_t h) { return ppl_net_own_number(PPL_CONN(h)->fd); }
PPL_UNUSED static int64_t pplx_std_net_listener_socket_c(int64_t h) { return ppl_net_own_number(((ppl_lsn *)(intptr_t)h)->fd); }

/* Takes over a socket that C code opened, as a connection (kind 1) or a
 * listener (2). 0 with the error set when the number is no open stream
 * socket of that kind; it is the caller's then, as before. */
PPL_UNUSED static int64_t pplx_std_net_adopt_socket_c(int64_t number, int64_t kind) {
    const char *what = kind == 2 ? "cannot take over as a listener" : "cannot take over as a connection";
    char name[64];
    snprintf(name, sizeof name, "socket %" PRId64, number);
    ppl_os_ok();
    int fd = -1;
    errno = EBADF;
#ifdef _WIN32
    fd = ppl_w_socket_fd(number);
#else
    if (number >= 0 && number <= 0x7fffffff) fd = (int)number;
#endif
    int type = 0, listens = 0;
    socklen_t n = sizeof type;
    if (fd < 0 || getsockopt(fd, SOL_SOCKET, SO_TYPE, (void *)&type, &n) != 0) {
        ppl_net_fail(4, what, name, errno == EBADF || errno == ENOTSOCK ? "it is not an open socket" : ppl_why(errno));
        return 0;
    }
    n = sizeof listens;
    if (getsockopt(fd, SOL_SOCKET, SO_ACCEPTCONN, (void *)&listens, &n) != 0) listens = 0;
    if (type != SOCK_STREAM || (kind == 2) != (listens != 0)) {
        ppl_net_fail(4, what, name, type != SOCK_STREAM ? "it is not a stream socket" : listens ? "it listens: net.adopt_listener takes it" : "it does not listen");
        return 0;
    }
#ifdef _WIN32
    ppl_w_socket_ours(fd);
#endif
    return kind == 2 ? pplx_std_net_adopt_listener_c(fd) : pplx_std_net_adopt_c(fd, (ppl_str){"", 0, NULL});
}

/* net.pair: two connections that are connected to each other. Gives the
 * first; pair_other_c gives the second, once. 0 with the error set. */
PPL_UNUSED static int64_t pplx_std_net_pair_c(void) {
    int fds[2];
    ppl_os_ok();
#ifdef _WIN32
    int r = ppl_w_socketpair(fds);
#else
    int r = socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, fds);
#endif
    if (r != 0) {
        ppl_net_fail(4, "cannot make", "a pair of connections", ppl_why(errno));
        return 0;
    }
    int64_t a = ppl_conn_wrap(fds[0], "\"the other end of a pair\"", (ppl_str){"", 0, NULL});
    PPL_CONN(a)->other = ppl_conn_wrap(fds[1], "\"the other end of a pair\"", (ppl_str){"", 0, NULL});
    return a;
}

PPL_UNUSED static int64_t pplx_std_net_pair_other_c(int64_t h) {
    int64_t other = PPL_CONN(h)->other;
    PPL_CONN(h)->other = 0;
    return other;
}

PPL_UNUSED static void pplx_std_net_conn_free_c(int64_t h) {
    ppl_conn *c = PPL_CONN(h);
    if (!c) return;
    if (c->other) pplx_std_net_conn_free_c(c->other);
    if (c->fd >= 0) close(c->fd);
    free(c->buf);
    free(c);
}
/* ---- datagrams (UDP)
 *
 * A socket that sends and receives whole datagrams. It has the family of
 * the address it is bound to. A name is looked up for each new address it
 * sends to; the last one is kept, so a stream of datagrams to one place
 * asks once. */

typedef struct {
    int fd;
    int family;
    int64_t timeout;              /* nanoseconds, or -1 for none */
    bool connected;
    /* The last address sent to. */
    char *to_host;
    int64_t to_len, to_port;
    struct sockaddr_storage to;
    socklen_t to_size;
    /* Who the last datagram came from. */
    struct sockaddr_storage from_at;
    char from[INET6_ADDRSTRLEN + 1];
    int64_t from_port;
    /* Where a datagram is received, 65535 bytes. */
    char *buf;
    /* The address it is bound to, with the port it got. */
    struct sockaddr_storage local;
    socklen_t local_size;
    char name[160];
} ppl_udp;

#define PPL_UDP(h) ((ppl_udp *)(intptr_t)(h))

/* An address as text and its port. An IPv4 address that an IPv6 socket
 * carries (::ffff:a.b.c.d) is written as the IPv4 address it is. */
PPL_UNUSED static int64_t ppl_net_text(const struct sockaddr_storage *ss, char *host, size_t n) {
    host[0] = 0;
    if (ss->ss_family == AF_INET) {
        const struct sockaddr_in *a = (const struct sockaddr_in *)ss;
        inet_ntop(AF_INET, &a->sin_addr, host, (socklen_t)n);
        return ntohs(a->sin_port);
    }
    if (ss->ss_family == AF_INET6) {
        const struct sockaddr_in6 *a = (const struct sockaddr_in6 *)ss;
        if (IN6_IS_ADDR_V4MAPPED(&a->sin6_addr)) inet_ntop(AF_INET, a->sin6_addr.s6_addr + 12, host, (socklen_t)n);
        else inet_ntop(AF_INET6, &a->sin6_addr, host, (socklen_t)n);
        return ntohs(a->sin6_port);
    }
    return 0;
}

/* Looks up host:port for a datagram socket of `family` (AF_UNSPEC: any).
 * An address as text never asks a name server. 0, or what getaddrinfo
 * said. */
PPL_UNUSED static int ppl_udp_lookup(const char *host, int64_t port, int family, bool passive, struct sockaddr_storage *out, socklen_t *size) {
    char pbuf[16];
    snprintf(pbuf, sizeof pbuf, "%d", (int)port);
    struct addrinfo hints = {0}, *res = NULL;
    hints.ai_family = family;
    hints.ai_socktype = SOCK_DGRAM;
    hints.ai_flags = AI_NUMERICHOST | AI_NUMERICSERV | (passive ? AI_PASSIVE : 0) | (family == AF_INET6 ? AI_V4MAPPED : 0);
    int g = getaddrinfo(host, pbuf, &hints, &res);
    if (g != 0 && host) {
        hints.ai_flags &= ~AI_NUMERICHOST;
        g = PPL_STILL(getaddrinfo(host, pbuf, &hints, &res));
    }
    if (g != 0) return g;
    memcpy(out, res->ai_addr, res->ai_addrlen);
    *size = res->ai_addrlen;
    freeaddrinfo(res);
    return 0;
}

PPL_UNUSED static int64_t pplx_std_net_udp_bind_c(ppl_str host, int64_t port, bool reuse) {
    char name[160], ps[16];
    snprintf(ps, sizeof ps, ":%d", (int)port);
    ppl_net_quote(name, sizeof name, host, ps);
    if (port < 0 || port > 65535) {
        ppl_net_fail(4, "cannot open a UDP socket on", name, "the port must be from 0 to 65535");
        return 0;
    }
    struct sockaddr_storage ss;
    socklen_t sl = 0;
    memset(&ss, 0, sizeof ss);
    if (host.len == 0) {
        /* Every IPv4 address: the family that has broadcast. */
        struct sockaddr_in *a = (struct sockaddr_in *)&ss;
        a->sin_family = AF_INET;
        a->sin_port = htons((uint16_t)port);
        a->sin_addr.s_addr = htonl(INADDR_ANY);
        sl = sizeof *a;
    } else {
        char *h = ppl_net_cstr(host, "cannot open a UDP socket on", name);
        if (!h) return 0;
        int g = ppl_udp_lookup(h, port, AF_UNSPEC, true, &ss, &sl);
        free(h);
        if (g != 0) {
            ppl_net_fail(7, "cannot open a UDP socket on", name, g == EAI_NONAME ? "no such host" : ppl_lower(gai_strerror(g)));
            return 0;
        }
    }
    int fd = ppl_net_socket(ss.ss_family, SOCK_DGRAM, 0);
    if (fd < 0) {
        ppl_net_errno("cannot open a UDP socket on", name, errno);
        return 0;
    }
    int one = 1, zero = 0;
    if (reuse) {
        setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
#ifdef SO_REUSEPORT
        setsockopt(fd, SOL_SOCKET, SO_REUSEPORT, &one, sizeof one);
#endif
    }
    /* An IPv6 socket on every address also takes IPv4, where the system
     * lets it. */
    if (ss.ss_family == AF_INET6) setsockopt(fd, IPPROTO_IPV6, IPV6_V6ONLY, &zero, sizeof zero);
    ppl_test_note('n', "udp", 3);
    if (bind(fd, (struct sockaddr *)&ss, sl) != 0) {
        int e = errno;
        close(fd);
        ppl_net_errno("cannot open a UDP socket on", name, e);
        return 0;
    }
    ppl_udp *u = calloc(1, sizeof *u);
    if (!u) ppl_oom();
    u->fd = fd;
    u->family = ss.ss_family;
    u->timeout = -1;
    /* Named by the address and the port it got. */
    char at[INET6_ADDRSTRLEN + 1];
    socklen_t got = sizeof ss;
    if (getsockname(fd, (struct sockaddr *)&ss, &got) == 0) {
        u->local = ss;
        u->local_size = got;
        int64_t p = ppl_net_text(&ss, at, sizeof at);
        snprintf(u->name, sizeof u->name, ss.ss_family == AF_INET6 ? "the UDP socket [%s]:%d" : "the UDP socket %s:%d", at, (int)p);
    } else {
        snprintf(u->name, sizeof u->name, "the UDP socket %.140s", name);
    }
    ppl_os_ok();
    return (int64_t)(intptr_t)u;
}

/* The address for host:port in u->to, looked up unless it is the last
 * one. False with the error set. */
PPL_UNUSED static bool ppl_udp_to(ppl_udp *u, ppl_str host, int64_t port, const char *what) {
    if (u->to_host && u->to_len == host.len && u->to_port == port && memcmp(u->to_host, host.p, (size_t)host.len) == 0) return true;
    char name[160], ps[16];
    snprintf(ps, sizeof ps, ":%d", (int)port);
    ppl_net_quote(name, sizeof name, host, ps);
    if (port < 1 || port > 65535) {
        ppl_net_fail(4, what, name, "the port must be from 1 to 65535");
        return false;
    }
    if (host.len == 0) {
        ppl_net_fail(7, what, name, "the host name is empty");
        return false;
    }
    char *h = ppl_net_cstr(host, what, name);
    if (!h) return false;
    struct sockaddr_storage ss;
    socklen_t sl = 0;
    memset(&ss, 0, sizeof ss);
    int g = ppl_udp_lookup(h, port, u->family, false, &ss, &sl);
    if (g != 0) {
        free(h);
        ppl_net_fail(7, what, name, g == EAI_NONAME || g == EAI_FAMILY ? (u->family == AF_INET ? "no such host with an IPv4 address, which is what this socket sends to" : "no such host") : ppl_lower(gai_strerror(g)));
        return false;
    }
    free(u->to_host);
    u->to_host = h;
    u->to_len = host.len;
    u->to_port = port;
    u->to = ss;
    u->to_size = sl;
    return true;
}

/* Sends one datagram: to host:port, or with port -1 to the address the
 * socket is connected to. */
PPL_UNUSED static void pplx_std_net_udp_send_c(int64_t h, ppl_str data, ppl_str host, int64_t port) {
    ppl_udp *u = PPL_UDP(h);
    ppl_os_ok();
    const struct sockaddr *to = NULL;
    socklen_t size = 0;
    if (port == -1) {
        if (!u->connected) {
            ppl_net_fail(4, "cannot send from", u->name, "the socket is not connected: give the address to `send_to`, or call `connect` first");
            return;
        }
    } else {
        if (!ppl_udp_to(u, host, port, "cannot send a datagram to")) return;
        to = (const struct sockaddr *)&u->to;
        size = u->to_size;
    }
    for (;;) {
        int w = ppl_net_wait(u->fd, POLLOUT, u->timeout);
        if (w == 0) {
            ppl_net_fail(5, "cannot send from", u->name, "the time ran out");
            return;
        }
        ssize_t r = w < 0 ? -1 : sendto(u->fd, data.p, (size_t)data.len, MSG_NOSIGNAL | MSG_DONTWAIT, to, size);
        if (r >= 0) return;
        if (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK) continue;
        if (errno == EMSGSIZE) ppl_net_fail(4, "cannot send from", u->name, "the datagram is too large to send in one piece");
        else if (errno == EACCES) ppl_net_fail(4, "cannot send from", u->name, "the address is a broadcast address: call `set_broadcast(true)` first");
        else ppl_net_errno("cannot send from", u->name, errno);
        return;
    }
}

/* The next datagram, up to `max` bytes of it; what is longer is dropped.
 * `timeout` -2 takes the socket's own. Who sent it is kept in the socket. */
PPL_UNUSED static ppl_str pplx_std_net_udp_receive_c(int64_t h, int64_t max, int64_t timeout) {
    ppl_udp *u = PPL_UDP(h);
    ppl_os_ok();
    u->from[0] = 0;
    u->from_port = 0;
    if (max < 0) max = 0;
    if (max > 65535) max = 65535;
    if (timeout == -2) timeout = u->timeout;
    if (!u->buf && !(u->buf = malloc(65536))) ppl_oom();
    char *p = u->buf;
    for (;;) {
        int w = ppl_net_wait(u->fd, POLLIN, timeout);
        if (w == 0) {
            ppl_net_fail(5, "no datagram came to", u->name, "the time ran out");
            return (ppl_str){"", 0, NULL};
        }
        struct sockaddr_storage ss;
        socklen_t sl = sizeof ss;
        memset(&ss, 0, sizeof ss);
        bool light = PPL_ON_LIGHT;
        ssize_t r = w < 0 ? -1
                  : light || timeout >= 0 ? recvfrom(u->fd, p, (size_t)max, MSG_DONTWAIT, (struct sockaddr *)&ss, &sl)
                                          : PPL_STILL(recvfrom(u->fd, p, (size_t)max, 0, (struct sockaddr *)&ss, &sl));
        if (r >= 0) {
            u->from_at = ss;
            u->from_port = ppl_net_text(&ss, u->from, sizeof u->from);
            char *q;
            ppl_str got = ppl_str_new(r, &q);
            if (r > 0) memcpy(q, p, (size_t)r);
            return got;
        }
        if (errno == EINTR) continue;
        if (w >= 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) continue;
        int e = errno;
        /* A connected socket hears that nothing listens at the other end. */
        ppl_net_errno("cannot receive on", u->name, e);
        return (ppl_str){"", 0, NULL};
    }
}

PPL_UNUSED static ppl_str pplx_std_net_udp_from_c(int64_t h) { return ppl_cstr(PPL_UDP(h)->from); }
/* Whether two addresses are the same host and port, however either was
 * written. */
PPL_UNUSED static bool ppl_net_same(const struct sockaddr_storage *a, const struct sockaddr_storage *b) {
    if (a->ss_family != b->ss_family) return false;
    if (a->ss_family == AF_INET) {
        const struct sockaddr_in *x = (const struct sockaddr_in *)a, *y = (const struct sockaddr_in *)b;
        return x->sin_port == y->sin_port && x->sin_addr.s_addr == y->sin_addr.s_addr;
    }
    if (a->ss_family == AF_INET6) {
        const struct sockaddr_in6 *x = (const struct sockaddr_in6 *)a, *y = (const struct sockaddr_in6 *)b;
        return x->sin6_port == y->sin6_port && memcmp(&x->sin6_addr, &y->sin6_addr, 16) == 0;
    }
    return false;
}

/* Whether the last datagram came from the address last sent to. */
PPL_UNUSED static bool pplx_std_net_udp_from_peer_c(int64_t h) { return ppl_net_same(&PPL_UDP(h)->from_at, &PPL_UDP(h)->to); }
PPL_UNUSED static int64_t pplx_std_net_udp_from_port_c(int64_t h) { return PPL_UDP(h)->from_port; }
PPL_UNUSED static void pplx_std_net_udp_set_timeout_c(int64_t h, int64_t ns) { PPL_UDP(h)->timeout = ns; }
PPL_UNUSED static int64_t pplx_std_net_udp_fd_c(int64_t h) { return PPL_UDP(h)->fd; }
PPL_UNUSED static int64_t pplx_std_net_udp_socket_c(int64_t h) { return ppl_net_own_number(PPL_UDP(h)->fd); }

/* From now on the socket sends to and hears from host:port alone; an empty
 * host takes the connection away again. */
PPL_UNUSED static void pplx_std_net_udp_connect_c(int64_t h, ppl_str host, int64_t port) {
    ppl_udp *u = PPL_UDP(h);
    ppl_os_ok();
    if (host.len == 0 && port == 0) {
        struct sockaddr sa;
        memset(&sa, 0, sizeof sa);
        sa.sa_family = AF_UNSPEC;
        connect(u->fd, &sa, sizeof sa);
        u->connected = false;
        /* Linux takes a port that it picked itself away with the
         * connection: the socket is bound to it again. */
        struct sockaddr_storage now;
        socklen_t size = sizeof now;
        char host[INET6_ADDRSTRLEN + 1];
        memset(&now, 0, sizeof now);
        if (u->local_size && getsockname(u->fd, (struct sockaddr *)&now, &size) == 0 && ppl_net_text(&now, host, sizeof host) == 0)
            bind(u->fd, (struct sockaddr *)&u->local, u->local_size);
        return;
    }
    if (!ppl_udp_to(u, host, port, "cannot connect a UDP socket to")) return;
    if (connect(u->fd, (struct sockaddr *)&u->to, u->to_size) != 0) {
        ppl_net_errno("cannot connect", u->name, errno);
        return;
    }
    u->connected = true;
}

/* The address the socket is bound to, and its port in ppl_net_port. */
PPL_UNUSED static ppl_str pplx_std_net_udp_address_c(int64_t h) {
    ppl_udp *u = PPL_UDP(h);
    ppl_os_ok();
    ppl_net_port = 0;
    struct sockaddr_storage ss;
    socklen_t sl = sizeof ss;
    memset(&ss, 0, sizeof ss);
    if (getsockname(u->fd, (struct sockaddr *)&ss, &sl) != 0) {
        ppl_net_fail(4, "cannot tell the local address of", u->name, ppl_why(errno));
        return (ppl_str){"", 0, NULL};
    }
    char host[INET6_ADDRSTRLEN + 1];
    ppl_net_port = ppl_net_text(&ss, host, sizeof host);
    return ppl_cstr(host);
}

/* An interface for multicast, by its name or, for IPv4, by an address it
 * has: its index, 0 for the system's choice, or -1 when there is none. */
PPL_UNUSED static int ppl_udp_iface(ppl_str iface, struct in_addr *v4) {
    v4->s_addr = htonl(INADDR_ANY);
    if (iface.len == 0) return 0;
    char buf[64];
    if (iface.len >= (int64_t)sizeof buf) return -1;
    memcpy(buf, iface.p, (size_t)iface.len);
    buf[iface.len] = 0;
    if (inet_pton(AF_INET, buf, v4) == 1) {
        /* Its index too, for IPv6 and for the systems that go by it. */
        struct ifaddrs *all = NULL;
        int index = 0;
        if (getifaddrs(&all) == 0) {
            for (struct ifaddrs *i = all; i; i = i->ifa_next)
                if (i->ifa_addr && i->ifa_addr->sa_family == AF_INET && ((struct sockaddr_in *)i->ifa_addr)->sin_addr.s_addr == v4->s_addr)
                    index = (int)if_nametoindex(i->ifa_name);
            freeifaddrs(all);
        }
        return index;
    }
    unsigned index = if_nametoindex(buf);
    if (index == 0) return -1;
    /* The first IPv4 address of the interface, for the IPv4 options. */
    struct ifaddrs *all = NULL;
    if (getifaddrs(&all) == 0) {
        for (struct ifaddrs *i = all; i; i = i->ifa_next)
            if (i->ifa_addr && i->ifa_addr->sa_family == AF_INET && strcmp(i->ifa_name, buf) == 0) {
                *v4 = ((struct sockaddr_in *)i->ifa_addr)->sin_addr;
                break;
            }
        freeifaddrs(all);
    }
    return (int)index;
}

/* Joins (how 1) or leaves (0) a multicast group, or (2) makes `iface` the
 * one that multicast datagrams leave by. */
PPL_UNUSED static void pplx_std_net_udp_group_c(int64_t h, ppl_str group, ppl_str iface, int64_t how) {
    ppl_udp *u = PPL_UDP(h);
    ppl_os_ok();
    const char *what = how == 1 ? "cannot join the group" : how == 0 ? "cannot leave the group" : "cannot send multicast by the interface";
    char name[160];
    ppl_net_quote(name, sizeof name, how == 2 ? iface : group, NULL);
    struct in_addr v4;
    int index = ppl_udp_iface(iface, &v4);
    if (index < 0) {
        ppl_net_fail(4, what, name, "there is no such interface: give its name, or for IPv4 an address it has");
        return;
    }
    int r;
    if (how == 2) {
        r = u->family == AF_INET6 ? setsockopt(u->fd, IPPROTO_IPV6, IPV6_MULTICAST_IF, &index, sizeof index)
                                  : setsockopt(u->fd, IPPROTO_IP, IP_MULTICAST_IF, &v4, sizeof v4);
    } else {
        char g[64];
        if (group.len >= (int64_t)sizeof g) {
            ppl_net_fail(4, what, name, "it is not a multicast address");
            return;
        }
        memcpy(g, group.p, (size_t)group.len);
        g[group.len] = 0;
        struct in_addr g4;
        struct in6_addr g6;
        if (u->family == AF_INET && inet_pton(AF_INET, g, &g4) == 1 && IN_MULTICAST(ntohl(g4.s_addr))) {
            struct ip_mreq m;
            m.imr_multiaddr = g4;
            m.imr_interface = v4;
            r = setsockopt(u->fd, IPPROTO_IP, how ? IP_ADD_MEMBERSHIP : IP_DROP_MEMBERSHIP, &m, sizeof m);
        } else if (u->family == AF_INET6 && inet_pton(AF_INET6, g, &g6) == 1 && IN6_IS_ADDR_MULTICAST(&g6)) {
            struct ipv6_mreq m;
            m.ipv6mr_multiaddr = g6;
            m.ipv6mr_interface = (unsigned)index;
#ifndef IPV6_JOIN_GROUP
#define IPV6_JOIN_GROUP IPV6_ADD_MEMBERSHIP
#define IPV6_LEAVE_GROUP IPV6_DROP_MEMBERSHIP
#endif
            r = setsockopt(u->fd, IPPROTO_IPV6, how ? IPV6_JOIN_GROUP : IPV6_LEAVE_GROUP, &m, sizeof m);
        } else {
            ppl_net_fail(4, what, name, u->family == AF_INET ? "it is not an IPv4 multicast address (224.0.0.0 to 239.255.255.255), which is what this socket takes" : "it is not an IPv6 multicast address (ff00::/8), which is what this socket takes");
            return;
        }
    }
    if (r != 0) ppl_net_errno(what, name, errno);
}

/* Options: 1 broadcast, 2 how many routers a datagram may pass, 3 the
 * same for multicast, 4 whether this machine hears its own multicast,
 * 5 and 6 the sizes of the receive and send buffers. */
PPL_UNUSED static void pplx_std_net_udp_option_c(int64_t h, int64_t which, int64_t value) {
    ppl_udp *u = PPL_UDP(h);
    ppl_os_ok();
    int v = (int)value;
    bool six = u->family == AF_INET6;
    int r = 0;
    if ((which == 2 || which == 3) && (value < 0 || value > 255)) {
        ppl_net_fail(4, "cannot set an option of", u->name, "the number of hops must be from 0 to 255");
        return;
    }
    if (which == 1) r = setsockopt(u->fd, SOL_SOCKET, SO_BROADCAST, &v, sizeof v);
    else if (which == 2) r = six ? setsockopt(u->fd, IPPROTO_IPV6, IPV6_UNICAST_HOPS, &v, sizeof v) : setsockopt(u->fd, IPPROTO_IP, IP_TTL, &v, sizeof v);
    else if (which == 3) {
        unsigned char c = (unsigned char)v;
        r = six ? setsockopt(u->fd, IPPROTO_IPV6, IPV6_MULTICAST_HOPS, &v, sizeof v) : setsockopt(u->fd, IPPROTO_IP, IP_MULTICAST_TTL, &c, sizeof c);
    } else if (which == 4) {
        unsigned char c = (unsigned char)v;
        unsigned on = (unsigned)v;
        r = six ? setsockopt(u->fd, IPPROTO_IPV6, IPV6_MULTICAST_LOOP, &on, sizeof on) : setsockopt(u->fd, IPPROTO_IP, IP_MULTICAST_LOOP, &c, sizeof c);
    } else if (which == 5) r = setsockopt(u->fd, SOL_SOCKET, SO_RCVBUF, &v, sizeof v);
    else if (which == 6) r = setsockopt(u->fd, SOL_SOCKET, SO_SNDBUF, &v, sizeof v);
    if (r != 0) ppl_net_errno("cannot set an option of", u->name, errno);
}

PPL_UNUSED static void pplx_std_net_udp_free_c(int64_t h) {
    ppl_udp *u = PPL_UDP(h);
    if (!u) return;
    if (u->fd >= 0) close(u->fd);
    free(u->to_host);
    free(u->buf);
    free(u);
}

/* The addresses of this machine's network interfaces, one on a line:
 * name, index, family (4 or 6), address, netmask, broadcast address or
 * nothing, and the flags u (up), l (loopback), b (broadcast), m
 * (multicast), with tabs between. */
PPL_UNUSED static ppl_str pplx_std_net_interfaces_c(void) {
    ppl_os_ok();
    struct ifaddrs *all = NULL;
    if (getifaddrs(&all) != 0) {
        ppl_net_fail(4, "cannot list", "the network interfaces", ppl_why(errno));
        return (ppl_str){"", 0, NULL};
    }
    ppl_buf b = {0};
    for (struct ifaddrs *i = all; i; i = i->ifa_next) {
        if (!i->ifa_addr || (i->ifa_addr->sa_family != AF_INET && i->ifa_addr->sa_family != AF_INET6)) continue;
        bool six = i->ifa_addr->sa_family == AF_INET6;
        char addr[INET6_ADDRSTRLEN + 1] = "", mask[INET6_ADDRSTRLEN + 1] = "", cast[INET6_ADDRSTRLEN + 1] = "";
        if (six) {
            inet_ntop(AF_INET6, &((struct sockaddr_in6 *)i->ifa_addr)->sin6_addr, addr, sizeof addr);
            if (i->ifa_netmask) inet_ntop(AF_INET6, &((struct sockaddr_in6 *)i->ifa_netmask)->sin6_addr, mask, sizeof mask);
        } else {
            inet_ntop(AF_INET, &((struct sockaddr_in *)i->ifa_addr)->sin_addr, addr, sizeof addr);
            if (i->ifa_netmask) inet_ntop(AF_INET, &((struct sockaddr_in *)i->ifa_netmask)->sin_addr, mask, sizeof mask);
            if ((i->ifa_flags & IFF_BROADCAST) && i->ifa_broadaddr)
                inet_ntop(AF_INET, &((struct sockaddr_in *)i->ifa_broadaddr)->sin_addr, cast, sizeof cast);
        }
        char line[400];
        int n = snprintf(line, sizeof line, "%s\t%u\t%d\t%s\t%s\t%s\t%s%s%s%s\n", i->ifa_name, if_nametoindex(i->ifa_name), six ? 6 : 4, addr, mask, cast,
                         i->ifa_flags & IFF_UP ? "u" : "", i->ifa_flags & IFF_LOOPBACK ? "l" : "", i->ifa_flags & IFF_BROADCAST ? "b" : "", i->ifa_flags & IFF_MULTICAST ? "m" : "");
        if (n > 0) ppl_buf_add(&b, line, n < (int)sizeof line ? n : (int)sizeof line - 1);
    }
    freeifaddrs(all);
    return ppl_buf_done(&b);
}

#endif /* std.net */
/* ------------------------------------------------------------ std.shm (19.10)
 *
 * A block is a memfd mapped MAP_SHARED, so forked children and processes
 * the descriptor is sent to see the same bytes. Links are Unix stream
 * sockets that carry one descriptor per byte (SCM_RIGHTS). Errors set
 * ppl_os_kind and ppl_os_msg; bounds are checked by std/shm.ppl, so the
 * functions here trust their arguments. On Windows a block is a mapping of the page
 * file (ppl_win.c), and there are no links. */

#if defined(__linux__)
#include <sys/file.h>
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
    bool named;
    char *path;  /* of one with a name, for the process that made it to remove */
    int64_t made_by;
    void *win;   /* the mapping and its view, on Windows */
} ppl_shm;

#define ppl_shm_ovf (ppl_stdl()->shm_ovf)
PPL_UNUSED static int64_t pplx_std_shm_last_kind(void) { return ppl_os_kind; }
PPL_UNUSED static int64_t pplx_std_os_unix_last_kind(void) { return ppl_os_kind; }
PPL_UNUSED static ppl_str pplx_std_os_unix_last_message(void) { return ppl_sys_str(ppl_os_msg); }
PPL_UNUSED static ppl_str pplx_std_shm_last_message(void) { return ppl_sys_str(ppl_os_msg); }
#define ppl_shm_pair (ppl_stdl()->shm_pair)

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
    ppl_shm *b = calloc(1, sizeof *b);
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

#ifdef _WIN32
/* In ppl_win.c, which knows the system. */
PPL_UNUSED static int64_t ppl_shm_win(const ppl_str *name, int64_t size) {
    char *c = name ? ppl_os_path(*name, "cannot make the shared block") : NULL;
    if (name && !c) return 0;
    ppl_shm *b = calloc(1, sizeof *b);
    if (!b) ppl_oom();
    b->fd = -1;
    b->writable = true;
    int e = ppl_w_shm(c, size, &b->win, &b->p, &b->size);
    if (c) ppl_free(c);
    if (e) {
        free(b);
        const char *what = size > 0 ? "cannot make the shared block" : "cannot open the shared block";
        if (name) ppl_os_fail(what, *name, e);
        else ppl_shm_fail(what, e);
        return 0;
    }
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
#elif defined(_WIN32)
    return ppl_shm_win(NULL, size);
#else
    (void)size;
    ppl_shm_fail_text("shared blocks are not there on this system yet");
    return 0;
#endif
}

#ifdef PPL_SHM
/* Whether nobody has the file `fd` as its maker any more, who holds a lock on it: the
 * maker was killed. Its name `path` goes then. While this has the lock nobody else
 * takes the name away, so `path` is looked at once more. */
PPL_UNUSED static bool ppl_shm_left(int fd, const char *path) {
    if (flock(fd, LOCK_EX | LOCK_NB) != 0) return false;
    struct stat a, b;
    if (fstat(fd, &a) == 0 && lstat(path, &b) == 0 && a.st_dev == b.st_dev && a.st_ino == b.st_ino) unlink(path);
    return true;
}

/* A new file with the name `path`, or -1 and errno. It gets its size and its lock
 * before its name, so whoever finds it finds it whole. */
PPL_UNUSED static int ppl_shm_make(const char *path, int64_t size) {
    int fd = open("/dev/shm", O_TMPFILE | O_RDWR | O_CLOEXEC, 0600);
    if (fd < 0) return -1;
    char self[64];
    snprintf(self, sizeof self, "/proc/self/fd/%d", fd);
    if (flock(fd, LOCK_EX | LOCK_NB) == 0 && ftruncate(fd, (off_t)size) == 0) {
        for (int turn = 0; turn < 8; turn++) {
            if (linkat(AT_FDCWD, self, AT_FDCWD, path, AT_SYMLINK_FOLLOW) == 0) return fd;
            if (errno != EEXIST) break;
            int old = open(path, O_RDWR | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK);
            if (old < 0 && errno == ENOENT) continue;
            bool left = old >= 0 && ppl_shm_left(old, path);
            if (old >= 0) close(old);
            errno = EEXIST;
            if (!left) break;
        }
    }
    int e = errno;
    close(fd);
    errno = e;
    return -1;
}
#endif

/* One with a name: made when `size` is above 0, else opened. On Linux it is a file in
 * /dev/shm that only this user can open. */
PPL_UNUSED static int64_t pplx_std_shm_named_c(ppl_str name, int64_t size) {
    ppl_os_ok();
#ifdef PPL_SHM
    const char *what = size > 0 ? "cannot make the shared block" : "cannot open the shared block";
    char path[128];
    snprintf(path, sizeof path, "/dev/shm/ppl-%lld-%.*s", (long long)getuid(), (int)name.len, name.p);
    int fd = size > 0 ? ppl_shm_make(path, size) : open(path, O_RDWR | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK);
    if (fd < 0) {
        ppl_os_fail(what, name, errno);
        return 0;
    }
    struct stat st;
    if (size == 0) {
        int e = fstat(fd, &st) != 0 ? errno : st.st_uid != getuid() ? EACCES : !S_ISREG(st.st_mode) || st.st_size == 0 || ppl_shm_left(fd, path) ? ENOENT : 0;
        if (e) {
            close(fd);
            ppl_os_fail(what, name, e);
            return 0;
        }
    }
    int64_t h = ppl_shm_wrap(fd, size > 0 ? size : (int64_t)st.st_size, true);
    ppl_shm *b = (ppl_shm *)(intptr_t)h;
    if (b) b->named = true;
    if (size > 0) {
        if (b) b->path = strdup(path), b->made_by = (int64_t)getpid();
        else unlink(path);
    }
    return h;
#elif defined(_WIN32)
    return ppl_shm_win(&name, size);
#else
    (void)name, (void)size;
    ppl_shm_fail_text("shared blocks are not there on this system yet");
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
        if (b->named)
            ppl_shm_fail_text("cannot seal the shared block: one with a name stays open for others to write");
        else if (e == EBUSY)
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
    ppl_shm_fail_text("this is not there for shared blocks on this system");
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
    ppl_shm_fail_text("this is not there for shared blocks on this system");
    return 0;
#endif
}

PPL_UNUSED static void pplx_std_shm_free_c(int64_t h) {
    ppl_shm *b = PPL_SHM_B(h);
    if (!b) return;
#ifdef PPL_SHM
    if (b->p) munmap(b->p, (size_t)b->size);
    /* A child made by fork has the block too, and does not take its name away. */
    if (b->path && b->made_by == (int64_t)getpid()) unlink(b->path);
    free(b->path);
#elif defined(_WIN32)
    ppl_w_shm_end(b->win);
#endif
    if (b->fd >= 0) close(b->fd);
    free(b);
}

/* ---- links, for std.os.unix */
#ifndef _WIN32

PPL_UNUSED static bool pplx_std_os_unix_pair_c(void) {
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
PPL_UNUSED static int64_t pplx_std_os_unix_pair_fd_c(int64_t which) { return ppl_shm_pair[which ? 1 : 0]; }

PPL_UNUSED static void pplx_std_os_unix_close_c(int64_t fd) {
    if (fd >= 0) close((int)fd);
}

/* A message on a link: a tag byte ('B' block, 'C' connection, 'L'
 * listener), then 8 bytes of length, little end first, then that many
 * bytes (a connection's bytes read but not used). The descriptor rides on
 * the first byte (SCM_RIGHTS). */
#define ppl_shm_tag (ppl_stdl()->shm_tag)
#define ppl_shm_extra (ppl_stdl()->shm_extra)

PPL_UNUSED static bool pplx_std_os_unix_send_c(int64_t sock, int64_t fd, int64_t tag, ppl_str extra) {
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
        r = PPL_STILL(send((int)sock, p, left, MSG_NOSIGNAL));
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
    while ((r = PPL_STILL(recvmsg(sock, &m, MSG_CMSG_CLOEXEC))) < 0 && errno == EINTR) {}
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
 * bytes kept for pplx_std_os_unix_tag_c and _extra_c; -1 with ppl_os_kind 1
 * when the other end closed the link, -1 with kind 4 on an error. */
PPL_UNUSED static int64_t pplx_std_os_unix_receive_c(int64_t sock) {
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
    if (fd < 0 || trunc || (head[0] != 'B' && head[0] != 'C' && head[0] != 'L' && head[0] != 'F') || n > (UINT64_C(1) << 26)) {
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

PPL_UNUSED static int64_t pplx_std_os_unix_tag_c(void) { return ppl_shm_tag; }
PPL_UNUSED static ppl_str pplx_std_os_unix_extra_c(void) {
    ppl_str r = ppl_shm_extra;
    ppl_shm_extra = (ppl_str){"", 0, NULL};
    return r;
}

/* ------------------------------------------------------------ std.shm channels
 *
 * A channel is a Unix SEQPACKET socket: each message is one record, so
 * messages never mix, whichever threads send them, and its descriptors
 * come with it. A record is a kind byte and then:
 *   'M'  the message's bytes;
 *   'L'  8 bytes, the length little end first, of bytes that are in a
 *        sealed memory file, the record's last descriptor.
 * The other descriptors are the message's own. C code may speak this
 * format too (ocak's links do, section 19.10). */

#define PPL_MSG_INLINE 65536
#define PPL_MSG_FDS 32

#define ppl_msg_fds (ppl_stdl()->msg_fds)
_Static_assert(PPL_MSG_FDS + 1 == 33, "ppl_std_local.msg_fds");
#define ppl_msg_nfds (ppl_stdl()->msg_nfds)

PPL_UNUSED static bool pplx_std_os_unix_channel_pair_c(void) {
#ifdef PPL_SHM
    if (socketpair(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0, ppl_shm_pair) != 0) {
        ppl_shm_fail("cannot make a channel", errno);
        return false;
    }
    ppl_os_ok();
    return true;
#else
    ppl_shm_fail_text("channels are only supported on Linux for now");
    return false;
#endif
}

#ifdef PPL_SHM
/* Sends one record, waiting while a socket that does not block is full. */
static bool ppl_msg_sendmsg(int sock, struct msghdr *m) {
    for (;;) {
        ssize_t r = PPL_STILL(sendmsg(sock, m, MSG_NOSIGNAL));
        if (r >= 0) return true;
        if (errno == EINTR) continue;
        if (errno == EAGAIN || errno == EWOULDBLOCK) {
            struct pollfd pf = {sock, POLLOUT, 0};
            (void)PPL_POLL_FD((&pf, 1, 1000));
            continue;
        }
        return false;
    }
}
#endif

/* Sends `data` with the descriptors in `fds` on a channel's socket. The
 * descriptors stay open here. */
PPL_UNUSED static bool pplx_std_os_unix_message_send_c(int64_t sock, ppl_str data, ppl_vec fds) {
#ifdef PPL_SHM
    int64_t n = ppl_vec_len(fds);
    if (n > PPL_MSG_FDS) {
        ppl_shm_fail_text("cannot send the message: it has more than 32 descriptors");
        return false;
    }
    const int64_t *fv = (const int64_t *)ppl_vdata(fds);
    int all[PPL_MSG_FDS + 1];
    for (int64_t i = 0; i < n; i++) all[i] = (int)fv[i];
    int nall = (int)n;
    unsigned char head[9];
    struct iovec io[2];
    int memfd = -1;
    if (data.len <= PPL_MSG_INLINE) {
        head[0] = 'M';
        io[0] = (struct iovec){head, 1};
        io[1] = (struct iovec){(void *)data.p, (size_t)data.len};
    } else {
        /* Too big for one record: the bytes go in a sealed memory file. */
        memfd = (int)syscall(SYS_memfd_create, "ppl-message", MFD_CLOEXEC | MFD_ALLOW_SEALING);
        if (memfd < 0) {
            ppl_shm_fail("cannot send the message", errno);
            return false;
        }
        int64_t done = 0;
        while (done < data.len) {
            ssize_t w = write(memfd, data.p + done, (size_t)(data.len - done));
            if (w < 0 && errno == EINTR) continue;
            if (w <= 0) {
                int e = errno;
                close(memfd);
                ppl_shm_fail("cannot send the message", e);
                return false;
            }
            done += w;
        }
        (void)fcntl(memfd, F_ADD_SEALS, F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_WRITE | F_SEAL_SEAL);
        head[0] = 'L';
        uint64_t len = (uint64_t)data.len;
        for (int i = 0; i < 8; i++) head[1 + i] = (unsigned char)(len >> (8 * i));
        io[0] = (struct iovec){head, 9};
        io[1] = (struct iovec){NULL, 0};
        all[nall++] = memfd;
    }
    union {
        char buf[CMSG_SPACE(sizeof(int) * (PPL_MSG_FDS + 1))];
        struct cmsghdr align;
    } u;
    memset(&u, 0, sizeof u);
    struct msghdr m = {0};
    m.msg_iov = io;
    m.msg_iovlen = io[1].iov_len > 0 ? 2 : 1;
    if (nall > 0) {
        m.msg_control = u.buf;
        m.msg_controllen = CMSG_SPACE(sizeof(int) * (size_t)nall);
        struct cmsghdr *c = CMSG_FIRSTHDR(&m);
        c->cmsg_level = SOL_SOCKET;
        c->cmsg_type = SCM_RIGHTS;
        c->cmsg_len = CMSG_LEN(sizeof(int) * (size_t)nall);
        memcpy(CMSG_DATA(c), all, sizeof(int) * (size_t)nall);
    }
    bool ok = ppl_msg_sendmsg((int)sock, &m);
    int e = errno;
    if (memfd >= 0) close(memfd);
    if (!ok) {
        if (e == EPIPE || e == ECONNRESET) {
            ppl_shm_fail_text("cannot send on the channel: the other end is closed");
            ppl_os_kind = 1;
        } else if (e == EMSGSIZE)
            ppl_shm_fail_text("cannot send on the channel: the socket takes one message at a time, so it must be a channel (shm.channel_pair)");
        else
            ppl_shm_fail("cannot send on the channel", e);
        return false;
    }
    ppl_os_ok();
    return true;
#else
    (void)sock; (void)data; (void)fds;
    ppl_shm_fail_text("channels are only supported on Linux for now");
    return false;
#endif
}

/* Waits at most `timeout_ms` (-1 for ever) for the next message: its
 * bytes, with its descriptors kept for pplx_std_os_unix_message_fd_c. With
 * ppl_os_kind 1 the other end closed; 2 the time ran out; 4 an error. */
PPL_UNUSED static ppl_str pplx_std_os_unix_message_receive_c(int64_t sock, int64_t timeout_ms) {
    ppl_msg_nfds = 0;
#ifdef PPL_SHM
    if (timeout_ms >= 0) {
        struct pollfd pf = {(int)sock, POLLIN, 0};
        int64_t end = ppl_dl_mono() + timeout_ms * 1000000;
        for (;;) {
            int64_t left = (end - ppl_dl_mono()) / 1000000;
            int p = PPL_POLL_FD((&pf, 1, (int)(left > 0 ? left : 0)));
            if (p > 0) break;
            if (p < 0 && errno == EINTR) continue;
            if (p < 0) {
                ppl_shm_fail("cannot receive on the channel", errno);
                return (ppl_str){"", 0, NULL};
            }
            ppl_os_kind = 2;
            snprintf(ppl_os_msg, sizeof ppl_os_msg, "no message came in time");
            return (ppl_str){"", 0, NULL};
        }
    }
    char *raw = malloc(PPL_MSG_INLINE + 16);
    if (!raw) ppl_oom();
    union {
        char buf[CMSG_SPACE(sizeof(int) * (PPL_MSG_FDS + 1))];
        struct cmsghdr align;
    } u;
    struct iovec io = {raw, PPL_MSG_INLINE + 16};
    struct msghdr m = {0};
    m.msg_iov = &io;
    m.msg_iovlen = 1;
    m.msg_control = u.buf;
    m.msg_controllen = sizeof u.buf;
    ssize_t r;
    while ((r = PPL_STILL(recvmsg((int)sock, &m, MSG_CMSG_CLOEXEC))) < 0 && errno == EINTR) {}
    int got[PPL_MSG_FDS + 1];
    int ngot = 0;
    for (struct cmsghdr *c = CMSG_FIRSTHDR(&m); r >= 0 && c; c = CMSG_NXTHDR(&m, c)) {
        if (c->cmsg_level != SOL_SOCKET || c->cmsg_type != SCM_RIGHTS) continue;
        size_t k = (c->cmsg_len - CMSG_LEN(0)) / sizeof(int);
        for (size_t i = 0; i < k; i++) {
            int fd;
            memcpy(&fd, CMSG_DATA(c) + i * sizeof(int), sizeof fd);
            if (ngot < PPL_MSG_FDS + 1) got[ngot++] = fd;
            else close(fd);
        }
    }
    const char *why = NULL;
    if (r < 0) {
        int e = errno;
        free(raw);
        ppl_shm_fail("cannot receive on the channel", e);
        return (ppl_str){"", 0, NULL};
    }
    if (r == 0) {
        free(raw);
        for (int i = 0; i < ngot; i++) close(got[i]);
        ppl_os_kind = 1;
        snprintf(ppl_os_msg, sizeof ppl_os_msg, "the other end of the channel is closed");
        return (ppl_str){"", 0, NULL};
    }
    if (m.msg_flags & (MSG_TRUNC | MSG_CTRUNC)) why = "the message is larger than a channel sends";
    else if (raw[0] != 'M' && !(raw[0] == 'L' && r == 9 && ngot > 0)) why = "the message is not one a channel sends";
    ppl_str out = {"", 0, NULL};
    if (!why && raw[0] == 'M') {
        char *p;
        out = ppl_str_new((int64_t)(r - 1), &p);
        if (r > 1) memcpy(p, raw + 1, (size_t)(r - 1));
    } else if (!why) {
        uint64_t len = 0;
        for (int i = 0; i < 8; i++) len |= (uint64_t)(unsigned char)raw[1 + i] << (8 * i);
        int memfd = got[--ngot];
        struct stat st;
        if (len > (UINT64_C(1) << 32) || fstat(memfd, &st) != 0 || (uint64_t)st.st_size < len) {
            why = "the message's memory file is not as long as it says";
        } else {
            char *p;
            out = ppl_str_new((int64_t)len, &p);
            uint64_t have = 0;
            while (have < len) {
                ssize_t k = pread(memfd, p + have, (size_t)(len - have), (off_t)have);
                if (k < 0 && errno == EINTR) continue;
                if (k <= 0) break;
                have += (uint64_t)k;
            }
            if (have < len) {
                ppl_str_rl(out);
                out = (ppl_str){"", 0, NULL};
                why = "the message's memory file could not be read";
            }
        }
        close(memfd);
    }
    free(raw);
    if (why) {
        for (int i = 0; i < ngot; i++) close(got[i]);
        ppl_shm_fail_text(why);
        return (ppl_str){"", 0, NULL};
    }
    for (int i = 0; i < ngot; i++) ppl_msg_fds[i] = got[i];
    ppl_msg_nfds = ngot;
    ppl_os_ok();
    return out;
#else
    (void)sock; (void)timeout_ms;
    ppl_shm_fail_text("channels are only supported on Linux for now");
    return (ppl_str){"", 0, NULL};
#endif
}

PPL_UNUSED static int64_t pplx_std_os_unix_message_fds_c(void) { return ppl_msg_nfds; }
PPL_UNUSED static int64_t pplx_std_os_unix_message_fd_c(int64_t i) { return i >= 0 && i < ppl_msg_nfds ? ppl_msg_fds[i] : -1; }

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

#else
PPL_UNUSED static int64_t pplx_std_shm_block_from_c(int64_t fd64) {
    (void)fd64;
    ppl_shm_fail_text("no shared block comes over a link on Windows");
    return 0;
}
#endif /* links */

/* ------------------------------------------------------------ std.sql.sqlite's pool
 *
 * Connections that `sqlite.reuse` gave back, by the path they were opened
 * with, for the next `reuse` of that path in any thread: opening a SQLite
 * file costs more than a query (reading the schema, and the SQLite file
 * locks that all threads of a process share). A mutex keeps it: a spin
 * lock would spin while the thread that holds it waits
 * for a core, which was 3% of all the time of a benchmark page with more request
 * threads than cores. */
#define PPL_SQLITE_POOL 64
#define PPL_SQLITE_PER_PATH 16
PPL_STATE struct {
    char *path;
    int64_t handle, watch;
} ppl_sqlite_pool[PPL_SQLITE_POOL];
#include <pthread.h>
PPL_STATE pthread_mutex_t ppl_sqlite_pool_mu PPL_INIT(PTHREAD_MUTEX_INITIALIZER);
#define ppl_sqlite_pool_watch (ppl_stdl()->sqlite_pool_watch)

static void ppl_sqlite_pool_enter(void) { pthread_mutex_lock(&ppl_sqlite_pool_mu); }
static void ppl_sqlite_pool_leave(void) { pthread_mutex_unlock(&ppl_sqlite_pool_mu); }

/* A connection given back for `path`, or 0; its watch with _watch_c. */
PPL_UNUSED static int64_t pplx_std_sql_sqlite_pool_take_c(ppl_str path) {
    int64_t h = 0;
    ppl_sqlite_pool_enter();
    for (int i = 0; i < PPL_SQLITE_POOL; i++) {
        char *k = ppl_sqlite_pool[i].path;
        if (k && (int64_t)strlen(k) == path.len && memcmp(k, path.p, (size_t)path.len) == 0) {
            h = ppl_sqlite_pool[i].handle;
            ppl_sqlite_pool_watch = ppl_sqlite_pool[i].watch;
            free(k);
            ppl_sqlite_pool[i].path = NULL;
            break;
        }
    }
    ppl_sqlite_pool_leave();
    return h;
}
PPL_UNUSED static int64_t pplx_std_sql_sqlite_pool_watch_c(void) { return ppl_sqlite_pool_watch; }

/* Keeps a connection for the next `reuse` of `path`: false when the pool
 * has no room, and the caller closes it. */
PPL_UNUSED static bool pplx_std_sql_sqlite_pool_give_c(ppl_str path, int64_t handle, int64_t watch) {
    char *k = malloc((size_t)path.len + 1);
    if (!k) return false;
    memcpy(k, path.p, (size_t)path.len);
    k[path.len] = 0;
    bool kept = false;
    ppl_sqlite_pool_enter();
    int same = 0, free_at = -1;
    for (int i = 0; i < PPL_SQLITE_POOL; i++) {
        char *o = ppl_sqlite_pool[i].path;
        if (!o) {
            if (free_at < 0) free_at = i;
        } else if (strcmp(o, k) == 0) {
            same++;
        }
    }
    if (free_at >= 0 && same < PPL_SQLITE_PER_PATH) {
        ppl_sqlite_pool[free_at].path = k;
        ppl_sqlite_pool[free_at].handle = handle;
        ppl_sqlite_pool[free_at].watch = watch;
        kept = true;
    }
    ppl_sqlite_pool_leave();
    if (!kept) free(k);
    return kept;
}

/* std.sql.link (section 19.9): the connections that `reuse` gave back, each
 * under what it was opened with, and written as text. The last one that came
 * goes out first, so those that are not needed grow old. */
#define PPL_LINK_POOL 256
#define PPL_LINK_PER_KEY 16
PPL_STATE struct {
    ppl_str key, conn;
    int64_t at;
} ppl_link_pool[PPL_LINK_POOL];
PPL_STATE int64_t ppl_link_pool_n;
PPL_STATE pthread_mutex_t ppl_link_pool_mu PPL_INIT(PTHREAD_MUTEX_INITIALIZER);

static ppl_str ppl_link_keep(ppl_str s) {
    ppl_str k = { 0 };
    char *p = malloc((size_t)s.len + 1);
    if (!p) return k;
    memcpy(p, s.p, (size_t)s.len);
    k.p = p;
    k.len = s.len;
    return k;
}

/* One given back for `key`, or "". */
PPL_UNUSED static ppl_str pplx_std_sql_link_pool_take_c(ppl_str key) {
    ppl_str found = { 0 };
    pthread_mutex_lock(&ppl_link_pool_mu);
    int64_t last = -1;
    for (int i = 0; i < PPL_LINK_POOL; i++) {
        ppl_str k = ppl_link_pool[i].key;
        if (k.p && k.len == key.len && memcmp(k.p, key.p, (size_t)k.len) == 0 && (last < 0 || ppl_link_pool[i].at > ppl_link_pool[last].at)) last = i;
    }
    if (last >= 0) {
        found = ppl_link_pool[last].conn;
        free((void *)ppl_link_pool[last].key.p);
        ppl_link_pool[last].key.p = NULL;
    }
    pthread_mutex_unlock(&ppl_link_pool_mu);
    char *out;
    ppl_str s = ppl_str_new(found.len, &out);
    if (found.len > 0) memcpy(out, found.p, (size_t)found.len);
    free((void *)found.p);
    return s;
}

/* Keeps one: false when there is no room, and the caller closes it. */
PPL_UNUSED static bool pplx_std_sql_link_pool_give_c(ppl_str key, ppl_str conn) {
    bool kept = false;
    pthread_mutex_lock(&ppl_link_pool_mu);
    int same = 0, free_at = -1;
    for (int i = 0; i < PPL_LINK_POOL; i++) {
        ppl_str k = ppl_link_pool[i].key;
        if (!k.p) {
            if (free_at < 0) free_at = i;
        } else if (k.len == key.len && memcmp(k.p, key.p, (size_t)k.len) == 0) {
            same++;
        }
    }
    if (free_at >= 0 && same < PPL_LINK_PER_KEY) {
        ppl_str k = ppl_link_keep(key), c = ppl_link_keep(conn);
        if (k.p && c.p) {
            ppl_link_pool[free_at].key = k;
            ppl_link_pool[free_at].conn = c;
            ppl_link_pool[free_at].at = ++ppl_link_pool_n;
            kept = true;
        } else {
            free((void *)k.p);
            free((void *)c.p);
        }
    }
    pthread_mutex_unlock(&ppl_link_pool_mu);
    return kept;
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

/* ------------------------------------------------------------ std.log (19.13)
 *
 * One entry is one line: the time in UTC, the level and the message, with
 * control characters written as \n, \t or \xNN so an entry can never
 * look like two, and cut at the line cap. Entries go to standard error,
 * or to the descriptor a host gives with set_sink; past the day's cap of
 * bytes, entries are dropped until the day (UTC) turns, and then one line
 * says how many were. */

PPL_STATE int ppl_log_fd PPL_INIT(2);
PPL_STATE int64_t ppl_log_line_cap PPL_INIT(8192);
PPL_STATE int64_t ppl_log_day_cap;   /* 0: no cap */
PPL_STATE int64_t ppl_log_day PPL_INIT(-1); /* the day the counts are for */
PPL_STATE int64_t ppl_log_bytes;
PPL_STATE int64_t ppl_log_dropped;
#ifdef PPL_THREADS
PPL_STATE pthread_mutex_t ppl_log_mu PPL_INIT(PTHREAD_MUTEX_INITIALIZER);
#endif

PPL_UNUSED static void ppl_log_out(const char *p, size_t n) {
    while (n > 0) {
        ssize_t w = write(ppl_log_fd, p, n);
        if (w < 0 && errno == EINTR) continue;
        if (w <= 0) return;
        p += w;
        n -= (size_t)w;
    }
}

PPL_UNUSED static void pplx_std_log_set_sink_c(int64_t fd, int64_t line_cap, int64_t day_cap) {
#ifdef PPL_THREADS
    pthread_mutex_lock(&ppl_log_mu);
#endif
    ppl_log_fd = (int)fd;
    ppl_log_line_cap = line_cap < 64 ? 64 : line_cap;
    ppl_log_day_cap = day_cap < 0 ? 0 : day_cap;
    ppl_log_day = -1;
    ppl_log_bytes = 0;
    ppl_log_dropped = 0;
#ifdef PPL_THREADS
    pthread_mutex_unlock(&ppl_log_mu);
#endif
}

/* Whether it was written; false when the day's cap dropped it. */
PPL_UNUSED static bool pplx_std_log_write_c(ppl_str level, ppl_str msg) {
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    time_t now = ts.tv_sec;
    struct tm tm;
    gmtime_r(&now, &tm);
    int64_t day = (int64_t)now / 86400;
    ppl_buf b = {0};
    char head[64];
    int hn = snprintf(head, sizeof head, "%04d-%02d-%02dT%02d:%02d:%02dZ %.*s ", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec, (int)(level.len > 16 ? 16 : level.len), level.p);
    ppl_buf_add(&b, head, hn);
    int64_t cap = ppl_log_line_cap;
    bool cut = false;
    for (int64_t i = 0; i < msg.len; i++) {
        unsigned char c = (unsigned char)msg.p[i];
        char e[8];
        int en = 0;
        if (c == '\n') en = snprintf(e, sizeof e, "\\n");
        else if (c == '\t') en = snprintf(e, sizeof e, "\\t");
        else if (c == '\r') en = snprintf(e, sizeof e, "\\r");
        else if (c == '\\') en = snprintf(e, sizeof e, "\\\\");
        else if (c < 32 || c == 127) en = snprintf(e, sizeof e, "\\x%02x", c);
        if (b.len + (en ? en : 1) > cap - 4) {
            /* Not in the middle of a character. */
            cut = true;
            break;
        }
        if (en) ppl_buf_add(&b, e, en);
        else ppl_buf_add(&b, (const char *)&c, 1);
    }
    if (cut) {
        while (b.len > hn && ((unsigned char)b.p[b.len - 1] & 0xC0) == 0x80) b.len--;
        if (b.len > hn && (unsigned char)b.p[b.len - 1] >= 0xC0) b.len--;
        ppl_buf_add(&b, "...", 3);
    }
    ppl_buf_add(&b, "\n", 1);
    bool wrote = false;
#ifdef PPL_THREADS
    pthread_mutex_lock(&ppl_log_mu);
#endif
    if (day != ppl_log_day) {
        if (ppl_log_dropped > 0) {
            char note[96];
            int nn = snprintf(note, sizeof note, "%.20s note %" PRId64 " lines dropped past the day's cap\n", head, ppl_log_dropped);
            ppl_log_out(note, (size_t)nn);
        }
        ppl_log_day = day;
        ppl_log_bytes = 0;
        ppl_log_dropped = 0;
    }
    if (ppl_log_day_cap > 0 && ppl_log_bytes + b.len > ppl_log_day_cap) {
        ppl_log_dropped++;
    } else {
        ppl_log_bytes += b.len;
        if (ppl_log_fd == 2) fflush(stderr);
        ppl_log_out(b.p, (size_t)b.len);
        wrote = true;
    }
#ifdef PPL_THREADS
    pthread_mutex_unlock(&ppl_log_mu);
#endif
    ppl_buf_free(&b);
    return wrote;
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
    ppl_stop_end();
    if (ppl_cc_n) ppl_cc_collect();
    ppl_gone_end();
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
#ifndef _WIN32
    ppl_str_rl(ppl_shm_extra);
    ppl_shm_extra = (ppl_str){"", 0, NULL};
#endif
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

/* ------------------------------------------------------------ std.encoding
 *
 * base64 (RFC 4648, sections 4 and 5) and hex. std.json uses them for
 * `bytes` fields. A text that is not one is reported by `bad()`. */

#define ppl_enc_bad (ppl_stdl()->enc_bad)

PPL_UNUSED static ppl_str pplx_std_encoding_base64_c(ppl_str s, bool url, bool pad) {
    static const char std_set[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    static const char url_set[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    const char *set = url ? url_set : std_set;
    if (s.len <= 0) return ppl_cstr("");
    char *o;
    ppl_str r = ppl_str_new((s.len + 2) / 3 * 4, &o);
    const unsigned char *p = (const unsigned char *)s.p;
    int64_t i = 0, n = 0;
    for (; i + 2 < s.len; i += 3) {
        o[n++] = set[p[i] >> 2];
        o[n++] = set[((p[i] & 3) << 4) | (p[i + 1] >> 4)];
        o[n++] = set[((p[i + 1] & 15) << 2) | (p[i + 2] >> 6)];
        o[n++] = set[p[i + 2] & 63];
    }
    if (s.len - i == 1) {
        o[n++] = set[p[i] >> 2];
        o[n++] = set[(p[i] & 3) << 4];
        if (pad) o[n++] = '=', o[n++] = '=';
    } else if (s.len - i == 2) {
        o[n++] = set[p[i] >> 2];
        o[n++] = set[((p[i] & 3) << 4) | (p[i + 1] >> 4)];
        o[n++] = set[(p[i + 1] & 15) << 2];
        if (pad) o[n++] = '=';
    }
    r.len = n;
    return r;
}

/* Base64 text back to bytes. `mode` 0 is the standard alphabet with its
 * padding; 1 is the URL alphabet, with or without padding; 2 is what
 * std.json has always taken: either alphabet, padding or none, and bits
 * left over at the end are not looked at. Modes 0 and 1 refuse the bits
 * that a canonical text has as zeros, so one text means one value. */
PPL_UNUSED static ppl_str pplx_std_encoding_unbase64_c(ppl_str s, int64_t mode) {
    ppl_enc_bad = false;
    int64_t len = s.len, pad = 0;
    while (len > 0 && s.p[len - 1] == '=' && pad < 3) len--, pad++;
    if (pad > 2 || (mode == 0 && (s.len % 4 != 0)) || (mode != 2 && pad > 0 && s.len % 4 != 0) || len % 4 == 1) {
        ppl_enc_bad = true;
        return ppl_cstr("");
    }
    if (len == 0) return ppl_cstr("");
    char *o;
    ppl_str r = ppl_str_new(len / 4 * 3 + 3, &o);
    int64_t n = 0;
    uint32_t acc = 0;
    int bits = 0;
    for (int64_t i = 0; i < len; i++) {
        unsigned char c = (unsigned char)s.p[i];
        int v;
        if (c >= 'A' && c <= 'Z') v = c - 'A';
        else if (c >= 'a' && c <= 'z') v = c - 'a' + 26;
        else if (c >= '0' && c <= '9') v = c - '0' + 52;
        else if ((c == '+' && mode != 1) || (c == '-' && mode != 0)) v = 62;
        else if ((c == '/' && mode != 1) || (c == '_' && mode != 0)) v = 63;
        else {
            ppl_enc_bad = true;
            ppl_str_rl(r);
            return ppl_cstr("");
        }
        acc = (acc << 6) | (uint32_t)v;
        bits += 6;
        if (bits >= 8) {
            bits -= 8;
            o[n++] = (char)((acc >> bits) & 0xFF);
        }
    }
    if (mode != 2 && bits > 0 && (acc & ((1u << bits) - 1)) != 0) {
        ppl_enc_bad = true;
        ppl_str_rl(r);
        return ppl_cstr("");
    }
    r.len = n;
    return r;
}

PPL_UNUSED static ppl_str pplx_std_encoding_hex_c(ppl_str s) {
    static const char digits[] = "0123456789abcdef";
    if (s.len <= 0) return ppl_cstr("");
    char *o;
    ppl_str r = ppl_str_new(s.len * 2, &o);
    for (int64_t i = 0; i < s.len; i++) {
        unsigned char c = (unsigned char)s.p[i];
        o[2 * i] = digits[c >> 4];
        o[2 * i + 1] = digits[c & 15];
    }
    return r;
}

PPL_UNUSED static ppl_str pplx_std_encoding_unhex_c(ppl_str s) {
    ppl_enc_bad = false;
    if (s.len % 2 != 0) {
        ppl_enc_bad = true;
        return ppl_cstr("");
    }
    if (s.len == 0) return ppl_cstr("");
    char *o;
    ppl_str r = ppl_str_new(s.len / 2, &o);
    for (int64_t i = 0; i < s.len; i += 2) {
        int v[2];
        for (int k = 0; k < 2; k++) {
            unsigned char c = (unsigned char)s.p[i + k];
            v[k] = c >= '0' && c <= '9' ? c - '0' : c >= 'a' && c <= 'f' ? c - 'a' + 10 : c >= 'A' && c <= 'F' ? c - 'A' + 10 : -1;
            if (v[k] < 0) {
                ppl_enc_bad = true;
                ppl_str_rl(r);
                return ppl_cstr("");
            }
        }
        o[i / 2] = (char)(v[0] * 16 + v[1]);
    }
    return r;
}

PPL_UNUSED static bool pplx_std_encoding_bad(void) { return ppl_enc_bad; }

/* Charsets: text in an older encoding to UTF-8 and back (section 19.14).
 * UTF-8, US-ASCII and UTF-16 are worked out; the single-byte ones have a
 * table each. */

#define ppl_enc_at (ppl_stdl()->enc_at)

/* Written by a script from the Unicode consortium's mapping files: the upper
 * half of each single-byte charset, 0 for a byte that it leaves undefined. */
static const uint16_t ppl_cs_iso_8859_1[128] = {
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x00A1, 0x00A2, 0x00A3,
    0x00A4, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x00AA, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00AF,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x00B4, 0x00B5, 0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x00BA, 0x00BB,
    0x00BC, 0x00BD, 0x00BE, 0x00BF, 0x00C0, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C6, 0x00C7,
    0x00C8, 0x00C9, 0x00CA, 0x00CB, 0x00CC, 0x00CD, 0x00CE, 0x00CF, 0x00D0, 0x00D1, 0x00D2, 0x00D3,
    0x00D4, 0x00D5, 0x00D6, 0x00D7, 0x00D8, 0x00D9, 0x00DA, 0x00DB, 0x00DC, 0x00DD, 0x00DE, 0x00DF,
    0x00E0, 0x00E1, 0x00E2, 0x00E3, 0x00E4, 0x00E5, 0x00E6, 0x00E7, 0x00E8, 0x00E9, 0x00EA, 0x00EB,
    0x00EC, 0x00ED, 0x00EE, 0x00EF, 0x00F0, 0x00F1, 0x00F2, 0x00F3, 0x00F4, 0x00F5, 0x00F6, 0x00F7,
    0x00F8, 0x00F9, 0x00FA, 0x00FB, 0x00FC, 0x00FD, 0x00FE, 0x00FF,
};
static const uint16_t ppl_cs_iso_8859_2[128] = {
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x0104, 0x02D8, 0x0141,
    0x00A4, 0x013D, 0x015A, 0x00A7, 0x00A8, 0x0160, 0x015E, 0x0164, 0x0179, 0x00AD, 0x017D, 0x017B,
    0x00B0, 0x0105, 0x02DB, 0x0142, 0x00B4, 0x013E, 0x015B, 0x02C7, 0x00B8, 0x0161, 0x015F, 0x0165,
    0x017A, 0x02DD, 0x017E, 0x017C, 0x0154, 0x00C1, 0x00C2, 0x0102, 0x00C4, 0x0139, 0x0106, 0x00C7,
    0x010C, 0x00C9, 0x0118, 0x00CB, 0x011A, 0x00CD, 0x00CE, 0x010E, 0x0110, 0x0143, 0x0147, 0x00D3,
    0x00D4, 0x0150, 0x00D6, 0x00D7, 0x0158, 0x016E, 0x00DA, 0x0170, 0x00DC, 0x00DD, 0x0162, 0x00DF,
    0x0155, 0x00E1, 0x00E2, 0x0103, 0x00E4, 0x013A, 0x0107, 0x00E7, 0x010D, 0x00E9, 0x0119, 0x00EB,
    0x011B, 0x00ED, 0x00EE, 0x010F, 0x0111, 0x0144, 0x0148, 0x00F3, 0x00F4, 0x0151, 0x00F6, 0x00F7,
    0x0159, 0x016F, 0x00FA, 0x0171, 0x00FC, 0x00FD, 0x0163, 0x02D9,
};
static const uint16_t ppl_cs_iso_8859_3[128] = {
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x0126, 0x02D8, 0x00A3,
    0x00A4, 0x0000, 0x0124, 0x00A7, 0x00A8, 0x0130, 0x015E, 0x011E, 0x0134, 0x00AD, 0x0000, 0x017B,
    0x00B0, 0x0127, 0x00B2, 0x00B3, 0x00B4, 0x00B5, 0x0125, 0x00B7, 0x00B8, 0x0131, 0x015F, 0x011F,
    0x0135, 0x00BD, 0x0000, 0x017C, 0x00C0, 0x00C1, 0x00C2, 0x0000, 0x00C4, 0x010A, 0x0108, 0x00C7,
    0x00C8, 0x00C9, 0x00CA, 0x00CB, 0x00CC, 0x00CD, 0x00CE, 0x00CF, 0x0000, 0x00D1, 0x00D2, 0x00D3,
    0x00D4, 0x0120, 0x00D6, 0x00D7, 0x011C, 0x00D9, 0x00DA, 0x00DB, 0x00DC, 0x016C, 0x015C, 0x00DF,
    0x00E0, 0x00E1, 0x00E2, 0x0000, 0x00E4, 0x010B, 0x0109, 0x00E7, 0x00E8, 0x00E9, 0x00EA, 0x00EB,
    0x00EC, 0x00ED, 0x00EE, 0x00EF, 0x0000, 0x00F1, 0x00F2, 0x00F3, 0x00F4, 0x0121, 0x00F6, 0x00F7,
    0x011D, 0x00F9, 0x00FA, 0x00FB, 0x00FC, 0x016D, 0x015D, 0x02D9,
};
static const uint16_t ppl_cs_iso_8859_4[128] = {
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x0104, 0x0138, 0x0156,
    0x00A4, 0x0128, 0x013B, 0x00A7, 0x00A8, 0x0160, 0x0112, 0x0122, 0x0166, 0x00AD, 0x017D, 0x00AF,
    0x00B0, 0x0105, 0x02DB, 0x0157, 0x00B4, 0x0129, 0x013C, 0x02C7, 0x00B8, 0x0161, 0x0113, 0x0123,
    0x0167, 0x014A, 0x017E, 0x014B, 0x0100, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C6, 0x012E,
    0x010C, 0x00C9, 0x0118, 0x00CB, 0x0116, 0x00CD, 0x00CE, 0x012A, 0x0110, 0x0145, 0x014C, 0x0136,
    0x00D4, 0x00D5, 0x00D6, 0x00D7, 0x00D8, 0x0172, 0x00DA, 0x00DB, 0x00DC, 0x0168, 0x016A, 0x00DF,
    0x0101, 0x00E1, 0x00E2, 0x00E3, 0x00E4, 0x00E5, 0x00E6, 0x012F, 0x010D, 0x00E9, 0x0119, 0x00EB,
    0x0117, 0x00ED, 0x00EE, 0x012B, 0x0111, 0x0146, 0x014D, 0x0137, 0x00F4, 0x00F5, 0x00F6, 0x00F7,
    0x00F8, 0x0173, 0x00FA, 0x00FB, 0x00FC, 0x0169, 0x016B, 0x02D9,
};
static const uint16_t ppl_cs_iso_8859_5[128] = {
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x0401, 0x0402, 0x0403,
    0x0404, 0x0405, 0x0406, 0x0407, 0x0408, 0x0409, 0x040A, 0x040B, 0x040C, 0x00AD, 0x040E, 0x040F,
    0x0410, 0x0411, 0x0412, 0x0413, 0x0414, 0x0415, 0x0416, 0x0417, 0x0418, 0x0419, 0x041A, 0x041B,
    0x041C, 0x041D, 0x041E, 0x041F, 0x0420, 0x0421, 0x0422, 0x0423, 0x0424, 0x0425, 0x0426, 0x0427,
    0x0428, 0x0429, 0x042A, 0x042B, 0x042C, 0x042D, 0x042E, 0x042F, 0x0430, 0x0431, 0x0432, 0x0433,
    0x0434, 0x0435, 0x0436, 0x0437, 0x0438, 0x0439, 0x043A, 0x043B, 0x043C, 0x043D, 0x043E, 0x043F,
    0x0440, 0x0441, 0x0442, 0x0443, 0x0444, 0x0445, 0x0446, 0x0447, 0x0448, 0x0449, 0x044A, 0x044B,
    0x044C, 0x044D, 0x044E, 0x044F, 0x2116, 0x0451, 0x0452, 0x0453, 0x0454, 0x0455, 0x0456, 0x0457,
    0x0458, 0x0459, 0x045A, 0x045B, 0x045C, 0x00A7, 0x045E, 0x045F,
};
static const uint16_t ppl_cs_iso_8859_6[128] = {
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x0000, 0x0000, 0x0000,
    0x00A4, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x060C, 0x00AD, 0x0000, 0x0000,
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x061B,
    0x0000, 0x0000, 0x0000, 0x061F, 0x0000, 0x0621, 0x0622, 0x0623, 0x0624, 0x0625, 0x0626, 0x0627,
    0x0628, 0x0629, 0x062A, 0x062B, 0x062C, 0x062D, 0x062E, 0x062F, 0x0630, 0x0631, 0x0632, 0x0633,
    0x0634, 0x0635, 0x0636, 0x0637, 0x0638, 0x0639, 0x063A, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000,
    0x0640, 0x0641, 0x0642, 0x0643, 0x0644, 0x0645, 0x0646, 0x0647, 0x0648, 0x0649, 0x064A, 0x064B,
    0x064C, 0x064D, 0x064E, 0x064F, 0x0650, 0x0651, 0x0652, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000,
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000,
};
static const uint16_t ppl_cs_iso_8859_7[128] = {
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x2018, 0x2019, 0x00A3,
    0x20AC, 0x20AF, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x037A, 0x00AB, 0x00AC, 0x00AD, 0x0000, 0x2015,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x0384, 0x0385, 0x0386, 0x00B7, 0x0388, 0x0389, 0x038A, 0x00BB,
    0x038C, 0x00BD, 0x038E, 0x038F, 0x0390, 0x0391, 0x0392, 0x0393, 0x0394, 0x0395, 0x0396, 0x0397,
    0x0398, 0x0399, 0x039A, 0x039B, 0x039C, 0x039D, 0x039E, 0x039F, 0x03A0, 0x03A1, 0x0000, 0x03A3,
    0x03A4, 0x03A5, 0x03A6, 0x03A7, 0x03A8, 0x03A9, 0x03AA, 0x03AB, 0x03AC, 0x03AD, 0x03AE, 0x03AF,
    0x03B0, 0x03B1, 0x03B2, 0x03B3, 0x03B4, 0x03B5, 0x03B6, 0x03B7, 0x03B8, 0x03B9, 0x03BA, 0x03BB,
    0x03BC, 0x03BD, 0x03BE, 0x03BF, 0x03C0, 0x03C1, 0x03C2, 0x03C3, 0x03C4, 0x03C5, 0x03C6, 0x03C7,
    0x03C8, 0x03C9, 0x03CA, 0x03CB, 0x03CC, 0x03CD, 0x03CE, 0x0000,
};
static const uint16_t ppl_cs_iso_8859_8[128] = {
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x0000, 0x00A2, 0x00A3,
    0x00A4, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x00D7, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00AF,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x00B4, 0x00B5, 0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x00F7, 0x00BB,
    0x00BC, 0x00BD, 0x00BE, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000,
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000,
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x2017,
    0x05D0, 0x05D1, 0x05D2, 0x05D3, 0x05D4, 0x05D5, 0x05D6, 0x05D7, 0x05D8, 0x05D9, 0x05DA, 0x05DB,
    0x05DC, 0x05DD, 0x05DE, 0x05DF, 0x05E0, 0x05E1, 0x05E2, 0x05E3, 0x05E4, 0x05E5, 0x05E6, 0x05E7,
    0x05E8, 0x05E9, 0x05EA, 0x0000, 0x0000, 0x200E, 0x200F, 0x0000,
};
static const uint16_t ppl_cs_iso_8859_9[128] = {
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x00A1, 0x00A2, 0x00A3,
    0x00A4, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x00AA, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00AF,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x00B4, 0x00B5, 0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x00BA, 0x00BB,
    0x00BC, 0x00BD, 0x00BE, 0x00BF, 0x00C0, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C6, 0x00C7,
    0x00C8, 0x00C9, 0x00CA, 0x00CB, 0x00CC, 0x00CD, 0x00CE, 0x00CF, 0x011E, 0x00D1, 0x00D2, 0x00D3,
    0x00D4, 0x00D5, 0x00D6, 0x00D7, 0x00D8, 0x00D9, 0x00DA, 0x00DB, 0x00DC, 0x0130, 0x015E, 0x00DF,
    0x00E0, 0x00E1, 0x00E2, 0x00E3, 0x00E4, 0x00E5, 0x00E6, 0x00E7, 0x00E8, 0x00E9, 0x00EA, 0x00EB,
    0x00EC, 0x00ED, 0x00EE, 0x00EF, 0x011F, 0x00F1, 0x00F2, 0x00F3, 0x00F4, 0x00F5, 0x00F6, 0x00F7,
    0x00F8, 0x00F9, 0x00FA, 0x00FB, 0x00FC, 0x0131, 0x015F, 0x00FF,
};
static const uint16_t ppl_cs_iso_8859_10[128] = {
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x0104, 0x0112, 0x0122,
    0x012A, 0x0128, 0x0136, 0x00A7, 0x013B, 0x0110, 0x0160, 0x0166, 0x017D, 0x00AD, 0x016A, 0x014A,
    0x00B0, 0x0105, 0x0113, 0x0123, 0x012B, 0x0129, 0x0137, 0x00B7, 0x013C, 0x0111, 0x0161, 0x0167,
    0x017E, 0x2015, 0x016B, 0x014B, 0x0100, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C6, 0x012E,
    0x010C, 0x00C9, 0x0118, 0x00CB, 0x0116, 0x00CD, 0x00CE, 0x00CF, 0x00D0, 0x0145, 0x014C, 0x00D3,
    0x00D4, 0x00D5, 0x00D6, 0x0168, 0x00D8, 0x0172, 0x00DA, 0x00DB, 0x00DC, 0x00DD, 0x00DE, 0x00DF,
    0x0101, 0x00E1, 0x00E2, 0x00E3, 0x00E4, 0x00E5, 0x00E6, 0x012F, 0x010D, 0x00E9, 0x0119, 0x00EB,
    0x0117, 0x00ED, 0x00EE, 0x00EF, 0x00F0, 0x0146, 0x014D, 0x00F3, 0x00F4, 0x00F5, 0x00F6, 0x0169,
    0x00F8, 0x0173, 0x00FA, 0x00FB, 0x00FC, 0x00FD, 0x00FE, 0x0138,
};
static const uint16_t ppl_cs_iso_8859_11[128] = {
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x0E01, 0x0E02, 0x0E03,
    0x0E04, 0x0E05, 0x0E06, 0x0E07, 0x0E08, 0x0E09, 0x0E0A, 0x0E0B, 0x0E0C, 0x0E0D, 0x0E0E, 0x0E0F,
    0x0E10, 0x0E11, 0x0E12, 0x0E13, 0x0E14, 0x0E15, 0x0E16, 0x0E17, 0x0E18, 0x0E19, 0x0E1A, 0x0E1B,
    0x0E1C, 0x0E1D, 0x0E1E, 0x0E1F, 0x0E20, 0x0E21, 0x0E22, 0x0E23, 0x0E24, 0x0E25, 0x0E26, 0x0E27,
    0x0E28, 0x0E29, 0x0E2A, 0x0E2B, 0x0E2C, 0x0E2D, 0x0E2E, 0x0E2F, 0x0E30, 0x0E31, 0x0E32, 0x0E33,
    0x0E34, 0x0E35, 0x0E36, 0x0E37, 0x0E38, 0x0E39, 0x0E3A, 0x0000, 0x0000, 0x0000, 0x0000, 0x0E3F,
    0x0E40, 0x0E41, 0x0E42, 0x0E43, 0x0E44, 0x0E45, 0x0E46, 0x0E47, 0x0E48, 0x0E49, 0x0E4A, 0x0E4B,
    0x0E4C, 0x0E4D, 0x0E4E, 0x0E4F, 0x0E50, 0x0E51, 0x0E52, 0x0E53, 0x0E54, 0x0E55, 0x0E56, 0x0E57,
    0x0E58, 0x0E59, 0x0E5A, 0x0E5B, 0x0000, 0x0000, 0x0000, 0x0000,
};
static const uint16_t ppl_cs_iso_8859_13[128] = {
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x201D, 0x00A2, 0x00A3,
    0x00A4, 0x201E, 0x00A6, 0x00A7, 0x00D8, 0x00A9, 0x0156, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00C6,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x201C, 0x00B5, 0x00B6, 0x00B7, 0x00F8, 0x00B9, 0x0157, 0x00BB,
    0x00BC, 0x00BD, 0x00BE, 0x00E6, 0x0104, 0x012E, 0x0100, 0x0106, 0x00C4, 0x00C5, 0x0118, 0x0112,
    0x010C, 0x00C9, 0x0179, 0x0116, 0x0122, 0x0136, 0x012A, 0x013B, 0x0160, 0x0143, 0x0145, 0x00D3,
    0x014C, 0x00D5, 0x00D6, 0x00D7, 0x0172, 0x0141, 0x015A, 0x016A, 0x00DC, 0x017B, 0x017D, 0x00DF,
    0x0105, 0x012F, 0x0101, 0x0107, 0x00E4, 0x00E5, 0x0119, 0x0113, 0x010D, 0x00E9, 0x017A, 0x0117,
    0x0123, 0x0137, 0x012B, 0x013C, 0x0161, 0x0144, 0x0146, 0x00F3, 0x014D, 0x00F5, 0x00F6, 0x00F7,
    0x0173, 0x0142, 0x015B, 0x016B, 0x00FC, 0x017C, 0x017E, 0x2019,
};
static const uint16_t ppl_cs_iso_8859_14[128] = {
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x1E02, 0x1E03, 0x00A3,
    0x010A, 0x010B, 0x1E0A, 0x00A7, 0x1E80, 0x00A9, 0x1E82, 0x1E0B, 0x1EF2, 0x00AD, 0x00AE, 0x0178,
    0x1E1E, 0x1E1F, 0x0120, 0x0121, 0x1E40, 0x1E41, 0x00B6, 0x1E56, 0x1E81, 0x1E57, 0x1E83, 0x1E60,
    0x1EF3, 0x1E84, 0x1E85, 0x1E61, 0x00C0, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C6, 0x00C7,
    0x00C8, 0x00C9, 0x00CA, 0x00CB, 0x00CC, 0x00CD, 0x00CE, 0x00CF, 0x0174, 0x00D1, 0x00D2, 0x00D3,
    0x00D4, 0x00D5, 0x00D6, 0x1E6A, 0x00D8, 0x00D9, 0x00DA, 0x00DB, 0x00DC, 0x00DD, 0x0176, 0x00DF,
    0x00E0, 0x00E1, 0x00E2, 0x00E3, 0x00E4, 0x00E5, 0x00E6, 0x00E7, 0x00E8, 0x00E9, 0x00EA, 0x00EB,
    0x00EC, 0x00ED, 0x00EE, 0x00EF, 0x0175, 0x00F1, 0x00F2, 0x00F3, 0x00F4, 0x00F5, 0x00F6, 0x1E6B,
    0x00F8, 0x00F9, 0x00FA, 0x00FB, 0x00FC, 0x00FD, 0x0177, 0x00FF,
};
static const uint16_t ppl_cs_iso_8859_15[128] = {
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x00A1, 0x00A2, 0x00A3,
    0x20AC, 0x00A5, 0x0160, 0x00A7, 0x0161, 0x00A9, 0x00AA, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00AF,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x017D, 0x00B5, 0x00B6, 0x00B7, 0x017E, 0x00B9, 0x00BA, 0x00BB,
    0x0152, 0x0153, 0x0178, 0x00BF, 0x00C0, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C6, 0x00C7,
    0x00C8, 0x00C9, 0x00CA, 0x00CB, 0x00CC, 0x00CD, 0x00CE, 0x00CF, 0x00D0, 0x00D1, 0x00D2, 0x00D3,
    0x00D4, 0x00D5, 0x00D6, 0x00D7, 0x00D8, 0x00D9, 0x00DA, 0x00DB, 0x00DC, 0x00DD, 0x00DE, 0x00DF,
    0x00E0, 0x00E1, 0x00E2, 0x00E3, 0x00E4, 0x00E5, 0x00E6, 0x00E7, 0x00E8, 0x00E9, 0x00EA, 0x00EB,
    0x00EC, 0x00ED, 0x00EE, 0x00EF, 0x00F0, 0x00F1, 0x00F2, 0x00F3, 0x00F4, 0x00F5, 0x00F6, 0x00F7,
    0x00F8, 0x00F9, 0x00FA, 0x00FB, 0x00FC, 0x00FD, 0x00FE, 0x00FF,
};
static const uint16_t ppl_cs_iso_8859_16[128] = {
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x0104, 0x0105, 0x0141,
    0x20AC, 0x201E, 0x0160, 0x00A7, 0x0161, 0x00A9, 0x0218, 0x00AB, 0x0179, 0x00AD, 0x017A, 0x017B,
    0x00B0, 0x00B1, 0x010C, 0x0142, 0x017D, 0x201D, 0x00B6, 0x00B7, 0x017E, 0x010D, 0x0219, 0x00BB,
    0x0152, 0x0153, 0x0178, 0x017C, 0x00C0, 0x00C1, 0x00C2, 0x0102, 0x00C4, 0x0106, 0x00C6, 0x00C7,
    0x00C8, 0x00C9, 0x00CA, 0x00CB, 0x00CC, 0x00CD, 0x00CE, 0x00CF, 0x0110, 0x0143, 0x00D2, 0x00D3,
    0x00D4, 0x0150, 0x00D6, 0x015A, 0x0170, 0x00D9, 0x00DA, 0x00DB, 0x00DC, 0x0118, 0x021A, 0x00DF,
    0x00E0, 0x00E1, 0x00E2, 0x0103, 0x00E4, 0x0107, 0x00E6, 0x00E7, 0x00E8, 0x00E9, 0x00EA, 0x00EB,
    0x00EC, 0x00ED, 0x00EE, 0x00EF, 0x0111, 0x0144, 0x00F2, 0x00F3, 0x00F4, 0x0151, 0x00F6, 0x015B,
    0x0171, 0x00F9, 0x00FA, 0x00FB, 0x00FC, 0x0119, 0x021B, 0x00FF,
};
static const uint16_t ppl_cs_windows_1250[128] = {
    0x20AC, 0x0000, 0x201A, 0x0000, 0x201E, 0x2026, 0x2020, 0x2021, 0x0000, 0x2030, 0x0160, 0x2039,
    0x015A, 0x0164, 0x017D, 0x0179, 0x0000, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x0000, 0x2122, 0x0161, 0x203A, 0x015B, 0x0165, 0x017E, 0x017A, 0x00A0, 0x02C7, 0x02D8, 0x0141,
    0x00A4, 0x0104, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x015E, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x017B,
    0x00B0, 0x00B1, 0x02DB, 0x0142, 0x00B4, 0x00B5, 0x00B6, 0x00B7, 0x00B8, 0x0105, 0x015F, 0x00BB,
    0x013D, 0x02DD, 0x013E, 0x017C, 0x0154, 0x00C1, 0x00C2, 0x0102, 0x00C4, 0x0139, 0x0106, 0x00C7,
    0x010C, 0x00C9, 0x0118, 0x00CB, 0x011A, 0x00CD, 0x00CE, 0x010E, 0x0110, 0x0143, 0x0147, 0x00D3,
    0x00D4, 0x0150, 0x00D6, 0x00D7, 0x0158, 0x016E, 0x00DA, 0x0170, 0x00DC, 0x00DD, 0x0162, 0x00DF,
    0x0155, 0x00E1, 0x00E2, 0x0103, 0x00E4, 0x013A, 0x0107, 0x00E7, 0x010D, 0x00E9, 0x0119, 0x00EB,
    0x011B, 0x00ED, 0x00EE, 0x010F, 0x0111, 0x0144, 0x0148, 0x00F3, 0x00F4, 0x0151, 0x00F6, 0x00F7,
    0x0159, 0x016F, 0x00FA, 0x0171, 0x00FC, 0x00FD, 0x0163, 0x02D9,
};
static const uint16_t ppl_cs_windows_1251[128] = {
    0x0402, 0x0403, 0x201A, 0x0453, 0x201E, 0x2026, 0x2020, 0x2021, 0x20AC, 0x2030, 0x0409, 0x2039,
    0x040A, 0x040C, 0x040B, 0x040F, 0x0452, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x0000, 0x2122, 0x0459, 0x203A, 0x045A, 0x045C, 0x045B, 0x045F, 0x00A0, 0x040E, 0x045E, 0x0408,
    0x00A4, 0x0490, 0x00A6, 0x00A7, 0x0401, 0x00A9, 0x0404, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x0407,
    0x00B0, 0x00B1, 0x0406, 0x0456, 0x0491, 0x00B5, 0x00B6, 0x00B7, 0x0451, 0x2116, 0x0454, 0x00BB,
    0x0458, 0x0405, 0x0455, 0x0457, 0x0410, 0x0411, 0x0412, 0x0413, 0x0414, 0x0415, 0x0416, 0x0417,
    0x0418, 0x0419, 0x041A, 0x041B, 0x041C, 0x041D, 0x041E, 0x041F, 0x0420, 0x0421, 0x0422, 0x0423,
    0x0424, 0x0425, 0x0426, 0x0427, 0x0428, 0x0429, 0x042A, 0x042B, 0x042C, 0x042D, 0x042E, 0x042F,
    0x0430, 0x0431, 0x0432, 0x0433, 0x0434, 0x0435, 0x0436, 0x0437, 0x0438, 0x0439, 0x043A, 0x043B,
    0x043C, 0x043D, 0x043E, 0x043F, 0x0440, 0x0441, 0x0442, 0x0443, 0x0444, 0x0445, 0x0446, 0x0447,
    0x0448, 0x0449, 0x044A, 0x044B, 0x044C, 0x044D, 0x044E, 0x044F,
};
static const uint16_t ppl_cs_windows_1252[128] = {
    0x20AC, 0x0000, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x0000, 0x017D, 0x0000, 0x0000, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x0000, 0x017E, 0x0178, 0x00A0, 0x00A1, 0x00A2, 0x00A3,
    0x00A4, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x00AA, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00AF,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x00B4, 0x00B5, 0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x00BA, 0x00BB,
    0x00BC, 0x00BD, 0x00BE, 0x00BF, 0x00C0, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C6, 0x00C7,
    0x00C8, 0x00C9, 0x00CA, 0x00CB, 0x00CC, 0x00CD, 0x00CE, 0x00CF, 0x00D0, 0x00D1, 0x00D2, 0x00D3,
    0x00D4, 0x00D5, 0x00D6, 0x00D7, 0x00D8, 0x00D9, 0x00DA, 0x00DB, 0x00DC, 0x00DD, 0x00DE, 0x00DF,
    0x00E0, 0x00E1, 0x00E2, 0x00E3, 0x00E4, 0x00E5, 0x00E6, 0x00E7, 0x00E8, 0x00E9, 0x00EA, 0x00EB,
    0x00EC, 0x00ED, 0x00EE, 0x00EF, 0x00F0, 0x00F1, 0x00F2, 0x00F3, 0x00F4, 0x00F5, 0x00F6, 0x00F7,
    0x00F8, 0x00F9, 0x00FA, 0x00FB, 0x00FC, 0x00FD, 0x00FE, 0x00FF,
};
static const uint16_t ppl_cs_windows_1253[128] = {
    0x20AC, 0x0000, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x0000, 0x2030, 0x0000, 0x2039,
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x0000, 0x2122, 0x0000, 0x203A, 0x0000, 0x0000, 0x0000, 0x0000, 0x00A0, 0x0385, 0x0386, 0x00A3,
    0x00A4, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x0000, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x2015,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x0384, 0x00B5, 0x00B6, 0x00B7, 0x0388, 0x0389, 0x038A, 0x00BB,
    0x038C, 0x00BD, 0x038E, 0x038F, 0x0390, 0x0391, 0x0392, 0x0393, 0x0394, 0x0395, 0x0396, 0x0397,
    0x0398, 0x0399, 0x039A, 0x039B, 0x039C, 0x039D, 0x039E, 0x039F, 0x03A0, 0x03A1, 0x0000, 0x03A3,
    0x03A4, 0x03A5, 0x03A6, 0x03A7, 0x03A8, 0x03A9, 0x03AA, 0x03AB, 0x03AC, 0x03AD, 0x03AE, 0x03AF,
    0x03B0, 0x03B1, 0x03B2, 0x03B3, 0x03B4, 0x03B5, 0x03B6, 0x03B7, 0x03B8, 0x03B9, 0x03BA, 0x03BB,
    0x03BC, 0x03BD, 0x03BE, 0x03BF, 0x03C0, 0x03C1, 0x03C2, 0x03C3, 0x03C4, 0x03C5, 0x03C6, 0x03C7,
    0x03C8, 0x03C9, 0x03CA, 0x03CB, 0x03CC, 0x03CD, 0x03CE, 0x0000,
};
static const uint16_t ppl_cs_windows_1254[128] = {
    0x20AC, 0x0000, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x0000, 0x0000, 0x0000, 0x0000, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x0000, 0x0000, 0x0178, 0x00A0, 0x00A1, 0x00A2, 0x00A3,
    0x00A4, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x00AA, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00AF,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x00B4, 0x00B5, 0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x00BA, 0x00BB,
    0x00BC, 0x00BD, 0x00BE, 0x00BF, 0x00C0, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C6, 0x00C7,
    0x00C8, 0x00C9, 0x00CA, 0x00CB, 0x00CC, 0x00CD, 0x00CE, 0x00CF, 0x011E, 0x00D1, 0x00D2, 0x00D3,
    0x00D4, 0x00D5, 0x00D6, 0x00D7, 0x00D8, 0x00D9, 0x00DA, 0x00DB, 0x00DC, 0x0130, 0x015E, 0x00DF,
    0x00E0, 0x00E1, 0x00E2, 0x00E3, 0x00E4, 0x00E5, 0x00E6, 0x00E7, 0x00E8, 0x00E9, 0x00EA, 0x00EB,
    0x00EC, 0x00ED, 0x00EE, 0x00EF, 0x011F, 0x00F1, 0x00F2, 0x00F3, 0x00F4, 0x00F5, 0x00F6, 0x00F7,
    0x00F8, 0x00F9, 0x00FA, 0x00FB, 0x00FC, 0x0131, 0x015F, 0x00FF,
};
static const uint16_t ppl_cs_windows_1255[128] = {
    0x20AC, 0x0000, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0000, 0x2039,
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0000, 0x203A, 0x0000, 0x0000, 0x0000, 0x0000, 0x00A0, 0x00A1, 0x00A2, 0x00A3,
    0x20AA, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x00D7, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00AF,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x00B4, 0x00B5, 0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x00F7, 0x00BB,
    0x00BC, 0x00BD, 0x00BE, 0x00BF, 0x05B0, 0x05B1, 0x05B2, 0x05B3, 0x05B4, 0x05B5, 0x05B6, 0x05B7,
    0x05B8, 0x05B9, 0x0000, 0x05BB, 0x05BC, 0x05BD, 0x05BE, 0x05BF, 0x05C0, 0x05C1, 0x05C2, 0x05C3,
    0x05F0, 0x05F1, 0x05F2, 0x05F3, 0x05F4, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000,
    0x05D0, 0x05D1, 0x05D2, 0x05D3, 0x05D4, 0x05D5, 0x05D6, 0x05D7, 0x05D8, 0x05D9, 0x05DA, 0x05DB,
    0x05DC, 0x05DD, 0x05DE, 0x05DF, 0x05E0, 0x05E1, 0x05E2, 0x05E3, 0x05E4, 0x05E5, 0x05E6, 0x05E7,
    0x05E8, 0x05E9, 0x05EA, 0x0000, 0x0000, 0x200E, 0x200F, 0x0000,
};
static const uint16_t ppl_cs_windows_1256[128] = {
    0x20AC, 0x067E, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0679, 0x2039,
    0x0152, 0x0686, 0x0698, 0x0688, 0x06AF, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x06A9, 0x2122, 0x0691, 0x203A, 0x0153, 0x200C, 0x200D, 0x06BA, 0x00A0, 0x060C, 0x00A2, 0x00A3,
    0x00A4, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x06BE, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00AF,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x00B4, 0x00B5, 0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x061B, 0x00BB,
    0x00BC, 0x00BD, 0x00BE, 0x061F, 0x06C1, 0x0621, 0x0622, 0x0623, 0x0624, 0x0625, 0x0626, 0x0627,
    0x0628, 0x0629, 0x062A, 0x062B, 0x062C, 0x062D, 0x062E, 0x062F, 0x0630, 0x0631, 0x0632, 0x0633,
    0x0634, 0x0635, 0x0636, 0x00D7, 0x0637, 0x0638, 0x0639, 0x063A, 0x0640, 0x0641, 0x0642, 0x0643,
    0x00E0, 0x0644, 0x00E2, 0x0645, 0x0646, 0x0647, 0x0648, 0x00E7, 0x00E8, 0x00E9, 0x00EA, 0x00EB,
    0x0649, 0x064A, 0x00EE, 0x00EF, 0x064B, 0x064C, 0x064D, 0x064E, 0x00F4, 0x064F, 0x0650, 0x00F7,
    0x0651, 0x00F9, 0x0652, 0x00FB, 0x00FC, 0x200E, 0x200F, 0x06D2,
};
static const uint16_t ppl_cs_windows_1257[128] = {
    0x20AC, 0x0000, 0x201A, 0x0000, 0x201E, 0x2026, 0x2020, 0x2021, 0x0000, 0x2030, 0x0000, 0x2039,
    0x0000, 0x00A8, 0x02C7, 0x00B8, 0x0000, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x0000, 0x2122, 0x0000, 0x203A, 0x0000, 0x00AF, 0x02DB, 0x0000, 0x00A0, 0x0000, 0x00A2, 0x00A3,
    0x00A4, 0x0000, 0x00A6, 0x00A7, 0x00D8, 0x00A9, 0x0156, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00C6,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x00B4, 0x00B5, 0x00B6, 0x00B7, 0x00F8, 0x00B9, 0x0157, 0x00BB,
    0x00BC, 0x00BD, 0x00BE, 0x00E6, 0x0104, 0x012E, 0x0100, 0x0106, 0x00C4, 0x00C5, 0x0118, 0x0112,
    0x010C, 0x00C9, 0x0179, 0x0116, 0x0122, 0x0136, 0x012A, 0x013B, 0x0160, 0x0143, 0x0145, 0x00D3,
    0x014C, 0x00D5, 0x00D6, 0x00D7, 0x0172, 0x0141, 0x015A, 0x016A, 0x00DC, 0x017B, 0x017D, 0x00DF,
    0x0105, 0x012F, 0x0101, 0x0107, 0x00E4, 0x00E5, 0x0119, 0x0113, 0x010D, 0x00E9, 0x017A, 0x0117,
    0x0123, 0x0137, 0x012B, 0x013C, 0x0161, 0x0144, 0x0146, 0x00F3, 0x014D, 0x00F5, 0x00F6, 0x00F7,
    0x0173, 0x0142, 0x015B, 0x016B, 0x00FC, 0x017C, 0x017E, 0x02D9,
};
static const uint16_t ppl_cs_windows_1258[128] = {
    0x20AC, 0x0000, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0000, 0x2039,
    0x0152, 0x0000, 0x0000, 0x0000, 0x0000, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0000, 0x203A, 0x0153, 0x0000, 0x0000, 0x0178, 0x00A0, 0x00A1, 0x00A2, 0x00A3,
    0x00A4, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x00AA, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00AF,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x00B4, 0x00B5, 0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x00BA, 0x00BB,
    0x00BC, 0x00BD, 0x00BE, 0x00BF, 0x00C0, 0x00C1, 0x00C2, 0x0102, 0x00C4, 0x00C5, 0x00C6, 0x00C7,
    0x00C8, 0x00C9, 0x00CA, 0x00CB, 0x0300, 0x00CD, 0x00CE, 0x00CF, 0x0110, 0x00D1, 0x0309, 0x00D3,
    0x00D4, 0x01A0, 0x00D6, 0x00D7, 0x00D8, 0x00D9, 0x00DA, 0x00DB, 0x00DC, 0x01AF, 0x0303, 0x00DF,
    0x00E0, 0x00E1, 0x00E2, 0x0103, 0x00E4, 0x00E5, 0x00E6, 0x00E7, 0x00E8, 0x00E9, 0x00EA, 0x00EB,
    0x0301, 0x00ED, 0x00EE, 0x00EF, 0x0111, 0x00F1, 0x0323, 0x00F3, 0x00F4, 0x01A1, 0x00F6, 0x00F7,
    0x00F8, 0x00F9, 0x00FA, 0x00FB, 0x00FC, 0x01B0, 0x20AB, 0x00FF,
};
static const uint16_t ppl_cs_windows_874[128] = {
    0x20AC, 0x0000, 0x0000, 0x0000, 0x0000, 0x2026, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000,
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x00A0, 0x0E01, 0x0E02, 0x0E03,
    0x0E04, 0x0E05, 0x0E06, 0x0E07, 0x0E08, 0x0E09, 0x0E0A, 0x0E0B, 0x0E0C, 0x0E0D, 0x0E0E, 0x0E0F,
    0x0E10, 0x0E11, 0x0E12, 0x0E13, 0x0E14, 0x0E15, 0x0E16, 0x0E17, 0x0E18, 0x0E19, 0x0E1A, 0x0E1B,
    0x0E1C, 0x0E1D, 0x0E1E, 0x0E1F, 0x0E20, 0x0E21, 0x0E22, 0x0E23, 0x0E24, 0x0E25, 0x0E26, 0x0E27,
    0x0E28, 0x0E29, 0x0E2A, 0x0E2B, 0x0E2C, 0x0E2D, 0x0E2E, 0x0E2F, 0x0E30, 0x0E31, 0x0E32, 0x0E33,
    0x0E34, 0x0E35, 0x0E36, 0x0E37, 0x0E38, 0x0E39, 0x0E3A, 0x0000, 0x0000, 0x0000, 0x0000, 0x0E3F,
    0x0E40, 0x0E41, 0x0E42, 0x0E43, 0x0E44, 0x0E45, 0x0E46, 0x0E47, 0x0E48, 0x0E49, 0x0E4A, 0x0E4B,
    0x0E4C, 0x0E4D, 0x0E4E, 0x0E4F, 0x0E50, 0x0E51, 0x0E52, 0x0E53, 0x0E54, 0x0E55, 0x0E56, 0x0E57,
    0x0E58, 0x0E59, 0x0E5A, 0x0E5B, 0x0000, 0x0000, 0x0000, 0x0000,
};
static const uint16_t ppl_cs_koi8_r[128] = {
    0x2500, 0x2502, 0x250C, 0x2510, 0x2514, 0x2518, 0x251C, 0x2524, 0x252C, 0x2534, 0x253C, 0x2580,
    0x2584, 0x2588, 0x258C, 0x2590, 0x2591, 0x2592, 0x2593, 0x2320, 0x25A0, 0x2219, 0x221A, 0x2248,
    0x2264, 0x2265, 0x00A0, 0x2321, 0x00B0, 0x00B2, 0x00B7, 0x00F7, 0x2550, 0x2551, 0x2552, 0x0451,
    0x2553, 0x2554, 0x2555, 0x2556, 0x2557, 0x2558, 0x2559, 0x255A, 0x255B, 0x255C, 0x255D, 0x255E,
    0x255F, 0x2560, 0x2561, 0x0401, 0x2562, 0x2563, 0x2564, 0x2565, 0x2566, 0x2567, 0x2568, 0x2569,
    0x256A, 0x256B, 0x256C, 0x00A9, 0x044E, 0x0430, 0x0431, 0x0446, 0x0434, 0x0435, 0x0444, 0x0433,
    0x0445, 0x0438, 0x0439, 0x043A, 0x043B, 0x043C, 0x043D, 0x043E, 0x043F, 0x044F, 0x0440, 0x0441,
    0x0442, 0x0443, 0x0436, 0x0432, 0x044C, 0x044B, 0x0437, 0x0448, 0x044D, 0x0449, 0x0447, 0x044A,
    0x042E, 0x0410, 0x0411, 0x0426, 0x0414, 0x0415, 0x0424, 0x0413, 0x0425, 0x0418, 0x0419, 0x041A,
    0x041B, 0x041C, 0x041D, 0x041E, 0x041F, 0x042F, 0x0420, 0x0421, 0x0422, 0x0423, 0x0416, 0x0412,
    0x042C, 0x042B, 0x0417, 0x0428, 0x042D, 0x0429, 0x0427, 0x042A,
};
static const uint16_t ppl_cs_koi8_u[128] = {
    0x2500, 0x2502, 0x250C, 0x2510, 0x2514, 0x2518, 0x251C, 0x2524, 0x252C, 0x2534, 0x253C, 0x2580,
    0x2584, 0x2588, 0x258C, 0x2590, 0x2591, 0x2592, 0x2593, 0x2320, 0x25A0, 0x2219, 0x221A, 0x2248,
    0x2264, 0x2265, 0x00A0, 0x2321, 0x00B0, 0x00B2, 0x00B7, 0x00F7, 0x2550, 0x2551, 0x2552, 0x0451,
    0x0454, 0x2554, 0x0456, 0x0457, 0x2557, 0x2558, 0x2559, 0x255A, 0x255B, 0x0491, 0x255D, 0x255E,
    0x255F, 0x2560, 0x2561, 0x0401, 0x0404, 0x2563, 0x0406, 0x0407, 0x2566, 0x2567, 0x2568, 0x2569,
    0x256A, 0x0490, 0x256C, 0x00A9, 0x044E, 0x0430, 0x0431, 0x0446, 0x0434, 0x0435, 0x0444, 0x0433,
    0x0445, 0x0438, 0x0439, 0x043A, 0x043B, 0x043C, 0x043D, 0x043E, 0x043F, 0x044F, 0x0440, 0x0441,
    0x0442, 0x0443, 0x0436, 0x0432, 0x044C, 0x044B, 0x0437, 0x0448, 0x044D, 0x0449, 0x0447, 0x044A,
    0x042E, 0x0410, 0x0411, 0x0426, 0x0414, 0x0415, 0x0424, 0x0413, 0x0425, 0x0418, 0x0419, 0x041A,
    0x041B, 0x041C, 0x041D, 0x041E, 0x041F, 0x042F, 0x0420, 0x0421, 0x0422, 0x0423, 0x0416, 0x0412,
    0x042C, 0x042B, 0x0417, 0x0428, 0x042D, 0x0429, 0x0427, 0x042A,
};
static const uint16_t ppl_cs_macintosh[128] = {
    0x00C4, 0x00C5, 0x00C7, 0x00C9, 0x00D1, 0x00D6, 0x00DC, 0x00E1, 0x00E0, 0x00E2, 0x00E4, 0x00E3,
    0x00E5, 0x00E7, 0x00E9, 0x00E8, 0x00EA, 0x00EB, 0x00ED, 0x00EC, 0x00EE, 0x00EF, 0x00F1, 0x00F3,
    0x00F2, 0x00F4, 0x00F6, 0x00F5, 0x00FA, 0x00F9, 0x00FB, 0x00FC, 0x2020, 0x00B0, 0x00A2, 0x00A3,
    0x00A7, 0x2022, 0x00B6, 0x00DF, 0x00AE, 0x00A9, 0x2122, 0x00B4, 0x00A8, 0x2260, 0x00C6, 0x00D8,
    0x221E, 0x00B1, 0x2264, 0x2265, 0x00A5, 0x00B5, 0x2202, 0x2211, 0x220F, 0x03C0, 0x222B, 0x00AA,
    0x00BA, 0x03A9, 0x00E6, 0x00F8, 0x00BF, 0x00A1, 0x00AC, 0x221A, 0x0192, 0x2248, 0x2206, 0x00AB,
    0x00BB, 0x2026, 0x00A0, 0x00C0, 0x00C3, 0x00D5, 0x0152, 0x0153, 0x2013, 0x2014, 0x201C, 0x201D,
    0x2018, 0x2019, 0x00F7, 0x25CA, 0x00FF, 0x0178, 0x2044, 0x20AC, 0x2039, 0x203A, 0xFB01, 0xFB02,
    0x2021, 0x00B7, 0x201A, 0x201E, 0x2030, 0x00C2, 0x00CA, 0x00C1, 0x00CB, 0x00C8, 0x00CD, 0x00CE,
    0x00CF, 0x00CC, 0x00D3, 0x00D4, 0xF8FF, 0x00D2, 0x00DA, 0x00DB, 0x00D9, 0x0131, 0x02C6, 0x02DC,
    0x00AF, 0x02D8, 0x02D9, 0x02DA, 0x00B8, 0x02DD, 0x02DB, 0x02C7,
};
#define PPL_CS_FIRST 5
static const struct { const char *name; const uint16_t *high; } ppl_cs_tables[] = {
    {"iso-8859-1", ppl_cs_iso_8859_1},
    {"iso-8859-2", ppl_cs_iso_8859_2},
    {"iso-8859-3", ppl_cs_iso_8859_3},
    {"iso-8859-4", ppl_cs_iso_8859_4},
    {"iso-8859-5", ppl_cs_iso_8859_5},
    {"iso-8859-6", ppl_cs_iso_8859_6},
    {"iso-8859-7", ppl_cs_iso_8859_7},
    {"iso-8859-8", ppl_cs_iso_8859_8},
    {"iso-8859-9", ppl_cs_iso_8859_9},
    {"iso-8859-10", ppl_cs_iso_8859_10},
    {"iso-8859-11", ppl_cs_iso_8859_11},
    {"iso-8859-13", ppl_cs_iso_8859_13},
    {"iso-8859-14", ppl_cs_iso_8859_14},
    {"iso-8859-15", ppl_cs_iso_8859_15},
    {"iso-8859-16", ppl_cs_iso_8859_16},
    {"windows-1250", ppl_cs_windows_1250},
    {"windows-1251", ppl_cs_windows_1251},
    {"windows-1252", ppl_cs_windows_1252},
    {"windows-1253", ppl_cs_windows_1253},
    {"windows-1254", ppl_cs_windows_1254},
    {"windows-1255", ppl_cs_windows_1255},
    {"windows-1256", ppl_cs_windows_1256},
    {"windows-1257", ppl_cs_windows_1257},
    {"windows-1258", ppl_cs_windows_1258},
    {"windows-874", ppl_cs_windows_874},
    {"koi8-r", ppl_cs_koi8_r},
    {"koi8-u", ppl_cs_koi8_u},
    {"macintosh", ppl_cs_macintosh},
};

#define PPL_CS_COUNT (PPL_CS_FIRST + (int64_t)(sizeof ppl_cs_tables / sizeof ppl_cs_tables[0]))

static const char *const ppl_cs_fixed[PPL_CS_FIRST] = {"utf-8", "us-ascii", "utf-16", "utf-16le", "utf-16be"};

/* Other names that are in use, written as ppl_cs_key leaves them. */
static const struct { const char *key; const char *name; } ppl_cs_alias[] = {
    {"utf8", "utf-8"}, {"ascii", "us-ascii"}, {"usascii", "us-ascii"}, {"ansix3.41968", "us-ascii"},
    {"utf16", "utf-16"}, {"utf16le", "utf-16le"}, {"utf16be", "utf-16be"},
    {"latin1", "iso-8859-1"}, {"l1", "iso-8859-1"}, {"latin2", "iso-8859-2"}, {"l2", "iso-8859-2"},
    {"latin3", "iso-8859-3"}, {"l3", "iso-8859-3"}, {"latin4", "iso-8859-4"}, {"l4", "iso-8859-4"},
    {"cyrillic", "iso-8859-5"}, {"arabic", "iso-8859-6"}, {"greek", "iso-8859-7"}, {"hebrew", "iso-8859-8"},
    {"latin5", "iso-8859-9"}, {"l5", "iso-8859-9"}, {"latin6", "iso-8859-10"}, {"l6", "iso-8859-10"},
    {"tis620", "iso-8859-11"}, {"latin7", "iso-8859-13"}, {"l7", "iso-8859-13"},
    {"latin8", "iso-8859-14"}, {"l8", "iso-8859-14"}, {"latin9", "iso-8859-15"}, {"l9", "iso-8859-15"},
    {"latin10", "iso-8859-16"}, {"l10", "iso-8859-16"},
    {"koi8r", "koi8-r"}, {"koi8u", "koi8-u"}, {"macroman", "macintosh"}, {"mac", "macintosh"},
    {"dos874", "windows-874"},
};

static const char *ppl_cs_name(int64_t id) {
    return id < PPL_CS_FIRST ? ppl_cs_fixed[id] : ppl_cs_tables[id - PPL_CS_FIRST].name;
}

/* A name without its case, `-`, `_` and spaces, and without a leading
 * `x-` or `cs`: "ISO_8859-9" and "iso8859-9" are one name. */
static int64_t ppl_cs_key(const char *p, int64_t n, char *out, int64_t cap) {
    int64_t k = 0;
    for (int64_t i = 0; i < n; i++) {
        char c = p[i];
        if (c >= 'A' && c <= 'Z') c = (char)(c - 'A' + 'a');
        if (c == '-' || c == '_' || c == ' ') continue;
        if (k + 1 >= cap) return -1;
        out[k++] = c;
    }
    out[k] = 0;
    return k;
}

static int64_t ppl_cs_find(const char *key) {
    char other[40];
    for (int64_t id = 0; id < PPL_CS_COUNT; id++) {
        const char *name = ppl_cs_name(id);
        ppl_cs_key(name, (int64_t)strlen(name), other, sizeof other);
        if (strcmp(key, other) == 0) return id;
    }
    return -1;
}

PPL_UNUSED static int64_t pplx_std_encoding_charset_c(ppl_str name) {
    char key[40], other[40];
    int64_t n = ppl_cs_key(name.p, name.len, key, sizeof key);
    if (n <= 0) return -1;
    int64_t id = ppl_cs_find(key);
    if (id >= 0) return id;
    for (size_t i = 0; i < sizeof ppl_cs_alias / sizeof ppl_cs_alias[0]; i++) {
        if (strcmp(key, ppl_cs_alias[i].key) == 0) {
            ppl_cs_key(ppl_cs_alias[i].name, (int64_t)strlen(ppl_cs_alias[i].name), other, sizeof other);
            return ppl_cs_find(other);
        }
    }
    /* cp1254 and x-cp1254: `cp` before a Windows page. */
    const char *rest = key;
    if (rest[0] == 'x') rest++;
    if (rest[0] == 'c' && rest[1] == 'p' && strlen(rest) < 20) {
        snprintf(other, sizeof other, "windows%s", rest + 2);
        return ppl_cs_find(other);
    }
    return -1;
}

PPL_UNUSED static int64_t pplx_std_encoding_charset_count(void) { return PPL_CS_COUNT; }

PPL_UNUSED static ppl_str pplx_std_encoding_charset_name_c(int64_t id) {
    if (id < 0 || id >= PPL_CS_COUNT) return ppl_cstr("");
    return ppl_cstr(ppl_cs_name(id));
}

PPL_UNUSED static int64_t pplx_std_encoding_bad_at(void) { return ppl_enc_at; }

static ppl_str ppl_enc_fail(ppl_str r, int64_t at) {
    ppl_enc_bad = true;
    ppl_enc_at = at;
    ppl_str_rl(r);
    return ppl_cstr("");
}

/* How many bytes at p (n left) are one well-formed UTF-8 character; 0 when
 * they are not. */
static int64_t ppl_enc_utf8_one(const char *p, int64_t n) {
    int64_t k = ppl_utf8_size((unsigned char)p[0]);
    if (k < 1 || k > n || !ppl_utf8_valid(p, k)) return 0;
    return k;
}

/* Bytes in the charset `id` as text. A byte that is not of the charset
 * ends it, or becomes U+FFFD with `replace`. */
PPL_UNUSED static ppl_str pplx_std_encoding_decode_c(ppl_str s, int64_t id, bool replace) {
    ppl_enc_bad = false;
    ppl_enc_at = 0;
    if (s.len <= 0 || id < 0 || id >= PPL_CS_COUNT) return ppl_cstr("");
    const unsigned char *in = (const unsigned char *)s.p;
    char *o;
    /* One byte gives at most three (a table's character, or U+FFFD); two
     * bytes of UTF-16 at most three as well. */
    ppl_str r = ppl_str_new(s.len * 3 + 3, &o);
    int64_t n = 0;
    if (id == 0) {
        for (int64_t i = 0; i < s.len;) {
            int64_t k = ppl_enc_utf8_one(s.p + i, s.len - i);
            if (k > 0) {
                memcpy(o + n, s.p + i, (size_t)k);
                n += k;
                i += k;
            } else if (replace) {
                n += ppl_utf8_put(0xFFFD, o + n);
                i++;
                /* The rest of one broken character is one mark, not many. */
                while (i < s.len && (in[i] & 0xC0) == 0x80 && ppl_enc_utf8_one(s.p + i, s.len - i) == 0) i++;
            } else {
                return ppl_enc_fail(r, i);
            }
        }
    } else if (id >= 2 && id <= 4) {
        bool little = id == 3;
        int64_t i = 0;
        if (id == 2 && s.len >= 2) {
            /* Its byte order mark says which; without one it is big-endian
             * (RFC 2781, section 4.3). */
            if (in[0] == 0xFF && in[1] == 0xFE) { little = true; i = 2; }
            else if (in[0] == 0xFE && in[1] == 0xFF) { i = 2; }
        }
        while (i < s.len) {
            if (i + 1 >= s.len) {
                if (!replace) return ppl_enc_fail(r, i);
                n += ppl_utf8_put(0xFFFD, o + n);
                break;
            }
            uint32_t c = little ? (uint32_t)(in[i] | (in[i + 1] << 8)) : (uint32_t)((in[i] << 8) | in[i + 1]);
            int64_t used = 2;
            if (c >= 0xD800 && c <= 0xDBFF && i + 3 < s.len) {
                uint32_t d = little ? (uint32_t)(in[i + 2] | (in[i + 3] << 8)) : (uint32_t)((in[i + 2] << 8) | in[i + 3]);
                if (d >= 0xDC00 && d <= 0xDFFF) {
                    c = 0x10000 + ((c - 0xD800) << 10) + (d - 0xDC00);
                    used = 4;
                }
            }
            if (c >= 0xD800 && c <= 0xDFFF) {
                /* Half of a pair, alone. */
                if (!replace) return ppl_enc_fail(r, i);
                c = 0xFFFD;
            }
            n += ppl_utf8_put(c, o + n);
            i += used;
        }
    } else {
        const uint16_t *high = id >= PPL_CS_FIRST ? ppl_cs_tables[id - PPL_CS_FIRST].high : NULL;
        for (int64_t i = 0; i < s.len; i++) {
            unsigned char b = in[i];
            if (b < 0x80) {
                o[n++] = (char)b;
                continue;
            }
            uint32_t c = high ? high[b - 0x80] : 0;
            if (c == 0) {
                if (!replace) return ppl_enc_fail(r, i);
                c = 0xFFFD;
            }
            n += ppl_utf8_put(c, o + n);
        }
    }
    r.len = n;
    return r;
}

/* Text as bytes in the charset `id`. A character that the charset does not
 * have ends it, or becomes `?` with `replace`. */
PPL_UNUSED static ppl_str pplx_std_encoding_encode_c(ppl_str s, int64_t id, bool replace) {
    ppl_enc_bad = false;
    ppl_enc_at = 0;
    if (id < 0 || id >= PPL_CS_COUNT) return ppl_cstr("");
    if (s.len <= 0 && id != 2) return ppl_cstr("");
    char *o;
    /* UTF-16 takes at most two bytes for each byte of UTF-8, and its mark. */
    ppl_str r = ppl_str_new(s.len * 2 + 2, &o);
    int64_t n = 0;
    if (id == 0) {
        memcpy(o, s.p, (size_t)s.len);
        r.len = s.len;
        return r;
    }
    if (id == 2) {
        o[n++] = (char)0xFE;
        o[n++] = (char)0xFF;
    }
    const uint16_t *high = id >= PPL_CS_FIRST ? ppl_cs_tables[id - PPL_CS_FIRST].high : NULL;
    for (int64_t i = 0; i < s.len;) {
        int64_t k;
        uint32_t c = ppl_utf8_get(s.p + i, s.len - i, &k);
        if (id >= 2 && id <= 4) {
            bool little = id == 3;
            uint32_t unit[2];
            int units = 1;
            if (c >= 0x10000) {
                unit[0] = 0xD800 + ((c - 0x10000) >> 10);
                unit[1] = 0xDC00 + ((c - 0x10000) & 0x3FF);
                units = 2;
            } else {
                unit[0] = c;
            }
            for (int u = 0; u < units; u++) {
                o[n++] = (char)(little ? unit[u] & 0xFF : unit[u] >> 8);
                o[n++] = (char)(little ? unit[u] >> 8 : unit[u] & 0xFF);
            }
        } else if (c < 0x80) {
            o[n++] = (char)c;
        } else {
            int found = -1;
            if (high && c < 0x10000) {
                for (int b = 0; b < 128; b++) {
                    if (high[b] == c) { found = b + 0x80; break; }
                }
            }
            if (found < 0) {
                if (!replace) return ppl_enc_fail(r, i);
                found = '?';
            }
            o[n++] = (char)found;
        }
        i += k;
    }
    r.len = n;
    return r;
}

/* ------------------------------------------------------------ std.hash
 *
 * SHA-1 (FIPS 180-4), for protocols that need it, such as the WebSocket
 * handshake, SHA-256 and SHA-512, and the parts of HMAC. */

#define PPL_ROL(x, n) (((x) << (n)) | ((x) >> (32 - (n))))
#define PPL_ROR(x, n) (((x) >> (n)) | ((x) << (32 - (n))))

/* The message padded as both hashes pad it: a 1 bit, zeros, and the length
 * in bits, to a multiple of 64 bytes. */
static unsigned char *ppl_hash_padded(ppl_str s, int64_t *blocks) {
    uint64_t len = (uint64_t)s.len;
    uint64_t total = (len + 9 + 63) / 64 * 64;
    unsigned char *m = calloc(1, total);
    if (!m) ppl_oom();
    if (len) memcpy(m, s.p, len);
    m[len] = 0x80;
    uint64_t bits = len * 8;
    for (int i = 0; i < 8; i++) m[total - 1 - i] = (unsigned char)(bits >> (8 * i));
    *blocks = (int64_t)(total / 64);
    return m;
}

static ppl_str ppl_hash_out(const uint32_t *h, int words) {
    char *o;
    ppl_str r = ppl_str_new(words * 4, &o);
    for (int i = 0; i < words; i++) {
        o[4 * i] = (char)(h[i] >> 24);
        o[4 * i + 1] = (char)(h[i] >> 16);
        o[4 * i + 2] = (char)(h[i] >> 8);
        o[4 * i + 3] = (char)h[i];
    }
    return r;
}

PPL_UNUSED static ppl_str pplx_std_hash_sha1_c(ppl_str s) {
    int64_t blocks;
    unsigned char *m = ppl_hash_padded(s, &blocks);
    uint32_t h[5] = {0x67452301u, 0xEFCDAB89u, 0x98BADCFEu, 0x10325476u, 0xC3D2E1F0u};
    for (int64_t b = 0; b < blocks; b++) {
        uint32_t w[80];
        const unsigned char *p = m + 64 * b;
        for (int i = 0; i < 16; i++) w[i] = (uint32_t)p[4 * i] << 24 | (uint32_t)p[4 * i + 1] << 16 | (uint32_t)p[4 * i + 2] << 8 | p[4 * i + 3];
        for (int i = 16; i < 80; i++) w[i] = PPL_ROL(w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16], 1);
        uint32_t a = h[0], bb = h[1], c = h[2], d = h[3], e = h[4];
        for (int i = 0; i < 80; i++) {
            uint32_t f, k;
            if (i < 20) f = (bb & c) | (~bb & d), k = 0x5A827999u;
            else if (i < 40) f = bb ^ c ^ d, k = 0x6ED9EBA1u;
            else if (i < 60) f = (bb & c) | (bb & d) | (c & d), k = 0x8F1BBCDCu;
            else f = bb ^ c ^ d, k = 0xCA62C1D6u;
            uint32_t t = PPL_ROL(a, 5) + f + e + k + w[i];
            e = d, d = c, c = PPL_ROL(bb, 30), bb = a, a = t;
        }
        h[0] += a, h[1] += bb, h[2] += c, h[3] += d, h[4] += e;
    }
    free(m);
    return ppl_hash_out(h, 5);
}

PPL_UNUSED static ppl_str pplx_std_hash_sha256_c(ppl_str s) {
    static const uint32_t k[64] = {
        0x428a2f98u, 0x71374491u, 0xb5c0fbcfu, 0xe9b5dba5u, 0x3956c25bu, 0x59f111f1u, 0x923f82a4u, 0xab1c5ed5u,
        0xd807aa98u, 0x12835b01u, 0x243185beu, 0x550c7dc3u, 0x72be5d74u, 0x80deb1feu, 0x9bdc06a7u, 0xc19bf174u,
        0xe49b69c1u, 0xefbe4786u, 0x0fc19dc6u, 0x240ca1ccu, 0x2de92c6fu, 0x4a7484aau, 0x5cb0a9dcu, 0x76f988dau,
        0x983e5152u, 0xa831c66du, 0xb00327c8u, 0xbf597fc7u, 0xc6e00bf3u, 0xd5a79147u, 0x06ca6351u, 0x14292967u,
        0x27b70a85u, 0x2e1b2138u, 0x4d2c6dfcu, 0x53380d13u, 0x650a7354u, 0x766a0abbu, 0x81c2c92eu, 0x92722c85u,
        0xa2bfe8a1u, 0xa81a664bu, 0xc24b8b70u, 0xc76c51a3u, 0xd192e819u, 0xd6990624u, 0xf40e3585u, 0x106aa070u,
        0x19a4c116u, 0x1e376c08u, 0x2748774cu, 0x34b0bcb5u, 0x391c0cb3u, 0x4ed8aa4au, 0x5b9cca4fu, 0x682e6ff3u,
        0x748f82eeu, 0x78a5636fu, 0x84c87814u, 0x8cc70208u, 0x90befffau, 0xa4506cebu, 0xbef9a3f7u, 0xc67178f2u};
    int64_t blocks;
    unsigned char *m = ppl_hash_padded(s, &blocks);
    uint32_t h[8] = {0x6a09e667u, 0xbb67ae85u, 0x3c6ef372u, 0xa54ff53au, 0x510e527fu, 0x9b05688cu, 0x1f83d9abu, 0x5be0cd19u};
    for (int64_t b = 0; b < blocks; b++) {
        uint32_t w[64];
        const unsigned char *p = m + 64 * b;
        for (int i = 0; i < 16; i++) w[i] = (uint32_t)p[4 * i] << 24 | (uint32_t)p[4 * i + 1] << 16 | (uint32_t)p[4 * i + 2] << 8 | p[4 * i + 3];
        for (int i = 16; i < 64; i++) {
            uint32_t s0 = PPL_ROR(w[i - 15], 7) ^ PPL_ROR(w[i - 15], 18) ^ (w[i - 15] >> 3);
            uint32_t s1 = PPL_ROR(w[i - 2], 17) ^ PPL_ROR(w[i - 2], 19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16] + s0 + w[i - 7] + s1;
        }
        uint32_t a = h[0], bb = h[1], c = h[2], d = h[3], e = h[4], f = h[5], g = h[6], hh = h[7];
        for (int i = 0; i < 64; i++) {
            uint32_t t1 = hh + (PPL_ROR(e, 6) ^ PPL_ROR(e, 11) ^ PPL_ROR(e, 25)) + ((e & f) ^ (~e & g)) + k[i] + w[i];
            uint32_t t2 = (PPL_ROR(a, 2) ^ PPL_ROR(a, 13) ^ PPL_ROR(a, 22)) + ((a & bb) ^ (a & c) ^ (bb & c));
            hh = g, g = f, f = e, e = d + t1, d = c, c = bb, bb = a, a = t1 + t2;
        }
        h[0] += a, h[1] += bb, h[2] += c, h[3] += d, h[4] += e, h[5] += f, h[6] += g, h[7] += hh;
    }
    free(m);
    return ppl_hash_out(h, 8);
}

PPL_UNUSED static ppl_str pplx_std_hash_sha512_c(ppl_str s) {
    static const uint64_t k[80] = {
        0x428a2f98d728ae22u, 0x7137449123ef65cdu, 0xb5c0fbcfec4d3b2fu, 0xe9b5dba58189dbbcu,
        0x3956c25bf348b538u, 0x59f111f1b605d019u, 0x923f82a4af194f9bu, 0xab1c5ed5da6d8118u,
        0xd807aa98a3030242u, 0x12835b0145706fbeu, 0x243185be4ee4b28cu, 0x550c7dc3d5ffb4e2u,
        0x72be5d74f27b896fu, 0x80deb1fe3b1696b1u, 0x9bdc06a725c71235u, 0xc19bf174cf692694u,
        0xe49b69c19ef14ad2u, 0xefbe4786384f25e3u, 0x0fc19dc68b8cd5b5u, 0x240ca1cc77ac9c65u,
        0x2de92c6f592b0275u, 0x4a7484aa6ea6e483u, 0x5cb0a9dcbd41fbd4u, 0x76f988da831153b5u,
        0x983e5152ee66dfabu, 0xa831c66d2db43210u, 0xb00327c898fb213fu, 0xbf597fc7beef0ee4u,
        0xc6e00bf33da88fc2u, 0xd5a79147930aa725u, 0x06ca6351e003826fu, 0x142929670a0e6e70u,
        0x27b70a8546d22ffcu, 0x2e1b21385c26c926u, 0x4d2c6dfc5ac42aedu, 0x53380d139d95b3dfu,
        0x650a73548baf63deu, 0x766a0abb3c77b2a8u, 0x81c2c92e47edaee6u, 0x92722c851482353bu,
        0xa2bfe8a14cf10364u, 0xa81a664bbc423001u, 0xc24b8b70d0f89791u, 0xc76c51a30654be30u,
        0xd192e819d6ef5218u, 0xd69906245565a910u, 0xf40e35855771202au, 0x106aa07032bbd1b8u,
        0x19a4c116b8d2d0c8u, 0x1e376c085141ab53u, 0x2748774cdf8eeb99u, 0x34b0bcb5e19b48a8u,
        0x391c0cb3c5c95a63u, 0x4ed8aa4ae3418acbu, 0x5b9cca4f7763e373u, 0x682e6ff3d6b2b8a3u,
        0x748f82ee5defb2fcu, 0x78a5636f43172f60u, 0x84c87814a1f0ab72u, 0x8cc702081a6439ecu,
        0x90befffa23631e28u, 0xa4506cebde82bde9u, 0xbef9a3f7b2c67915u, 0xc67178f2e372532bu,
        0xca273eceea26619cu, 0xd186b8c721c0c207u, 0xeada7dd6cde0eb1eu, 0xf57d4f7fee6ed178u,
        0x06f067aa72176fbau, 0x0a637dc5a2c898a6u, 0x113f9804bef90daeu, 0x1b710b35131c471bu,
        0x28db77f523047d84u, 0x32caab7b40c72493u, 0x3c9ebe0a15c9bebcu, 0x431d67c49c100d4cu,
        0x4cc5d4becb3e42b6u, 0x597f299cfc657e2au, 0x5fcb6fab3ad6faecu, 0x6c44198c4a475817u};
    uint64_t h[8] = {0x6a09e667f3bcc908u, 0xbb67ae8584caa73bu, 0x3c6ef372fe94f82bu, 0xa54ff53a5f1d36f1u, 0x510e527fade682d1u, 0x9b05688c2b3e6c1fu, 0x1f83d9abfb41bd6bu, 0x5be0cd19137e2179u};
    uint64_t len = (uint64_t)s.len, total = (len + 17 + 127) / 128 * 128;
    unsigned char *m = calloc(1, total);
    if (!m) ppl_oom();
    if (len) memcpy(m, s.p, len);
    m[len] = 0x80;
    for (int i = 0; i < 8; i++) m[total - 1 - i] = (unsigned char)(len * 8 >> (8 * i));
    m[total - 9] = (unsigned char)(len >> 61);
    for (uint64_t at = 0; at < total; at += 128) {
        uint64_t w[80], v[8];
        for (int i = 0; i < 16; i++) {
            w[i] = 0;
            for (int b = 0; b < 8; b++) w[i] = w[i] << 8 | m[at + (uint64_t)(8 * i + b)];
        }
#define PPL_ROR64(x, n) (((x) >> (n)) | ((x) << (64 - (n))))
        for (int i = 16; i < 80; i++) {
            uint64_t a = w[i - 15], b = w[i - 2];
            w[i] = w[i - 16] + (PPL_ROR64(a, 1) ^ PPL_ROR64(a, 8) ^ a >> 7) + w[i - 7] + (PPL_ROR64(b, 19) ^ PPL_ROR64(b, 61) ^ b >> 6);
        }
        memcpy(v, h, sizeof v);
        for (int i = 0; i < 80; i++) {
            uint64_t e = v[4], a = v[0];
            uint64_t x = v[7] + (PPL_ROR64(e, 14) ^ PPL_ROR64(e, 18) ^ PPL_ROR64(e, 41)) + ((e & v[5]) ^ (~e & v[6])) + k[i] + w[i];
            uint64_t y = (PPL_ROR64(a, 28) ^ PPL_ROR64(a, 34) ^ PPL_ROR64(a, 39)) + ((a & v[1]) ^ (a & v[2]) ^ (v[1] & v[2]));
            memmove(v + 1, v, 7 * sizeof *v);
            v[4] += x;
            v[0] = x + y;
        }
#undef PPL_ROR64
        for (int i = 0; i < 8; i++) h[i] += v[i];
    }
    free(m);
    char *o;
    ppl_str r = ppl_str_new(64, &o);
    for (int i = 0; i < 64; i++) o[i] = (char)(h[i / 8] >> (56 - 8 * (i % 8)));
    return r;
}

/* A key as HMAC mixes it in (RFC 2104): up to `size` bytes, each with `with`. */
PPL_UNUSED static ppl_str pplx_std_hash_pad_c(ppl_str key, int64_t size, int64_t with) {
    char *o;
    ppl_str r = ppl_str_new(size, &o);
    for (int64_t i = 0; i < size; i++) o[i] = (char)((i < key.len ? key.p[i] : 0) ^ with);
    return r;
}

/* Every byte is looked at, so the time does not tell where they differ. */
PPL_UNUSED static bool pplx_std_hash_equal_c(ppl_str a, ppl_str b) {
    if (a.len != b.len) return false;
    volatile unsigned char d = 0;
    for (int64_t i = 0; i < a.len; i++) d |= (unsigned char)(a.p[i] ^ b.p[i]);
    return d == 0;
}

#if !defined(_WIN32) || defined(PPL_W_NET)
/* ------------------------------------------------------------ std.http WebSockets
 *
 * The open WebSockets of std.http's own server and their topics, which
 * every thread of the server reaches. A frame goes out under one lock, so
 * a publish from another socket's thread never cuts into a frame that the
 * socket's own thread is writing. A socket that is not live yet (its
 * handshake has not been answered) gets no publishes. */

typedef struct {
    int fd;
    bool live;
    bool broken;
    int ntopics, cap;
    char **topics;
} ppl_ws_entry;

PPL_STATE ppl_ws_entry *ppl_ws_all;
PPL_STATE int64_t ppl_ws_n;
PPL_STATE int64_t ppl_ws_cap;
#ifdef PPL_THREADS
PPL_STATE pthread_mutex_t ppl_ws_mu PPL_INIT(PTHREAD_MUTEX_INITIALIZER);
#define PPL_WS_LOCK() pthread_mutex_lock(&ppl_ws_mu)
#define PPL_WS_UNLOCK() pthread_mutex_unlock(&ppl_ws_mu)
#else
#define PPL_WS_LOCK() ((void)0)
#define PPL_WS_UNLOCK() ((void)0)
#endif

static ppl_ws_entry *ppl_ws_find(int fd) {
    for (int64_t i = 0; i < ppl_ws_n; i++)
        if (ppl_ws_all[i].fd == fd) return &ppl_ws_all[i];
    return NULL;
}

/* Writes all of `p`, waiting at most 5 seconds each time the socket is
 * full; false when it could not. */
static bool ppl_ws_write(int fd, const char *p, int64_t n) {
    while (n > 0) {
        ssize_t w = send(fd, p, (size_t)n, MSG_NOSIGNAL | MSG_DONTWAIT);
        if (w < 0 && errno == EINTR) continue;
        if (w < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
            struct pollfd pf = {fd, POLLOUT, 0};
            if (poll(&pf, 1, 5000) <= 0) return false;
            continue;
        }
        if (w <= 0) return false;
        p += w;
        n -= w;
    }
    return true;
}

/* Adds a socket; gives how many were open before it, or -1 when `max`
 * were open already and it was not added. */
PPL_UNUSED static int64_t pplx_std_http_ws_open_c(int64_t fd, int64_t max) {
    PPL_WS_LOCK();
    int64_t before = ppl_ws_n;
    if (before >= max) {
        PPL_WS_UNLOCK();
        return -1;
    }
    if (ppl_ws_n == ppl_ws_cap) {
        int64_t cap = ppl_ws_cap ? ppl_ws_cap * 2 : 16;
        ppl_ws_entry *more = realloc(ppl_ws_all, (size_t)cap * sizeof *more);
        if (!more) ppl_oom();
        ppl_ws_all = more;
        ppl_ws_cap = cap;
    }
    ppl_ws_all[ppl_ws_n++] = (ppl_ws_entry){(int)fd, false, false, 0, 0, NULL};
    PPL_WS_UNLOCK();
    return before;
}

PPL_UNUSED static void pplx_std_http_ws_live_c(int64_t fd) {
    PPL_WS_LOCK();
    ppl_ws_entry *e = ppl_ws_find((int)fd);
    if (e) e->live = true;
    PPL_WS_UNLOCK();
}

/* Takes a socket off, with its topics; before its descriptor is closed. */
PPL_UNUSED static void pplx_std_http_ws_shut_c(int64_t fd) {
    PPL_WS_LOCK();
    ppl_ws_entry *e = ppl_ws_find((int)fd);
    if (e) {
        for (int i = 0; i < e->ntopics; i++) free(e->topics[i]);
        free(e->topics);
        *e = ppl_ws_all[--ppl_ws_n];
        if (ppl_ws_n == 0) {
            free(ppl_ws_all);
            ppl_ws_all = NULL;
            ppl_ws_cap = 0;
        }
    }
    PPL_WS_UNLOCK();
}

/* Sends the bytes of a frame to one socket; false when it could not. */
PPL_UNUSED static bool pplx_std_http_ws_send_c(int64_t fd, ppl_str frame) {
    PPL_WS_LOCK();
    ppl_ws_entry *e = ppl_ws_find((int)fd);
    bool ok = e && !e->broken && ppl_ws_write((int)fd, frame.p, frame.len);
    if (e && !ok) e->broken = true;
    PPL_WS_UNLOCK();
    return ok;
}

static int ppl_ws_topic_at(ppl_ws_entry *e, ppl_str topic) {
    for (int i = 0; i < e->ntopics; i++)
        if ((int64_t)strlen(e->topics[i]) == topic.len && memcmp(e->topics[i], topic.p, (size_t)topic.len) == 0) return i;
    return -1;
}

PPL_UNUSED static void pplx_std_http_ws_subscribe_c(int64_t fd, ppl_str topic) {
    PPL_WS_LOCK();
    ppl_ws_entry *e = ppl_ws_find((int)fd);
    if (e && ppl_ws_topic_at(e, topic) < 0 && !memchr(topic.p, 0, (size_t)topic.len)) {
        if (e->ntopics == e->cap) {
            int cap = e->cap ? e->cap * 2 : 4;
            char **more = realloc(e->topics, (size_t)cap * sizeof *more);
            if (!more) ppl_oom();
            e->topics = more;
            e->cap = cap;
        }
        char *t = malloc((size_t)topic.len + 1);
        if (!t) ppl_oom();
        memcpy(t, topic.p, (size_t)topic.len);
        t[topic.len] = 0;
        e->topics[e->ntopics++] = t;
    }
    PPL_WS_UNLOCK();
}

PPL_UNUSED static void pplx_std_http_ws_unsubscribe_c(int64_t fd, ppl_str topic) {
    PPL_WS_LOCK();
    ppl_ws_entry *e = ppl_ws_find((int)fd);
    int at = e ? ppl_ws_topic_at(e, topic) : -1;
    if (at >= 0) {
        free(e->topics[at]);
        e->topics[at] = e->topics[--e->ntopics];
    }
    PPL_WS_UNLOCK();
}

/* Sends the bytes of a frame to every live socket of a topic; gives how
 * many it reached. */
PPL_UNUSED static int64_t pplx_std_http_ws_publish_c(ppl_str topic, ppl_str frame) {
    int64_t sent = 0;
    PPL_WS_LOCK();
    for (int64_t i = 0; i < ppl_ws_n; i++) {
        ppl_ws_entry *e = &ppl_ws_all[i];
        if (!e->live || e->broken || ppl_ws_topic_at(e, topic) < 0) continue;
        if (ppl_ws_write(e->fd, frame.p, frame.len)) sent++;
        else e->broken = true;
    }
    PPL_WS_UNLOCK();
    return sent;
}

/* ------------------------------------------------------------ site libraries
 *
 * The C half of std.http's code for a site library (ppl_site.h): reading a
 * ppl_req, calling the host back through a ppl_resp, and the state of a
 * page while it runs. A request and a response cross as addresses held in
 * `int`; only the code that the compiler writes for `--site` passes them,
 * and `@hosting_refused` keeps site code from calling these. */

#define PPL_SITE_REQ(a) ((const ppl_req *)(intptr_t)(a))
#define PPL_SITE_RESP(a) ((const ppl_resp *)(intptr_t)(a))
/* Whether a struct of `size` bytes, as the host knows it, has `field`. */
#define PPL_SITE_HAS(p, type, field) ((size_t)(p)->size >= offsetof(type, field) + sizeof((p)->field))

/* The host of this library, from ppl_site_init. */
PPL_STATE const ppl_host *ppl_site_host;

static ppl_str ppl_site_copy(const char *p, size_t n) {
    char *out;
    ppl_str s = ppl_str_new((int64_t)n, &out);
    if (n) memcpy(out, p, n);
    return s;
}

/* Text field `which` of a request, in the order of ppl_req. */
/* Boundary version 2: requests as light threads of this runtime
 * (ppl_site.h, ppl_light_api). */
#if defined(PPL_LIGHT) && defined(PPL_LIB)
typedef struct {
    void (*handle)(const ppl_req *, const ppl_resp *);
    const ppl_req *req;
    const ppl_resp *resp;
    void (*done)(void *, int32_t);
    void *ctx;
    int32_t spent;
} ppl_site_job;

static void ppl_site_job_run(void *p) {
    ppl_site_job *j = p;
    j->handle(j->req, j->resp);
    /* 2: ended at a safe point past its deadline, which is no panic. */
    j->spent = ppl_lt_cur->cancelled == 1 ? 2 : (ppl_thread_spent ? 1 : 0);
}

static void ppl_site_job_done(void *p) {
    ppl_site_job j = *(ppl_site_job *)p;
    free(p);
    j.done(j.ctx, j.spent);
}

static int32_t ppl_site_light_start(int32_t carriers, int64_t stack, int64_t slice_ns) {
    if (stack >= 16384) ppl_lt_stack_len = (stack + 4095) / 4096 * 4096;
    if (slice_ns > 0) __atomic_store_n(&ppl_lt_slice_ns, slice_ns, __ATOMIC_RELAXED);
    ppl_light_start(carriers, carriers);
    return ppl_ncarriers;
}

static int32_t ppl_site_light_post(void (*handle)(const ppl_req *, const ppl_resp *), const ppl_req *req, const ppl_resp *resp,
                                   void (*done)(void *, int32_t), void *ctx, int64_t tag) {
    ppl_site_job *j = malloc(sizeof *j);
    if (!j) return -1;
    *j = (ppl_site_job){handle, req, resp, done, ctx, 0};
    ppl_lt *lt = ppl_lt_make(ppl_site_job_run, j, ppl_site_job_done, j, true);
    if (!lt) {
        free(j);
        return -1;
    }
    /* It is in no PPL code until the entry point takes it in. */
    lt->tls.inside = 0;
    lt->deadline = req->size >= offsetof(ppl_req, deadline) + sizeof req->deadline && req->deadline > 0 ? req->deadline : 0;
    lt->tag = tag;
    lt->user = ctx;
    ppl_lt_ready(lt);
    return 0;
}

static int32_t ppl_site_light_wait(int32_t fd, int32_t events, int32_t ms) {
    struct pollfd p = {fd, (short)events, 0};
    return ppl_lt_poll(&p, 1, ms);
}

static void *ppl_site_light_current(void) {
    ppl_lt *lt = ppl_lt_cur;
    return lt ? lt->user : NULL;
}

static void ppl_site_light_on_overrun(void (*fn)(int64_t)) { ppl_lt_on_overrun = fn; }

static int32_t ppl_site_light_watch(int32_t fd, void (*fn)(void *), void *ctx) { return ppl_lt_watch(fd, fn, ctx) ? 0 : -1; }
#endif

PPL_UNUSED static int64_t pplx_std_http_site_light_c(int64_t a) {
#if defined(PPL_LIGHT) && defined(PPL_LIB)
    ppl_light_api *api = (ppl_light_api *)(intptr_t)a;
    if (!api || api->size < sizeof *api) return 0;
    api->start = ppl_site_light_start;
    api->post = ppl_site_light_post;
    api->wait_fd = ppl_site_light_wait;
    api->current = ppl_site_light_current;
    api->on_overrun = ppl_site_light_on_overrun;
    api->watch = ppl_site_light_watch;
    return 1;
#else
    (void)a;
    return 0;
#endif
}

PPL_UNUSED static ppl_str pplx_std_http_site_text_c(int64_t a, int64_t which) {
    const ppl_req *r = PPL_SITE_REQ(a);
    const ppl_site_text *t = NULL;
    switch (which) {
    case 0: t = &r->method; break;
    case 1: t = &r->target; break;
    case 2: t = &r->path; break;
    case 3: t = &r->query; break;
    case 4: t = &r->version; break;
    case 5: t = &r->scheme; break;
    case 6: t = &r->remote_address; break;
    case 7: t = &r->local_address; break;
    case 8: if (PPL_SITE_HAS(r, ppl_req, ws_id)) t = &r->ws_id; break;
    }
    if (!t || !t->ptr) return ppl_site_copy("", 0);
    return ppl_site_copy(t->ptr, t->len);
}

/* Number field `which` of a request. */
PPL_UNUSED static int64_t pplx_std_http_site_number_c(int64_t a, int64_t which) {
    const ppl_req *r = PPL_SITE_REQ(a);
    switch (which) {
    case 0: return r->kind;
    case 1: return r->remote_port;
    case 2: return r->local_port;
    case 3: return (int64_t)r->header_count;
    case 4: return r->body_fd;
    case 5: return r->body_fd_length;
    case 6: return r->deadline;
    case 7: return PPL_SITE_HAS(r, ppl_req, ws_data_count) ? (int64_t)r->ws_data_count : 0;
    case 8: return PPL_SITE_HAS(r, ppl_req, ws_text) ? r->ws_text : 0;
    case 9: return PPL_SITE_HAS(r, ppl_req, ws_code) ? r->ws_code : 1006;
    case 10: return PPL_SITE_HAS(r, ppl_req, ws_opened) ? r->ws_opened : 0;
    case 11: return (int64_t)r->body_length;
    }
    return 0;
}

/* Header `i`'s name (`value` false) or value; the same for the socket's
 * data with `data`. */
PPL_UNUSED static ppl_str pplx_std_http_site_field_c(int64_t a, int64_t i, bool data, bool value) {
    const ppl_req *r = PPL_SITE_REQ(a);
    const ppl_site_field *all = data ? r->ws_data : r->headers;
    size_t n = data ? r->ws_data_count : r->header_count;
    if (!all || i < 0 || (size_t)i >= n) return ppl_site_copy("", 0);
    const ppl_site_text *t = value ? &all[i].value : &all[i].name;
    return ppl_site_copy(t->ptr ? t->ptr : "", t->ptr ? t->len : 0);
}

PPL_UNUSED static ppl_str pplx_std_http_site_body_c(int64_t a) {
    const ppl_req *r = PPL_SITE_REQ(a);
    if (!r->body) return ppl_site_copy("", 0);
    return ppl_site_copy((const char *)r->body, r->body_length);
}

PPL_UNUSED static ppl_str pplx_std_http_site_message_c(int64_t a) {
    const ppl_req *r = PPL_SITE_REQ(a);
    if (!PPL_SITE_HAS(r, ppl_req, ws_message_length) || !r->ws_message) return ppl_site_copy("", 0);
    return ppl_site_copy((const char *)r->ws_message, r->ws_message_length);
}

PPL_UNUSED static void pplx_std_http_site_status_c(int64_t a, int64_t status) {
    const ppl_resp *r = PPL_SITE_RESP(a);
    if (r->status) r->status(r->ctx, (int32_t)status);
}

PPL_UNUSED static void pplx_std_http_site_header_c(int64_t a, ppl_str name, ppl_str value) {
    const ppl_resp *r = PPL_SITE_RESP(a);
    if (r->header) r->header(r->ctx, name.p, (size_t)name.len, value.p, (size_t)value.len);
}

PPL_UNUSED static bool pplx_std_http_site_write_c(int64_t a, ppl_str data) {
    const ppl_resp *r = PPL_SITE_RESP(a);
    if (!r->write) return false;
    return data.len == 0 || r->write(r->ctx, (const uint8_t *)data.p, (size_t)data.len) == 0;
}

PPL_UNUSED static bool pplx_std_http_site_flush_c(int64_t a) {
    const ppl_resp *r = PPL_SITE_RESP(a);
    return r->flush && r->flush(r->ctx) == 0;
}

/* Hands an open file to the host, which closes it; false when the host
 * cannot take it, and then it is closed here. */
PPL_UNUSED static bool pplx_std_http_site_file_c(int64_t a, int64_t fd, int64_t offset, int64_t length) {
    const ppl_resp *r = PPL_SITE_RESP(a);
    int copy = fcntl((int)fd, F_DUPFD_CLOEXEC, 0);
    if (copy < 0) return false;
    if (!r->file || r->file(r->ctx, copy, offset, length) != 0) {
        close(copy);
        return false;
    }
    return true;
}

PPL_UNUSED static bool pplx_std_http_site_ws_c(int64_t a, int64_t action, ppl_str x, ppl_str y) {
    const ppl_resp *r = PPL_SITE_RESP(a);
    if (!PPL_SITE_HAS(r, ppl_resp, ws) || !r->ws) return false;
    return r->ws(r->ctx, (int32_t)action, x.p, (size_t)x.len, (const uint8_t *)y.p, (size_t)y.len) == 0;
}

/* The host's settings: 0 the log's descriptor, 1 its line, 2 its day. */
PPL_UNUSED static int64_t pplx_std_http_site_host_c(int64_t a, int64_t which) {
    const ppl_host *h = (const ppl_host *)(intptr_t)a;
    if (!h) return which == 0 ? -1 : 0;
    ppl_site_host = h;
    switch (which) {
    case 0: return h->log_fd;
    case 1: return h->log_line;
    case 2: return h->log_day;
    }
    return 0;
}

/* The most bytes a page may hold before http.flush. */
PPL_UNUSED static int64_t pplx_std_http_site_page_buffer_c(void) {
    const ppl_host *h = ppl_site_host;
    if (h && PPL_SITE_HAS(h, ppl_host, page_buffer) && h->page_buffer > 0) return h->page_buffer;
    return 8 << 20;
}

/* Whether this program is a site library whose host takes the messages
 * of http.publish; then -1 when it did not, or how many it reached. */
PPL_UNUSED static bool pplx_std_http_site_hosted_c(void) {
    return ppl_site_host != NULL;
}

PPL_UNUSED static int64_t pplx_std_http_site_publish_c(ppl_str topic, ppl_str data, bool binary) {
    const ppl_host *h = ppl_site_host;
    if (!h || !PPL_SITE_HAS(h, ppl_host, publish) || !h->publish) return -1;
    return h->publish(h->ctx, topic.p, (size_t)topic.len, (const uint8_t *)data.p, (size_t)data.len, binary);
}

/* mail.send: what the host says about its mail, as JSON; "" without it. */
PPL_UNUSED static ppl_str pplx_std_mail_site_mail_c(void) {
    const ppl_host *h = ppl_site_host;
    const char *s = h && PPL_SITE_HAS(h, ppl_host, mail) && h->mail ? h->mail : "";
    return ppl_site_copy(s, strlen(s));
}

/* http.forget: the host lets the answers go that it kept for a path. */
PPL_UNUSED static void pplx_std_http_site_forget_c(ppl_str path) {
    const ppl_host *h = ppl_site_host;
    if (h && PPL_SITE_HAS(h, ppl_host, forget) && h->forget) h->forget(h->ctx, path.p, (size_t)path.len);
}

/* http.limiter: the host counts, so that every request and process of the
 * site has the same numbers. -1 for a host that does not. */
PPL_UNUSED static int64_t pplx_std_http_site_limit_c(ppl_str key, int64_t each, int64_t burst, int64_t what) {
    const ppl_host *h = ppl_site_host;
    if (!h || !PPL_SITE_HAS(h, ppl_host, limit) || !h->limit) return -1;
    return h->limit(h->ctx, key.p, (size_t)key.len, each, burst, (int32_t)what);
}

/* A descriptor of its own for a file the host passed, which the caller
 * closes; -1 when there is none. The position is the file's, the same for
 * every descriptor, so each reader begins at the start again. */
PPL_UNUSED static int64_t pplx_std_http_site_reopen_c(int64_t fd) {
    int own = fcntl((int)fd, F_DUPFD_CLOEXEC, 0);
    if (own >= 0) (void)lseek(own, 0, SEEK_SET);
    return own;
}

/* The host's response this thread answers, for a page's http.flush. */
#define ppl_site_cur (ppl_stdl()->site_cur)
PPL_UNUSED static int64_t pplx_std_http_site_current_c(void) { return ppl_site_cur; }
PPL_UNUSED static void pplx_std_http_site_set_current_c(int64_t resp) { ppl_site_cur = resp; }

/* ppl_site_info's text, kept for the life of the library. */
PPL_UNUSED static char *pplx_std_http_entry_keep_info(ppl_str json) {
    static char *kept;
#ifdef PPL_THREADS
    static pthread_mutex_t mu = PTHREAD_MUTEX_INITIALIZER;
    pthread_mutex_lock(&mu);
#endif
    if (!kept) {
        char *p = malloc((size_t)json.len + 1);
        if (!p) ppl_oom();
        memcpy(p, json.p, (size_t)json.len);
        p[json.len] = 0;
        kept = p;
    }
#ifdef PPL_THREADS
    pthread_mutex_unlock(&mu);
#endif
    return kept;
}

/* ------------------------------------------------------------ pages
 *
 * A page (`kind = pages`) runs on one thread from start to end, so what it
 * set is kept per thread: the status, the headers, what `echo` wrote
 * (ppl_echo looks at ppl_page_on), and the request's values that GET,
 * POST, HEADER, COOKIE and SERVER give. */

typedef struct {
    ppl_str name, value;
} ppl_page_pair;

typedef struct {
    ppl_page_pair *all;
    int64_t n, cap;
} ppl_page_list;

/* 0 GET, 1 POST, 2 HEADER, 3 COOKIE, 4 SERVER, 5 headers to send, 6 the
 * whole request as JSON */
#define PPL_PAGE_LISTS 7
#define ppl_page_lists ((ppl_page_list *)(void *)ppl_stdl()->page_lists)
_Static_assert(PPL_PAGE_LISTS == 7 && sizeof(ppl_page_list) == sizeof(((ppl_std_local *)0)->page_lists[0]), "ppl_std_local.page_lists");
#define ppl_page_status_code (ppl_stdl()->page_status_code)
#define ppl_page_resp (ppl_stdl()->page_resp)
#define ppl_page_streaming (ppl_stdl()->page_streaming)

static void ppl_page_clear(int which) {
    ppl_page_list *l = &ppl_page_lists[which];
    for (int64_t i = 0; i < l->n; i++) {
        ppl_str_rl(l->all[i].name);
        ppl_str_rl(l->all[i].value);
    }
    free(l->all);
    *l = (ppl_page_list){NULL, 0, 0};
}

/* Starts or ends a page on this thread; `resp` is the host's response, or
 * 0 for std.http's own server. */
static bool ppl_page_sink(int64_t to, const char *p, int64_t n) {
    const ppl_resp *r = PPL_SITE_RESP(to);
    return r->write && r->write(r->ctx, (const uint8_t *)p, (size_t)n) == 0;
}

PPL_UNUSED static void pplx_std_http_page_begin_c(int64_t resp) {
    ppl_echo_sink = ppl_page_sink;
    for (int i = 0; i < PPL_PAGE_LISTS; i++) ppl_page_clear(i);
    ppl_page_status_code = 200;
    ppl_page_resp = resp;
    ppl_page_streaming = false;
    ppl_echo_capture(true);
}

PPL_UNUSED static void pplx_std_http_page_end_c(void) {
    for (int i = 0; i < PPL_PAGE_LISTS; i++) ppl_page_clear(i);
    ppl_page_resp = 0;
    ppl_page_streaming = false;
    ppl_echo_capture(false);
}

PPL_UNUSED static bool pplx_std_http_page_running_c(void) { return ppl_echo_capturing(); }

PPL_UNUSED static void pplx_std_http_page_add_c(int64_t which, ppl_str name, ppl_str value) {
    ppl_page_list *l = &ppl_page_lists[which];
    if (l->n == l->cap) {
        int64_t cap = l->cap ? l->cap * 2 : 8;
        ppl_page_pair *more = realloc(l->all, (size_t)cap * sizeof *more);
        if (!more) ppl_oom();
        l->all = more;
        l->cap = cap;
    }
    l->all[l->n++] = (ppl_page_pair){ppl_site_copy(name.p, (size_t)name.len), ppl_site_copy(value.p, (size_t)value.len)};
}

PPL_UNUSED static int64_t pplx_std_http_page_count_c(int64_t which) { return ppl_page_lists[which].n; }

PPL_UNUSED static ppl_str pplx_std_http_page_item_c(int64_t which, int64_t i, bool value) {
    ppl_page_list *l = &ppl_page_lists[which];
    if (i < 0 || i >= l->n) return ppl_site_copy("", 0);
    return ppl_str_rt(value ? l->all[i].value : l->all[i].name);
}

PPL_UNUSED static void pplx_std_http_page_set_status_c(int64_t status) { ppl_page_status_code = status; }
PPL_UNUSED static int64_t pplx_std_http_page_status_c(void) { return ppl_page_status_code; }
PPL_UNUSED static bool pplx_std_http_page_streaming_c(void) { return ppl_page_streaming; }
PPL_UNUSED static int64_t pplx_std_http_page_resp_c(void) { return ppl_page_resp; }

/* What echo wrote since the last call. */
PPL_UNUSED static ppl_str pplx_std_http_page_take_c(void) { return ppl_echo_take(); }

PPL_UNUSED static int64_t pplx_std_http_page_held_c(void) { return ppl_echo_held(); }

/* After http.flush: echo goes straight to the host. */
PPL_UNUSED static void pplx_std_http_page_stream_c(void) {
    ppl_page_streaming = true;
    ppl_echo_direct(ppl_page_resp);
}
#ifdef _WIN32
/* Its names back, for the C headers that a program reads itself. */
#include "ppl_win_net.h"
#undef pollfd
#endif
#endif /* std.net */
