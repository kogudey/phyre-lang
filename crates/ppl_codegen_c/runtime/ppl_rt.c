/* The PPL runtime for the C target: strings, printing, checked integer
 * arithmetic, panics, errors and collections. pplc puts this text at the top of every
 * generated C file, so a program is one translation unit.
 *
 * It needs GCC or Clang (statement expressions, __builtin_*_overflow).
 *
 * Memory (section 12, the `rc` manager): strings, error values, arrays,
 * maps, sets, objects and closures live in counted blocks. A count is the
 * number of places that hold the block: variables, fields, elements and
 * the values a function hands back. When it reaches zero the block lets
 * go of what it holds and is freed. Objects that can reach themselves are
 * also checked for dead cycles. Resources are never counted. */

#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <inttypes.h>
#include <errno.h>
#include <float.h>
#include <dirent.h>
#include <sys/stat.h>
#include <unistd.h>
#include <time.h>
#include <pwd.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <sys/wait.h>
#include <sys/resource.h>

/* Threads (section 11): a program that uses them is compiled with
 * PPL_THREADS defined. Counts then change with atomic operations, so two
 * threads that hold the same block can let go of it at the same time
 * (section 12.6). Without threads they are plain increments. */
#ifdef PPL_THREADS
#include <pthread.h>
#define PPL_INC(x) __atomic_add_fetch(&(x), 1, __ATOMIC_RELAXED)
#define PPL_DEC(x) __atomic_sub_fetch(&(x), 1, __ATOMIC_ACQ_REL)
#define PPL_GET(x) __atomic_load_n(&(x), __ATOMIC_ACQUIRE)
#else
#define PPL_INC(x) (++(x))
#define PPL_DEC(x) (--(x))
#define PPL_GET(x) (x)
#endif

/* The count at the start of a counted block. */
typedef struct { int64_t rc; } ppl_rc;

/* A string: its bytes and, when they live in a counted block, that block.
 * Literals and other permanent text have no block. A part of a string
 * (a character, a slice) shares the whole string's block. */
typedef struct { const char *p; int64_t len; ppl_rc *h; } ppl_str;

/* A string's counted block: the count, how many bytes of text the block
 * has room for, then the text. `+=` adds to a string in its own block
 * when nothing else holds the block and there is room. */
typedef struct { ppl_rc rc; int64_t cap; } ppl_sblk;

#define PPL_NORETURN __attribute__((noreturn))
#define PPL_UNUSED __attribute__((unused))
/* A part of a long function, which must not be put back into it. */
#define PPL_APART __attribute__((noinline, unused))

/* State shared by the whole program. When the program is split into one
 * C file per module, the header defines PPL_STATE as `extern`, and as
 * nothing in the file with `main`. */
#ifndef PPL_STATE
#define PPL_STATE static
#endif
/* An initializer for shared state, given only where it is defined. */
#ifndef PPL_INIT
#define PPL_INIT(x) = x
#endif

/* The source file names, set at the start of main. A source position is
 * an int64_t: the file's number in the top 32 bits, the line below. */
PPL_STATE const char *const *ppl_files;
#define PPL_POS_FILE(pos) (ppl_files ? ppl_files[(pos) >> 32] : "")
#define PPL_POS_LINE(pos) ((pos) & INT64_C(0xffffffff))

/* pplc test (section 19.8): the report that tests write their results
 * to, or NULL in a normal build. */
PPL_STATE FILE *ppl_test_report;
PPL_STATE int64_t ppl_test_id;
static void ppl_test_rec(const char *kind, ppl_str file, int64_t line, const char *what, ppl_str msg);
static void ppl_test_cleanup(void);

/* ------------------------------------------------------------ panics */

PPL_NORETURN static void ppl_panic_at(int64_t line, const char *what, ppl_str msg) {
    fflush(stdout);
    if (!ppl_test_report) {
        fprintf(stderr, "panic: %s%.*s\n", what, (int)msg.len, msg.p);
        /* 0 stands for a place that is not known. */
        if (line)
            fprintf(stderr, "  at %s:%" PRId64 "\n", PPL_POS_FILE(line), PPL_POS_LINE(line));
    } else {
        /* A panic fails the test it happened in (section 19.8). */
        const char *f = PPL_POS_FILE(line);
        char head[256];
        snprintf(head, sizeof head, "panic: %s", what);
        ppl_test_rec("fail", (ppl_str){f, (int64_t)strlen(f)}, PPL_POS_LINE(line), head, msg);
        ppl_test_cleanup();
    }
    exit(101);
}

PPL_NORETURN static void ppl_panic_c(int64_t line, const char *msg) {
    ppl_panic_at(line, msg, (ppl_str){"", 0});
}

PPL_NORETURN PPL_UNUSED static void ppl_unreachable(void) {
    ppl_panic_c(0, "internal error: a union held a member its type does not allow");
}

/* Arithmetic on two arrays of different lengths (Numeric work, B3). */
PPL_NORETURN PPL_UNUSED static void ppl_vec_lens_fail(int64_t a, int64_t b, int64_t line) {
    char buf[96];
    snprintf(buf, sizeof buf, "arrays of different lengths: %" PRId64 " and %" PRId64, a, b);
    ppl_panic_c(line, buf);
}

/* `min()` or `max()` of an empty array. */
PPL_NORETURN PPL_UNUSED static void ppl_vec_empty_fail(const char *what, int64_t line) {
    char buf[64];
    snprintf(buf, sizeof buf, "%s() of an empty array", what);
    ppl_panic_c(line, buf);
}

/* ------------------------------------------------------------ a full stack
 *
 * Calls that go too deep use up the thread's stack, and the system then
 * sends SIGSEGV. The handler runs on a small stack of its own and ends the
 * program as a panic does. It may have interrupted any code, so it takes no
 * lock that could be held and allocates nothing. Where the calls were made
 * is not known. Any other SIGSEGV ends the program as it always did. */

#define PPL_ALT_STACK 65536
/* Where the stack of this thread starts, and how large it may get; 0 when
 * it has no limit or is not watched. */
PPL_STATE _Thread_local char *ppl_stack_top;
PPL_STATE _Thread_local size_t ppl_stack_size;
PPL_STATE _Thread_local void *ppl_stack_alt;

static void ppl_stack_hit(int sig, siginfo_t *info, void *context) {
    (void)context;
    /* A second fault, here or after the return, ends the program. */
    signal(sig, SIG_DFL);
    if (info->si_code <= 0) {
        /* Sent by a program, so the return would not bring it again. */
        raise(sig);
        return;
    }
    uintptr_t at = (uintptr_t)info->si_addr, top = (uintptr_t)ppl_stack_top;
    uintptr_t slack = (uintptr_t)1 << 20;
    /* The arguments and the environment are in the main thread's stack
     * too, up to a quarter of it, above the first address we know. */
    uintptr_t least = ppl_stack_size > 2 * slack ? ppl_stack_size - slack : ppl_stack_size / 2;
    if (!ppl_stack_size || at >= top || top - at < least || top - at > ppl_stack_size + ppl_stack_size / 4 + slack) return;
    static const char what[] = "panic: stack overflow: the calls are nested too deeply, or never end\n";
    if (ftrylockfile(stdout) == 0) {
        fflush(stdout);
        funlockfile(stdout);
    }
    if (ppl_test_report) {
        char rec[200];
        int n = snprintf(rec, sizeof rec, "fail %" PRId64 " %d\n\n%s", ppl_test_id, (int)sizeof what - 1, what);
        /* The text ends in a newline; the record needs one after it. */
        if (n > 0) (void)!write(fileno(ppl_test_report), rec, (size_t)n);
        alarm(5);
        ppl_test_cleanup();
    } else {
        (void)!write(2, what, sizeof what - 1);
    }
    _exit(101);
}

/* Gives this thread a stack for the handler. `size` is how large the
 * thread's own stack may get. */
PPL_UNUSED static void ppl_stack_watch(char *top, size_t size) {
    stack_t old;
    /* A memory checker may have given the thread one for its own handler. */
    if (sigaltstack(NULL, &old) != 0 || !(old.ss_flags & SS_DISABLE)) return;
    void *alt = malloc(PPL_ALT_STACK);
    if (!alt) return;
    stack_t st = {.ss_sp = alt, .ss_size = PPL_ALT_STACK};
    if (sigaltstack(&st, NULL) != 0) {
        free(alt);
        return;
    }
    ppl_stack_alt = alt;
    ppl_stack_top = top;
    ppl_stack_size = size;
}

PPL_UNUSED static void ppl_stack_unwatch(void) {
    if (!ppl_stack_alt) return;
    stack_t st = {.ss_flags = SS_DISABLE};
    sigaltstack(&st, NULL);
    free(ppl_stack_alt);
    ppl_stack_alt = NULL;
    ppl_stack_size = 0;
}

/* Called once, at the start of main. A handler that is there already, such
 * as that of a memory checker, stays. */
PPL_UNUSED static void ppl_stack_start(void) {
    char here;
    struct rlimit lim;
    struct sigaction act = {0}, now;
    bool limited = getrlimit(RLIMIT_STACK, &lim) == 0 && lim.rlim_cur != RLIM_INFINITY;
    ppl_stack_watch(&here, limited ? (size_t)lim.rlim_cur : 0);
    act.sa_sigaction = ppl_stack_hit;
    act.sa_flags = SA_SIGINFO | SA_ONSTACK;
    sigemptyset(&act.sa_mask);
    static const int sigs[] = {SIGSEGV, SIGBUS};
    for (int i = 0; i < 2; i++)
        if (sigaction(sigs[i], NULL, &now) == 0 && !(now.sa_flags & SA_SIGINFO) && now.sa_handler == SIG_DFL)
            sigaction(sigs[i], &act, NULL);
}

/* ------------------------------------------------------------ memory */

/* Blocks allocated and not yet freed, for the leak check. */
PPL_STATE int64_t ppl_live;

PPL_NORETURN static void ppl_oom(void) {
    fflush(stdout);
    fprintf(stderr, "panic: out of memory\n");
    exit(101);
}

static void *ppl_alloc(size_t n) {
    void *p = malloc(n ? n : 1);
    if (!p) ppl_oom();
    PPL_INC(ppl_live);
    return p;
}

static void *ppl_realloc(void *p, size_t n) {
    void *q = realloc(p, n ? n : 1);
    if (!q) ppl_oom();
    if (!p) PPL_INC(ppl_live);
    return q;
}

static void ppl_free(void *p) {
    if (p) {
        PPL_DEC(ppl_live);
        free(p);
    }
}

/* Blocks whose last holder is gone wait here to be freed when a block like
 * them can hold them: closures, and arrays, maps and sets of a type that
 * can hold itself. Freeing a long chain of them then does not
 * recurse once per block. `free` lets go of what the block holds, then
 * frees it. */
typedef struct { void (*free)(void *block); void *block; } ppl_waiting;
PPL_STATE _Thread_local ppl_waiting *ppl_wfree;
PPL_STATE _Thread_local int64_t ppl_nwfree, ppl_cwfree;
PPL_STATE _Thread_local bool ppl_wfreeing;

/* Frees the blocks that wait, down to the first `base`. */
static void ppl_free_waiting(int64_t base) {
    bool was = ppl_wfreeing;
    ppl_wfreeing = true;
    while (ppl_nwfree > base) {
        ppl_waiting w = ppl_wfree[--ppl_nwfree];
        w.free(w.block);
    }
    ppl_wfreeing = was;
}

PPL_UNUSED static void ppl_free_deep(void (*free_block)(void *), void *block) {
    if (ppl_nwfree == ppl_cwfree) {
        ppl_cwfree = ppl_cwfree ? ppl_cwfree * 2 : 64;
        ppl_wfree = realloc(ppl_wfree, (size_t)ppl_cwfree * sizeof *ppl_wfree);
        if (!ppl_wfree) ppl_oom();
    }
    ppl_wfree[ppl_nwfree++] = (ppl_waiting){free_block, block};
    if (!ppl_wfreeing) ppl_free_waiting(0);
}

/* ------------------------------------------------------------ integers
 * Each operation panics on overflow (section 5.4), on division by zero and
 * on a shift by a negative amount or by the bit width or more (5.7). */

#define PPL_INT_OPS(S, T, MIN, BITS, SIGNED)                                              \
    PPL_UNUSED static T ppl_add_##S(T a, T b, int64_t line) {                             \
        T r; if (__builtin_add_overflow(a, b, &r)) ppl_panic_c(line, "integer overflow in +"); return r; } \
    PPL_UNUSED static T ppl_sub_##S(T a, T b, int64_t line) {                             \
        T r; if (__builtin_sub_overflow(a, b, &r)) ppl_panic_c(line, "integer overflow in -"); return r; } \
    PPL_UNUSED static T ppl_mul_##S(T a, T b, int64_t line) {                             \
        T r; if (__builtin_mul_overflow(a, b, &r)) ppl_panic_c(line, "integer overflow in *"); return r; } \
    PPL_UNUSED static T ppl_div_##S(T a, T b, int64_t line) {                             \
        if (b == 0) ppl_panic_c(line, "division by zero");                                \
        if (SIGNED && a == (T)(MIN) && b == (T)-1) ppl_panic_c(line, "integer overflow in /"); \
        return (T)(a / b); }                                                              \
    PPL_UNUSED static T ppl_rem_##S(T a, T b, int64_t line) {                             \
        if (b == 0) ppl_panic_c(line, "division by zero in %");                           \
        if (SIGNED && b == (T)-1) return 0;                                               \
        return (T)(a % b); }                                                              \
    PPL_UNUSED static T ppl_neg_##S(T a, int64_t line) {                                  \
        T r; if (__builtin_sub_overflow((T)0, a, &r)) ppl_panic_c(line, "integer overflow in -"); return r; } \
    PPL_UNUSED static T ppl_pow_##S(T a, T b, int64_t line) {                             \
        if (SIGNED && (int64_t)b < 0) ppl_panic_c(line, "negative exponent in **");             \
        T r = 1;                                                                          \
        while (b > (T)0) {                                                                \
            if (b & 1) { if (__builtin_mul_overflow(r, a, &r)) ppl_panic_c(line, "integer overflow in **"); } \
            b = (T)(b >> 1);                                                              \
            if (b > (T)0 && __builtin_mul_overflow(a, a, &a)) ppl_panic_c(line, "integer overflow in **"); \
        }                                                                                 \
        return r; }                                                                       \
    PPL_UNUSED static T ppl_shl_##S(T a, int64_t n, int64_t line) {                       \
        if (n < 0 || n >= BITS) ppl_panic_c(line, "shift amount out of range");           \
        return (T)((uint64_t)a << n); }                                                   \
    PPL_UNUSED static T ppl_shr_##S(T a, int64_t n, int64_t line) {                       \
        if (n < 0 || n >= BITS) ppl_panic_c(line, "shift amount out of range");           \
        return (T)(a >> n); }

PPL_INT_OPS(i8, int8_t, INT8_MIN, 8, 1)
PPL_INT_OPS(i16, int16_t, INT16_MIN, 16, 1)
PPL_INT_OPS(i32, int32_t, INT32_MIN, 32, 1)
PPL_INT_OPS(i64, int64_t, INT64_MIN, 64, 1)
PPL_INT_OPS(u8, uint8_t, 0, 8, 0)
PPL_INT_OPS(u16, uint16_t, 0, 16, 0)
PPL_INT_OPS(u32, uint32_t, 0, 32, 0)
PPL_INT_OPS(u64, uint64_t, 0, 64, 0)

/* float to integer: truncates toward zero, panics on NaN or out of range
 * (3.11). LO and HI are the nearest doubles whose whole part is outside the
 * type's range, so neither is allowed itself. */
#define PPL_F2I(S, T, LO, HI)                                                             \
    PPL_UNUSED static T ppl_f2i_##S(double x, int64_t line) {                             \
        if (isnan(x) || x <= (double)(LO) || x >= (double)(HI))                           \
            ppl_panic_c(line, "float value out of range for the integer type");           \
        return (T)x; }
PPL_F2I(i8, int8_t, -129.0, 128.0)
PPL_F2I(i16, int16_t, -32769.0, 32768.0)
PPL_F2I(i32, int32_t, -2147483649.0, 2147483648.0)
PPL_F2I(i64, int64_t, -9223372036854777856.0, 9223372036854775808.0)
PPL_F2I(u8, uint8_t, -1.0, 256.0)
PPL_F2I(u16, uint16_t, -1.0, 65536.0)
PPL_F2I(u32, uint32_t, -1.0, 4294967296.0)
PPL_F2I(u64, uint64_t, -1.0, 18446744073709551616.0)

/* ------------------------------------------------------------ strings */

#define PPL_LIT(s, n) ((ppl_str){(s), (n), NULL})

/* One more holder of a string; the string itself, to pass on. */
PPL_UNUSED static ppl_str ppl_str_rt(ppl_str s) {
    if (s.h) PPL_INC(s.h->rc);
    return s;
}

PPL_UNUSED static void ppl_str_rl(ppl_str s) {
    if (s.h && PPL_DEC(s.h->rc) == 0) ppl_free(s.h);
}

/* The same, for a string at a pointer; releasing also empties the place. */
PPL_UNUSED static void ppl_rt_str(void *p) {
    ppl_str *s = p;
    if (s->h) PPL_INC(s->h->rc);
}

PPL_UNUSED static void ppl_rl_str(void *p) {
    ppl_str *s = p;
    ppl_str_rl(*s);
    *s = (ppl_str){NULL, 0, NULL};
}

/* A new counted string of n bytes for the caller to fill in. */
static ppl_str ppl_str_new(int64_t n, char **out) {
    if (n <= 0) {
        *out = NULL;
        return (ppl_str){"", 0, NULL};
    }
    ppl_sblk *h = ppl_alloc(sizeof(ppl_sblk) + (size_t)n);
    h->rc.rc = 1;
    h->cap = n;
    *out = (char *)(h + 1);
    return (ppl_str){*out, n, &h->rc};
}

/* The same with `room` more bytes after the string that the caller may
 * write over, for code that stores whole words. */
PPL_UNUSED static ppl_str ppl_str_new_room(int64_t n, int64_t room, char **out) {
    if (n <= 0) {
        *out = NULL;
        return (ppl_str){"", 0, NULL};
    }
    ppl_sblk *h = ppl_alloc(sizeof(ppl_sblk) + (size_t)(n + room));
    h->rc.rc = 1;
    h->cap = n + room;
    *out = (char *)(h + 1);
    return (ppl_str){*out, n, &h->rc};
}

PPL_UNUSED static bool ppl_str_eq(ppl_str a, ppl_str b) {
    return a.len == b.len && (a.len == 0 || memcmp(a.p, b.p, (size_t)a.len) == 0);
}

/* Byte order (5.5). */
PPL_UNUSED static int ppl_str_cmp(ppl_str a, ppl_str b) {
    int64_t n = a.len < b.len ? a.len : b.len;
    int c = n ? memcmp(a.p, b.p, (size_t)n) : 0;
    if (c) return c < 0 ? -1 : 1;
    return a.len < b.len ? -1 : a.len > b.len ? 1 : 0;
}

PPL_UNUSED static ppl_str ppl_str_concat(ppl_str a, ppl_str b) {
    /* A counted part is shared; an uncounted one may be a number's text in
     * a buffer on the stack, so it is copied. */
    if (a.len == 0 && b.len == 0) return (ppl_str){"", 0, NULL};
    if (a.len == 0 && b.h) return ppl_str_rt(b);
    if (b.len == 0 && a.h) return ppl_str_rt(a);
    char *p;
    ppl_str r = ppl_str_new(a.len + b.len, &p);
    if (a.len > 0) memcpy(p, a.p, (size_t)a.len);
    if (b.len > 0) memcpy(p + a.len, b.p, (size_t)b.len);
    return r;
}

/* `a + b + c …` in one step: the parts are measured, then copied into one
 * new string. A single counted part that is not empty is shared, not
 * copied. */
PPL_UNUSED static ppl_str ppl_str_concatn(int n, const ppl_str *parts) {
    int64_t len = 0;
    int full = -1, count = 0;
    for (int i = 0; i < n; i++) {
        if (parts[i].len) {
            len += parts[i].len;
            full = i;
            count++;
        }
    }
    if (count == 0) return (ppl_str){"", 0, NULL};
    if (count == 1 && parts[full].h) return ppl_str_rt(parts[full]);
    char *p;
    ppl_str r = ppl_str_new(len, &p);
    for (int i = 0; i < n; i++) {
        if (parts[i].len) {
            memcpy(p, parts[i].p, (size_t)parts[i].len);
            p += parts[i].len;
        }
    }
    return r;
}

/* `s += a + b …`: the parts are added to the end of s. When s is the only
 * holder of its block and no part lies in that block, the text is added in
 * place, and a block that is too small grows to twice what it needs, so a
 * loop of `+=` copies each byte a constant number of times. Otherwise s
 * gets a new block with room to grow, and lets go of the old one.
 *
 * ppl_str_room makes room for add more bytes and gives where they go, with
 * room bytes more after them that may be written over. s keeps
 * its length until ppl_str_done; *old is the block to let go of then, which
 * the parts may lie in, so it is let go of only after they are copied. */
PPL_UNUSED static char *ppl_str_room(ppl_str *s, int n, const ppl_str *parts, int64_t add, int64_t room,
                                     ppl_str *old) {
    *old = (ppl_str){0};
    /* Whether a part lies in s's block, worked out without a branch per
     * part: a text literal has no block, so most parts differ. */
    bool shared = false;
    if (s->h)
        for (int i = 0; i < n; i++) shared |= (parts[i].h == s->h) & (parts[i].len != 0);
    int64_t len = s->len + add;
    ppl_sblk *b = (ppl_sblk *)s->h;
    if (b && !shared && PPL_GET(b->rc.rc) == 1) {
        char *base = (char *)(b + 1);
        int64_t off = (int64_t)(s->p - base);
        if (off + len + room <= b->cap) return base + off + s->len;
        if (off == 0) {
            int64_t cap = b->cap * 2 > len + room ? b->cap * 2 : len * 2 + room;
            b = ppl_realloc(b, sizeof(ppl_sblk) + (size_t)cap);
            b->cap = cap;
            base = (char *)(b + 1);
            *s = (ppl_str){base, s->len, &b->rc};
            return base + s->len;
        }
    }
    int64_t cap = len < 16 ? 32 + room : len * 2 + room;
    ppl_sblk *nb = ppl_alloc(sizeof(ppl_sblk) + (size_t)cap);
    nb->rc.rc = 1;
    nb->cap = cap;
    char *base = (char *)(nb + 1);
    if (s->len) memcpy(base, s->p, (size_t)s->len);
    *old = *s;
    *s = (ppl_str){base, s->len, &nb->rc};
    return base + s->len;
}

static inline void ppl_str_done(ppl_str *s, int64_t add, ppl_str old) {
    s->len += add;
    if (old.h) ppl_str_rl(old);
}

/* Copies t to p and gives the byte after it. */
static inline char *ppl_str_put(char *p, ppl_str t) {
    if (t.len) memcpy(p, t.p, (size_t)t.len);
    return p + t.len;
}

PPL_UNUSED static void ppl_str_addn(ppl_str *s, int n, const ppl_str *parts) {
    int64_t add = 0;
    for (int i = 0; i < n; i++) add += parts[i].len;
    if (add == 0) return;
    if (s->len == 0 && n == 1 && !s->h && parts[0].h) {
        /* `s += x` on an empty string shares a counted x until something
         * is added. */
        *s = ppl_str_rt(parts[0]);
        return;
    }
    ppl_str old;
    char *at = ppl_str_room(s, n, parts, add, 0, &old);
    for (int i = 0; i < n; i++) at = ppl_str_put(at, parts[i]);
    ppl_str_done(s, add, old);
}

PPL_UNUSED static void ppl_str_add(ppl_str *s, ppl_str t) { ppl_str_addn(s, 1, &t); }

/* `s += parts` when working out the parts ran code that may have changed
 * s: the parts are added to *old, the value s had before, which is held
 * and is let go of here. When s still is that value, they go in place. */
PPL_UNUSED static void ppl_str_addn_to(ppl_str *s, ppl_str *old, int n, const ppl_str *parts) {
    if (s->p == old->p && s->len == old->len && s->h == old->h) {
        ppl_rl_str(old);
        ppl_str_addn(s, n, parts);
        return;
    }
    /* A part may lie in the new value, so that is let go of last. */
    ppl_str now = *s;
    *s = *old;
    *old = (ppl_str){0};
    ppl_str_addn(s, n, parts);
    ppl_str_rl(now);
}

/* Bytes in the UTF-8 sequence that starts with byte c. */
PPL_UNUSED static int64_t ppl_utf8_size(unsigned char c) {
    if (c < 0x80) return 1;
    if ((c >> 5) == 0x6) return 2;
    if ((c >> 4) == 0xE) return 3;
    if ((c >> 3) == 0x1E) return 4;
    return 1;
}

/* How many of the 8 bytes at p start a character: every byte but the
 * continuation bytes 10xxxxxx. A string is always valid UTF-8 (section
 * 3.2), so this counts its characters 8 bytes at a time. */
static inline int64_t ppl_utf8_starts8(const char *p) {
    uint64_t w;
    memcpy(&w, p, 8);
    uint64_t cont = (w & ~(w << 1)) & UINT64_C(0x8080808080808080);
    return 8 - (int64_t)(((cont >> 7) * UINT64_C(0x0101010101010101)) >> 56);
}

static inline bool ppl_utf8_cont(char c) { return ((unsigned char)c & 0xC0) == 0x80; }

/* Characters (code points), section 3.2. */
PPL_UNUSED static int64_t ppl_str_len(ppl_str s) {
    int64_t n = 0, i = 0;
    for (; i + 8 <= s.len; i += 8) n += ppl_utf8_starts8(s.p + i);
    for (; i < s.len; i++) n += !ppl_utf8_cont(s.p[i]);
    return n;
}

/* The byte offset of character number idx (0 to the length), or s.len
 * when the string is shorter. */
PPL_UNUSED static int64_t ppl_str_off(ppl_str s, int64_t idx) {
    int64_t i = 0;
    if (idx <= 0) return 0;
    /* Whole words whose characters all come before character idx. */
    while (i + 8 <= s.len) {
        int64_t c = ppl_utf8_starts8(s.p + i);
        if (c >= idx) break;
        idx -= c;
        i += 8;
    }
    /* The rest of a character the last word cut. */
    while (i < s.len && ppl_utf8_cont(s.p[i])) i++;
    while (idx > 0 && i < s.len) {
        i += ppl_utf8_size((unsigned char)s.p[i]);
        idx--;
    }
    return i < s.len ? i : s.len;
}

/* `s.get(i)`: character number idx in *out, held; false out of range. */
PPL_UNUSED static bool ppl_str_get(ppl_str s, int64_t idx, ppl_str *out) {
    if (idx < 0) return false;
    int64_t i = ppl_str_off(s, idx);
    if (i >= s.len) return false;
    int64_t k = ppl_utf8_size((unsigned char)s.p[i]);
    *out = ppl_str_rt((ppl_str){s.p + i, i + k <= s.len ? k : s.len - i, s.h});
    return true;
}

PPL_UNUSED static ppl_str ppl_str_index(ppl_str s, int64_t idx, int64_t line) {
    ppl_str c;
    if (ppl_str_get(s, idx, &c)) return c;
    char buf[96];
    snprintf(buf, sizeof buf, "string index %" PRId64 " out of range for length %" PRId64, idx, ppl_str_len(s));
    ppl_panic_c(line, buf);
}

/* A growing buffer for interpolation and text conversion. It becomes a
 * counted string with `ppl_buf_done`, or is let go with `ppl_buf_free`. */
typedef struct { char *p; int64_t len, cap; ppl_rc *h; } ppl_buf;

static void ppl_buf_add(ppl_buf *b, const char *p, int64_t n) {
    if (b->len + n > b->cap) {
        int64_t cap = b->cap ? b->cap * 2 : 64;
        while (cap < b->len + n) cap *= 2;
        b->h = ppl_realloc(b->h, sizeof(ppl_sblk) + (size_t)cap);
        b->p = (char *)((ppl_sblk *)b->h + 1);
        b->cap = cap;
    }
    if (n) memcpy(b->p + b->len, p, (size_t)n);
    b->len += n;
}

PPL_UNUSED static void ppl_buf_str(ppl_buf *b, ppl_str s) { ppl_buf_add(b, s.p, s.len); }

/* The text so far as a string the caller holds; the buffer is used up. */
PPL_UNUSED static ppl_str ppl_buf_done(ppl_buf *b) {
    if (!b->len) {
        ppl_free(b->h);
        *b = (ppl_buf){0};
        return (ppl_str){"", 0, NULL};
    }
    b->h->rc = 1;
    ((ppl_sblk *)b->h)->cap = b->cap;
    ppl_str r = {b->p, b->len, b->h};
    *b = (ppl_buf){0};
    return r;
}

PPL_UNUSED static void ppl_buf_free(ppl_buf *b) {
    ppl_free(b->h);
    *b = (ppl_buf){0};
}

/* Adds a string the buffer is given, and lets go of it. */
PPL_UNUSED static void ppl_buf_str_own(ppl_buf *b, ppl_str s) {
    ppl_buf_add(b, s.p, s.len);
    ppl_str_rl(s);
}

static ppl_str ppl_cstr(const char *s) {
    char *p;
    ppl_str r = ppl_str_new((int64_t)strlen(s), &p);
    if (r.len) memcpy(p, s, (size_t)r.len);
    return r;
}

/* ------------------------------------------------------------ numbers as text
 * Each `ppl_*_buf` writes a value's text into a buffer the caller gives
 * and returns it as an uncounted string that lies in that buffer.
 * Generated code passes a buffer on the stack, so a number added to a
 * string, echoed or interpolated makes no string of its own. */

#define PPL_NUM_BUF 32
#define PPL_FLOAT_BUF 64
#define PPL_DUR_BUF 96

static const char ppl_digit_pairs[201] =
    "00010203040506070809101112131415161718192021222324252627282930313233343536373839"
    "40414243444546474849505152535455565758596061626364656667686970717273747576777879"
    "8081828384858687888990919293949596979899";

/* Writes v's digits so that they end at `end`; returns where they start. */
static char *ppl_u64_digits(uint64_t v, char *end) {
    char *p = end;
    while (v >= 100) {
        unsigned r = (unsigned)(v % 100);
        v /= 100;
        p -= 2;
        memcpy(p, ppl_digit_pairs + r * 2, 2);
    }
    if (v >= 10) {
        p -= 2;
        memcpy(p, ppl_digit_pairs + v * 2, 2);
    } else {
        *--p = (char)('0' + v);
    }
    return p;
}

PPL_UNUSED static ppl_str ppl_u64_buf(uint64_t v, char *buf) {
    char *end = buf + PPL_NUM_BUF;
    char *p = ppl_u64_digits(v, end);
    return (ppl_str){p, (int64_t)(end - p), NULL};
}

PPL_UNUSED static ppl_str ppl_i64_buf(int64_t v, char *buf) {
    char *end = buf + PPL_NUM_BUF;
    uint64_t u = v < 0 ? (uint64_t)0 - (uint64_t)v : (uint64_t)v;
    char *p = ppl_u64_digits(u, end);
    if (v < 0) *--p = '-';
    return (ppl_str){p, (int64_t)(end - p), NULL};
}

/* The shortest text that reads back as the same value; whole numbers keep
 * a ".0" so a float never prints like an int. */
static ppl_str ppl_float_buf(double v, int single, char *buf) {
    if (isnan(v)) return PPL_LIT("NaN", 3);
    if (isinf(v)) return v > 0 ? PPL_LIT("INF", 3) : PPL_LIT("-INF", 4);
    double a = fabs(v);
    if (!single && a >= 1e-4 && a < 1e15) {
        /* Most doubles in this range have a short decimal form: the fewest
         * decimals k for which the nearest whole number m to v * 10^k gives
         * back v as m / 10^k. Both are exact below 2^53 and 10^22, and the
         * division rounds once, so that test is exact. %.15g gives the same
         * digits for any form of 15 digits or fewer. */
        static const double pow10[] = {1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9,
                                       1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18};
        for (int k = 0; k <= 18; k++) {
            double m = nearbyint(a * pow10[k]);
            if (m >= 1e15) break;
            double off = fma(a, pow10[k], -m);
            if (off > 0.5) m += 1;
            else if (off < -0.5) m -= 1;
            if (m / pow10[k] != a) continue;
            char *end = buf + PPL_FLOAT_BUF;
            uint64_t u = (uint64_t)m;
            char *p = end;
            if (k == 0) {
                *--p = '0';
                *--p = '.';
                p = ppl_u64_digits(u, p);
            } else {
                for (int i = 0; i < k; i++) {
                    *--p = (char)('0' + u % 10);
                    u /= 10;
                }
                *--p = '.';
                p = ppl_u64_digits(u, p);
            }
            if (signbit(v)) *--p = '-';
            return (ppl_str){p, (int64_t)(end - p), NULL};
        }
    }
    /* %g drops zeros at the end, so a short form of a normal value shows up
     * at 6 or 15 digits; a value nearer to zero holds fewer digits. */
    int prec = a < (single ? FLT_MIN : DBL_MIN) ? 1 : single ? 6 : 15;
    for (; prec <= 17; prec++) {
        snprintf(buf, PPL_FLOAT_BUF, "%.*g", prec, v);
        if (single ? strtof(buf, NULL) == (float)v : strtod(buf, NULL) == v) break;
    }
    char *e = strchr(buf, 'e');
    if (e) {
        /* 1e+21 is written 1e21, and 1e-07 is written 1e-7, as in a PPL literal. */
        char *src = e + 1, *dst = e + 1;
        if (*src == '+') src++;
        else if (*src == '-') *dst++ = *src++;
        while (*src == '0' && src[1]) src++;
        memmove(dst, src, strlen(src) + 1);
    } else if (!strchr(buf, '.')) {
        strcat(buf, ".0");
    }
    return (ppl_str){buf, (int64_t)strlen(buf), NULL};
}

PPL_UNUSED static ppl_str ppl_f64_buf(double v, char *buf) { return ppl_float_buf(v, 0, buf); }
PPL_UNUSED static ppl_str ppl_f32_buf(float v, char *buf) { return ppl_float_buf((double)v, 1, buf); }

/* The literal form of a duration, such as 1h30m or 1s500ms. */
PPL_UNUSED static ppl_str ppl_dur_buf(int64_t ns, char *buf) {
    if (ns == 0) return PPL_LIT("0s", 2);
    int n = 0;
    uint64_t v;
    if (ns < 0) {
        buf[n++] = '-';
        v = (uint64_t)0 - (uint64_t)ns;
    } else {
        v = (uint64_t)ns;
    }
    static const struct { uint64_t size; const char *unit; } units[] = {
        {3600000000000ull, "h"}, {60000000000ull, "m"}, {1000000000ull, "s"},
        {1000000ull, "ms"}, {1000ull, "us"}, {1ull, "ns"},
    };
    for (int i = 0; i < 6; i++) {
        uint64_t k = v / units[i].size;
        if (k) {
            n += snprintf(buf + n, PPL_DUR_BUF - (size_t)n, "%" PRIu64 "%s", k, units[i].unit);
            v -= k * units[i].size;
        }
    }
    return (ppl_str){buf, n, NULL};
}

/* A counted copy of a string that may lie in a buffer. */
static ppl_str ppl_str_keep(ppl_str s) {
    if (s.h || !s.len) return s;
    char *p;
    ppl_str r = ppl_str_new(s.len, &p);
    memcpy(p, s.p, (size_t)s.len);
    return r;
}

PPL_UNUSED static ppl_str ppl_str_from_i64(int64_t v) {
    char buf[PPL_NUM_BUF];
    return ppl_str_keep(ppl_i64_buf(v, buf));
}

PPL_UNUSED static ppl_str ppl_str_from_u64(uint64_t v) {
    char buf[PPL_NUM_BUF];
    return ppl_str_keep(ppl_u64_buf(v, buf));
}

/* Whether n is a Unicode scalar value: 0 to 0x10FFFF, not a surrogate. */
PPL_UNUSED static bool ppl_cp_valid(int64_t n) {
    return n >= 0 && n <= 0x10FFFF && !(n >= 0xD800 && n <= 0xDFFF);
}

/* The UTF-8 string of one valid code point. */
PPL_UNUSED static ppl_str ppl_str_from_cp(int64_t n) {
    char *o;
    if (n < 0x80) {
        ppl_str s = ppl_str_new(1, &o);
        o[0] = (char)n;
        return s;
    }
    if (n < 0x800) {
        ppl_str s = ppl_str_new(2, &o);
        o[0] = (char)(0xC0 | (n >> 6));
        o[1] = (char)(0x80 | (n & 0x3F));
        return s;
    }
    if (n < 0x10000) {
        ppl_str s = ppl_str_new(3, &o);
        o[0] = (char)(0xE0 | (n >> 12));
        o[1] = (char)(0x80 | ((n >> 6) & 0x3F));
        o[2] = (char)(0x80 | (n & 0x3F));
        return s;
    }
    ppl_str s = ppl_str_new(4, &o);
    o[0] = (char)(0xF0 | (n >> 18));
    o[1] = (char)(0x80 | ((n >> 12) & 0x3F));
    o[2] = (char)(0x80 | ((n >> 6) & 0x3F));
    o[3] = (char)(0x80 | (n & 0x3F));
    return s;
}

PPL_UNUSED static ppl_str ppl_str_from_bool(bool v) {
    return v ? PPL_LIT("true", 4) : PPL_LIT("false", 5);
}

PPL_UNUSED static ppl_str ppl_str_from_f64(double v) {
    char buf[PPL_FLOAT_BUF];
    ppl_str s = ppl_f64_buf(v, buf);
    return s.p >= buf && s.p < buf + PPL_FLOAT_BUF ? ppl_str_keep(s) : s;
}

PPL_UNUSED static ppl_str ppl_str_from_f32(float v) {
    char buf[PPL_FLOAT_BUF];
    ppl_str s = ppl_f32_buf(v, buf);
    return s.p >= buf && s.p < buf + PPL_FLOAT_BUF ? ppl_str_keep(s) : s;
}

PPL_UNUSED static ppl_str ppl_str_from_duration(int64_t ns) {
    char buf[PPL_DUR_BUF];
    ppl_str s = ppl_dur_buf(ns, buf);
    return s.p >= buf && s.p < buf + PPL_DUR_BUF ? ppl_str_keep(s) : s;
}

/* ------------------------------------------------------------ output */

/* The errno of the first write to standard output that failed, or 0. `echo`
 * gives no error, so the program says so when it ends (ppl_finish). */
PPL_STATE int ppl_out_err;
/* Set when SIGPIPE is ignored for the sake of pipes to started programs. */
PPL_STATE bool ppl_sigpipe_off;

/* A write to a standard stream failed with `err`. When its reader is gone
 * and only ppl_spawn keeps SIGPIPE from ending the program, it ends as if
 * nothing had: `prog | head` must not run on for nobody. */
PPL_UNUSED static void ppl_std_gone(int err) {
    if (err != EPIPE || !__atomic_load_n(&ppl_sigpipe_off, __ATOMIC_RELAXED)) return;
    signal(SIGPIPE, SIG_DFL);
    raise(SIGPIPE);
}

PPL_UNUSED static void ppl_out_failed(int err) {
    int none = 0;
    __atomic_compare_exchange_n(&ppl_out_err, &none, err ? err : EIO, false, __ATOMIC_RELAXED, __ATOMIC_RELAXED);
    ppl_std_gone(err);
}

PPL_UNUSED static void ppl_echo(ppl_str s) {
    if (s.len && fwrite(s.p, 1, (size_t)s.len, stdout) != (size_t)s.len) ppl_out_failed(errno);
}

/* The exit status for `code` at the end of the program. The system keeps
 * only the low 8 bits, so a code such as 256 becomes 1, not success. Lost
 * output is a failure too. */
PPL_UNUSED static int ppl_finish(int64_t code) {
    if (fflush(stdout) != 0) ppl_out_failed(errno);
    int status = (int)(code & 0xff);
    if (code != 0 && status == 0) status = 1;
    int err = __atomic_load_n(&ppl_out_err, __ATOMIC_RELAXED);
    if (err) {
        fprintf(stderr, "error: cannot write to standard output: %s\n", strerror(err));
        if (status == 0) status = 1;
    }
    return status;
}

/* ------------------------------------------------------------ errors
 * Every error value starts with this header (section 8.1). An error record
 * is a C struct whose first member is the header and whose second is
 * `cause`; on its own it is a plain struct, and inside `error` or a union
 * it is copied to the heap and held by pointer. */

typedef struct {
    uint32_t type;   /* the type id of the error record, or of plain `error` */
    uint32_t size;   /* the size of the whole struct, for copying */
    ppl_str message;
    ppl_str file;
    int64_t line;
    ppl_str function;
} ppl_err_head;

typedef struct { ppl_err_head h; ppl_str cause; } ppl_plain_error;

/* Type id of plain `error`; set to the value the compiler uses. */
PPL_STATE uint32_t ppl_plain_error_type;

/* A boxed error is a counted block: this header, then the record. */
typedef struct { int64_t rc, _pad; } ppl_bh;
#define PPL_BH(e) ((ppl_bh *)(e) - 1)

/* Retains (op 1) or releases (op 0) what the record in a box holds; made
 * by the compiler, since it knows each error record's fields. */
static void ppl_err_fields(ppl_err_head *e, int op);

/* Whether errors of this type hold text in `cause`, as plain errors do; an
 * error record may declare a `cause` of a record type instead. */
PPL_UNUSED static bool ppl_cause_is_text(uint32_t type);

/* A box holding a copy of `rec`; the box takes over what the record
 * holds, so the caller lets go of its copy without releasing it. */
PPL_UNUSED static ppl_err_head *ppl_box(const void *rec, size_t size) {
    ppl_bh *h = ppl_alloc(sizeof(ppl_bh) + size);
    h->rc = 1;
    h->_pad = 0;
    memcpy(h + 1, rec, size);
    return (ppl_err_head *)(h + 1);
}

PPL_UNUSED static ppl_err_head *ppl_err_rt(ppl_err_head *e) {
    if (e) PPL_INC(PPL_BH(e)->rc);
    return e;
}

PPL_UNUSED static void ppl_err_rl(ppl_err_head *e) {
    if (e && PPL_DEC(PPL_BH(e)->rc) == 0) {
        ppl_err_fields(e, 0);
        ppl_free(PPL_BH(e));
    }
}

PPL_UNUSED static void ppl_rt_err(void *p) { ppl_err_rt(*(ppl_err_head **)p); }

PPL_UNUSED static void ppl_rl_err(void *p) {
    ppl_err_rl(*(ppl_err_head **)p);
    *(ppl_err_head **)p = NULL;
}

/* `error(message)`; the message is borrowed. */
PPL_UNUSED static ppl_err_head *ppl_error_new(ppl_str message, int64_t line, ppl_str function) {
    ppl_plain_error e = {{ppl_plain_error_type, sizeof(ppl_plain_error), ppl_str_rt(message),
                          {PPL_POS_FILE(line), (int64_t)strlen(PPL_POS_FILE(line)), NULL}, PPL_POS_LINE(line),
                          ppl_str_rt(function)},
                         {"", 0, NULL}};
    return ppl_box(&e, sizeof e);
}

/* wrap(e, text): a copy of e with the new message, and the old message,
 * place and cause in `cause` (section 8.4). The arguments are borrowed.
 * An error record whose `cause` is a record has no place for that text. The
 * compiler refuses to wrap one whose type it knows; one held as `error`
 * gives a plain error. */
/* The text `wrap` puts in a cause: the error's message, file and line, then
 * its own cause when that is text (sections 8.3 and 8.4). */
PPL_UNUSED static ppl_str ppl_cause_text(const ppl_err_head *e) {
    ppl_buf b = {0};
    char num[32];
    ppl_buf_str(&b, e->message);
    ppl_buf_add(&b, " (", 2);
    ppl_buf_str(&b, e->file);
    snprintf(num, sizeof num, ":%" PRId64 ")", e->line);
    ppl_buf_add(&b, num, (int64_t)strlen(num));
    ppl_str old_cause = ppl_cause_is_text(e->type) ? ((const ppl_plain_error *)e)->cause : (ppl_str){"", 0, NULL};
    if (old_cause.len) {
        ppl_buf_add(&b, "; caused by: ", 13);
        ppl_buf_str(&b, old_cause);
    }
    return ppl_buf_done(&b);
}

PPL_UNUSED static ppl_err_head *ppl_wrap(const ppl_err_head *e, ppl_str text, ppl_str file, int64_t line, ppl_str function) {
    ppl_str cause = ppl_cause_text(e);
    ppl_plain_error plain = {*e, {"", 0, NULL}};
    plain.h.type = ppl_plain_error_type;
    plain.h.size = sizeof plain;
    if (!ppl_cause_is_text(e->type)) e = &plain.h;
    ppl_err_head *w = ppl_box(e, e->size);
    ppl_err_fields(w, 1);
    ppl_str_rl(w->message);
    ppl_str_rl(w->file);
    ppl_str_rl(w->function);
    ppl_str_rl(((ppl_plain_error *)w)->cause);
    w->message = ppl_str_rt(text);
    w->file = ppl_str_rt(file);
    w->line = line;
    w->function = ppl_str_rt(function);
    ((ppl_plain_error *)w)->cause = cause;
    return w;
}

/* An error passed up by `try` at top level (section 15.3). */
PPL_NORETURN PPL_UNUSED static void ppl_top_error(const ppl_err_head *e) {
    fflush(stdout);
    fprintf(stderr, "error: %.*s\n  at %.*s:%" PRId64 "\n", (int)e->message.len, e->message.p,
            (int)e->file.len, e->file.p, e->line);
    exit(1);
}

/* ------------------------------------------------------------ parsing */

/* Whether c is a space C's number parsers skip. */
PPL_UNUSED static bool ppl_space_c(char c) { return c == ' ' || (c >= '\t' && c <= '\r'); }

PPL_UNUSED static bool ppl_parse_i(ppl_str s, int64_t lo, uint64_t hi, bool is_signed, uint64_t *out) {
    bool neg = is_signed && s.len > 0 && s.p[0] == '-';
    int64_t i = neg;
    if (i == s.len) return false;
    uint64_t v = 0, limit = neg ? 0 - (uint64_t)lo : hi;
    for (; i < s.len; i++) {
        unsigned d = (unsigned)(unsigned char)s.p[i] - '0';
        if (d > 9 || v > (UINT64_MAX - d) / 10) return false;
        v = v * 10 + d;
    }
    if (v > limit) return false;
    *out = neg ? 0 - v : v;
    return true;
}

/* The text of a float for C's number parsers: in `small` when it fits, or
 * from malloc. NULL when it is nothing they should read. */
static char *ppl_float_text(ppl_str s, char *small, int64_t size) {
    if (s.len == 0 || ppl_space_c(s.p[0])) return NULL;
    /* Decimal only: C would also read hexadecimal, and "nan(123)". */
    for (int64_t i = 0; i < s.len; i++)
        if (s.p[i] == 'x' || s.p[i] == 'X' || s.p[i] == '(') return NULL;
    char *buf = s.len < size ? small : malloc((size_t)s.len + 1);
    if (!buf) ppl_oom();
    memcpy(buf, s.p, (size_t)s.len);
    buf[s.len] = 0;
    return buf;
}

/* Reads a float with READ. A `float32` is read as one: through a double it
 * would be rounded twice. All of the text must be the number, also when it
 * holds a 0 byte. */
#define PPL_PARSE_F(NAME, T, READ)                                                        \
    PPL_UNUSED static bool NAME(ppl_str s, T *out) {                                      \
        char small[128], *end;                                                            \
        char *buf = ppl_float_text(s, small, sizeof small);                               \
        if (!buf) return false;                                                           \
        T v = READ(buf, &end);                                                            \
        bool ok = end == buf + s.len;                                                     \
        if (buf != small) free(buf);                                                      \
        if (ok) *out = v;                                                                 \
        return ok; }
PPL_PARSE_F(ppl_parse_f, double, strtod)
PPL_PARSE_F(ppl_parse_f32, float, strtof)

PPL_UNUSED static ppl_err_head *ppl_parse_error(ppl_str s, const char *what, int64_t line, ppl_str function) {
    ppl_buf b = {0};
    ppl_buf_add(&b, "cannot convert \"", 16);
    ppl_buf_str(&b, s);
    ppl_buf_add(&b, "\" to ", 5);
    ppl_buf_add(&b, what, (int64_t)strlen(what));
    ppl_str m = ppl_buf_done(&b);
    ppl_err_head *e = ppl_error_new(m, line, function);
    ppl_str_rl(m);
    return e;
}

PPL_NORETURN PPL_UNUSED static void ppl_assert_fail(int64_t line, ppl_str msg) {
    ppl_panic_at(line, msg.len ? "assertion failed: " : "assertion failed", msg);
}

/* ------------------------------------------------------------ collections
 * Arrays, maps and sets are values (section 3.7). Several places can hold
 * one buffer; `rc` counts the places (variables, elements, map values)
 * that hold it. A change made through a place first makes the buffer its
 * own: when another place holds it too, the buffer is copied. Elements
 * are retained and released with the functions the compiler passes in. */

typedef void (*ppl_share_fn)(void *);
typedef bool (*ppl_eq_fn)(const void *, const void *);
typedef int (*ppl_cmp_fn)(const void *, const void *);

/* An array: a header, then the elements. The empty array has no header. */
/* An array's block. `base` is NULL when the block holds its items. A
 * block made by filter or slice for a local that keeps it may
 * instead copy the items of another block without holding them: `base` is
 * that block, which it holds, and `cap` equals `len`, so that nothing is
 * added before the block takes the items as its own. */
typedef struct ppl_vh { int64_t rc, len, cap; struct ppl_vh *base; } ppl_vh;
typedef struct { ppl_vh *h; } ppl_vec;

PPL_UNUSED static char *ppl_vdata(ppl_vec v) { return v.h ? (char *)(v.h + 1) : NULL; }

/* `bytes.of(a)`: the bytes of an `array<byte>`, which holds one byte per
 * item. */
PPL_UNUSED static ppl_str ppl_bytes_of(ppl_vec v) {
    int64_t n = v.h ? v.h->len : 0;
    char *o;
    ppl_str s = ppl_str_new(n, &o);
    if (n > 0) memcpy(o, (char *)(v.h + 1), (size_t)n);
    return s;
}
PPL_UNUSED static int64_t ppl_vec_len(ppl_vec v) { return v.h ? v.h->len : 0; }
PPL_UNUSED static ppl_vec ppl_vec_shared(ppl_vec v) { if (v.h) PPL_INC(v.h->rc); return v; }
PPL_UNUSED static void ppl_sh_vec(void *p) { ppl_vec *v = p; if (v->h) PPL_INC(v->h->rc); }

/* Lets go of the array in *p, releasing its elements with `rl` when it
 * was the last holder, and empties the place. */
PPL_UNUSED static void ppl_vec_rl(void *p, int64_t es, ppl_share_fn rl) {
    ppl_vec *v = p;
    ppl_vh *h = v->h;
    v->h = NULL;
    if (!h || PPL_DEC(h->rc) > 0) return;
    if (h->base) {
        ppl_vec b = {h->base};
        ppl_free(h);
        ppl_vec_rl(&b, es, rl);
        return;
    }
    if (rl) {
        char *d = (char *)(h + 1);
        for (int64_t i = 0; i < h->len; i++) rl(d + i * es);
    }
    ppl_free(h);
}

/* An index of type uint64 too large for int64 is out of range anyway. */
PPL_UNUSED static int64_t ppl_idx_u64(uint64_t i) { return i > (uint64_t)INT64_MAX ? INT64_MAX : (int64_t)i; }

static ppl_vh *ppl_vh_alloc(int64_t es, int64_t cap) {
    ppl_vh *h = ppl_alloc(sizeof(ppl_vh) + (size_t)(es * cap));
    h->rc = 1;
    h->len = 0;
    h->cap = cap;
    h->base = NULL;
    return h;
}

/* A new array of n elements for the caller to fill in. */
PPL_UNUSED static ppl_vec ppl_vec_new(int64_t es, int64_t n) {
    if (n <= 0) return (ppl_vec){NULL};
    ppl_vh *h = ppl_vh_alloc(es, n);
    h->len = n;
    return (ppl_vec){h};
}

static void ppl_share_all(char *d, int64_t n, int64_t es, ppl_share_fn sh) {
    if (sh)
        for (int64_t i = 0; i < n; i++) sh(d + i * es);
}

/* Makes a block that shares another's items hold them itself. */
static void ppl_vec_unlend(ppl_vec *v, int64_t es, ppl_share_fn sh, ppl_share_fn rl) {
    ppl_vh *h = v->h, *b = h->base;
    if (PPL_GET(h->rc) > 1) {
        ppl_vh *n = ppl_vh_alloc(es, h->len < 4 ? 4 : h->len);
        n->len = h->len;
        memcpy(n + 1, h + 1, (size_t)(es * h->len));
        ppl_share_all((char *)(n + 1), n->len, es, sh);
        if (PPL_DEC(h->rc) == 0) {
            ppl_vec t = {h};
            PPL_INC(h->rc);
            ppl_vec_rl(&t, es, rl);
        }
        v->h = n;
        return;
    }
    ppl_share_all((char *)(h + 1), h->len, es, sh);
    h->base = NULL;
    ppl_vec t = {b};
    ppl_vec_rl(&t, es, rl);
}

/* Makes *v's buffer its own, with room for `need` elements. */
static void ppl_vec_own(ppl_vec *v, int64_t es, int64_t need, ppl_share_fn sh, ppl_share_fn rl) {
    ppl_vh *h = v->h;
    if (!h) {
        if (need <= 0) return;
        h = ppl_vh_alloc(es, need < 4 ? 4 : need);
        h->rc = 1;
        v->h = h;
        return;
    }
    if (h->base) {
        ppl_vec_unlend(v, es, sh, rl);
        h = v->h;
    }
    if (PPL_GET(h->rc) > 1) {
        int64_t cap = need > h->len ? need : h->len;
        if (cap < 4) cap = 4;
        ppl_vh *n = ppl_vh_alloc(es, cap);
        n->rc = 1;
        n->len = h->len;
        memcpy(n + 1, h + 1, (size_t)(es * h->len));
        ppl_share_all((char *)(n + 1), n->len, es, sh);
        /* Another thread may have let go of the buffer meanwhile, leaving
         * this the last holder of the old one. */
        if (PPL_DEC(h->rc) == 0) {
            if (rl)
                for (int64_t i = 0; i < h->len; i++) rl((char *)(h + 1) + i * es);
            ppl_free(h);
        }
        v->h = n;
        return;
    }
    h->rc = 1;
    if (need > h->cap) {
        int64_t cap = h->cap * 2;
        if (cap < need) cap = need;
        h = ppl_realloc(h, sizeof(ppl_vh) + (size_t)(es * cap));
        h->cap = cap;
        v->h = h;
    }
}

/* Makes *v's buffer its own to put its items in another order: one that
 * shares another block's items can keep sharing them. */
PPL_UNUSED static void ppl_vec_own_order(ppl_vec *v, int64_t es, ppl_share_fn sh, ppl_share_fn rl) {
    ppl_vh *h = v->h;
    if (!h || (h->base && PPL_GET(h->rc) == 1)) return;
    if (h->base) {
        ppl_vh *n = ppl_vh_alloc(es, h->len);
        n->len = h->len;
        memcpy(n + 1, h + 1, (size_t)(es * h->len));
        n->base = h->base;
        PPL_INC(n->base->rc);
        ppl_vec t = {h};
        ppl_vec_rl(&t, es, rl);
        v->h = n;
        return;
    }
    ppl_vec_own(v, es, 0, sh, rl);
}

/* The end of a filter loop for a local that keeps its result: `r` holds
 * copies of items of the array in *pin without holding them. They stay
 * shared with the block that holds them when that block is not much
 * larger than the array filtered, so that a change to it later costs no
 * more than the filter did; otherwise `r` takes them as its own. *pin is
 * let go of either way. */
PPL_UNUSED static ppl_vec ppl_vec_lend(ppl_vec r, ppl_vec *pin, int64_t es, ppl_share_fn sh, ppl_share_fn rl) {
    ppl_vh *h = r.h, *s = pin->h;
    if (!h) {
        ppl_vec_rl(pin, es, rl);
        return r;
    }
    ppl_vh *b = s->base ? s->base : s;
    if (b == s) {
        h->base = s;
        pin->h = NULL;
    } else if (b->len <= 4 * s->len) {
        PPL_INC(b->rc);
        h->base = b;
        ppl_vec_rl(pin, es, rl);
    } else {
        ppl_share_all((char *)(h + 1), h->len, es, sh);
        ppl_vec_rl(pin, es, rl);
        return r;
    }
    h->cap = h->len;
    return r;
}

PPL_UNUSED static void *ppl_vec_at(ppl_vec v, int64_t i, int64_t es) {
    if (i < 0 || i >= ppl_vec_len(v)) return NULL;
    return ppl_vdata(v) + i * es;
}

/* Room for one more element at the end; the caller stores it. */
PPL_UNUSED static inline void *ppl_vec_push(ppl_vec *v, int64_t es, ppl_share_fn sh, ppl_share_fn rl) {
    /* The common case, an array of one holder with room, inline. */
    ppl_vh *h = v->h;
    if (h && PPL_GET(h->rc) == 1 && h->len < h->cap) return ppl_vdata(*v) + es * h->len++;
    ppl_vec_own(v, es, ppl_vec_len(*v) + 1, sh, rl);
    return ppl_vdata(*v) + es * v->h->len++;
}

PPL_UNUSED static void *ppl_vec_insert(ppl_vec *v, int64_t es, int64_t i, ppl_share_fn sh, ppl_share_fn rl, int64_t line) {
    int64_t n = ppl_vec_len(*v);
    if (i < 0 || i > n) {
        char buf[96];
        snprintf(buf, sizeof buf, "insert position %" PRId64 " out of range for length %" PRId64, i, n);
        ppl_panic_c(line, buf);
    }
    ppl_vec_own(v, es, n + 1, sh, rl);
    char *d = ppl_vdata(*v);
    memmove(d + (i + 1) * es, d + i * es, (size_t)((n - i) * es));
    v->h->len++;
    return d + i * es;
}

PPL_UNUSED static void ppl_vec_remove(ppl_vec *v, int64_t es, int64_t i, void *out, ppl_share_fn sh, ppl_share_fn rl, int64_t line) {
    int64_t n = ppl_vec_len(*v);
    if (i < 0 || i >= n) {
        char buf[96];
        snprintf(buf, sizeof buf, "remove index %" PRId64 " out of range for length %" PRId64, i, n);
        ppl_panic_c(line, buf);
    }
    ppl_vec_own(v, es, 0, sh, rl);
    char *d = ppl_vdata(*v);
    memcpy(out, d + i * es, (size_t)es);
    memmove(d + i * es, d + (i + 1) * es, (size_t)((n - i - 1) * es));
    v->h->len--;
}

/* The last element, taken off; NULL when the array is empty. */
PPL_UNUSED static void *ppl_vec_pop(ppl_vec *v, int64_t es, ppl_share_fn sh, ppl_share_fn rl) {
    if (ppl_vec_len(*v) == 0) return NULL;
    ppl_vec_own(v, es, 0, sh, rl);
    v->h->len--;
    return ppl_vdata(*v) + v->h->len * es;
}

PPL_UNUSED static void ppl_vec_clear(ppl_vec *v, int64_t es, ppl_share_fn rl) { ppl_vec_rl(v, es, rl); }

/* Keeps the first n elements and lets go of the rest; the block and its
 * room stay, so an array used as a stack can shrink and grow again
 * without new allocations. */
PPL_UNUSED static void ppl_vec_truncate(ppl_vec *v, int64_t es, int64_t n, ppl_share_fn sh, ppl_share_fn rl, int64_t line) {
    if (n < 0) {
        char buf[64];
        snprintf(buf, sizeof buf, "truncate length %" PRId64 " is below 0", n);
        ppl_panic_c(line, buf);
    }
    int64_t len = ppl_vec_len(*v);
    if (n >= len) return;
    ppl_vec_own(v, es, 0, sh, rl);
    char *d = ppl_vdata(*v);
    if (rl)
        for (int64_t i = n; i < len; i++) rl(d + i * es);
    v->h->len = n;
}

PPL_UNUSED static int64_t ppl_seq_find(const char *d, int64_t n, int64_t es, const void *x, ppl_eq_fn eq) {
    for (int64_t i = 0; i < n; i++)
        if (eq(d + i * es, x)) return i;
    return -1;
}

/* A position for slice: negative counts from the end; clamped to 0..n. */
/* A slice position is clamped to 0 .. n; a negative one is 0, not counted
 * from the end (Numeric work A1 and section 19.1). */
static int64_t ppl_slice_pos(int64_t p, int64_t n) {
    if (p < 0) return 0;
    return p > n ? n : p;
}

PPL_UNUSED static ppl_vec ppl_seq_slice(const char *d, int64_t n, int64_t es, int64_t start, bool has_end, int64_t end, ppl_share_fn sh) {
    start = ppl_slice_pos(start, n);
    end = has_end ? ppl_slice_pos(end, n) : n;
    if (end <= start) return (ppl_vec){NULL};
    ppl_vec r = ppl_vec_new(es, end - start);
    memcpy(ppl_vdata(r), d + start * es, (size_t)((end - start) * es));
    ppl_share_all(ppl_vdata(r), end - start, es, sh);
    return r;
}

/* The elements of `n` arrays in one new array, for a variadic parameter
 * given `...` spreads (section 10.3). */
PPL_UNUSED static ppl_vec ppl_vec_concat(int64_t es, ppl_share_fn sh, int64_t n, const ppl_vec *parts) {
    int64_t total = 0;
    for (int64_t i = 0; i < n; i++) total += ppl_vec_len(parts[i]);
    if (total == 0) return (ppl_vec){NULL};
    ppl_vec r = ppl_vec_new(es, total);
    char *d = ppl_vdata(r);
    for (int64_t i = 0; i < n; i++) {
        int64_t k = ppl_vec_len(parts[i]);
        if (k > 0) memcpy(d, ppl_vdata(parts[i]), (size_t)(k * es));
        d += k * es;
    }
    ppl_share_all(ppl_vdata(r), total, es, sh);
    return r;
}

/* `slice` for a local that keeps its result: the items are
 * shared with the block that holds them when the slice is at least a
 * quarter of that block, so that a change to it later costs no more than
 * four times the slice did. */
PPL_UNUSED static ppl_vec ppl_vec_slice_lend(ppl_vec v, int64_t es, int64_t start, bool has_end, int64_t end, ppl_share_fn sh) {
    int64_t n = ppl_vec_len(v);
    start = ppl_slice_pos(start, n);
    end = has_end ? ppl_slice_pos(end, n) : n;
    if (end <= start) return (ppl_vec){NULL};
    ppl_vh *b = v.h->base ? v.h->base : v.h;
    if (4 * (end - start) < b->len) return ppl_seq_slice(ppl_vdata(v), n, es, start, true, end, sh);
    ppl_vec r = ppl_vec_new(es, end - start);
    memcpy(ppl_vdata(r), ppl_vdata(v) + start * es, (size_t)((end - start) * es));
    r.h->base = b;
    PPL_INC(b->rc);
    return r;
}

PPL_UNUSED static ppl_str ppl_seq_join(const char *d, int64_t n, ppl_str sep) {
    const ppl_str *s = (const ppl_str *)d;
    ppl_buf b = {0};
    for (int64_t i = 0; i < n; i++) {
        if (i) ppl_buf_str(&b, sep);
        ppl_buf_str(&b, s[i]);
    }
    return ppl_buf_done(&b);
}

/* A stable merge sort. `less` gets `ctx` first and tells whether its first
 * element goes before its second (a comparison giving -1, 0 or
 * 1 is something the C compiler cannot always reduce once inlined). */
typedef int (*ppl_cmp_ctx_fn)(void *ctx, const void *, const void *);
/* One of two pointers, `a` when `t`, chosen without a branch.
 * The outcome of a comparison in a sort is hard to guess, and each wrong
 * guess costs the CPU more than the few instructions this takes. The empty
 * asm hides where the mask came from; without it the compiler turns the
 * choice back into a branch on the comparison. */
static inline char *ppl_pick(bool t, char *a, char *b) {
    uintptr_t m = (uintptr_t)0 - (uintptr_t)t;
    __asm__("" : "+r"(m));
    return (char *)(((uintptr_t)a & m) | ((uintptr_t)b & ~m));
}

/* A stable sort. It sorts pointers to the elements, so a large
 * element such as a record moves once, at the end, not at every step.
 *
 * No step branches on what the compare function returns.
 * Runs of four are sorted by six compare-and-swaps of neighbours, which
 * keeps equal elements in order. Runs are then merged back and forth
 * between two lists of pointers, from both ends of each pair of runs at
 * once: the front takes the smallest element left and the back the
 * largest, so the two chains of work do not wait on each other. If the
 * compare function does not describe one order, the two ends do not meet
 * where they should; the pair is then left as it was, so the result is
 * always some order of the same elements and nothing is read out of
 * bounds. */
static inline __attribute__((always_inline)) void ppl_sort_ctx_in(char *base, int64_t n, int64_t es,
                                                                  ppl_cmp_ctx_fn cmp, void *ctx) {
    if (n < 2) return;
    char **p = ppl_alloc(sizeof(char *) * (size_t)n * 2);
    char **q = p + n;
    for (int64_t i = 0; i < n; i++) p[i] = base + i * es;
#define PPL_SWAP_IF(a, b)                                                                                    \
    do {                                                                                                     \
        char *x_ = p[a], *y_ = p[b];                                                                         \
        bool t_ = cmp(ctx, y_, x_);                                                                          \
        __asm__("" : "+r"(t_));                                                                              \
        p[a] = ppl_pick(t_, y_, x_);                                                                         \
        p[b] = ppl_pick(t_, x_, y_);                                                                         \
    } while (0)
    const int64_t run = 4;
    int64_t full = n - n % run;
    for (int64_t lo = 0; lo < full; lo += run) {
        PPL_SWAP_IF(lo, lo + 1);
        PPL_SWAP_IF(lo + 2, lo + 3);
        PPL_SWAP_IF(lo + 1, lo + 2);
        PPL_SWAP_IF(lo, lo + 1);
        PPL_SWAP_IF(lo + 2, lo + 3);
        PPL_SWAP_IF(lo + 1, lo + 2);
    }
#undef PPL_SWAP_IF
    /* The last one to three elements: a plain insertion sort. */
    for (int64_t i = full + 1; i < n; i++) {
        char *x = p[i];
        int64_t j = i;
        while (j > full && cmp(ctx, x, p[j - 1])) {
            p[j] = p[j - 1];
            j--;
        }
        p[j] = x;
    }
    for (int64_t w = run; w < n; w *= 2) {
        for (int64_t lo = 0; lo < n; lo += 2 * w) {
            int64_t mid = lo + w < n ? lo + w : n;
            int64_t hi = lo + 2 * w < n ? lo + 2 * w : n;
            if (mid >= hi || !cmp(ctx, p[mid], p[mid - 1])) {
                /* One run, or two already in order. */
                memcpy(q + lo, p + lo, sizeof(char *) * (size_t)(hi - lo));
                continue;
            }
            int64_t lf = lo, rf = mid, lb = mid - 1, rb = hi - 1, kf = lo, kb = hi - 1;
            for (int64_t s = (hi - lo) / 2; s > 0 && lf < mid && rf < hi && lb >= lo && rb >= mid; s--) {
                /* Front: the right element goes first only if it is less. */
                char *a = p[lf], *b = p[rf];
                bool t = cmp(ctx, b, a);
                __asm__("" : "+r"(t));
                q[kf++] = ppl_pick(t, b, a);
                rf += t;
                lf += !t;
                /* Back: the left element goes last only if the right one is less. */
                char *c = p[lb], *d = p[rb];
                bool u = cmp(ctx, d, c);
                __asm__("" : "+r"(u));
                q[kb--] = ppl_pick(u, c, d);
                lb -= u;
                rb -= !u;
            }
            /* What is left lies between the two ends. */
            while (kf <= kb && lf <= lb && rf <= rb && lf < mid && rf < hi) {
                char *a = p[lf], *b = p[rf];
                bool t = cmp(ctx, b, a);
                __asm__("" : "+r"(t));
                q[kf++] = ppl_pick(t, b, a);
                rf += t;
                lf += !t;
            }
            while (kf <= kb && lf <= lb && lf < mid) q[kf++] = p[lf++];
            while (kf <= kb && rf <= rb && rf < hi) q[kf++] = p[rf++];
            if (kf != kb + 1 || lf != lb + 1 || rf != rb + 1)
                memcpy(q + lo, p + lo, sizeof(char *) * (size_t)(hi - lo));
        }
        char **t = p;
        p = q;
        q = t;
    }
    /* p[k] is the element that goes to place k. Each cycle of moves is
     * followed with one element set aside, so every element moves once
     * and no copy of the whole array is made. A place done is
     * marked by pointing at itself. */
    char small[256];
    char *tmp = es <= (int64_t)sizeof small ? small : NULL;
    for (int64_t k = 0; k < n; k++) {
        char *at = base + k * es;
        if (p[k] == at) continue;
        if (!tmp) tmp = ppl_alloc((size_t)es);
        memcpy(tmp, at, (size_t)es);
        int64_t j = k;
        for (;;) {
            char *from = p[j];
            p[j] = base + j * es;
            if (from == at) {
                memcpy(base + j * es, tmp, (size_t)es);
                break;
            }
            memcpy(base + j * es, from, (size_t)es);
            j = (int64_t)(from - base) / es;
        }
    }
    if (tmp && tmp != small) ppl_free(tmp);
    ppl_free(p < q ? p : q);
}

/* The same, called: for a comparison the compiler does not know. With a
 * known one, the code calls ppl_sort_ctx_in, so the comparison is inlined
 * into the loops. */
PPL_UNUSED static void ppl_sort_ctx(char *base, int64_t n, int64_t es, ppl_cmp_ctx_fn cmp, void *ctx) {
    ppl_sort_ctx_in(base, n, es, cmp, ctx);
}

static int ppl_cmp_plain(void *ctx, const void *a, const void *b) { return (*(ppl_cmp_fn *)ctx)(a, b) < 0; }

PPL_UNUSED static void ppl_sort(char *base, int64_t n, int64_t es, ppl_cmp_fn cmp) {
    ppl_sort_ctx(base, n, es, ppl_cmp_plain, &cmp);
}

/* A sort in the natural order, inlined where it is called with a known
 * comparison. */
static inline __attribute__((always_inline)) void ppl_sort_in(char *base, int64_t n, int64_t es, ppl_cmp_fn cmp) {
    ppl_sort_ctx_in(base, n, es, ppl_cmp_plain, &cmp);
}

PPL_UNUSED static void ppl_reverse(char *base, int64_t n, int64_t es) {
    if (n < 2) return;
    char *t = ppl_alloc((size_t)es);
    for (int64_t i = 0, j = n - 1; i < j; i++, j--) {
        memcpy(t, base + i * es, (size_t)es);
        memcpy(base + i * es, base + j * es, (size_t)es);
        memcpy(base + j * es, t, (size_t)es);
    }
    ppl_free(t);
}

/* Hashing for map keys and set items. */
PPL_UNUSED static uint64_t ppl_mix(uint64_t x) {
    x += UINT64_C(0x9e3779b97f4a7c15);
    x = (x ^ (x >> 30)) * UINT64_C(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)) * UINT64_C(0x94d049bb133111eb);
    return x ^ (x >> 31);
}

PPL_UNUSED static uint64_t ppl_hash_bytes(const char *p, int64_t n) {
    uint64_t h = UINT64_C(0xcbf29ce484222325);
    for (int64_t i = 0; i < n; i++) h = (h ^ (unsigned char)p[i]) * UINT64_C(0x100000001b3);
    return ppl_mix(h);
}

PPL_UNUSED static uint64_t ppl_hash_comb(uint64_t h, uint64_t x) { return ppl_mix(h * 31 + x); }

PPL_UNUSED static uint64_t ppl_hash_f64(double d) {
    if (d == 0) d = 0; /* -0.0 and 0.0 are equal, so they hash alike */
    uint64_t u;
    memcpy(&u, &d, sizeof u);
    return ppl_mix(u);
}

/* A map or a set: a header, then the entries in the order they were added,
 * then a separate table of entry numbers for lookups (open addressing).
 * A removed entry stays where it is, marked dead, until the map grows. */
typedef struct { uint64_t hash; bool alive; } ppl_eh;
typedef struct { int64_t rc, len, used, cap; int64_t *tab; int64_t tcap; } ppl_mh;
typedef struct { ppl_mh *h; } ppl_map;

/* What the runtime needs to know about one map or set type. */
typedef struct {
    int64_t es, ko, vo, ks, vs;
    uint64_t (*hash)(const void *key);
    ppl_eq_fn eq;
    ppl_share_fn share; /* retains a value, or NULL */
    ppl_share_fn vrl;   /* releases a value, or NULL */
    ppl_share_fn krt;   /* retains a key, or NULL */
    ppl_share_fn krl;   /* releases a key, or NULL */
} ppl_map_ty;

PPL_UNUSED static int64_t ppl_map_len(ppl_map m) { return m.h ? m.h->len : 0; }
PPL_UNUSED static char *ppl_mdata(ppl_map m) { return (char *)(m.h + 1); }
PPL_UNUSED static ppl_map ppl_map_shared(ppl_map m) { if (m.h) PPL_INC(m.h->rc); return m; }
PPL_UNUSED static void ppl_sh_map(void *p) { ppl_map *m = p; if (m->h) PPL_INC(m->h->rc); }

/* Retains (or with `rl` releases) the key and value of a live entry. */
static void ppl_me_hold(const ppl_map_ty *t, char *e, bool rl) {
    if (!((ppl_eh *)e)->alive) return;
    ppl_share_fn k = rl ? t->krl : t->krt, v = rl ? t->vrl : t->share;
    if (k) k(e + t->ko);
    if (v) v(e + t->vo);
}

static void ppl_mh_free(ppl_mh *h) {
    ppl_free(h->tab);
    ppl_free(h);
}

/* Lets go of what a map or set that nothing holds has in it, and frees it. */
static void ppl_mh_drop(ppl_mh *h, const ppl_map_ty *t) {
    for (int64_t j = 0; j < h->used; j++) ppl_me_hold(t, (char *)(h + 1) + j * t->es, true);
    ppl_mh_free(h);
}

/* Lets go of the map or set in *p and empties the place. */
PPL_UNUSED static void ppl_map_rl(void *p, const ppl_map_ty *t) {
    ppl_map *m = p;
    ppl_mh *h = m->h;
    m->h = NULL;
    if (!h || PPL_DEC(h->rc) > 0) return;
    ppl_mh_drop(h, t);
}

static void ppl_map_link(ppl_mh *h, uint64_t hash, int64_t j) {
    uint64_t mask = (uint64_t)h->tcap - 1;
    uint64_t s = hash & mask;
    while (h->tab[s] >= 0) s = (s + 1) & mask;
    h->tab[s] = j;
}

static int64_t ppl_map_find_h(ppl_map m, const ppl_map_ty *t, const void *key, uint64_t hash) {
    if (!m.h || !m.h->len) return -1;
    uint64_t mask = (uint64_t)m.h->tcap - 1;
    for (uint64_t s = hash & mask;; s = (s + 1) & mask) {
        int64_t j = m.h->tab[s];
        if (j < 0) return -1;
        ppl_eh *e = (ppl_eh *)(ppl_mdata(m) + j * t->es);
        if (e->alive && e->hash == hash && t->eq((char *)e + t->ko, key)) return j;
    }
}

/* The entry number of a key, or -1. */
PPL_UNUSED static int64_t ppl_map_find(ppl_map m, const ppl_map_ty *t, const void *key) {
    if (!m.h || !m.h->len) return -1;
    return ppl_map_find_h(m, t, key, t->hash(key));
}

static ppl_mh *ppl_mh_alloc(const ppl_map_ty *t, int64_t cap) {
    ppl_mh *h = ppl_alloc(sizeof(ppl_mh) + (size_t)(cap * t->es));
    h->rc = 1;
    h->len = 0;
    h->used = 0;
    h->cap = cap;
    h->tcap = cap * 2;
    h->tab = ppl_alloc((size_t)h->tcap * sizeof(int64_t));
    for (int64_t i = 0; i < h->tcap; i++) h->tab[i] = -1;
    return h;
}

/* A new buffer of `cap` entries holding the live entries of *m. */
static void ppl_map_rebuild(ppl_map *m, const ppl_map_ty *t, int64_t cap) {
    ppl_mh *o = m->h;
    ppl_mh *h = ppl_mh_alloc(t, cap);
    bool share = o && PPL_GET(o->rc) > 1;
    if (o) {
        for (int64_t j = 0; j < o->used; j++) {
            char *e = ppl_mdata(*m) + j * t->es;
            if (!((ppl_eh *)e)->alive) continue;
            char *d = (char *)(h + 1) + h->used * t->es;
            memcpy(d, e, (size_t)t->es);
            ppl_map_link(h, ((ppl_eh *)e)->hash, h->used);
            if (share) ppl_me_hold(t, d, false);
            h->used++;
            h->len++;
        }
        if (!share) ppl_mh_free(o);
        else if (PPL_DEC(o->rc) == 0) {
            /* The other holder let go meanwhile. */
            for (int64_t j = 0; j < o->used; j++) ppl_me_hold(t, (char *)(o + 1) + j * t->es, true);
            ppl_mh_free(o);
        }
    }
    m->h = h;
}

/* Makes *m's buffer its own, with room for `extra` new entries. */
static void ppl_map_own(ppl_map *m, const ppl_map_ty *t, int64_t extra) {
    ppl_mh *h = m->h;
    if (!h) {
        if (extra > 0) ppl_map_rebuild(m, t, 8);
        return;
    }
    if (h->used + extra > h->cap) {
        int64_t cap = 8;
        while (cap < (h->len + extra) * 2) cap *= 2;
        ppl_map_rebuild(m, t, cap);
        return;
    }
    if (PPL_GET(h->rc) > 1) {
        /* Copied as it is, so entry numbers stay the same. */
        ppl_mh *n = ppl_mh_alloc(t, h->cap);
        n->len = h->len;
        n->used = h->used;
        memcpy(n + 1, h + 1, (size_t)(h->used * t->es));
        memcpy(n->tab, h->tab, (size_t)h->tcap * sizeof(int64_t));
        for (int64_t j = 0; j < n->used; j++) ppl_me_hold(t, (char *)(n + 1) + j * t->es, false);
        if (PPL_DEC(h->rc) == 0) {
            for (int64_t j = 0; j < h->used; j++) ppl_me_hold(t, (char *)(h + 1) + j * t->es, true);
            ppl_mh_free(h);
        }
        m->h = n;
        return;
    }
    h->rc = 1;
}

/* The entry for `key`, added with a zero value when missing. */
PPL_UNUSED static void *ppl_map_slot(ppl_map *m, const ppl_map_ty *t, const void *key, bool *fresh) {
    ppl_map_own(m, t, 1);
    uint64_t hash = t->hash(key);
    int64_t j = ppl_map_find_h(*m, t, key, hash);
    if (j >= 0) {
        *fresh = false;
        return ppl_mdata(*m) + j * t->es;
    }
    ppl_mh *h = m->h;
    j = h->used++;
    char *e = ppl_mdata(*m) + j * t->es;
    memset(e, 0, (size_t)t->es);
    ((ppl_eh *)e)->hash = hash;
    ((ppl_eh *)e)->alive = true;
    memcpy(e + t->ko, key, (size_t)t->ks);
    if (t->krt) t->krt(e + t->ko);
    h->len++;
    ppl_map_link(h, hash, j);
    *fresh = true;
    return e;
}

/* Removes `key`; copies its value to `out` when given. */
PPL_UNUSED static bool ppl_map_del(ppl_map *m, const ppl_map_ty *t, const void *key, void *out) {
    if (ppl_map_find(*m, t, key) < 0) return false;
    ppl_map_own(m, t, 0);
    int64_t j = ppl_map_find(*m, t, key);
    char *e = ppl_mdata(*m) + j * t->es;
    if (t->krl) t->krl(e + t->ko);
    if (out) memcpy(out, e + t->vo, (size_t)t->vs);
    else if (t->vrl) t->vrl(e + t->vo);
    ((ppl_eh *)e)->alive = false;
    m->h->len--;
    return true;
}

PPL_UNUSED static void ppl_map_clear(ppl_map *m, const ppl_map_ty *t) { ppl_map_rl(m, t); }

/* The keys, or with `values` the values, in the order they were added. */
PPL_UNUSED static ppl_vec ppl_map_list(ppl_map m, const ppl_map_ty *t, bool values) {
    int64_t sz = values ? t->vs : t->ks, off = values ? t->vo : t->ko;
    ppl_vec r = ppl_vec_new(sz, ppl_map_len(m));
    char *d = ppl_vdata(r);
    if (m.h)
        for (int64_t j = 0; j < m.h->used; j++) {
            char *e = ppl_mdata(m) + j * t->es;
            if (!((ppl_eh *)e)->alive) continue;
            memcpy(d, e + off, (size_t)sz);
            ppl_share_fn h = values ? t->share : t->krt;
            if (h) h(d);
            d += sz;
        }
    return r;
}

/* `union` (0), `intersect` (1) and `difference` (2) of two sets. */
PPL_UNUSED static ppl_map ppl_set_op(ppl_map a, ppl_map b, const ppl_map_ty *t, int op) {
    ppl_map r = {NULL};
    bool fresh;
    if (a.h)
        for (int64_t j = 0; j < a.h->used; j++) {
            char *e = ppl_mdata(a) + j * t->es;
            if (!((ppl_eh *)e)->alive) continue;
            bool in_b = ppl_map_find(b, t, e + t->ko) >= 0;
            if (op == 0 || (op == 1) == in_b) ppl_map_slot(&r, t, e + t->ko, &fresh);
        }
    if (op == 0 && b.h)
        for (int64_t j = 0; j < b.h->used; j++) {
            char *e = ppl_mdata(b) + j * t->es;
            if (((ppl_eh *)e)->alive) ppl_map_slot(&r, t, e + t->ko, &fresh);
        }
    return r;
}

/* Equal keys with equal values, in any order; `veq` is NULL for a set. */
PPL_UNUSED static bool ppl_map_eq(ppl_map a, ppl_map b, const ppl_map_ty *t, ppl_eq_fn veq) {
    if (ppl_map_len(a) != ppl_map_len(b)) return false;
    if (!a.h || a.h == b.h) return true;
    for (int64_t j = 0; j < a.h->used; j++) {
        char *e = ppl_mdata(a) + j * t->es;
        if (!((ppl_eh *)e)->alive) continue;
        int64_t k = ppl_map_find(b, t, e + t->ko);
        if (k < 0) return false;
        if (veq && !veq(e + t->vo, ppl_mdata(b) + k * t->es + t->vo)) return false;
    }
    return true;
}

/* The messages of `index_error` and `key_error` (section 7.8). */
PPL_UNUSED static ppl_str ppl_index_msg(int64_t i, int64_t n) {
    char buf[96];
    snprintf(buf, sizeof buf, "index %" PRId64 " out of range for length %" PRId64, i, n);
    return ppl_cstr(buf);
}

PPL_UNUSED static ppl_str ppl_key_msg(ppl_str key, bool quote) {
    ppl_buf b = {0};
    ppl_buf_add(&b, "key ", 4);
    if (quote) ppl_buf_add(&b, "\"", 1);
    ppl_buf_str(&b, key);
    if (quote) ppl_buf_add(&b, "\"", 1);
    ppl_buf_add(&b, " not found", 10);
    return ppl_buf_done(&b);
}

PPL_NORETURN PPL_UNUSED static void ppl_index_bug(int64_t line) {
    ppl_panic_c(line, "internal error: an index proven in range was out of range");
}

/* ------------------------------------------------------------ program */

/* ------------------------------------------------------------ classes
 *
 * An object starts with a pointer to its class's descriptor. A descriptor
 * names the parent class, the table of virtual methods (one entry per
 * slot, a parent's slots first) and, for each interface the class
 * implements, the table of that interface's methods in its own order.
 * It also has the functions that release an object's fields and that
 * visit the objects it holds, for the cycle check below.
 *
 * An object is counted. A resource has one owner, which closes it; `rc`
 * counts the owner and the objects that refer to it, and only keeps the
 * memory, so a use after the close is found (section 9.2). In a resource,
 * `color` counts the uses through such objects that are going on, and
 * `root` is 1 once it is closed. */

typedef struct ppl_class ppl_class;
typedef struct ppl_obj {
    const ppl_class *cls;
    int64_t rc;
    uint32_t color;    /* for the cycle check */
    uint32_t root;     /* 1 + its place in the list of possible cycle roots, or 0 */
} ppl_obj;
typedef void (*ppl_fnptr)(void);
/* Calls a function on each object a value holds (section 12.3). */
typedef void (*ppl_visit)(ppl_obj *);
/* A function value (section 10.5): code that takes `env` first. The
 * environment of a closure is a counted block that starts with ppl_env. */
typedef struct {
    ppl_fnptr fn;
    void *env;
} ppl_fn;
typedef struct {
    int64_t rc;
    void (*drop)(void *env);
    void (*trace)(void *env, ppl_visit v);
} ppl_env;
typedef struct {
    uint32_t iface;
    const ppl_fnptr *fns;
} ppl_itab;
struct ppl_class {
    const char *name;
    const ppl_class *parent;
    const ppl_fnptr *vt;
    const ppl_itab *itabs;
    uint32_t nitabs;
    void (*drop)(ppl_obj *o);               /* releases the fields */
    void (*trace)(ppl_obj *o, ppl_visit v); /* visits the objects it holds */
    uint32_t cyclic;                        /* can reach an object of its own class */
    uint32_t size;
    void (*close)(ppl_obj *o);              /* a resource's close function */
};

/* Closes a resource known only by an interface it implements. */
PPL_UNUSED static void ppl_close_dyn(ppl_obj *o) {
    if (o) o->cls->close(o);
}

PPL_UNUSED static ppl_obj *ppl_new(size_t size, const ppl_class *cls) {
    ppl_obj *o = ppl_alloc(size);
    memset(o, 0, size);
    o->cls = cls;
    o->rc = 1;
    return o;
}

/* ------------------------------------------------------------ resources objects refer to
 * All of this happens in one thread (see ppl_sema's keeps.rs). */

PPL_UNUSED static ppl_obj *ppl_res_ref(ppl_obj *o) {
    if (o) o->rc++;
    return o;
}

/* Lets go of one of the counts; the last one frees the memory. */
PPL_UNUSED static void ppl_res_let(ppl_obj *o) {
    if (o && --o->rc == 0) ppl_free(o);
}

/* The resource o, read from the field `name` of an object. */
PPL_UNUSED static ppl_obj *ppl_res_use(ppl_obj *o, int64_t line, const char *name) {
    if (!o || o->root) {
        char m[200];
        snprintf(m, sizeof m, "the resource in `%s` is already closed", name);
        ppl_panic_c(line, m);
    }
    return o;
}

/* Ends the use noted in *pin, if any, and notes one of o, if any. */
PPL_UNUSED static void ppl_res_pin(ppl_obj **pin, ppl_obj *o) {
    if (o) o->color++;
    if (*pin) (*pin)->color--;
    *pin = o;
}

/* The owner closes o: from here on no object can use it. */
PPL_UNUSED static void ppl_res_close(ppl_obj *o) {
    if (o->color) {
        char m[200];
        snprintf(m, sizeof m, "a `%s` is closed while it is used through an object that refers to it",
                 o->cls->name);
        ppl_panic_c(0, m);
    }
    o->root = 1;
}

/* ------------------------------------------------------------ counting objects
 * The cycle check is trial deletion (Bacon and Rajan, as in Nim's ORC).
 * An object of a class that can reach itself whose count drops but stays
 * above zero may be part of a dead cycle, so it goes on a list of
 * candidates. When the candidates hold enough memory, and at the end of a
 * leak check, the list is checked: counts held inside the group reachable
 * from the candidates are taken away, and what is left at zero is garbage.
 * The walk passes through an array, map, error or closure only when the
 * object is that block's one holder, so a block held from outside keeps
 * what it holds alive. */

enum { PPL_BLACK, PPL_PURPLE, PPL_GRAY, PPL_WHITE };

PPL_STATE ppl_obj **ppl_cc_roots;
PPL_STATE int64_t ppl_cc_n, ppl_cc_cap, ppl_cc_bytes;
/* Set while the check frees garbage, so a count that drops then is not
 * taken for a new candidate. */
PPL_STATE int ppl_cc_busy;
#define PPL_CC_LIMIT (INT64_C(16) << 20)
#ifdef PPL_THREADS
/* Threads started and not yet finished. The cycle check runs only when
 * there are none, so nothing changes the counts while it works; the list
 * of candidates is guarded by a lock. */
PPL_STATE int64_t ppl_threads_live;
PPL_STATE pthread_mutex_t ppl_cc_mu PPL_INIT(PTHREAD_MUTEX_INITIALIZER);
#endif

static void ppl_cc_collect(void);

PPL_UNUSED static ppl_obj *ppl_obj_rt(ppl_obj *o) {
    if (o) PPL_INC(o->rc);
    return o;
}

/* Objects whose count reached zero wait here to be dropped, so freeing a
 * long chain of objects does not recurse once per object. */
PPL_STATE _Thread_local ppl_obj **ppl_dead;
PPL_STATE _Thread_local int64_t ppl_ndead, ppl_cdead;
PPL_STATE _Thread_local int ppl_draining;

static void ppl_obj_free(ppl_obj *o) {
    if (ppl_ndead == ppl_cdead) {
        ppl_cdead = ppl_cdead ? ppl_cdead * 2 : 64;
        ppl_dead = realloc(ppl_dead, (size_t)ppl_cdead * sizeof *ppl_dead);
        if (!ppl_dead) ppl_oom();
    }
    ppl_dead[ppl_ndead++] = o;
    if (ppl_draining) return;
    ppl_draining = 1;
    while (ppl_ndead) {
        ppl_obj *d = ppl_dead[--ppl_ndead];
        d->cls->drop(d);
        ppl_free(d);
    }
    ppl_draining = 0;
}

/* Puts o on the list of cycle candidates; true when the list has grown
 * enough to be checked. */
static bool ppl_cc_add(ppl_obj *o) {
    if (o->root || ppl_cc_n == UINT32_MAX - 1) return false;
    o->color = PPL_PURPLE;
    if (ppl_cc_n == ppl_cc_cap) {
        ppl_cc_cap = ppl_cc_cap ? ppl_cc_cap * 2 : 256;
        ppl_cc_roots = realloc(ppl_cc_roots, (size_t)ppl_cc_cap * sizeof *ppl_cc_roots);
        if (!ppl_cc_roots) ppl_oom();
    }
    ppl_cc_roots[ppl_cc_n++] = o;
    o->root = (uint32_t)ppl_cc_n;
    ppl_cc_bytes += o->cls->size;
    return ppl_cc_bytes >= PPL_CC_LIMIT;
}

/* Takes o, whose count reached zero, off the list; the last candidate
 * gets its place. A dead object may still wait to be dropped, so a check
 * that runs meanwhile must not find it there. */
static void ppl_cc_forget(ppl_obj *o) {
    if (!o->root) return;
    ppl_obj *last = ppl_cc_roots[--ppl_cc_n];
    ppl_cc_roots[o->root - 1] = last;
    last->root = o->root;
    o->root = 0;
    ppl_cc_bytes -= o->cls->size;
}

PPL_UNUSED static void ppl_obj_rl(ppl_obj *o) {
    if (!o) return;
#ifdef PPL_THREADS
    if (o->cls->cyclic) {
        /* The count and the candidate list change together, so a thread
         * that lets go of the last count never frees an object another
         * thread is putting on the list. */
        pthread_mutex_lock(&ppl_cc_mu);
        if (PPL_DEC(o->rc) == 0) {
            ppl_cc_forget(o);
            pthread_mutex_unlock(&ppl_cc_mu);
            ppl_obj_free(o);
            return;
        }
        bool full = !ppl_cc_busy && ppl_cc_add(o);
        pthread_mutex_unlock(&ppl_cc_mu);
        if (full) ppl_cc_collect();
        return;
    }
#endif
    if (PPL_DEC(o->rc) == 0) {
        ppl_cc_forget(o);
        ppl_obj_free(o);
        return;
    }
    if (!o->cls->cyclic || ppl_cc_busy) return;
    if (ppl_cc_add(o)) ppl_cc_collect();
}

PPL_UNUSED static void ppl_rt_obj(void *p) { ppl_obj_rt(*(ppl_obj **)p); }

PPL_UNUSED static void ppl_rl_obj(void *p) {
    ppl_obj *o = *(ppl_obj **)p;
    *(ppl_obj **)p = NULL;
    ppl_obj_rl(o);
}

/* Function values. */
PPL_UNUSED static ppl_fn ppl_fn_rt(ppl_fn f) {
    if (f.env) PPL_INC(((ppl_env *)f.env)->rc);
    return f;
}

static void ppl_env_free(void *env) {
    ((ppl_env *)env)->drop(env);
    ppl_free(env);
}

PPL_UNUSED static void ppl_fn_rl(ppl_fn f) {
    ppl_env *e = f.env;
    if (e && PPL_DEC(e->rc) == 0) ppl_free_deep(ppl_env_free, e);
}

PPL_UNUSED static void ppl_rt_fnv(void *p) { ppl_fn_rt(*(ppl_fn *)p); }

PPL_UNUSED static void ppl_rl_fnv(void *p) {
    ppl_fn f = *(ppl_fn *)p;
    *(ppl_fn *)p = (ppl_fn){NULL, NULL};
    ppl_fn_rl(f);
}

/* Visits the objects in a closure's captures, when the object being
 * walked is the closure's one holder. */
PPL_UNUSED static void ppl_tr_fnv(void *p, ppl_visit v) {
    ppl_env *e = ((ppl_fn *)p)->env;
    if (e && e->rc == 1) e->trace(e, v);
}

PPL_UNUSED static void ppl_tr_obj(void *p, ppl_visit v) {
    ppl_obj *o = *(ppl_obj **)p;
    if (o) v(o);
}

/* The walks keep their own stack, so a long chain of objects does not
 * use up the C stack. */
PPL_STATE ppl_obj **ppl_cc_stk;
PPL_STATE int64_t ppl_cc_ns, ppl_cc_cs;

static void ppl_cc_push(ppl_obj *o) {
    if (ppl_cc_ns == ppl_cc_cs) {
        ppl_cc_cs = ppl_cc_cs ? ppl_cc_cs * 2 : 256;
        ppl_cc_stk = realloc(ppl_cc_stk, (size_t)ppl_cc_cs * sizeof *ppl_cc_stk);
        if (!ppl_cc_stk) ppl_oom();
    }
    ppl_cc_stk[ppl_cc_ns++] = o;
}

/* Mark gray: take away the counts held inside the group. */
static void ppl_cc_dec(ppl_obj *o) {
    o->rc--;
    if (o->color != PPL_GRAY) {
        o->color = PPL_GRAY;
        ppl_cc_push(o);
    }
}
static void ppl_cc_gray(ppl_obj *o) {
    if (o->color == PPL_GRAY) return;
    o->color = PPL_GRAY;
    ppl_cc_push(o);
    while (ppl_cc_ns) {
        ppl_obj *x = ppl_cc_stk[--ppl_cc_ns];
        x->cls->trace(x, ppl_cc_dec);
    }
}

/* Mark black: an object still held from outside, and all it reaches,
 * get their counts back. */
static void ppl_cc_inc(ppl_obj *o) {
    o->rc++;
    if (o->color != PPL_BLACK) {
        o->color = PPL_BLACK;
        ppl_cc_push(o);
    }
}
static void ppl_cc_black(ppl_obj *o) {
    size_t base = (size_t)ppl_cc_ns;
    o->color = PPL_BLACK;
    ppl_cc_push(o);
    while ((size_t)ppl_cc_ns > base) {
        ppl_obj *x = ppl_cc_stk[--ppl_cc_ns];
        x->cls->trace(x, ppl_cc_inc);
    }
}

/* Scan: gray objects left at zero are white (garbage) for now. */
static void ppl_cc_scan_push(ppl_obj *o) {
    if (o->color == PPL_GRAY) ppl_cc_push(o);
}
static void ppl_cc_scan(ppl_obj *o) {
    ppl_cc_scan_push(o);
    while (ppl_cc_ns) {
        ppl_obj *x = ppl_cc_stk[--ppl_cc_ns];
        if (x->color != PPL_GRAY) continue;
        if (x->rc > 0) {
            ppl_cc_black(x);
        } else {
            x->color = PPL_WHITE;
            x->cls->trace(x, ppl_cc_scan_push);
        }
    }
}

/* The garbage found, gathered before any of it is freed. */
PPL_STATE ppl_obj **ppl_cc_white;
PPL_STATE int64_t ppl_cc_nw, ppl_cc_cw;

static void ppl_cc_take(ppl_obj *o) {
    if (o->color != PPL_WHITE) return;
    o->color = PPL_BLACK;
    if (ppl_cc_nw == ppl_cc_cw) {
        ppl_cc_cw = ppl_cc_cw ? ppl_cc_cw * 2 : 64;
        ppl_cc_white = realloc(ppl_cc_white, (size_t)ppl_cc_cw * sizeof *ppl_cc_white);
        if (!ppl_cc_white) ppl_oom();
    }
    ppl_cc_white[ppl_cc_nw++] = o;
    ppl_cc_push(o);
}
static void ppl_cc_gather(ppl_obj *o) {
    ppl_cc_take(o);
    while (ppl_cc_ns) {
        ppl_obj *x = ppl_cc_stk[--ppl_cc_ns];
        x->cls->trace(x, ppl_cc_take);
    }
}

static void ppl_cc_restore(ppl_obj *o) { o->rc++; }

static void ppl_cc_collect(void) {
#ifdef PPL_THREADS
    if (PPL_GET(ppl_threads_live) > 0) return;
#endif
    if (ppl_cc_busy) return;
    ppl_cc_busy = 1;
    for (int64_t i = 0; i < ppl_cc_n; i++) ppl_cc_gray(ppl_cc_roots[i]);
    for (int64_t i = 0; i < ppl_cc_n; i++) ppl_cc_scan(ppl_cc_roots[i]);
    ppl_cc_nw = 0;
    for (int64_t i = 0; i < ppl_cc_n; i++) {
        ppl_obj *o = ppl_cc_roots[i];
        o->root = 0;
        ppl_cc_gather(o);
    }
    ppl_cc_n = 0;
    ppl_cc_bytes = 0;
    /* Put back the counts the trial took from what the garbage holds,
     * hold each piece of garbage once more so none is freed while the
     * others let go of it, release the fields, then free them all. Blocks
     * that then wait to be freed may hold a piece, so they go first. */
    for (int64_t i = 0; i < ppl_cc_nw; i++) ppl_cc_white[i]->cls->trace(ppl_cc_white[i], ppl_cc_restore);
    for (int64_t i = 0; i < ppl_cc_nw; i++) ppl_cc_white[i]->rc++;
    int64_t waiting = ppl_nwfree;
    for (int64_t i = 0; i < ppl_cc_nw; i++) ppl_cc_white[i]->cls->drop(ppl_cc_white[i]);
    ppl_free_waiting(waiting);
    for (int64_t i = 0; i < ppl_cc_nw; i++) ppl_free(ppl_cc_white[i]);
    ppl_cc_nw = 0;
    ppl_cc_busy = 0;
}

PPL_UNUSED static bool ppl_isa(const ppl_obj *o, const ppl_class *cls) {
    for (const ppl_class *k = o->cls; k; k = k->parent)
        if (k == cls) return true;
    return false;
}

PPL_UNUSED static const ppl_itab *ppl_itab_of(const ppl_obj *o, uint32_t iface) {
    for (const ppl_class *k = o->cls; k; k = k->parent)
        for (uint32_t i = 0; i < k->nitabs; i++)
            if (k->itabs[i].iface == iface) return &k->itabs[i];
    return NULL;
}

PPL_UNUSED static bool ppl_impl(const ppl_obj *o, uint32_t iface) {
    return ppl_itab_of(o, iface) != NULL;
}

/* Whether two references are to the same object (section 5.9). */
PPL_UNUSED static bool ppl_same(const ppl_obj *a, const ppl_obj *b) {
    return a == b;
}

/* Method `k` of interface `iface` on an object the checker proved has it. */
PPL_UNUSED static ppl_fnptr ppl_ifn(const ppl_obj *o, uint32_t iface, uint32_t k) {
    const ppl_itab *t = ppl_itab_of(o, iface);
    if (!t) ppl_unreachable();
    return t->fns[k];
}

/* ------------------------------------------------------------ tests
 * Used only by `pplc test` (section 19.8). Each result goes to the report
 * as a line `kind id length` followed by that many bytes and a newline:
 * the place (`file:line`, or nothing), a newline, then the message. */

PPL_UNUSED static void ppl_test_rec(const char *kind, ppl_str file, int64_t line, const char *what, ppl_str msg) {
    if (!ppl_test_report) return;
    ppl_buf b = {0};
    if (file.len) {
        char num[32];
        ppl_buf_str(&b, file);
        snprintf(num, sizeof num, ":%" PRId64, line);
        ppl_buf_add(&b, num, (int64_t)strlen(num));
    }
    ppl_buf_add(&b, "\n", 1);
    ppl_buf_add(&b, what, (int64_t)strlen(what));
    ppl_buf_str(&b, msg);
    fprintf(ppl_test_report, "%s %" PRId64 " %" PRId64 "\n", kind, ppl_test_id, b.len);
    fwrite(b.p, 1, (size_t)b.len, ppl_test_report);
    fputc('\n', ppl_test_report);
    fflush(ppl_test_report);
    ppl_buf_free(&b);
}

PPL_UNUSED static void ppl_test_at(const char *kind, int64_t pos, ppl_str msg) {
    const char *f = PPL_POS_FILE(pos);
    ppl_test_rec(kind, (ppl_str){f, (int64_t)strlen(f)}, PPL_POS_LINE(pos), "", msg);
}

/* A folder that ppl_rm_tree is inside: its name in the folder around it,
 * and which folder that is. */
typedef struct { char *name; dev_t dev; ino_t ino; } ppl_rm_level;

/* Removes the first thing in the open folder d that can go, or opens the
 * first folder in it that is not empty: then *down is that folder and
 * *name its name, from malloc. *end tells that nothing is left. */
static int ppl_rm_step(DIR *d, int *down, char **name, bool *end) {
    struct dirent *e;
    for (;;) {
        errno = 0;
        if (!(e = readdir(d))) {
            *end = true;
            return errno;
        }
        if (!strcmp(e->d_name, ".") || !strcmp(e->d_name, "..")) continue;
        struct stat st;
        if (fstatat(dirfd(d), e->d_name, &st, AT_SYMLINK_NOFOLLOW) != 0) return errno;
        if (unlinkat(dirfd(d), e->d_name, S_ISDIR(st.st_mode) ? AT_REMOVEDIR : 0) == 0) continue;
        if (!S_ISDIR(st.st_mode) || (errno != ENOTEMPTY && errno != EEXIST)) return errno;
        *down = openat(dirfd(d), e->d_name, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
        if (*down < 0) return errno;
        if (!(*name = strdup(e->d_name))) ppl_oom();
        return 0;
    }
}

/* Removes path and everything under it, and gives 0 or an errno. Links
 * are removed, not followed, also when another program puts one in the
 * place of a folder meanwhile. One folder is open at a time and names are
 * looked up from it, so neither the depth nor the length of a path is
 * limited. */
PPL_UNUSED static int ppl_rm_tree(const char *path) {
    struct stat st;
    if (lstat(path, &st) != 0) return errno;
    if (!S_ISDIR(st.st_mode)) return unlink(path) == 0 ? 0 : errno;
    int fd = open(path, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (fd < 0) return errno;
    ppl_rm_level *up = NULL;
    int64_t n = 0, cap = 0;
    int err = 0;
    for (;;) {
        DIR *d = fdopendir(fd);
        if (!d) {
            err = errno;
            close(fd);
            break;
        }
        bool end = false;
        int next = -1;
        char *name = NULL;
        if (fstat(fd, &st) != 0) err = errno;
        if (!err) err = ppl_rm_step(d, &next, &name, &end);
        if (!err && !end) {
            if (n == cap) {
                cap = cap ? cap * 2 : 16;
                if (!(up = realloc(up, (size_t)cap * sizeof *up))) ppl_oom();
            }
            up[n++] = (ppl_rm_level){name, st.st_dev, st.st_ino};
        } else if (!err && n > 0) {
            /* Back to the folder around it, if it has not been moved. */
            ppl_rm_level l = up[--n];
            next = openat(fd, "..", O_RDONLY | O_DIRECTORY | O_CLOEXEC);
            if (next < 0 || fstat(next, &st) != 0) err = errno;
            else if (st.st_dev != l.dev || st.st_ino != l.ino) err = ENOENT;
            else if (unlinkat(next, l.name, AT_REMOVEDIR) != 0) err = errno;
            free(l.name);
        }
        closedir(d);
        if (err && next >= 0) close(next);
        if (err || next < 0) break;
        fd = next;
    }
    while (n > 0) free(up[--n].name);
    free(up);
    return err ? err : rmdir(path) == 0 ? 0 : errno;
}

/* The folders `test.temp_dir()` made for the running test. */
PPL_STATE char **ppl_test_dirs;
PPL_STATE int64_t ppl_test_ndirs, ppl_test_cdirs;

PPL_UNUSED static void ppl_test_cleanup(void) {
    for (int64_t i = 0; i < ppl_test_ndirs; i++) ppl_rm_tree(ppl_test_dirs[i]);
    ppl_test_ndirs = 0;
}

PPL_UNUSED static ppl_str ppl_test_temp_dir(int64_t pos) {
    const char *base = getenv("TMPDIR");
    if (!base || !*base) base = "/tmp";
    size_t n = strlen(base) + 24;
    char *dir = ppl_alloc(n);
    snprintf(dir, n, "%s/ppl-test-XXXXXX", base);
    if (!mkdtemp(dir)) ppl_panic_c(pos, "test.temp_dir() could not make a folder");
    if (ppl_test_ndirs == ppl_test_cdirs) {
        ppl_test_cdirs = ppl_test_cdirs ? ppl_test_cdirs * 2 : 4;
        char **d = ppl_alloc((size_t)ppl_test_cdirs * sizeof *d);
        if (ppl_test_ndirs) memcpy(d, ppl_test_dirs, (size_t)ppl_test_ndirs * sizeof *d);
        ppl_test_dirs = d;
    }
    ppl_test_dirs[ppl_test_ndirs++] = dir;
    return (ppl_str){dir, (int64_t)strlen(dir)};
}

/* A failed check ends the test and its process; the runner starts a new
 * process for the tests after it, since nothing unwinds the stack. */
PPL_NORETURN PPL_UNUSED static void ppl_test_fail(int64_t pos, ppl_str msg) {
    fflush(stdout);
    ppl_test_at("fail", pos, msg);
    ppl_test_cleanup();
    exit(1);
}

PPL_NORETURN PPL_UNUSED static void ppl_test_skip(int64_t pos, ppl_str reason) {
    fflush(stdout);
    ppl_test_at("skip", pos, reason);
    ppl_test_cleanup();
    exit(0);
}

PPL_NORETURN PPL_UNUSED static void ppl_test_fail_buf(int64_t pos, ppl_buf *b) {
    ppl_test_fail(pos, (ppl_str){b->p, b->len});
}

/* Descriptions of values in failure messages. */
PPL_UNUSED static void ppl_desc_cstr(ppl_buf *b, const char *s) { ppl_buf_add(b, s, (int64_t)strlen(s)); }

PPL_UNUSED static void ppl_desc_q(ppl_buf *b, ppl_str s, bool bytes) {
    if (bytes) ppl_buf_add(b, "b", 1);
    ppl_buf_add(b, "\"", 1);
    for (int64_t i = 0; i < s.len; i++) {
        unsigned char c = (unsigned char)s.p[i];
        char esc[8];
        switch (c) {
        case '"': ppl_buf_add(b, "\\\"", 2); break;
        case '\\': ppl_buf_add(b, "\\\\", 2); break;
        case '\n': ppl_buf_add(b, "\\n", 2); break;
        case '\t': ppl_buf_add(b, "\\t", 2); break;
        case '\r': ppl_buf_add(b, "\\r", 2); break;
        default:
            if (c < 0x20 || c == 0x7f || (bytes && c >= 0x80)) {
                snprintf(esc, sizeof esc, "\\x%02x", c);
                ppl_buf_add(b, esc, 4);
            } else {
                ppl_buf_add(b, (const char *)&s.p[i], 1);
            }
        }
    }
    ppl_buf_add(b, "\"", 1);
}

PPL_UNUSED static void ppl_desc_plain_error(ppl_buf *b, const ppl_err_head *e) {
    ppl_desc_cstr(b, "error(");
    ppl_desc_q(b, e->message, false);
    ppl_desc_cstr(b, ")");
}

/* ------------------------------------------------------------ threads
 * Section 11. Each `spawn` makes a block that starts with a ppl_thread
 * head, followed by the arguments and the result; the code made for the
 * spawned function fills it in. `wait` joins the thread, takes the result
 * and frees the block. A thread that a function leaves without waiting
 * for (a `return` or `try` that leaves early) is joined on the way out. */
#ifdef PPL_THREADS

typedef struct ppl_thread {
    pthread_t id;
    int64_t roff;    /* where the result is, from the head */
    ppl_share_fn rl; /* releases the result, or NULL */
    void *(*run)(void *);
} ppl_thread;

static void *ppl_thread_main(void *p) {
    char here;
    pthread_attr_t attr;
    size_t size = 0;
    /* The thread was made with the default size. */
    if (pthread_attr_init(&attr) == 0) {
        if (pthread_attr_getstacksize(&attr, &size) != 0) size = 0;
        pthread_attr_destroy(&attr);
    }
    ppl_stack_watch(&here, size);
    void *r = ((ppl_thread *)p)->run(p);
    ppl_stack_unwatch();
    return r;
}

PPL_UNUSED static void ppl_thread_start(ppl_thread *t, void *(*run)(void *), int64_t line) {
    PPL_INC(ppl_threads_live);
    t->run = run;
    if (pthread_create(&t->id, NULL, ppl_thread_main, t) != 0) {
        PPL_DEC(ppl_threads_live);
        ppl_panic_c(line, "cannot start a thread");
    }
}

/* The locks this thread holds. Locks are not re-entrant (section 11.4). The
 * checker refuses a `lock` written inside another; a function that a `lock`
 * block calls may still name the same value, which is found here. */
typedef struct ppl_shared ppl_shared;
PPL_STATE _Thread_local ppl_shared **ppl_held;
PPL_STATE _Thread_local int64_t ppl_nheld, ppl_cheld;

/* A thread's last step. */
PPL_UNUSED static void ppl_thread_end(void) {
    free(ppl_dead);
    ppl_dead = NULL;
    ppl_cdead = 0;
    free(ppl_wfree);
    ppl_wfree = NULL;
    ppl_cwfree = 0;
    free(ppl_held);
    ppl_held = NULL;
    ppl_cheld = 0;
    PPL_DEC(ppl_threads_live);
}

/* Waits for the thread to finish; its result. */
PPL_UNUSED static void *ppl_thread_join(ppl_thread *t) {
    pthread_join(t->id, NULL);
    return (char *)t + t->roff;
}

/* Waits for a thread whose result nobody takes, and empties the place. */
PPL_UNUSED static void ppl_rl_thr(void *p) {
    ppl_thread *t = *(ppl_thread **)p;
    *(ppl_thread **)p = NULL;
    if (!t) return;
    void *r = ppl_thread_join(t);
    if (t->rl) t->rl(r);
    ppl_free(t);
}

/* A thread has one holder, so there is never a second count to take. */
PPL_UNUSED static void ppl_rt_thr(void *p) { (void)p; }

/* `wait` on an array of threads: the results in order, as a new array. */
PPL_UNUSED static ppl_vec ppl_wait_all(ppl_vec *a, int64_t es) {
    int64_t n = ppl_vec_len(*a);
    ppl_vec r = es ? ppl_vec_new(es, n) : (ppl_vec){NULL};
    ppl_thread **ts = (ppl_thread **)ppl_vdata(*a);
    for (int64_t i = 0; i < n; i++) {
        ppl_thread *t = ts[i];
        ts[i] = NULL;
        if (!t) continue;
        void *res = ppl_thread_join(t);
        if (es) memcpy(ppl_vdata(r) + i * es, res, (size_t)es);
        ppl_free(t);
    }
    ppl_vec_rl(a, sizeof(ppl_thread *), ppl_rl_thr);
    return r;
}

/* A `shared` value: a reader-writer lock, then the value. */
struct ppl_shared {
    pthread_rwlock_t lk;
    ppl_share_fn rl; /* releases the value, or NULL */
    __attribute__((aligned(16))) unsigned char data[];
};

PPL_UNUSED static ppl_shared *ppl_shared_new(size_t n, ppl_share_fn rl) {
    ppl_shared *s = ppl_alloc(sizeof *s + n);
    pthread_rwlock_init(&s->lk, NULL);
    s->rl = rl;
    memset(s->data, 0, n);
    return s;
}

PPL_UNUSED static void ppl_shared_free(ppl_shared *s) {
    if (!s) return;
    if (s->rl) s->rl(s->data);
    pthread_rwlock_destroy(&s->lk);
    ppl_free(s);
}

/* An atomic is a value on the heap that every holder points to. */
PPL_UNUSED static void *ppl_atomic_new(size_t n) {
    void *p = ppl_alloc(n);
    memset(p, 0, n);
    return p;
}

/* The values of one `lock` in address order, so two threads that lock
 * the same values take them in the same order and cannot wait for each
 * other forever. The same value passed in twice is taken once. */
PPL_UNUSED static void ppl_lock_order(ppl_shared **s, int n) {
    for (int i = 1; i < n; i++)
        for (int j = i; j > 0 && (uintptr_t)s[j] < (uintptr_t)s[j - 1]; j--) {
            ppl_shared *x = s[j];
            s[j] = s[j - 1];
            s[j - 1] = x;
        }
}

static bool ppl_lock_held(const ppl_shared *s) {
    for (int64_t i = 0; i < ppl_nheld; i++)
        if (ppl_held[i] == s) return true;
    return false;
}

static void ppl_lock_note(ppl_shared *s) {
    if (ppl_nheld == ppl_cheld) {
        ppl_cheld = ppl_cheld ? ppl_cheld * 2 : 8;
        ppl_held = realloc(ppl_held, (size_t)ppl_cheld * sizeof *ppl_held);
        if (!ppl_held) ppl_oom();
    }
    ppl_held[ppl_nheld++] = s;
}

static void ppl_unlock(ppl_shared *s) {
    for (int64_t i = ppl_nheld - 1; i >= 0; i--)
        if (ppl_held[i] == s) {
            ppl_held[i] = ppl_held[--ppl_nheld];
            break;
        }
    pthread_rwlock_unlock(&s->lk);
}

PPL_UNUSED static void ppl_lock_n(ppl_shared **s, int n, bool read, int64_t line) {
    ppl_lock_order(s, n);
    for (int i = 0; i < n; i++) {
        if (i && s[i] == s[i - 1]) continue;
        if (ppl_lock_held(s[i]))
            ppl_panic_c(line, "lock: this thread already holds the lock, and locks are not re-entrant");
        int e = read ? pthread_rwlock_rdlock(&s[i]->lk) : pthread_rwlock_wrlock(&s[i]->lk);
        if (e) ppl_panic_at(line, "lock: ", (ppl_str){strerror(e), (int64_t)strlen(strerror(e)), NULL});
        ppl_lock_note(s[i]);
    }
}

PPL_UNUSED static void ppl_unlock_n(ppl_shared **s, int n) {
    for (int i = n - 1; i >= 0; i--) {
        if (i && s[i] == s[i - 1]) continue;
        ppl_unlock(s[i]);
    }
}

PPL_UNUSED static struct timespec ppl_deadline(int64_t ns) {
    struct timespec t;
    clock_gettime(CLOCK_REALTIME, &t);
    if (ns < 0) ns = 0;
    t.tv_sec += (time_t)(ns / 1000000000);
    t.tv_nsec += (long)(ns % 1000000000);
    if (t.tv_nsec >= 1000000000) {
        t.tv_sec++;
        t.tv_nsec -= 1000000000;
    }
    return t;
}

/* `lock nowait` / `lock wait`: 0 when every lock was taken (the case `acquired`), 1 when
 * one was held (`busy`), 2 when `timeout` passed first (`timed_out`). A
 * negative timeout tries once. A lock this thread holds already could only
 * be waited for in vain, so that gives up at once. */
PPL_UNUSED static int32_t ppl_trylock_n(ppl_shared **s, int n, bool read, int64_t timeout) {
    ppl_lock_order(s, n);
    struct timespec at = ppl_deadline(timeout);
    for (int i = 0; i < n; i++) {
        if (i && s[i] == s[i - 1]) continue;
        int e;
        if (ppl_lock_held(s[i])) e = EDEADLK;
        else if (timeout < 0) e = read ? pthread_rwlock_tryrdlock(&s[i]->lk) : pthread_rwlock_trywrlock(&s[i]->lk);
        else e = read ? pthread_rwlock_timedrdlock(&s[i]->lk, &at) : pthread_rwlock_timedwrlock(&s[i]->lk, &at);
        if (e) {
            ppl_unlock_n(s, i);
            return timeout < 0 ? 1 : 2;
        }
        ppl_lock_note(s[i]);
    }
    return 0;
}

/* Channels (section 11.7): a ring of values. One lock and one condition
 * cover all channels, which keeps `select` simple: a thread that waits on
 * several channels wakes up when any of them changes. */
typedef struct {
    int64_t es, cap, n, head;
    bool closed;
    char *buf;
    ppl_share_fn rl; /* releases a value, or NULL */
} ppl_chan;

PPL_STATE pthread_mutex_t ppl_chan_mu PPL_INIT(PTHREAD_MUTEX_INITIALIZER);
PPL_STATE pthread_cond_t ppl_chan_cv PPL_INIT(PTHREAD_COND_INITIALIZER);

PPL_UNUSED static ppl_chan *ppl_chan_new(int64_t es, int64_t cap, ppl_share_fn rl, int64_t line) {
    if (cap < 1) {
        char m[96];
        snprintf(m, sizeof m, "a channel's capacity must be at least 1, not %" PRId64, cap);
        ppl_panic_c(line, m);
    }
    if (cap > INT64_MAX / (es ? es : 1)) {
        char m[96];
        snprintf(m, sizeof m, "a channel's capacity of %" PRId64 " is too large", cap);
        ppl_panic_c(line, m);
    }
    ppl_chan *c = ppl_alloc(sizeof *c);
    c->es = es ? es : 1;
    c->cap = cap;
    c->n = 0;
    c->head = 0;
    c->closed = false;
    c->rl = rl;
    c->buf = ppl_alloc((size_t)(c->es * cap));
    return c;
}

/* Frees a channel at the end of its scope, letting go of the values
 * still in it. */
PPL_UNUSED static void ppl_chan_free(ppl_chan *c) {
    if (!c) return;
    if (c->rl)
        for (int64_t i = 0; i < c->n; i++) c->rl(c->buf + ((c->head + i) % c->cap) * c->es);
    ppl_free(c->buf);
    ppl_free(c);
}

PPL_UNUSED static void ppl_chan_put(ppl_chan *c, const void *v) {
    memcpy(c->buf + ((c->head + c->n) % c->cap) * c->es, v, (size_t)c->es);
    c->n++;
}

PPL_UNUSED static void ppl_chan_take(ppl_chan *c, void *out) {
    memcpy(out, c->buf + c->head * c->es, (size_t)c->es);
    c->head = (c->head + 1) % c->cap;
    c->n--;
}

PPL_NORETURN PPL_UNUSED static void ppl_chan_closed(int64_t line) {
    pthread_mutex_unlock(&ppl_chan_mu);
    ppl_panic_c(line, "send on a closed channel");
}

/* Blocks while the channel is full; the channel takes over the value. */
PPL_UNUSED static void ppl_chan_send(ppl_chan *c, const void *v, int64_t line) {
    pthread_mutex_lock(&ppl_chan_mu);
    while (!c->closed && c->n == c->cap) pthread_cond_wait(&ppl_chan_cv, &ppl_chan_mu);
    if (c->closed) ppl_chan_closed(line);
    ppl_chan_put(c, v);
    pthread_cond_broadcast(&ppl_chan_cv);
    pthread_mutex_unlock(&ppl_chan_mu);
}

/* Blocks while the channel is empty and open; false once it is closed
 * and empty. */
PPL_UNUSED static bool ppl_chan_recv(ppl_chan *c, void *out) {
    pthread_mutex_lock(&ppl_chan_mu);
    while (!c->closed && c->n == 0) pthread_cond_wait(&ppl_chan_cv, &ppl_chan_mu);
    bool got = c->n > 0;
    if (got) {
        ppl_chan_take(c, out);
        pthread_cond_broadcast(&ppl_chan_cv);
    }
    pthread_mutex_unlock(&ppl_chan_mu);
    return got;
}

PPL_UNUSED static void ppl_chan_close(ppl_chan *c) {
    pthread_mutex_lock(&ppl_chan_mu);
    c->closed = true;
    pthread_cond_broadcast(&ppl_chan_cv);
    pthread_mutex_unlock(&ppl_chan_mu);
}

/* One arm of a `select`: c is NULL when its guard left it out. For a
 * send, v is the value; for a receive, where the value goes, and ok says
 * whether one came. */
typedef struct {
    ppl_chan *c;
    void *v;
    bool send, ok;
} ppl_sel;

PPL_STATE _Thread_local uint64_t ppl_sel_seed;

/* Section 11.8: the arm that went ahead, or -1 when `default` or
 * `timeout` runs. timeout: -1 waits for ever, -2 is `default`. When
 * several arms are ready, the search starts at a random arm. */
PPL_UNUSED static int ppl_select(ppl_sel *a, int n, int64_t timeout, int64_t line) {
    int live = 0;
    for (int i = 0; i < n; i++) live += a[i].c != NULL;
    if (!live && timeout == -1) ppl_panic_c(line, "every arm of this select is left out by its guard, so it can never finish");
    if (!ppl_sel_seed) ppl_sel_seed = (uint64_t)(uintptr_t)&ppl_sel_seed ^ (uint64_t)time(NULL) ^ 0x9e3779b97f4a7c15u;
    struct timespec at = ppl_deadline(timeout);
    pthread_mutex_lock(&ppl_chan_mu);
    for (;;) {
        ppl_sel_seed ^= ppl_sel_seed << 13;
        ppl_sel_seed ^= ppl_sel_seed >> 7;
        ppl_sel_seed ^= ppl_sel_seed << 17;
        int start = (int)(ppl_sel_seed % (uint64_t)n);
        for (int k = 0; k < n; k++) {
            int i = (start + k) % n;
            ppl_chan *c = a[i].c;
            if (!c) continue;
            if (a[i].send) {
                if (c->closed) ppl_chan_closed(line);
                if (c->n < c->cap) {
                    ppl_chan_put(c, a[i].v);
                    pthread_cond_broadcast(&ppl_chan_cv);
                    pthread_mutex_unlock(&ppl_chan_mu);
                    return i;
                }
            } else if (c->n > 0 || c->closed) {
                a[i].ok = c->n > 0;
                if (a[i].ok) {
                    ppl_chan_take(c, a[i].v);
                    pthread_cond_broadcast(&ppl_chan_cv);
                }
                pthread_mutex_unlock(&ppl_chan_mu);
                return i;
            }
        }
        if (timeout == -2) break;
        if (timeout == -1) pthread_cond_wait(&ppl_chan_cv, &ppl_chan_mu);
        else if (pthread_cond_timedwait(&ppl_chan_cv, &ppl_chan_mu, &at) == ETIMEDOUT) break;
    }
    pthread_mutex_unlock(&ppl_chan_mu);
    return -1;
}

#endif
