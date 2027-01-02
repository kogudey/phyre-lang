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
#if defined(__linux__)
#include <stdio_ext.h>
#endif
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <inttypes.h>
#include <errno.h>
#include <float.h>
#ifdef _WIN32
#include "ppl_win.h"
#else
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
#endif

/* Threads (section 11): a program that uses them is compiled with
 * PPL_THREADS defined. Counts then change with atomic operations, so two
 * threads that hold the same block can let go of it at the same time
 * (section 12.6). Without threads they are plain increments. */
#ifdef PPL_THREADS
#include <pthread.h>
/* Light threads: where the runtime knows how to switch stacks
 * and has epoll and futexes. */
#if defined(__linux__) && (defined(__x86_64__) || defined(__aarch64__)) && !defined(PPL_NO_LIGHT)
#define PPL_LIGHT 1
#include <sched.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/mman.h>
#include <sys/syscall.h>
/* musl comes without the kernel's headers. */
#if __has_include(<linux/futex.h>)
#include <linux/futex.h>
#else
#define FUTEX_WAIT_PRIVATE 128
#define FUTEX_WAKE_PRIVATE 129
#endif
#endif
#include <setjmp.h>
#ifdef PPL_MAYBE_ALONE
/* The C of this file is the same in every program (section 15.10), so it asks
 * the start file whether this one has threads: counting without atomics is
 * about twice as fast. */
extern int ppl_many;
#define PPL_ALONE (!ppl_many)
#define PPL_INC(x) (ppl_many ? __atomic_add_fetch(&(x), 1, __ATOMIC_RELAXED) : ++(x))
#define PPL_DEC(x) (ppl_many ? __atomic_sub_fetch(&(x), 1, __ATOMIC_ACQ_REL) : --(x))
#else
#define PPL_ALONE false
#define PPL_INC(x) __atomic_add_fetch(&(x), 1, __ATOMIC_RELAXED)
#define PPL_DEC(x) __atomic_sub_fetch(&(x), 1, __ATOMIC_ACQ_REL)
#endif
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
/* A function that makes a large table once, as the lists of std.reflect: the
 * C compiler is to keep it small. Clang put every helper into such a
 * function at -O2 and took more than 5 GB for some dozens of records, and a
 * twelfth of that so. */
#define PPL_ONCE __attribute__((cold))

/* State shared by the whole program. When the program is split into one
 * C file per module, the header defines PPL_STATE as `extern`, and as
 * nothing in the file with `main`. */
#ifndef PPL_STATE
#define PPL_STATE static
#endif
/* A function that lists what the whole program has, as its error records.
 * When the program is split, the header defines PPL_TABLE as nothing: the
 * function is in the file with `main` alone, and the other files, which
 * only call it, are the same in every program that has their module. */
#ifndef PPL_TABLE
#define PPL_TABLE PPL_UNUSED static
#endif
/* An initializer for shared state, given only where it is defined. */
#ifndef PPL_INIT
#define PPL_INIT(x) = x
#endif

/* The source file names, set at the start of main. A source position is
 * an int64_t: the file's number in the top 32 bits, the line below. */
/* The source files of the program, each with the number that the places in
 * the generated C have for it; the last has no name. The number comes from
 * the file's name, so a place is the same in every program. */
typedef struct {
    uint32_t number;
    const char *name;
} ppl_file_name;
PPL_STATE const ppl_file_name *ppl_files;
PPL_UNUSED static const char *ppl_pos_file(int64_t pos) {
    uint32_t number = (uint32_t)((uint64_t)pos >> 32);
    if (ppl_files && number)
        for (const ppl_file_name *f = ppl_files; f->name; f++)
            if (f->number == number) return f->name;
    return "";
}
#define PPL_POS_FILE(pos) ppl_pos_file(pos)
#define PPL_POS_LINE(pos) ((pos) & INT64_C(0xffffffff))

/* pplc test (section 19.8): the report that tests write their results
 * to, or NULL in a normal build. */
PPL_STATE FILE *ppl_test_report;
PPL_STATE int64_t ppl_test_id;
/* Where the tests say what they look at outside of the program, or NULL. */
PPL_STATE FILE *ppl_test_notes;
static void ppl_test_rec(const char *kind, ppl_str file, int64_t line, const char *what, ppl_str msg);
static void ppl_test_cleanup(void);

/* ------------------------------------------------------------ panics */

#ifdef PPL_LIB
/* The panic boundary of a C library (section 8.5): with a hook set, a
 * panic in a call from C ends that call. The message and where it happened
 * go to the hook, the PPL frames of the call are left as they are, and the
 * C function returns its zero value. The thread never runs PPL code of the
 * library again: its later calls return at once. */
typedef void (*ppl_panic_hook)(const char *message, const char *trace, void *ctx);
PPL_STATE ppl_panic_hook ppl_hook;
PPL_STATE void *ppl_hook_ctx;
/* Where the outermost call from C on this thread goes back to. */
PPL_STATE _Thread_local jmp_buf *ppl_call_jb;
PPL_STATE _Thread_local bool ppl_thread_spent;

/* Gives the panic to the hook and leaves the call, when there is one to
 * leave. */
static void ppl_panic_boundary(int64_t line, const char *what, ppl_str msg) {
    if (!ppl_hook || !ppl_call_jb) return;
    char text[1024], trace[512];
    snprintf(text, sizeof text, "%s%.*s", what, (int)(msg.len > 900 ? 900 : msg.len), msg.p);
    trace[0] = 0;
    if (line) snprintf(trace, sizeof trace, "  at %s:%" PRId64 "\n", PPL_POS_FILE(line), PPL_POS_LINE(line));
    ppl_hook(text, trace, ppl_hook_ctx);
    jmp_buf *jb = ppl_call_jb;
    ppl_call_jb = NULL;
    ppl_thread_spent = true;
    longjmp(*jb, 1);
}
#endif

PPL_NORETURN static void ppl_panic_at(int64_t line, const char *what, ppl_str msg) {
#ifdef PPL_LIB
    ppl_panic_boundary(line, what, msg);
#endif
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

#ifdef _WIN32
/* The system calls this on what is left of the full stack. */
static void ppl_stack_full(void) {
    static const char what[] = "panic: stack overflow: the calls are nested too deeply, or never end\n";
    fflush(stdout);
    if (ppl_test_report) {
        char rec[200];
        int n = snprintf(rec, sizeof rec, "fail %" PRId64 " %d\n\n%s", ppl_test_id, (int)sizeof what - 1, what);
        if (n > 0) (void)!write(_fileno(ppl_test_report), rec, (size_t)n);
    } else {
        (void)!write(2, what, sizeof what - 1);
    }
    _exit(101);
}

PPL_UNUSED static void ppl_stack_watch(char *top, size_t size) {
    (void)top, (void)size;
    ppl_w_thread_start();
}

PPL_UNUSED static void ppl_stack_unwatch(void) {}

#ifdef PPL_THREADS
static int ppl_enter(void);
#endif
PPL_UNUSED static void ppl_stack_start(void) {
#ifdef PPL_THREADS
    (void)ppl_enter();
#endif
    ppl_w_start(ppl_stack_full);
}
#else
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
#ifdef PPL_THREADS
static int ppl_enter(void);
#endif
PPL_UNUSED static void ppl_stack_start(void) {
#ifdef PPL_THREADS
    (void)ppl_enter();
#endif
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
#endif

/* ------------------------------------------------------------ memory */

/* Blocks allocated and not yet freed, for the leak check. */
PPL_STATE int64_t ppl_live;

PPL_NORETURN static void ppl_oom(void) {
    fflush(stdout);
    fprintf(stderr, "panic: out of memory\n");
    exit(101);
}

/* Bytes asked for since this thread last told the cycle check. */
#ifdef PPL_THREADS
PPL_STATE _Thread_local int64_t ppl_cc_new;
#else
PPL_STATE int64_t ppl_cc_new;
#endif

/* Where the blocks come from. A C library (PPL_LIB) can be given functions
 * of the program that uses it (section 15.6). They are set before the first
 * block is asked for and never change after that, so a block always goes
 * back to where it came from. Small tables of the runtime itself, and text
 * made for C functions, stay with malloc. */
#ifdef PPL_LIB
typedef struct {
    void *(*alloc)(void *ctx, size_t size);
    void *(*resize)(void *ctx, void *block, size_t size);
    void (*release)(void *ctx, void *block);
    void *ctx;
} ppl_allocator;
PPL_STATE ppl_allocator ppl_from;
PPL_STATE bool ppl_lib_started;
PPL_STATE pthread_mutex_t ppl_from_lock PPL_INIT(PTHREAD_MUTEX_INITIALIZER);

/* Sets where blocks come from; all three NULL means malloc. Whether that was
 * done: not once the library has started, nor with only some of them. */
PPL_UNUSED static bool ppl_set_allocator(ppl_allocator a) {
    bool all = a.alloc && a.resize && a.release;
    bool none = !a.alloc && !a.resize && !a.release;
    pthread_mutex_lock(&ppl_from_lock);
    bool ok = (all || none) && !ppl_lib_started;
    if (ok) ppl_from = a;
    pthread_mutex_unlock(&ppl_from_lock);
    return ok;
}

/* What to do when a thread of the C program that used the library ends. */
PPL_STATE pthread_key_t ppl_guest_key;
PPL_STATE bool ppl_has_guest_key;
static void ppl_tables_end(void);

PPL_UNUSED static void ppl_guest_ends(void *p) {
    (void)p;
    ppl_tables_end();
}

/* The first call into the library: from here on the allocator stays. */
PPL_UNUSED static void ppl_lib_starts(void) {
    pthread_mutex_lock(&ppl_from_lock);
    ppl_lib_started = true;
    pthread_mutex_unlock(&ppl_from_lock);
    ppl_has_guest_key = pthread_key_create(&ppl_guest_key, ppl_guest_ends) == 0;
}

/* Whether the C program has ended the library. */
PPL_STATE bool ppl_lib_over;

PPL_UNUSED static void ppl_lib_check(void) {
    if (!__atomic_load_n(&ppl_lib_over, __ATOMIC_ACQUIRE)) return;
    fflush(stdout);
    fprintf(stderr, "panic: the C program called a function of the library after ending it\n");
    exit(101);
}

/* Sets the hook that panics go to; false once the library has run. */
PPL_UNUSED static bool ppl_set_panic_hook(ppl_panic_hook hook, void *ctx) {
    pthread_mutex_lock(&ppl_from_lock);
    bool ok = !ppl_lib_started;
    if (ok) {
        ppl_hook = hook;
        ppl_hook_ctx = ctx;
    }
    pthread_mutex_unlock(&ppl_from_lock);
    return ok;
}

/* Notes that the library ends; whether it has run at all. */
PPL_UNUSED static bool ppl_lib_ends(void) {
    pthread_mutex_lock(&ppl_from_lock);
    bool ran = ppl_lib_started && !ppl_lib_over;
    ppl_lib_started = true;
    __atomic_store_n(&ppl_lib_over, true, __ATOMIC_RELEASE);
    pthread_mutex_unlock(&ppl_from_lock);
    return ran;
}

#ifdef PPL_MAIN_TU
/* The library goes while the program runs on (`dlclose`): a thread that ends
 * later must not call into it. */
__attribute__((destructor)) static void ppl_lib_gone(void) {
    if (ppl_has_guest_key) pthread_key_delete(ppl_guest_key);
}
#endif

static inline void *ppl_get_block(size_t n) {
    return ppl_from.alloc ? ppl_from.alloc(ppl_from.ctx, n) : malloc(n);
}

static inline void *ppl_resize_block(void *p, size_t n) {
    if (!ppl_from.alloc) return realloc(p, n);
    return p ? ppl_from.resize(ppl_from.ctx, p, n) : ppl_from.alloc(ppl_from.ctx, n);
}

static inline void ppl_give_block(void *p) {
    if (ppl_from.alloc) ppl_from.release(ppl_from.ctx, p);
    else free(p);
}
#else
#define ppl_get_block(n) malloc(n)
#define ppl_resize_block(p, n) realloc(p, n)
#define ppl_give_block(p) free(p)
#endif

/* ------------------------------------------------------------ profile
 * `--profile` (section 15.12): the program writes where its time and its
 * memory went when it ends. Each function of the program says at its start
 * that it runs (PPL_PROF), on a list of its thread; a timer of the
 * processor time the program uses looks at that list some thousand times a
 * second and counts it; and each block asked for and each copy of a shared
 * array or map is counted for the function that is on top. */
#ifdef PPL_PROFILE
#include <sys/time.h>
#include <sys/mman.h>

#define PPL_PROF_DEPTH 192
#define PPL_PROF_SLOTS (1 << 16)
#define PPL_PROF_ROOM (1 << 22)

typedef struct ppl_prof_fn {
    const char *name;
    int64_t pos;
    struct ppl_prof_fn *next;
    int64_t calls, allocs, bytes, copies;
    int seen; /* atomic: it is on the list */
    int index;
} ppl_prof_fn;

/* The functions that run on one thread, the outermost first. Calls nested
 * deeper than it has room for are counted and not kept. */
typedef struct {
    int64_t depth;
    ppl_prof_fn *at[PPL_PROF_DEPTH];
} ppl_prof_stack;

typedef struct {
    ppl_prof_stack *s;
    int64_t depth;
} ppl_prof_frame;

/* One list of functions that was seen, and how often. */
typedef struct {
    uint64_t key;  /* atomic: 0 while it is free */
    int64_t count; /* atomic */
    int64_t at;    /* atomic: 1 + where it is in the room; -1 when there was none */
    int64_t len;
} ppl_prof_slot;

/* One `new` of the program: the class, where it stands, how its objects are
 * freed (section 12.2: 1 the stack, 2 an arena, 3 at a known point, 4 counted,
 * 5 counted and checked for cycles; 0 with `--memory=rc`, which counts all),
 * and how often it ran. */
typedef struct ppl_prof_site {
    const char *name;
    int64_t pos;
    int tier;
    int seen; /* atomic: it is on the list */
    struct ppl_prof_site *next;
    int64_t count;
} ppl_prof_site;

PPL_STATE ppl_prof_site *ppl_prof_sites;
PPL_STATE _Thread_local ppl_prof_stack *ppl_prof_cur;
PPL_STATE _Thread_local ppl_prof_stack ppl_prof_os;
PPL_STATE ppl_prof_fn *ppl_prof_fns;
PPL_STATE ppl_prof_slot *ppl_prof_slots;
PPL_STATE ppl_prof_fn **ppl_prof_room;
PPL_STATE int64_t ppl_prof_used, ppl_prof_samples, ppl_prof_outside, ppl_prof_lost;
PPL_STATE int64_t ppl_prof_out_allocs, ppl_prof_out_bytes, ppl_prof_out_copies;
PPL_STATE int64_t ppl_prof_cc_runs, ppl_prof_cc_ns;
PPL_STATE int64_t ppl_prof_t0, ppl_prof_hz, ppl_prof_pid;
PPL_STATE const char *ppl_prof_program;

/* A count that several threads may raise at once: one that is lost now and
 * then does not matter, so it is not locked. */
#define PPL_PROF_UP(x, n) __atomic_store_n(&(x), __atomic_load_n(&(x), __ATOMIC_RELAXED) + (n), __ATOMIC_RELAXED)

PPL_APART static ppl_prof_stack *ppl_prof_begin(void) {
    return ppl_prof_cur = &ppl_prof_os;
}

PPL_APART static void ppl_prof_reg(ppl_prof_fn *f) {
    if (__atomic_exchange_n(&f->seen, 1, __ATOMIC_ACQ_REL)) return;
    ppl_prof_fn *head = __atomic_load_n(&ppl_prof_fns, __ATOMIC_ACQUIRE);
    do f->next = head;
    while (!__atomic_compare_exchange_n(&ppl_prof_fns, &head, f, true, __ATOMIC_RELEASE, __ATOMIC_ACQUIRE));
}

PPL_UNUSED static inline ppl_prof_frame ppl_prof_enter(ppl_prof_fn *f) {
    ppl_prof_stack *s = ppl_prof_cur;
    if (__builtin_expect(!s, 0)) s = ppl_prof_begin();
    if (__builtin_expect(!__atomic_load_n(&f->seen, __ATOMIC_RELAXED), 0)) ppl_prof_reg(f);
    PPL_PROF_UP(f->calls, 1);
    int64_t d = s->depth;
    if (d < PPL_PROF_DEPTH) s->at[d] = f;
    s->depth = d + 1;
    return (ppl_prof_frame){ s, d };
}

/* Puts the depth back to what it was, so that a function that was left
 * without this (a panic that ends only its call) costs nothing later. */
PPL_UNUSED static inline void ppl_prof_leave(ppl_prof_frame *f) {
    f->s->depth = f->depth;
}

PPL_APART static void ppl_prof_site_reg(ppl_prof_site *s) {
    if (__atomic_exchange_n(&s->seen, 1, __ATOMIC_ACQ_REL)) return;
    ppl_prof_site *head = __atomic_load_n(&ppl_prof_sites, __ATOMIC_ACQUIRE);
    do s->next = head;
    while (!__atomic_compare_exchange_n(&ppl_prof_sites, &head, s, true, __ATOMIC_RELEASE, __ATOMIC_ACQUIRE));
}

PPL_UNUSED static inline void ppl_prof_made(ppl_prof_site *s) {
    if (__builtin_expect(!__atomic_load_n(&s->seen, __ATOMIC_RELAXED), 0)) ppl_prof_site_reg(s);
    PPL_PROF_UP(s->count, 1);
}

#define PPL_PROF_NEW(text, pos, tier) \
    do { \
        static ppl_prof_site ppl_pns = { text, pos, tier }; \
        ppl_prof_made(&ppl_pns); \
    } while (0)

#define PPL_PROF(text, pos) \
    static ppl_prof_fn ppl_pfn = { text, pos }; \
    ppl_prof_frame ppl_pfr __attribute__((cleanup(ppl_prof_leave), unused)) = ppl_prof_enter(&ppl_pfn)

/* The function on top of this thread's list, or NULL. Apart, so that the
 * thread's values are looked up anew after a light thread changed its OS
 * thread. */
PPL_APART static ppl_prof_fn *ppl_prof_top(void) {
    ppl_prof_stack *s = ppl_prof_cur;
    if (!s || s->depth <= 0 || s->depth > PPL_PROF_DEPTH) return NULL;
    return s->at[s->depth - 1];
}

PPL_APART static void ppl_prof_alloc(size_t n) {
    ppl_prof_fn *f = ppl_prof_top();
    if (f) {
        PPL_PROF_UP(f->allocs, 1);
        PPL_PROF_UP(f->bytes, (int64_t)n);
    } else {
        PPL_PROF_UP(ppl_prof_out_allocs, 1);
        PPL_PROF_UP(ppl_prof_out_bytes, (int64_t)n);
    }
}

PPL_APART static void ppl_prof_copy(void) {
    ppl_prof_fn *f = ppl_prof_top();
    if (f) PPL_PROF_UP(f->copies, 1);
    else PPL_PROF_UP(ppl_prof_out_copies, 1);
}

static int64_t ppl_prof_clock(clockid_t c) {
    struct timespec t;
    clock_gettime(c, &t);
    return (int64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}

/* The timer's signal: counts the list of the thread it came to. It takes no
 * lock and asks for no memory, since it may come at any instruction. */
PPL_UNUSED static void ppl_prof_tick(int sig) {
    (void)sig;
    int e = errno;
    ppl_prof_stack *s = ppl_prof_cur;
    __atomic_add_fetch(&ppl_prof_samples, 1, __ATOMIC_RELAXED);
    int64_t n = s ? s->depth : 0;
    if (n > PPL_PROF_DEPTH) n = PPL_PROF_DEPTH;
    uint64_t h = UINT64_C(1469598103934665603);
    int64_t len = 0;
    for (; len < n && s->at[len]; len++) {
        h ^= (uint64_t)(uintptr_t)s->at[len];
        h *= UINT64_C(1099511628211);
    }
    if (!len) {
        __atomic_add_fetch(&ppl_prof_outside, 1, __ATOMIC_RELAXED);
        errno = e;
        return;
    }
    h ^= (uint64_t)len;
    h *= UINT64_C(1099511628211);
    if (!h) h = 1;
    for (uint64_t i = h, tries = 0; tries < 64; i++, tries++) {
        ppl_prof_slot *p = &ppl_prof_slots[i & (PPL_PROF_SLOTS - 1)];
        uint64_t k = __atomic_load_n(&p->key, __ATOMIC_ACQUIRE);
        if (!k && __atomic_compare_exchange_n(&p->key, &k, h, false, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
            int64_t at = __atomic_fetch_add(&ppl_prof_used, len, __ATOMIC_RELAXED);
            if (at + len <= PPL_PROF_ROOM) {
                memcpy(ppl_prof_room + at, s->at, (size_t)len * sizeof(ppl_prof_fn *));
                p->len = len;
                __atomic_store_n(&p->at, at + 1, __ATOMIC_RELEASE);
            } else {
                __atomic_store_n(&p->at, -1, __ATOMIC_RELEASE);
            }
            k = h;
        }
        if (k == h) {
            __atomic_add_fetch(&p->count, 1, __ATOMIC_RELAXED);
            errno = e;
            return;
        }
    }
    __atomic_add_fetch(&ppl_prof_lost, 1, __ATOMIC_RELAXED);
    errno = e;
}

/* The file the profile goes to: what PPL_PROFILE_OUT names, with `%p` for
 * the number of the process, or the program's name with `.pplprof` in the
 * folder the program was started in. */
PPL_UNUSED static void ppl_prof_path(char *to, size_t room) {
    const char *asked = getenv("PPL_PROFILE_OUT");
    if (asked && *asked) {
        size_t n = 0;
        for (const char *c = asked; *c && n + 24 < room; c++) {
            if (c[0] == '%' && c[1] == 'p') {
                n += (size_t)snprintf(to + n, room - n, "%lld", (long long)getpid());
                c++;
            } else {
                to[n++] = *c;
            }
        }
        to[n] = 0;
        return;
    }
    const char *name = ppl_prof_program ? ppl_prof_program : "program";
    const char *cut = strrchr(name, '/');
    snprintf(to, room, "%s.pplprof", cut ? cut + 1 : name);
}

/* Writes the profile, as the program ends. Lines of fields with tabs
 * between them; `pplc profile` reads them. */
PPL_UNUSED static void ppl_prof_write(void) {
    if (!ppl_prof_slots || (int64_t)getpid() != ppl_prof_pid) return;
    struct itimerval off = { { 0, 0 }, { 0, 0 } };
    setitimer(ITIMER_PROF, &off, NULL);
    signal(SIGPROF, SIG_IGN);
    int64_t wall = ppl_prof_clock(CLOCK_MONOTONIC) - ppl_prof_t0;
    int64_t cpu = ppl_prof_clock(CLOCK_PROCESS_CPUTIME_ID);
    char path[4096];
    ppl_prof_path(path, sizeof path);
    FILE *f = fopen(path, "w");
    if (!f) {
        fprintf(stderr, "profile: cannot write %s: %s\n", path, strerror(errno));
        return;
    }
    int nfns = 0;
    for (ppl_prof_fn *p = __atomic_load_n(&ppl_prof_fns, __ATOMIC_ACQUIRE); p; p = p->next) p->index = nfns++;
    int64_t lost = ppl_prof_lost;
    for (int64_t i = 0; i < PPL_PROF_SLOTS; i++)
        if (ppl_prof_slots[i].key && ppl_prof_slots[i].at <= 0) lost += ppl_prof_slots[i].count;
    fprintf(f, "pplprof\t1\n");
    fprintf(f, "program\t%s\n", ppl_prof_program ? ppl_prof_program : "");
    fprintf(f, "hz\t%lld\n", (long long)ppl_prof_hz);
    fprintf(f, "wall_ns\t%lld\n", (long long)wall);
    fprintf(f, "cpu_ns\t%lld\n", (long long)cpu);
    fprintf(f, "samples\t%lld\t%lld\t%lld\n", (long long)ppl_prof_samples, (long long)ppl_prof_outside, (long long)lost);
    fprintf(f, "cycle_passes\t%lld\t%lld\n", (long long)ppl_prof_cc_runs, (long long)ppl_prof_cc_ns);
    fprintf(f, "outside\t%lld\t%lld\t%lld\n", (long long)ppl_prof_out_allocs, (long long)ppl_prof_out_bytes, (long long)ppl_prof_out_copies);
    for (ppl_prof_fn *p = ppl_prof_fns; p; p = p->next) {
        const char *file = ppl_pos_file(p->pos);
        fprintf(f, "fn\t%d\t%lld\t%lld\t%lld\t%lld\t%lld\t%s\t%s\n", p->index, (long long)p->calls, (long long)p->allocs,
                (long long)p->bytes, (long long)p->copies, (long long)(p->pos & 0xffffffff), file ? file : "", p->name);
    }
    for (ppl_prof_site *p = __atomic_load_n(&ppl_prof_sites, __ATOMIC_ACQUIRE); p; p = p->next) {
        const char *file = ppl_pos_file(p->pos);
        fprintf(f, "new\t%lld\t%d\t%lld\t%s\t%s\n", (long long)p->count, p->tier, (long long)(p->pos & 0xffffffff), file ? file : "", p->name);
    }
    for (int64_t i = 0; i < PPL_PROF_SLOTS; i++) {
        ppl_prof_slot *p = &ppl_prof_slots[i];
        if (!p->key || p->at <= 0) continue;
        fprintf(f, "stack\t%lld", (long long)p->count);
        for (int64_t j = 0; j < p->len; j++) fprintf(f, "%c%d", j ? ' ' : '\t', ppl_prof_room[p->at - 1 + j]->index);
        fputc('\n', f);
    }
    bool bad = ferror(f) != 0;
    if (fclose(f) != 0 || bad) fprintf(stderr, "profile: cannot write %s\n", path);
    else if (!getenv("PPL_PROFILE_OUT")) fprintf(stderr, "profile: %s (read it with `pplc profile %s`)\n", path, path);
}

/* Starts the timer; at the start of main. PPL_PROFILE_HZ says how often it
 * looks in a second of processor time, 1000 without it. */
PPL_UNUSED static void ppl_prof_start(const char *program) {
    ppl_prof_program = program;
    ppl_prof_pid = (int64_t)getpid();
    ppl_prof_hz = 1000;
    const char *hz = getenv("PPL_PROFILE_HZ");
    if (hz && atoi(hz) >= 1 && atoi(hz) <= 10000) ppl_prof_hz = atoi(hz);
    void *slots = mmap(NULL, sizeof(ppl_prof_slot) * PPL_PROF_SLOTS, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    void *room = mmap(NULL, sizeof(ppl_prof_fn *) * PPL_PROF_ROOM, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
    if (slots == MAP_FAILED || room == MAP_FAILED) {
        fprintf(stderr, "profile: no memory for it, so none is written\n");
        return;
    }
    ppl_prof_room = room;
    ppl_prof_slots = slots;
    ppl_prof_t0 = ppl_prof_clock(CLOCK_MONOTONIC);
    atexit(ppl_prof_write);
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_handler = ppl_prof_tick;
    sa.sa_flags = SA_RESTART;
    sigemptyset(&sa.sa_mask);
    sigaction(SIGPROF, &sa, NULL);
    long us = 1000000 / (long)ppl_prof_hz;
    struct itimerval every = { { us / 1000000, us % 1000000 }, { us / 1000000, us % 1000000 } };
    setitimer(ITIMER_PROF, &every, NULL);
}

#define PPL_PROF_ALLOC(n) ppl_prof_alloc(n)
#define PPL_PROF_COPY() ppl_prof_copy()
#else
#define PPL_PROF_ALLOC(n) ((void)0)
#define PPL_PROF_COPY() ((void)0)
#endif

static void *ppl_alloc(size_t n) {
    void *p = ppl_get_block(n ? n : 1);
    if (!p) ppl_oom();
    ppl_cc_new += (int64_t)n;
    PPL_INC(ppl_live);
    PPL_PROF_ALLOC(n);
    return p;
}

static void *ppl_realloc(void *p, size_t n) {
    void *q = ppl_resize_block(p, n ? n : 1);
    if (!q) ppl_oom();
    ppl_cc_new += (int64_t)n;
    if (!p) PPL_INC(ppl_live);
    PPL_PROF_ALLOC(n);
    return q;
}

static void ppl_free(void *p) {
    if (p) {
        PPL_DEC(ppl_live);
        ppl_give_block(p);
    }
}

/* A large record that fields of objects share: its count is before it, in as much room as
 * keeps any record in its place. */
typedef struct { int64_t rc, room; } ppl_rbh;
#define PPL_RB(r) ((ppl_rbh *)(void *)(r) - 1)

/* Room for a record of `n` bytes, with one holder. */
PPL_UNUSED static void *ppl_rb_new(size_t n) {
    ppl_rbh *h = ppl_alloc(sizeof *h + n);
    h->rc = 1;
    return h + 1;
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

/* `int128` and `uint128` (section 3.1). Aligned as an int64_t is, so they
 * sit in arrays, records and unions as every other number does. */
typedef __int128 ppl_i128 __attribute__((aligned(8)));
typedef unsigned __int128 ppl_u128 __attribute__((aligned(8)));
#define PPL_I128_MAX ((ppl_i128)(~(unsigned __int128)0 >> 1))
#define PPL_I128_MIN (-PPL_I128_MAX - 1)
#define PPL_U128_MAX ((ppl_u128)~(unsigned __int128)0)

/* U is the unsigned type that a left shift is done in, and W the signed
 * type that tells a negative exponent. */
#define PPL_INT_OPS(S, T, MIN, BITS, SIGNED, U, W)                                        \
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
        if (SIGNED && (W)b < 0) ppl_panic_c(line, "negative exponent in **");                   \
        T r = 1;                                                                          \
        while (b > (T)0) {                                                                \
            if (b & 1) { if (__builtin_mul_overflow(r, a, &r)) ppl_panic_c(line, "integer overflow in **"); } \
            b = (T)(b >> 1);                                                              \
            if (b > (T)0 && __builtin_mul_overflow(a, a, &a)) ppl_panic_c(line, "integer overflow in **"); \
        }                                                                                 \
        return r; }                                                                       \
    /* `@wrapping` (section 5.4): modulo two to the power of the width. */                 \
    PPL_UNUSED static T ppl_wadd_##S(T a, T b) { return (T)((U)a + (U)b); }               \
    PPL_UNUSED static T ppl_wsub_##S(T a, T b) { return (T)((U)a - (U)b); }               \
    PPL_UNUSED static T ppl_wmul_##S(T a, T b) { return (T)((U)a * (U)b); }               \
    PPL_UNUSED static T ppl_wpow_##S(T a, T b, int64_t line) {                            \
        if (SIGNED && (W)b < 0) ppl_panic_c(line, "negative exponent in **");             \
        U r = 1, m = (U)a;                                                                \
        while (b > (T)0) { if (b & 1) r *= m; b = (T)(b >> 1); m *= m; }                  \
        return (T)r; }                                                                    \
    PPL_UNUSED static T ppl_shl_##S(T a, int64_t n, int64_t line) {                       \
        if (n < 0 || n >= BITS) ppl_panic_c(line, "shift amount out of range");           \
        return (T)((U)a << n); }                                                          \
    PPL_UNUSED static T ppl_shr_##S(T a, int64_t n, int64_t line) {                       \
        if (n < 0 || n >= BITS) ppl_panic_c(line, "shift amount out of range");           \
        return (T)(a >> n); }

PPL_INT_OPS(i8, int8_t, INT8_MIN, 8, 1, uint64_t, int64_t)
PPL_INT_OPS(i16, int16_t, INT16_MIN, 16, 1, uint64_t, int64_t)
PPL_INT_OPS(i32, int32_t, INT32_MIN, 32, 1, uint64_t, int64_t)
PPL_INT_OPS(i64, int64_t, INT64_MIN, 64, 1, uint64_t, int64_t)
PPL_INT_OPS(u8, uint8_t, 0, 8, 0, uint64_t, int64_t)
PPL_INT_OPS(u16, uint16_t, 0, 16, 0, uint64_t, int64_t)
PPL_INT_OPS(u32, uint32_t, 0, 32, 0, uint64_t, int64_t)
PPL_INT_OPS(u64, uint64_t, 0, 64, 0, uint64_t, int64_t)
PPL_INT_OPS(i128, ppl_i128, PPL_I128_MIN, 128, 1, ppl_u128, ppl_i128)
PPL_INT_OPS(u128, ppl_u128, 0, 128, 0, ppl_u128, ppl_i128)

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
/* -2^127 is a double, so the first one outside is the next below it. */
PPL_F2I(i128, ppl_i128, -0x1.0000000000001p127, 0x1p127)
PPL_F2I(u128, ppl_u128, -1.0, 0x1p128)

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

/* The digits of a 128-bit number, written backwards from `end`. */
static char *ppl_u128_digits(ppl_u128 v, char *end) {
    char *p = end;
    /* Nineteen digits at a time, which is what a uint64_t holds. */
    while (v > UINT64_MAX) {
        uint64_t part = (uint64_t)(v % UINT64_C(10000000000000000000));
        v /= UINT64_C(10000000000000000000);
        char *q = ppl_u64_digits(part, p);
        while (p - q < 19) *--q = '0';
        p = q;
    }
    return ppl_u64_digits((uint64_t)v, p);
}

#define PPL_WIDE_BUF 48

PPL_UNUSED static ppl_str ppl_u128_buf(ppl_u128 v, char *buf) {
    char *end = buf + PPL_WIDE_BUF;
    char *p = ppl_u128_digits(v, end);
    return (ppl_str){p, (int64_t)(end - p), NULL};
}

PPL_UNUSED static ppl_str ppl_i128_buf(ppl_i128 v, char *buf) {
    char *end = buf + PPL_WIDE_BUF;
    char *p = ppl_u128_digits(v < 0 ? (ppl_u128)0 - (ppl_u128)v : (ppl_u128)v, end);
    if (v < 0) *--p = '-';
    return (ppl_str){p, (int64_t)(end - p), NULL};
}

PPL_UNUSED static ppl_str ppl_str_from_i128(ppl_i128 v) {
    char buf[PPL_WIDE_BUF];
    return ppl_str_keep(ppl_i128_buf(v, buf));
}

PPL_UNUSED static ppl_str ppl_str_from_u128(ppl_u128 v) {
    char buf[PPL_WIDE_BUF];
    return ppl_str_keep(ppl_u128_buf(v, buf));
}

/* An index or a count given as a 128-bit number: one past what any
 * collection holds when it is too large, so that the bounds check that
 * follows refuses it, and -1 when it is negative. */
PPL_UNUSED static int64_t ppl_idx_i128(ppl_i128 i) { return i < 0 ? -1 : i > INT64_MAX ? INT64_MAX : (int64_t)i; }
PPL_UNUSED static int64_t ppl_idx_u128(ppl_u128 i) { return i > (ppl_u128)INT64_MAX ? INT64_MAX : (int64_t)i; }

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

/* Complex numbers (section 5.16). A product is worked out as written, without the
 * look for NaN and infinities that C asks for, so that a loop over many of them can
 * use the wide registers. */
typedef double _Complex ppl_c64;
typedef float _Complex ppl_c32;

PPL_UNUSED static inline ppl_c64 ppl_mul_c64(ppl_c64 a, ppl_c64 b) {
    double ar = __real__ a, ai = __imag__ a, br = __real__ b, bi = __imag__ b;
    return __builtin_complex(ar * br - ai * bi, ar * bi + ai * br);
}

PPL_UNUSED static inline ppl_c32 ppl_mul_c32(ppl_c32 a, ppl_c32 b) {
    float ar = __real__ a, ai = __imag__ a, br = __real__ b, bi = __imag__ b;
    return __builtin_complex(ar * br - ai * bi, ar * bi + ai * br);
}

/* Smith's way, which does not overflow in the middle; by zero it is infinite. */
PPL_UNUSED static inline ppl_c64 ppl_div_c64(ppl_c64 a, ppl_c64 b) {
    double ar = __real__ a, ai = __imag__ a, br = __real__ b, bi = __imag__ b;
    if (br == 0 && bi == 0) return __builtin_complex(ar / br, ai / br);
    if (fabs(br) >= fabs(bi)) {
        double r = bi / br, d = br + bi * r;
        return __builtin_complex((ar + ai * r) / d, (ai - ar * r) / d);
    }
    double r = br / bi, d = br * r + bi;
    return __builtin_complex((ar * r + ai) / d, (ai * r - ar) / d);
}

PPL_UNUSED static inline ppl_c32 ppl_div_c32(ppl_c32 a, ppl_c32 b) {
    float ar = __real__ a, ai = __imag__ a, br = __real__ b, bi = __imag__ b;
    if (br == 0 && bi == 0) return __builtin_complex(ar / br, ai / br);
    if (fabsf(br) >= fabsf(bi)) {
        float r = bi / br, d = br + bi * r;
        return __builtin_complex((ar + ai * r) / d, (ai - ar * r) / d);
    }
    float r = br / bi, d = br * r + bi;
    return __builtin_complex((ar * r + ai) / d, (ai * r - ar) / d);
}

/* `3.0+4.0i`. */
static ppl_str ppl_str_of_parts(ppl_str re, ppl_str im) {
    bool sign = im.len > 0 && im.p[0] == '-';
    char *o;
    ppl_str r = ppl_str_new(re.len + im.len + (sign ? 1 : 2), &o);
    memcpy(o, re.p, (size_t)re.len);
    int64_t n = re.len;
    if (!sign) o[n++] = '+';
    memcpy(o + n, im.p, (size_t)im.len);
    o[n + im.len] = 'i';
    ppl_str_rl(re);
    ppl_str_rl(im);
    return r;
}

PPL_UNUSED static ppl_str ppl_str_from_c64(ppl_c64 v) { return ppl_str_of_parts(ppl_str_from_f64(__real__ v), ppl_str_from_f64(__imag__ v)); }
PPL_UNUSED static ppl_str ppl_str_from_c32(ppl_c32 v) { return ppl_str_of_parts(ppl_str_from_f32(__real__ v), ppl_str_from_f32(__imag__ v)); }

PPL_UNUSED static ppl_str ppl_str_from_duration(int64_t ns) {
    char buf[PPL_DUR_BUF];
    ppl_str s = ppl_dur_buf(ns, buf);
    return s.p >= buf && s.p < buf + PPL_DUR_BUF ? ppl_str_keep(s) : s;
}

/* ------------------------------------------------------------ decimal */

/* A `decimal` (section 5.13): a whole number of up to 38 digits and the
 * count of them that stand after the point, 0 to 38. Arithmetic is exact
 * where the result fits; where it does not, digits after the point are
 * rounded away, as few as make it fit, and a result that has none left to
 * lose is an overflow. */
typedef __int128 ppl_dec_whole __attribute__((aligned(8)));
/* Aligned as an int64_t is, so 24 bytes and not 32: a union that may hold a
 * decimal, as a value of std.data, is smaller for it. */
typedef struct { ppl_dec_whole c; int32_t s; } ppl_dec;

/* An unsigned number of 256 bits, lowest part first: what a product or a
 * sum of two decimals needs before it is fitted. */
typedef struct { uint64_t w[4]; } ppl_u256;

#define PPL_DEC_DIGITS 38
#define PPL_DEC_STR_BUF 48

/* The ways to round: `rounding` of section 5.13, in the enum's order. */
enum { PPL_ROUND_HALF_UP, PPL_ROUND_HALF_EVEN, PPL_ROUND_DOWN, PPL_ROUND_UP, PPL_ROUND_FLOOR, PPL_ROUND_CEILING };

/* 10 to the powers 0 to 38, as constants: any thread may ask. C has no
 * literals of 128 bits, so each is made of two halves of 19 digits. */
#define PPL_P10(high, low) ((ppl_u128)UINT64_C(high) * UINT64_C(10000000000000000000) + UINT64_C(low))
PPL_UNUSED static const ppl_u128 ppl_dec_pow10_tab[PPL_DEC_DIGITS + 1] = {
    PPL_P10(0, 1), PPL_P10(0, 10), PPL_P10(0, 100), PPL_P10(0, 1000), PPL_P10(0, 10000),
    PPL_P10(0, 100000), PPL_P10(0, 1000000), PPL_P10(0, 10000000), PPL_P10(0, 100000000),
    PPL_P10(0, 1000000000), PPL_P10(0, 10000000000), PPL_P10(0, 100000000000),
    PPL_P10(0, 1000000000000), PPL_P10(0, 10000000000000), PPL_P10(0, 100000000000000),
    PPL_P10(0, 1000000000000000), PPL_P10(0, 10000000000000000), PPL_P10(0, 100000000000000000),
    PPL_P10(0, 1000000000000000000), PPL_P10(1, 0), PPL_P10(10, 0), PPL_P10(100, 0),
    PPL_P10(1000, 0), PPL_P10(10000, 0), PPL_P10(100000, 0), PPL_P10(1000000, 0),
    PPL_P10(10000000, 0), PPL_P10(100000000, 0), PPL_P10(1000000000, 0), PPL_P10(10000000000, 0),
    PPL_P10(100000000000, 0), PPL_P10(1000000000000, 0), PPL_P10(10000000000000, 0),
    PPL_P10(100000000000000, 0), PPL_P10(1000000000000000, 0), PPL_P10(10000000000000000, 0),
    PPL_P10(100000000000000000, 0), PPL_P10(1000000000000000000, 0),
    PPL_P10(10000000000000000000, 0),
};

PPL_UNUSED static ppl_u128 ppl_dec_pow10(int n) {
    return ppl_dec_pow10_tab[n];
}

PPL_UNUSED static ppl_u256 ppl_u256_of(ppl_u128 v) {
    return (ppl_u256){{(uint64_t)v, (uint64_t)(v >> 64), 0, 0}};
}

PPL_UNUSED static bool ppl_u256_zero(ppl_u256 a) {
    return (a.w[0] | a.w[1] | a.w[2] | a.w[3]) == 0;
}

PPL_UNUSED static int ppl_u256_cmp(ppl_u256 a, ppl_u256 b) {
    for (int i = 3; i >= 0; i--) {
        if (a.w[i] != b.w[i]) return a.w[i] < b.w[i] ? -1 : 1;
    }
    return 0;
}

PPL_UNUSED static ppl_u256 ppl_u256_add(ppl_u256 a, ppl_u256 b) {
    ppl_u256 r;
    ppl_u128 carry = 0;
    for (int i = 0; i < 4; i++) {
        ppl_u128 t = (ppl_u128)a.w[i] + b.w[i] + carry;
        r.w[i] = (uint64_t)t;
        carry = t >> 64;
    }
    return r;
}

/* a - b, for a >= b. */
PPL_UNUSED static ppl_u256 ppl_u256_sub(ppl_u256 a, ppl_u256 b) {
    ppl_u256 r;
    uint64_t borrow = 0;
    for (int i = 0; i < 4; i++) {
        ppl_u128 t = (ppl_u128)a.w[i] - b.w[i] - borrow;
        r.w[i] = (uint64_t)t;
        borrow = (uint64_t)(t >> 64) & 1;
    }
    return r;
}

/* The product of two numbers of 128 bits. */
PPL_UNUSED static ppl_u256 ppl_u256_mul(ppl_u128 a, ppl_u128 b) {
    uint64_t x[2] = {(uint64_t)a, (uint64_t)(a >> 64)};
    uint64_t y[2] = {(uint64_t)b, (uint64_t)(b >> 64)};
    ppl_u256 r = {{0, 0, 0, 0}};
    for (int i = 0; i < 2; i++) {
        ppl_u128 carry = 0;
        for (int j = 0; j < 2; j++) {
            ppl_u128 t = (ppl_u128)x[i] * y[j] + r.w[i + j] + carry;
            r.w[i + j] = (uint64_t)t;
            carry = t >> 64;
        }
        r.w[i + 2] = (uint64_t)carry;
    }
    return r;
}

/* a times a number of 128 bits; the caller knows that it fits. */
PPL_UNUSED static ppl_u256 ppl_u256_mul_small(ppl_u256 a, ppl_u128 b) {
    ppl_u256 low = ppl_u256_mul(((ppl_u128)a.w[1] << 64) | a.w[0], b);
    ppl_u256 high = ppl_u256_mul(((ppl_u128)a.w[3] << 64) | a.w[2], b);
    ppl_u256 shifted = {{0, 0, high.w[0], high.w[1]}};
    return ppl_u256_add(low, shifted);
}

PPL_UNUSED static int ppl_u256_bits(ppl_u256 a) {
    for (int i = 3; i >= 0; i--) {
        if (a.w[i]) return i * 64 + 64 - __builtin_clzll(a.w[i]);
    }
    return 0;
}

PPL_UNUSED static ppl_u256 ppl_u256_shl1(ppl_u256 a) {
    ppl_u256 r;
    r.w[3] = (a.w[3] << 1) | (a.w[2] >> 63);
    r.w[2] = (a.w[2] << 1) | (a.w[1] >> 63);
    r.w[1] = (a.w[1] << 1) | (a.w[0] >> 63);
    r.w[0] = a.w[0] << 1;
    return r;
}

/* a / b and what is left, bit by bit; b is not 0. */
PPL_UNUSED static ppl_u256 ppl_u256_divmod(ppl_u256 a, ppl_u256 b, ppl_u256 *rem) {
    ppl_u256 q = {{0, 0, 0, 0}}, r = {{0, 0, 0, 0}};
    for (int i = ppl_u256_bits(a) - 1; i >= 0; i--) {
        r = ppl_u256_shl1(r);
        r.w[0] |= (a.w[i / 64] >> (i % 64)) & 1;
        if (ppl_u256_cmp(r, b) >= 0) {
            r = ppl_u256_sub(r, b);
            q.w[i / 64] |= (uint64_t)1 << (i % 64);
        }
    }
    *rem = r;
    return q;
}

/* 10 to the power n, for n up to 76. */
PPL_UNUSED static ppl_u256 ppl_u256_pow10(int n) {
    if (n <= PPL_DEC_DIGITS) return ppl_u256_of(ppl_dec_pow10(n));
    return ppl_u256_mul(ppl_dec_pow10(PPL_DEC_DIGITS), ppl_dec_pow10(n - PPL_DEC_DIGITS));
}

/* How many decimal digits a number has; 0 has none. */
PPL_UNUSED static int ppl_u256_digits(ppl_u256 a) {
    if (ppl_u256_zero(a)) return 0;
    /* log10(2) is a little above 1233/4096: the guess is right or one low. */
    int n = (ppl_u256_bits(a) * 1233) >> 12;
    if (n > 76) return 78;
    return ppl_u256_cmp(a, ppl_u256_pow10(n)) >= 0 ? n + 1 : n;
}

/* m / 10^k, rounded the way `mode` says; `negative` is the sign of the
 * number that m is the size of. */
PPL_UNUSED static ppl_u256 ppl_u256_drop(ppl_u256 m, int k, int mode, bool negative) {
    if (k <= 0) return m;
    ppl_u256 rem, q;
    if (k > 76) {
        q = (ppl_u256){{0, 0, 0, 0}};
        rem = m;
        /* Far below a half of the last digit that is kept. */
        bool some = !ppl_u256_zero(m);
        bool up = mode == PPL_ROUND_UP ? some : mode == PPL_ROUND_FLOOR ? some && negative : mode == PPL_ROUND_CEILING ? some && !negative : false;
        return up ? ppl_u256_of(1) : q;
    }
    ppl_u256 by = ppl_u256_pow10(k);
    q = ppl_u256_divmod(m, by, &rem);
    if (ppl_u256_zero(rem)) return q;
    bool up;
    if (mode == PPL_ROUND_DOWN) up = false;
    else if (mode == PPL_ROUND_UP) up = true;
    else if (mode == PPL_ROUND_FLOOR) up = negative;
    else if (mode == PPL_ROUND_CEILING) up = !negative;
    else {
        /* Against a half: twice what is left against the divisor. */
        int c = ppl_u256_cmp(ppl_u256_shl1(rem), by);
        up = c > 0 || (c == 0 && (mode == PPL_ROUND_HALF_UP || (q.w[0] & 1)));
    }
    return up ? ppl_u256_add(q, ppl_u256_of(1)) : q;
}

/* A decimal from a size, a sign and a scale that may be too large: the
 * digits after the point that do not fit are rounded away. `ok` is false
 * when the number does not fit even without any. */
PPL_UNUSED static ppl_dec ppl_dec_fit(ppl_u256 m, bool negative, int scale, bool *ok) {
    *ok = true;
    if (scale < 0) {
        /* Only from a division whose scale was cut: zeros come back. */
        if (ppl_u256_digits(m) - scale > PPL_DEC_DIGITS) { *ok = false; return (ppl_dec){0, 0}; }
        m = ppl_u256_mul_small(m, ppl_dec_pow10(-scale));
        scale = 0;
    }
    for (int round = 0; round < 2; round++) {
        int digits = ppl_u256_digits(m);
        int drop = digits - PPL_DEC_DIGITS;
        if (scale - PPL_DEC_DIGITS > drop) drop = scale - PPL_DEC_DIGITS;
        if (drop <= 0) break;
        if (drop > scale) { *ok = false; return (ppl_dec){0, 0}; }
        /* Rounding up may give one digit more, once. */
        m = ppl_u256_drop(m, drop, PPL_ROUND_HALF_UP, negative);
        scale -= drop;
    }
    if (ppl_u256_digits(m) > PPL_DEC_DIGITS) { *ok = false; return (ppl_dec){0, 0}; }
    __int128 c = (__int128)(((ppl_u128)m.w[1] << 64) | m.w[0]);
    return (ppl_dec){negative ? -c : c, scale};
}

PPL_UNUSED static ppl_u128 ppl_dec_size(ppl_dec a) {
    return a.c < 0 ? (ppl_u128)(-a.c) : (ppl_u128)a.c;
}

PPL_UNUSED static bool ppl_dec_fits(__int128 c) {
    ppl_u128 limit = ppl_dec_pow10(PPL_DEC_DIGITS);
    return c < 0 ? (ppl_u128)(-c) < limit : (ppl_u128)c < limit;
}

/* The literal `12.50d`: its digits in two halves, and its scale. */
PPL_UNUSED static ppl_dec ppl_dec_lit(uint64_t high, uint64_t low, int32_t scale, bool negative) {
    __int128 c = (__int128)(((ppl_u128)high << 64) | low);
    return (ppl_dec){negative ? -c : c, scale};
}

PPL_UNUSED static ppl_dec ppl_dec_from_i64(int64_t v) {
    return (ppl_dec){v, 0};
}

PPL_UNUSED static ppl_dec ppl_dec_from_u64(uint64_t v) {
    return (ppl_dec){(__int128)v, 0};
}

/* A 128-bit number has up to 39 digits, one more than a decimal holds. */
PPL_UNUSED static ppl_dec ppl_dec_from_i128(ppl_i128 v, int64_t line) {
    ppl_u128 m = v < 0 ? (ppl_u128)0 - (ppl_u128)v : (ppl_u128)v;
    if (m >= ppl_dec_pow10(PPL_DEC_DIGITS)) ppl_panic_c(line, "decimal overflow in conversion from an integer");
    return (ppl_dec){v, 0};
}

PPL_UNUSED static ppl_dec ppl_dec_from_u128(ppl_u128 v, int64_t line) {
    if (v >= ppl_dec_pow10(PPL_DEC_DIGITS)) ppl_panic_c(line, "decimal overflow in conversion from an integer");
    return (ppl_dec){(__int128)v, 0};
}

/* a + b, or a - b with `minus`. */
PPL_UNUSED static ppl_dec ppl_dec_sum(ppl_dec a, ppl_dec b, bool minus, bool *ok) {
    *ok = true;
    if (minus) b.c = -b.c;
    if (a.s == b.s) {
        __int128 c = a.c + b.c;       /* both below 10^38: no overflow of 128 bits */
        if (ppl_dec_fits(c)) return (ppl_dec){c, a.s};
    } else {
        ppl_dec low = a.s < b.s ? a : b, high = a.s < b.s ? b : a;
        __int128 scaled;
        if (!__builtin_mul_overflow(low.c, (__int128)ppl_dec_pow10(high.s - low.s), &scaled) && ppl_dec_fits(scaled)) {
            __int128 c = scaled + high.c;
            if (ppl_dec_fits(c)) return (ppl_dec){c, high.s};
        }
    }
    /* The long way, with room for every digit. */
    int scale = a.s > b.s ? a.s : b.s;
    ppl_u256 x = ppl_u256_mul(ppl_dec_size(a), ppl_dec_pow10(scale - a.s));
    ppl_u256 y = ppl_u256_mul(ppl_dec_size(b), ppl_dec_pow10(scale - b.s));
    bool xn = a.c < 0, yn = b.c < 0;
    if (xn == yn) return ppl_dec_fit(ppl_u256_add(x, y), xn, scale, ok);
    int c = ppl_u256_cmp(x, y);
    if (c == 0) return (ppl_dec){0, scale > PPL_DEC_DIGITS ? PPL_DEC_DIGITS : scale};
    return c > 0 ? ppl_dec_fit(ppl_u256_sub(x, y), xn, scale, ok) : ppl_dec_fit(ppl_u256_sub(y, x), yn, scale, ok);
}

PPL_UNUSED static ppl_dec ppl_dec_product(ppl_dec a, ppl_dec b, bool *ok) {
    *ok = true;
    __int128 c;
    if (a.s + b.s <= PPL_DEC_DIGITS && !__builtin_mul_overflow(a.c, b.c, &c) && ppl_dec_fits(c)) {
        return (ppl_dec){c, a.s + b.s};
    }
    return ppl_dec_fit(ppl_u256_mul(ppl_dec_size(a), ppl_dec_size(b)), (a.c < 0) != (b.c < 0), a.s + b.s, ok);
}

/* a / b, with six digits more after the point than the larger scale;
 * `zero` says that b is 0. */
PPL_UNUSED static ppl_dec ppl_dec_quotient(ppl_dec a, ppl_dec b, bool *ok, bool *zero) {
    *ok = true;
    *zero = b.c == 0;
    if (*zero) return (ppl_dec){0, 0};
    int scale = (a.s > b.s ? a.s : b.s) + 6;
    if (scale > PPL_DEC_DIGITS) scale = PPL_DEC_DIGITS;
    bool negative = (a.c < 0) != (b.c < 0);
    if (a.c == 0) return (ppl_dec){0, scale};
    /* a / b = (size of a) * 10^e / (size of b), counted in 10^-scale. */
    int e = scale + b.s - a.s;
    ppl_u256 top = ppl_u256_of(ppl_dec_size(a));
    /* The top has room for 76 digits: with fewer digits after the point
     * when it would need more. */
    int room = 76 - ppl_u256_digits(top);
    if (e > room) { scale -= e - room; e = room; }
    top = ppl_u256_mul_small(top, ppl_dec_pow10(e > PPL_DEC_DIGITS ? PPL_DEC_DIGITS : e));
    if (e > PPL_DEC_DIGITS) top = ppl_u256_mul_small(top, ppl_dec_pow10(e - PPL_DEC_DIGITS));
    ppl_u256 by = ppl_u256_of(ppl_dec_size(b)), rem;
    ppl_u256 q = ppl_u256_divmod(top, by, &rem);
    if (ppl_u256_cmp(ppl_u256_shl1(rem), by) >= 0) q = ppl_u256_add(q, ppl_u256_of(1));
    return ppl_dec_fit(q, negative && !ppl_u256_zero(q), scale, ok);
}

/* What is left of a / b when the quotient is cut to a whole number. */
PPL_UNUSED static ppl_dec ppl_dec_remainder(ppl_dec a, ppl_dec b, bool *zero) {
    *zero = b.c == 0;
    if (*zero) return (ppl_dec){0, 0};
    int scale = a.s > b.s ? a.s : b.s;
    ppl_u256 x = ppl_u256_mul(ppl_dec_size(a), ppl_dec_pow10(scale - a.s));
    ppl_u256 y = ppl_u256_mul(ppl_dec_size(b), ppl_dec_pow10(scale - b.s));
    ppl_u256 rem;
    ppl_u256_divmod(x, y, &rem);
    /* What is left is below the size of b at this scale, and may still
     * have more than 38 digits when the scales are far apart. */
    bool ok;
    ppl_dec r = ppl_dec_fit(rem, a.c < 0 && !ppl_u256_zero(rem), scale, &ok);
    return r;
}

PPL_UNUSED static int ppl_dec_cmp(ppl_dec a, ppl_dec b) {
    if ((a.c < 0) != (b.c < 0)) return a.c < 0 ? -1 : 1;
    if (a.s == b.s) return a.c < b.c ? -1 : a.c > b.c ? 1 : 0;
    int scale = a.s > b.s ? a.s : b.s;
    int c = ppl_u256_cmp(ppl_u256_mul(ppl_dec_size(a), ppl_dec_pow10(scale - a.s)), ppl_u256_mul(ppl_dec_size(b), ppl_dec_pow10(scale - b.s)));
    return a.c < 0 ? -c : c;
}

PPL_UNUSED static bool ppl_dec_eq(ppl_dec a, ppl_dec b) {
    return ppl_dec_cmp(a, b) == 0;
}

/* The same number without zeros at its end, so that equal numbers are the
 * same bits: for a key of a map. */
PPL_UNUSED static ppl_dec ppl_dec_plain(ppl_dec a) {
    if (a.c == 0) return (ppl_dec){0, 0};
    while (a.s > 0 && a.c % 10 == 0) { a.c /= 10; a.s--; }
    return a;
}

PPL_UNUSED static uint64_t ppl_dec_hash(ppl_dec a) {
    a = ppl_dec_plain(a);
    uint64_t h = 1469598103934665603ULL;
    uint64_t parts[3] = {(uint64_t)a.c, (uint64_t)((ppl_u128)a.c >> 64), (uint64_t)(uint32_t)a.s};
    for (int i = 0; i < 3; i++) {
        for (int j = 0; j < 8; j++) { h ^= (parts[i] >> (j * 8)) & 255; h *= 1099511628211ULL; }
    }
    return h;
}

/* Rounded to `digits` after the point; a negative count rounds before it,
 * and the result has scale 0 then. More digits than the number has adds
 * zeros, as many as fit. */
PPL_UNUSED static ppl_dec ppl_dec_round(ppl_dec a, int64_t digits, int mode) {
    if (digits < -200) digits = -200;          /* nothing is left long before that */
    if (digits >= a.s) {
        int want = digits > PPL_DEC_DIGITS ? PPL_DEC_DIGITS : (int)digits;
        while (want > a.s) {
            __int128 c;
            if (__builtin_mul_overflow(a.c, (__int128)ppl_dec_pow10(want - a.s), &c) || !ppl_dec_fits(c)) { want--; continue; }
            return (ppl_dec){c, want};
        }
        return a;
    }
    int64_t drop = (int64_t)a.s - digits;
    bool negative = a.c < 0;
    ppl_u256 m = ppl_u256_drop(ppl_u256_of(ppl_dec_size(a)), drop > 200 ? 200 : (int)drop, mode, negative);
    int scale = digits < 0 ? 0 : (int)digits;
    if (digits < 0) {
        /* The zeros before the point come back. */
        if (-digits > PPL_DEC_DIGITS || ppl_u256_digits(m) - digits > PPL_DEC_DIGITS + (ppl_u256_zero(m) ? 100 : 0)) {
            if (!ppl_u256_zero(m)) ppl_panic_c(0, "decimal overflow in round");
        } else {
            m = ppl_u256_mul_small(m, ppl_dec_pow10((int)-digits));
        }
    }
    bool ok;
    ppl_dec r = ppl_dec_fit(m, negative && !ppl_u256_zero(m), scale, &ok);
    if (!ok) ppl_panic_c(0, "decimal overflow in round");
    return r;
}

PPL_UNUSED static ppl_dec ppl_dec_neg(ppl_dec a) {
    return (ppl_dec){-a.c, a.s};
}

PPL_UNUSED static ppl_dec ppl_dec_abs(ppl_dec a) {
    return (ppl_dec){a.c < 0 ? -a.c : a.c, a.s};
}

PPL_UNUSED static ppl_dec ppl_dec_add(ppl_dec a, ppl_dec b, int64_t line) {
    bool ok;
    ppl_dec r = ppl_dec_sum(a, b, false, &ok);
    if (!ok) ppl_panic_c(line, "decimal overflow in +");
    return r;
}

PPL_UNUSED static ppl_dec ppl_dec_sub(ppl_dec a, ppl_dec b, int64_t line) {
    bool ok;
    ppl_dec r = ppl_dec_sum(a, b, true, &ok);
    if (!ok) ppl_panic_c(line, "decimal overflow in -");
    return r;
}

PPL_UNUSED static ppl_dec ppl_dec_mul(ppl_dec a, ppl_dec b, int64_t line) {
    bool ok;
    ppl_dec r = ppl_dec_product(a, b, &ok);
    if (!ok) ppl_panic_c(line, "decimal overflow in *");
    return r;
}

PPL_UNUSED static ppl_dec ppl_dec_div(ppl_dec a, ppl_dec b, int64_t line) {
    bool ok, zero;
    ppl_dec r = ppl_dec_quotient(a, b, &ok, &zero);
    if (zero) ppl_panic_c(line, "division by zero");
    if (!ok) ppl_panic_c(line, "decimal overflow in /");
    return r;
}

PPL_UNUSED static ppl_dec ppl_dec_rem(ppl_dec a, ppl_dec b, int64_t line) {
    bool zero;
    ppl_dec r = ppl_dec_remainder(a, b, &zero);
    if (zero) ppl_panic_c(line, "division by zero");
    return r;
}

/* The digits of a decimal, in `buf`; the text's length. */
PPL_UNUSED static int ppl_dec_text(ppl_dec a, char *buf) {
    char digits[40];
    int n = 0;
    ppl_u128 m = ppl_dec_size(a);
    while (m > 0) { digits[n++] = (char)('0' + (int)(m % 10)); m /= 10; }
    /* At least one digit before the point. */
    while (n <= a.s) digits[n++] = '0';
    int at = 0;
    if (a.c < 0) buf[at++] = '-';
    for (int i = n - 1; i >= 0; i--) {
        buf[at++] = digits[i];
        if (i == a.s && a.s > 0) buf[at++] = '.';
    }
    return at;
}

PPL_UNUSED static ppl_str ppl_str_from_dec(ppl_dec a) {
    char buf[PPL_DEC_STR_BUF];
    int n = ppl_dec_text(a, buf);
    char *p;
    ppl_str s = ppl_str_new(n, &p);
    memcpy(p, buf, (size_t)n);
    return s;
}

/* Reads `12.50`, with a sign or none; false for anything else, and for
 * more than 38 digits. */
PPL_UNUSED static bool ppl_dec_parse(ppl_str s, ppl_dec *out) {
    int64_t i = 0;
    bool negative = false;
    if (i < s.len && (s.p[i] == '+' || s.p[i] == '-')) { negative = s.p[i] == '-'; i++; }
    ppl_u128 m = 0;
    int digits = 0, scale = 0, seen = 0;
    bool point = false;
    for (; i < s.len; i++) {
        char ch = s.p[i];
        if (ch == '.' && !point) { point = true; continue; }
        if (ch < '0' || ch > '9') return false;
        seen++;
        if (point) scale++;
        if (m == 0 && ch == '0') continue;         /* zeros before the first digit do not count */
        if (++digits > PPL_DEC_DIGITS) return false;
        m = m * 10 + (ppl_u128)(ch - '0');
    }
    /* A digit on each side of a point, as PPL writes them. */
    if (seen == 0 || scale > PPL_DEC_DIGITS || (point && (scale == 0 || seen == scale))) return false;
    *out = (ppl_dec){negative && m != 0 ? -(__int128)m : (__int128)m, scale};
    return true;
}

/* The nearest float. */
PPL_UNUSED static double ppl_dec_to_f64(ppl_dec a) {
    char buf[PPL_DEC_STR_BUF];
    int n = ppl_dec_text(a, buf);
    buf[n] = 0;
    return strtod(buf, NULL);
}

/* A float as a decimal: the fewest digits that read back as the same
 * float, which are the ones it is written with (section 3.11). */
PPL_UNUSED static ppl_dec ppl_dec_from_f64(double v, bool single, int64_t line) {
    if (!isfinite(v)) ppl_panic_c(line, "a decimal cannot hold an infinity or a NaN");
    char buf[40];
    int p = 0;
    for (; p < 17; p++) {
        snprintf(buf, sizeof buf, "%.*e", p, v);
        if (single ? strtof(buf, NULL) == (float)v : strtod(buf, NULL) == v) break;
    }
    const char *q = buf;
    bool negative = *q == '-';
    if (negative) q++;
    ppl_u128 m = 0;
    int after = 0;
    bool point = false;
    for (; *q && *q != 'e'; q++) {
        if (*q == '.') { point = true; continue; }
        m = m * 10 + (ppl_u128)(*q - '0');
        if (point) after++;
    }
    int scale = after - atoi(q + 1);
    for (; scale < 0 && m != 0; scale++) {
        if (m >= ppl_dec_pow10(PPL_DEC_DIGITS - 1)) ppl_panic_c(line, "decimal overflow in conversion from a float");
        m *= 10;
    }
    if (scale < 0) scale = 0;
    /* Too small to leave a digit. */
    if (scale > 3 * PPL_DEC_DIGITS) return (ppl_dec){0, PPL_DEC_DIGITS};
    bool ok = true;
    ppl_dec r = ppl_dec_fit(ppl_u256_of(m), negative, scale, &ok);
    if (!ok) ppl_panic_c(line, "decimal overflow in conversion from a float");
    return r;
}

/* Without the digits after the point; `ok` is false when the rest does
 * not fit in 64 bits. */
PPL_UNUSED static int64_t ppl_dec_to_i64(ppl_dec a, bool *ok) {
    __int128 whole = a.c / (__int128)ppl_dec_pow10(a.s);
    *ok = whole >= INT64_MIN && whole <= INT64_MAX;
    return *ok ? (int64_t)whole : 0;
}

/* Without the digits after the point. A decimal's whole part always fits
 * in 128 bits; `ok` is false for a negative one that is to be unsigned. */
PPL_UNUSED static ppl_i128 ppl_dec_to_i128(ppl_dec a, bool is_signed, bool *ok) {
    __int128 whole = a.c / (__int128)ppl_dec_pow10(a.s);
    *ok = is_signed || whole >= 0;
    return *ok ? whole : 0;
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
#ifdef _WIN32
    /* There no signal ends it in either case. */
    if (err != EPIPE) return;
#else
    if (err != EPIPE || !__atomic_load_n(&ppl_sigpipe_off, __ATOMIC_RELAXED)) return;
#endif
    signal(SIGPIPE, SIG_DFL);
    raise(SIGPIPE);
}

PPL_UNUSED static void ppl_out_failed(int err) {
    int none = 0;
    __atomic_compare_exchange_n(&ppl_out_err, &none, err ? err : EIO, false, __ATOMIC_RELAXED, __ATOMIC_RELAXED);
    ppl_std_gone(err);
}

/* A page of a site (std.http, `kind = pages`) takes what `echo` writes on
 * its thread: into a buffer until http.flush, then straight to the host
 * through the write function of its response (ppl_site.h), which
 * ppl_echo_sink calls. */
typedef struct {
    bool on;
    char *p;
    int64_t len, cap;
    int64_t direct;
} ppl_echo_buf;
PPL_STATE _Thread_local ppl_echo_buf ppl_echo_to;
PPL_STATE bool (*ppl_echo_sink)(int64_t to, const char *p, int64_t n);

PPL_UNUSED static void ppl_echo_capture(bool on) {
    free(ppl_echo_to.p);
    ppl_echo_to = (ppl_echo_buf){on, NULL, 0, 0, 0};
}

PPL_UNUSED static bool ppl_echo_capturing(void) { return ppl_echo_to.on; }

PPL_UNUSED static int64_t ppl_echo_held(void) { return ppl_echo_to.len; }

PPL_UNUSED static void ppl_echo_direct(int64_t to) { ppl_echo_to.direct = to; }

/* What was written since the last call, which the caller holds. */
PPL_UNUSED static ppl_str ppl_echo_take(void) {
    char *out;
    ppl_str s = ppl_str_new(ppl_echo_to.len, &out);
    if (ppl_echo_to.len) memcpy(out, ppl_echo_to.p, (size_t)ppl_echo_to.len);
    ppl_echo_to.len = 0;
    return s;
}

PPL_UNUSED static void ppl_echo(ppl_str s) {
    if (ppl_echo_to.on) {
        if (!s.len) return;
        if (ppl_echo_to.direct && ppl_echo_sink) {
            ppl_echo_sink(ppl_echo_to.direct, s.p, s.len);
            return;
        }
        if (ppl_echo_to.len + s.len > ppl_echo_to.cap) {
            int64_t cap = ppl_echo_to.cap ? ppl_echo_to.cap : 4096;
            while (cap < ppl_echo_to.len + s.len) cap *= 2;
            char *more = realloc(ppl_echo_to.p, (size_t)cap);
            if (!more) ppl_oom();
            ppl_echo_to.p = more;
            ppl_echo_to.cap = cap;
        }
        memcpy(ppl_echo_to.p + ppl_echo_to.len, s.p, (size_t)s.len);
        ppl_echo_to.len += s.len;
        return;
    }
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
#if defined(__GLIBC__)
    /* A thread that waits for standard input holds its lock, and `exit`
     * would wait for it. */
    __fsetlocking(stdin, FSETLOCKING_BYCALLER);
#endif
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
PPL_TABLE void ppl_err_fields(ppl_err_head *e, int op);

/* Whether errors of this type hold text in `cause`, as plain errors do; an
 * error record may declare a `cause` of a record type instead. */
PPL_TABLE bool ppl_cause_is_text(uint32_t type);

/* The error that such a record holds as its `cause`, or NULL. */
PPL_TABLE const ppl_err_head *ppl_err_cause(const ppl_err_head *e);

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
    const char *what = "error";
    for (;;) {
        fprintf(stderr, "%s: %.*s\n  at %.*s:%" PRId64 "\n", what, (int)e->message.len, e->message.p,
                (int)e->file.len, e->file.p, e->line);
        if (ppl_cause_is_text(e->type)) break;
        e = ppl_err_cause(e);
        if (!e) exit(1);
        what = "caused by";
    }
    /* The text that `wrap` keeps: `message (file:line)`, one for each time. */
    ppl_str c = ((const ppl_plain_error *)e)->cause;
    const char *p = c.p, *end = c.p + c.len;
    while (p < end) {
        const char *next = NULL;
        for (const char *q = p; q + 13 <= end; q++) {
            if (memcmp(q, "; caused by: ", 13) == 0) { next = q; break; }
        }
        const char *stop = next ? next : end, *at = stop;
        while (at > p && *at != '(') at--;
        if (at > p && at[-1] == ' ' && stop[-1] == ')')
            fprintf(stderr, "caused by: %.*s\n  at %.*s\n", (int)(at - 1 - p), p, (int)(stop - 1 - (at + 1)), at + 1);
        else
            fprintf(stderr, "caused by: %.*s\n", (int)(stop - p), p);
        p = next ? next + 13 : end;
    }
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

/* The same for `int128` and `uint128`. */
PPL_UNUSED static bool ppl_parse_wide(ppl_str s, bool is_signed, ppl_u128 *out) {
    bool neg = is_signed && s.len > 0 && s.p[0] == '-';
    int64_t i = neg;
    if (i == s.len) return false;
    ppl_u128 v = 0;
    ppl_u128 limit = !is_signed ? PPL_U128_MAX : neg ? (ppl_u128)PPL_I128_MAX + 1 : (ppl_u128)PPL_I128_MAX;
    for (; i < s.len; i++) {
        unsigned d = (unsigned)(unsigned char)s.p[i] - '0';
        if (d > 9 || v > (PPL_U128_MAX - d) / 10) return false;
        v = v * 10 + d;
    }
    if (v > limit) return false;
    *out = neg ? (ppl_u128)0 - v : v;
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

/* `ppl_vec_own` where there is something to do. */
/* How many items a new array has room for at the least: fewer when they are
 * large, since many an array never gets a second one. */
#define PPL_FEW(es) ((es) >= 64 ? 1 : (es) >= 32 ? 2 : 4)

__attribute__((noinline)) static void ppl_vec_make_own(ppl_vec *v, int64_t es, int64_t need, ppl_share_fn sh, ppl_share_fn rl) {
    ppl_vh *h = v->h;
    if (!h) {
        if (need <= 0) return;
        int64_t few = PPL_FEW(es);
        h = ppl_vh_alloc(es, need < few ? few : need);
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
        if (cap < PPL_FEW(es)) cap = PPL_FEW(es);
        PPL_PROF_COPY();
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

/* Makes *v's buffer its own, with room for `need` elements. Each write to an
 * array does this, and the buffer is its own nearly always, so that is looked
 * at in place. */
PPL_UNUSED static inline void ppl_vec_own(ppl_vec *v, int64_t es, int64_t need, ppl_share_fn sh, ppl_share_fn rl) {
    ppl_vh *h = v->h;
    if (h && PPL_GET(h->rc) == 1 && !h->base && need <= h->cap) return;
    ppl_vec_make_own(v, es, need, sh, rl);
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

/* ---- matrices (section 5.17): `rows * cols` numbers, a row after the other */

PPL_NORETURN PPL_UNUSED __attribute__((cold)) static void ppl_mat_in_fail(int64_t i, int64_t j, int64_t rows, int64_t cols, int64_t line) {
    char buf[200];
    snprintf(buf, sizeof buf, "matrix index [%" PRId64 ", %" PRId64 "] is out of range for %" PRId64 " rows and %" PRId64 " columns", i, j, rows, cols);
    ppl_panic_c(line, buf);
}

PPL_NORETURN PPL_UNUSED static void ppl_mat_same_fail(int64_t ar, int64_t ac, int64_t br, int64_t bc, int64_t line) {
    char buf[200];
    snprintf(buf, sizeof buf, "matrices of different sizes: %" PRId64 " x %" PRId64 " and %" PRId64 " x %" PRId64, ar, ac, br, bc);
    ppl_panic_c(line, buf);
}

PPL_NORETURN PPL_UNUSED static void ppl_mat_dot_fail(int64_t ar, int64_t ac, int64_t br, int64_t bc, int64_t line) {
    char buf[240];
    snprintf(buf, sizeof buf, "dot of a matrix of %" PRId64 " x %" PRId64 " with one of %" PRId64 " x %" PRId64 ": the second needs %" PRId64 " rows", ar, ac, br, bc, ac);
    ppl_panic_c(line, buf);
}

#define PPL_MAT_IN(i, j, rows, cols, line) \
    do { \
        if (__builtin_expect((uint64_t)(i) >= (uint64_t)(rows) || (uint64_t)(j) >= (uint64_t)(cols), 0)) ppl_mat_in_fail(i, j, rows, cols, line); \
    } while (0)
#define PPL_MAT_SAME(r, c, rows, cols, line) \
    do { \
        if ((r) != (rows) || (c) != (cols)) ppl_mat_same_fail(r, c, rows, cols, line); \
    } while (0)

/* The numbers of a new one, all 0. */
PPL_UNUSED static ppl_vec ppl_mat_zero(int64_t rows, int64_t cols, int64_t es, int64_t line) {
    int64_t n, all;
    if (rows < 0 || cols < 0 || __builtin_mul_overflow(rows, cols, &n) || __builtin_mul_overflow(n, es, &all) || all > INT64_MAX / 2) {
        char buf[120];
        snprintf(buf, sizeof buf, "a matrix cannot have %" PRId64 " rows and %" PRId64 " columns", rows, cols);
        ppl_panic_c(line, buf);
    }
    ppl_vec v = ppl_vec_new(es, n);
    if (n > 0) memset(ppl_vdata(v), 0, (size_t)all);
    return v;
}

/* From an array of rows. */
PPL_UNUSED static ppl_vec ppl_mat_of(ppl_vec all, int64_t es, int64_t *rows, int64_t *cols, int64_t line) {
    const ppl_vec *each = (const ppl_vec *)ppl_vdata(all);
    int64_t r = ppl_vec_len(all), c = r ? ppl_vec_len(each[0]) : 0;
    ppl_vec v = ppl_vec_new(es, r * c);
    for (int64_t i = 0; i < r; i++) {
        if (ppl_vec_len(each[i]) != c) {
            char buf[160];
            snprintf(buf, sizeof buf, "the rows of a matrix have one length, but row %" PRId64 " has %" PRId64 " numbers and row 0 has %" PRId64, i, ppl_vec_len(each[i]), c);
            ppl_panic_c(line, buf);
        }
        if (c) memcpy(ppl_vdata(v) + i * c * es, ppl_vdata(each[i]), (size_t)(c * es));
    }
    *rows = r, *cols = c;
    return v;
}

#define PPL_MAT_TURN(t) \
    for (int64_t a = 0; a < rows; a += 16) \
        for (int64_t b = 0; b < cols; b += 16) \
            for (int64_t i = a; i < rows && i < a + 16; i++) \
                for (int64_t j = b; j < cols && j < b + 16; j++) ((t *)(void *)to)[j * rows + i] = ((const t *)(const void *)from)[i * cols + j];

/* Rows for columns, in squares, so that the memory stays near. */
PPL_UNUSED static ppl_vec ppl_mat_turn(ppl_vec v, int64_t rows, int64_t cols, int64_t es) {
    ppl_vec out = ppl_vec_new(es, rows * cols);
    const char *from = ppl_vdata(v);
    char *to = ppl_vdata(out);
    if (es == 1) {
        PPL_MAT_TURN(uint8_t)
    } else if (es == 2) {
        PPL_MAT_TURN(uint16_t)
    } else if (es == 4) {
        PPL_MAT_TURN(uint32_t)
    } else if (es == 8) {
        PPL_MAT_TURN(uint64_t)
    } else {
        for (int64_t i = 0; i < rows; i++)
            for (int64_t j = 0; j < cols; j++) memcpy(to + (j * rows + i) * es, from + (i * cols + j) * es, (size_t)es);
    }
    return out;
}

PPL_UNUSED static void ppl_mat_line_ok(const char *what, int64_t i, int64_t n, int64_t line) {
    if (i >= 0 && i < n) return;
    char buf[120];
    snprintf(buf, sizeof buf, "%s %" PRId64 " is out of range for a matrix with %" PRId64, what, i, n);
    ppl_panic_c(line, buf);
}

PPL_UNUSED static ppl_vec ppl_mat_row(ppl_vec v, int64_t rows, int64_t cols, int64_t es, int64_t i, int64_t line) {
    ppl_mat_line_ok("row", i, rows, line);
    ppl_vec out = ppl_vec_new(es, cols);
    if (cols) memcpy(ppl_vdata(out), ppl_vdata(v) + i * cols * es, (size_t)(cols * es));
    return out;
}

PPL_UNUSED static ppl_vec ppl_mat_column(ppl_vec v, int64_t rows, int64_t cols, int64_t es, int64_t j, int64_t line) {
    ppl_mat_line_ok("column", j, cols, line);
    ppl_vec out = ppl_vec_new(es, rows);
    for (int64_t i = 0; i < rows; i++) memcpy(ppl_vdata(out) + i * es, ppl_vdata(v) + (i * cols + j) * es, (size_t)es);
    return out;
}

PPL_UNUSED static void ppl_mat_fit(const char *what, int64_t have, int64_t want, int64_t line) {
    if (have == want) return;
    char buf[120];
    snprintf(buf, sizeof buf, "a %s of this matrix has %" PRId64 " numbers, not %" PRId64, what, want, have);
    ppl_panic_c(line, buf);
}

PPL_UNUSED static void ppl_mat_set_row(ppl_vec v, int64_t rows, int64_t cols, int64_t es, int64_t i, ppl_vec from, int64_t line) {
    ppl_mat_line_ok("row", i, rows, line);
    ppl_mat_fit("row", ppl_vec_len(from), cols, line);
    if (cols) memcpy(ppl_vdata(v) + i * cols * es, ppl_vdata(from), (size_t)(cols * es));
}

PPL_UNUSED static void ppl_mat_set_column(ppl_vec v, int64_t rows, int64_t cols, int64_t es, int64_t j, ppl_vec from, int64_t line) {
    ppl_mat_line_ok("column", j, cols, line);
    ppl_mat_fit("column", ppl_vec_len(from), rows, line);
    for (int64_t i = 0; i < rows; i++) memcpy(ppl_vdata(v) + (i * cols + j) * es, ppl_vdata(from) + i * es, (size_t)es);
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
        PPL_PROF_COPY();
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
    bool on_stack; /* only its captures are let go of */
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
    void (*inner)(ppl_obj *o, ppl_visit v); /* visits the resources in a resource, for `@holds` */
    uint32_t lock;                          /* where an object of a shared class has its lock, or 0 */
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

/* What holds a resource that objects or closures may refer to (`@holds`,
 * section 9.6): `by` is the open value that holds `what`, through the
 * annotation `id`. Few are open at a time. */
typedef struct {
    ppl_obj *by, *what;
    int64_t line;
    const char *fn;
    int32_t id;
} ppl_hold;
PPL_STATE ppl_hold *ppl_holds;
PPL_STATE int64_t ppl_nholds, ppl_holds_cap;

PPL_UNUSED static void ppl_hold_add(ppl_obj *by, ppl_obj *what, int32_t id, const char *fn, int64_t line) {
    if (!by || !what) return;
    if (ppl_nholds == ppl_holds_cap) {
        int64_t cap = ppl_holds_cap ? ppl_holds_cap * 2 : 8;
        ppl_hold *more = ppl_alloc((size_t)cap * sizeof *more);
        if (ppl_nholds) memcpy(more, ppl_holds, (size_t)ppl_nholds * sizeof *more);
        if (ppl_holds) ppl_free(ppl_holds);
        ppl_holds = more;
        ppl_holds_cap = cap;
    }
    ppl_holds[ppl_nholds++] = (ppl_hold){ by, what, line, fn, id };
}

/* `by` closes, and holds nothing any more. */
PPL_UNUSED static void ppl_hold_end(ppl_obj *by) {
    int64_t n = 0;
    for (int64_t i = 0; i < ppl_nholds; i++) {
        if (ppl_holds[i].by != by) ppl_holds[n++] = ppl_holds[i];
    }
    ppl_nholds = n;
    if (n == 0 && ppl_holds) {
        ppl_free(ppl_holds);
        ppl_holds = NULL;
        ppl_holds_cap = 0;
    }
}

PPL_NORETURN static void ppl_hold_bug(const ppl_hold *h, int64_t line, const char *name) {
    char m[400];
    snprintf(m, sizeof m, "`%s` is held: the `%s` that `%s` gave on line %lld is still open",
             name, h->by->cls->name, h->fn, (long long)h->line);
    ppl_panic_c(line, m);
}

PPL_STATE int64_t ppl_hold_line;
PPL_STATE const char *ppl_hold_name;
PPL_UNUSED static void ppl_hold_inside(ppl_obj *o) {
    if (!o) return;
    for (int64_t i = 0; i < ppl_nholds; i++) {
        if (ppl_holds[i].what == o) ppl_hold_bug(&ppl_holds[i], ppl_hold_line, ppl_hold_name);
    }
    if (o->cls->inner) o->cls->inner(o, ppl_hold_inside);
}

/* A use of o through `name`, which the holds `fine` (up to -1) allow. */
PPL_UNUSED static ppl_obj *ppl_hold_test(ppl_obj *o, int64_t line, const char *name, const int32_t *fine, bool inside) {
    if (!ppl_nholds) return o;
    for (int64_t i = 0; i < ppl_nholds; i++) {
        if (ppl_holds[i].what != o) continue;
        const int32_t *p = fine;
        while (*p >= 0 && *p != ppl_holds[i].id) p++;
        if (*p < 0) ppl_hold_bug(&ppl_holds[i], line, name);
    }
    if (inside && o->cls->inner) {
        ppl_hold_line = line;
        ppl_hold_name = name;
        o->cls->inner(o, ppl_hold_inside);
    }
    return o;
}

/* The owner closes o: from here on no object can use it. */
PPL_UNUSED static void ppl_res_close(ppl_obj *o) {
    if (o->color) {
        char m[200];
        snprintf(m, sizeof m, "a `%s` is closed while it is used through an object or a closure that refers to it",
                 o->cls->name);
        ppl_panic_c(0, m);
    }
    for (int64_t i = 0; i < ppl_nholds; i++) {
        if (ppl_holds[i].what == o) ppl_hold_bug(&ppl_holds[i], 0, o->cls->name);
    }
    o->root |= 1;
}

/* The place of an abstract method in the table of an abstract resource: the
 * object is one of that class only while its `destruct` runs. */
PPL_UNUSED static void ppl_no_method(void) {
    ppl_panic_c(0, "an abstract method is called while the resource closes; what defines it is closed already");
}

/* ------------------------------------------------------------ counting objects
 * The cycle check is trial deletion (Bacon and Rajan, as in Nim's ORC).
 * An object of a class that can reach itself whose count drops but stays
 * above zero may be part of a dead cycle, so it goes on a list of
 * candidates. When the candidates are 16 MB, when the program has asked for
 * 64 MB since the last check, or later in a program with many living objects (a small object may hold a large text or
 * array), and at the end of a leak check, the list is checked: counts held inside the group reachable
 * from the candidates are taken away, and what is left at zero is garbage.
 * The walk passes straight through an array, map or closure that has one
 * holder. One with more holders takes part like an object of its own (see
 * ppl_cc_block): what it holds is garbage only when all its holders are. */

/* PPL_DEAD: found to be garbage, and being freed. */
enum { PPL_BLACK, PPL_PURPLE, PPL_GRAY, PPL_WHITE, PPL_DEAD };

PPL_STATE ppl_obj **ppl_cc_roots;
PPL_STATE int64_t ppl_cc_n, ppl_cc_cap, ppl_cc_bytes;
/* How many bytes of candidates start a check: PPL_CC_LIMIT, and more when the
 * last check found many references between living objects. Else a program that goes over all of
 * a large tree fills the list again and again with what is alive, and each
 * check looks at the whole tree. `--cycle-pass` sets a limit that stays. */
#ifdef PPL_CC_LIMIT
#define PPL_CC_ROOM(alive) PPL_CC_LIMIT
#else
#define PPL_CC_LIMIT (INT64_C(16) << 20)
#define PPL_CC_ROOM(alive) ((alive) > PPL_CC_LIMIT / 128 ? (alive) * 128 : PPL_CC_LIMIT)
#endif
PPL_STATE int64_t ppl_cc_room PPL_INIT(PPL_CC_LIMIT);
/* Bytes the program has asked for since the last check, and how many start
 * the next one: at least PPL_CC_ALLOC, and more when the last check had to
 * look at many objects, so checks stay a small part of the work. */
#define PPL_CC_ALLOC (INT64_C(64) << 20)
PPL_STATE int64_t ppl_cc_total, ppl_cc_next PPL_INIT(PPL_CC_ALLOC);
/* References the running check has followed, and those of objects that it
 * found alive. */
PPL_STATE int64_t ppl_cc_seen, ppl_cc_alive;
/* A check is running, or is freeing what it found. */
PPL_STATE int ppl_cc_busy;

/* ---- stopping the other threads
 * The check needs the counts and the objects to stay as they are, so it
 * runs while every other thread stands still. A thread stands still where
 * it waits for something (a lock, a channel, the network, a program, a
 * sleep): it is then between ppl_still_in and ppl_still_out. One that is
 * working stops at PPL_POLL, at the start of each function and each turn of
 * a loop, or when it lets go of an object. `ppl_moving` counts the threads that are not
 * still. A thread of a C program counts only while it is in PPL code: an
 * exported function and a function given to C start with PPL_INSIDE. A thread that does not stop within PPL_HALT_NS (in a long call of
 * a C function, say) makes the check give up; the next one waits for twice
 * as much memory. */
#ifdef PPL_THREADS
#define PPL_HALT_NS INT64_C(20000000)
/* Threads started and not yet finished. */
PPL_STATE int64_t ppl_threads_live;
/* Guards the list of candidates and what goes with it. */
PPL_STATE pthread_mutex_t ppl_cc_mu PPL_INIT(PTHREAD_MUTEX_INITIALIZER);
PPL_STATE int64_t ppl_moving;
PPL_STATE int ppl_halted;
PPL_STATE _Thread_local int ppl_still;
PPL_STATE _Thread_local int ppl_inside; /* calls of PPL code from C */
PPL_STATE pthread_mutex_t ppl_halt_mu PPL_INIT(PTHREAD_MUTEX_INITIALIZER);
PPL_STATE pthread_cond_t ppl_halt_cv PPL_INIT(PTHREAD_COND_INITIALIZER); /* a thread stands still */
PPL_STATE pthread_cond_t ppl_go_cv PPL_INIT(PTHREAD_COND_INITIALIZER);   /* the check is done */
PPL_STATE _Thread_local bool ppl_cc_freeing; /* this thread frees what its check found */

static void ppl_stop_moving(void) {
    __atomic_sub_fetch(&ppl_moving, 1, __ATOMIC_SEQ_CST);
    if (!__atomic_load_n(&ppl_halted, __ATOMIC_SEQ_CST)) return;
    pthread_mutex_lock(&ppl_halt_mu);
    pthread_cond_signal(&ppl_halt_cv);
    pthread_mutex_unlock(&ppl_halt_mu);
}

/* Counts this thread as moving, once no check is running. */
static void ppl_move(void) {
    __atomic_add_fetch(&ppl_moving, 1, __ATOMIC_SEQ_CST);
    while (__atomic_load_n(&ppl_halted, __ATOMIC_SEQ_CST)) {
        ppl_stop_moving();
        pthread_mutex_lock(&ppl_halt_mu);
        while (__atomic_load_n(&ppl_halted, __ATOMIC_SEQ_CST)) pthread_cond_wait(&ppl_go_cv, &ppl_halt_mu);
        pthread_mutex_unlock(&ppl_halt_mu);
        __atomic_add_fetch(&ppl_moving, 1, __ATOMIC_SEQ_CST);
    }
}

/* From here to ppl_still_out the thread changes no count and no object. */
PPL_UNUSED static void ppl_still_in(void) {
    if (ppl_still++) return;
    int e = errno;
    ppl_stop_moving();
    errno = e;
}

PPL_UNUSED static void ppl_still_out(void) {
    if (--ppl_still) return;
    int e = errno;
    ppl_move();
    errno = e;
}

#ifdef PPL_LIB
PPL_STATE _Thread_local bool ppl_guest;
#endif

static int ppl_enter(void) {
#ifdef PPL_LIB
    if (!ppl_guest) {
        ppl_guest = true;
        if (ppl_has_guest_key) pthread_setspecific(ppl_guest_key, &ppl_guest);
    }
#endif
    if (!ppl_inside++) ppl_move();
    return 0;
}

PPL_UNUSED static void ppl_leave(int *p) {
    (void)p;
    if (!--ppl_inside) ppl_stop_moving();
}

#ifdef PPL_LIB
/* After a panic left a call from C: what the call's frames counted as
 * inside, and still, is taken back, so the cycle check does not wait for
 * this thread. */
PPL_UNUSED static void ppl_left_by_panic(int inside) {
    if (ppl_still) {
        ppl_still = 0;
        ppl_move();
    }
    while (ppl_inside > inside) {
        if (!--ppl_inside) ppl_stop_moving();
    }
}
#endif

#define PPL_INSIDE PPL_UNUSED __attribute__((cleanup(ppl_leave))) int ppl_in_ = ppl_enter()

#ifdef PPL_LIGHT
/* Non-zero while a thread must look up at its next safe point: 1 for the
 * cycle check (ppl_halted), 2 for a carrier whose light thread has used up
 * its slice. */
PPL_STATE int ppl_attn;
static void ppl_lt_tick(void);
static bool ppl_lt_away(void);
static void ppl_lt_home(void);
#define PPL_ATTN(on) ((on) ? (void)__atomic_fetch_or(&ppl_attn, 1, __ATOMIC_SEQ_CST) : (void)__atomic_fetch_and(&ppl_attn, ~1, __ATOMIC_SEQ_CST))

/* A safe point that found something to do: the start of a function or a
 * turn of a loop. */
PPL_UNUSED PPL_APART static void ppl_poll(void) {
    if (__atomic_load_n(&ppl_halted, __ATOMIC_RELAXED)) {
        ppl_still_in();
        ppl_still_out();
    }
    ppl_lt_tick();
}

#define PPL_POLL() do { if (__builtin_expect(__atomic_load_n(&ppl_attn, __ATOMIC_RELAXED), 0)) ppl_poll(); } while (0)
/* The value of a C call that may wait for long. A light thread makes the
 * call on a helper thread (ppl_lt_away), so nothing in `call` may read
 * what the runtime keeps per thread. */
#define PPL_STILL(call) __extension__({ ppl_still_in(); bool ppl_m_ = ppl_lt_away(); __typeof__(call) ppl_r_ = (call); if (ppl_m_) ppl_lt_home(); ppl_still_out(); ppl_r_; })
#else
#define PPL_ATTN(on) ((void)0)
PPL_UNUSED PPL_APART static void ppl_poll(void) {
    ppl_still_in();
    ppl_still_out();
}

#define PPL_POLL() do { if (__builtin_expect(__atomic_load_n(&ppl_halted, __ATOMIC_RELAXED), 0)) ppl_poll(); } while (0)
/* The value of a C call that may wait for long. */
#define PPL_STILL(call) __extension__({ ppl_still_in(); __typeof__(call) ppl_r_ = (call); ppl_still_out(); ppl_r_; })
#endif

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

static void ppl_go_on(void) {
    pthread_mutex_lock(&ppl_halt_mu);
    __atomic_store_n(&ppl_halted, 0, __ATOMIC_SEQ_CST);
    PPL_ATTN(0);
    pthread_cond_broadcast(&ppl_go_cv);
    pthread_mutex_unlock(&ppl_halt_mu);
}

/* Waits until this is the only thread that moves; false when that takes
 * too long, and then the others go on. Only one thread is ever in here. */
static bool ppl_halt(void) {
    bool alone = true;
    pthread_mutex_lock(&ppl_halt_mu);
    __atomic_store_n(&ppl_halted, 1, __ATOMIC_SEQ_CST);
    PPL_ATTN(1);
    if (__atomic_load_n(&ppl_moving, __ATOMIC_SEQ_CST) > 1) {
        struct timespec at = ppl_deadline(PPL_HALT_NS);
        while (alone && __atomic_load_n(&ppl_moving, __ATOMIC_SEQ_CST) > 1)
            alone = pthread_cond_timedwait(&ppl_halt_cv, &ppl_halt_mu, &at) != ETIMEDOUT ||
                    __atomic_load_n(&ppl_moving, __ATOMIC_SEQ_CST) <= 1;
    }
    pthread_mutex_unlock(&ppl_halt_mu);
    if (!alone) ppl_go_on();
    return alone;
}
#else
#define PPL_STILL(call) (call)
#define PPL_INSIDE (void)0
PPL_UNUSED static void ppl_still_in(void) {}
PPL_UNUSED static void ppl_still_out(void) {}
#endif
/* How often the limits are doubled: once for each check given up. */
PPL_STATE int ppl_cc_late;

static void ppl_cc_collect(void);

/* ---- `--memory=check`
 * The program is built as for `--memory=tiered`. The memory of an object
 * that was freed is kept for a while, so that code that still uses the
 * object finds its count below zero and stops the program. */
#ifdef PPL_CHECK
#define PPL_GONE (INT64_MIN / 2)
#define PPL_GONE_MAX 65536
PPL_STATE ppl_obj *ppl_gone[PPL_GONE_MAX];
PPL_STATE int64_t ppl_gone_n;

PPL_NORETURN static void ppl_freed_early(int64_t line) {
    ppl_panic_c(line, "an object was freed while it is still used here; this is a fault in pplc, which `--memory=rc` avoids");
}

/* `o`, which is about to be used. */
PPL_UNUSED static ppl_obj *ppl_look(ppl_obj *o, int64_t line) {
    if (o && PPL_GET(o->rc) <= 0) ppl_freed_early(line);
    return o;
}

static void ppl_obj_gone(ppl_obj *o) {
    __atomic_store_n(&o->rc, PPL_GONE, __ATOMIC_SEQ_CST);
    PPL_DEC(ppl_live);
    int64_t at = __atomic_fetch_add(&ppl_gone_n, 1, __ATOMIC_RELAXED) % PPL_GONE_MAX;
    ppl_obj *old = __atomic_exchange_n(&ppl_gone[at], o, __ATOMIC_ACQ_REL);
    if (!old) return;
    PPL_INC(ppl_live);
    ppl_free(old);
}

/* Frees what is still kept, when the program ends. */
PPL_UNUSED static void ppl_gone_end(void) {
    for (int64_t i = 0; i < PPL_GONE_MAX; i++) {
        if (!ppl_gone[i]) continue;
        PPL_INC(ppl_live);
        ppl_free(ppl_gone[i]);
        ppl_gone[i] = NULL;
    }
}
#define PPL_USED(o) ppl_look(o, 0)
#else
#define ppl_obj_gone(o) ppl_free(o)
#define ppl_gone_end() (void)0
#define PPL_USED(o) (void)0
#endif

PPL_UNUSED static ppl_obj *ppl_obj_rt(ppl_obj *o) {
    PPL_USED(o);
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
        ppl_obj_gone(d);
    }
    ppl_draining = 0;
}

/* Whether it is time for a check. */
static bool ppl_cc_due(void) {
    return ppl_cc_bytes >= ppl_cc_room << ppl_cc_late || ppl_cc_total >= ppl_cc_next << ppl_cc_late;
}

/* Puts o on the list of cycle candidates; true when it is time for a
 * check. */
static bool ppl_cc_add(ppl_obj *o) {
    ppl_cc_total += ppl_cc_new;
    ppl_cc_new = 0;
    if (o->color == PPL_DEAD) return false;
    if (o->root || ppl_cc_n == UINT32_MAX - 1) return ppl_cc_due();
    o->color = PPL_PURPLE;
    if (ppl_cc_n == ppl_cc_cap) {
        ppl_cc_cap = ppl_cc_cap ? ppl_cc_cap * 2 : 256;
        ppl_cc_roots = realloc(ppl_cc_roots, (size_t)ppl_cc_cap * sizeof *ppl_cc_roots);
        if (!ppl_cc_roots) ppl_oom();
    }
    ppl_cc_roots[ppl_cc_n++] = o;
    o->root = (uint32_t)ppl_cc_n;
    ppl_cc_bytes += o->cls->size;
    return ppl_cc_due();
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
    PPL_USED(o);
#ifdef PPL_THREADS
    if (!PPL_ALONE && o->cls->cyclic) {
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
        bool full = ppl_cc_add(o);
        pthread_mutex_unlock(&ppl_cc_mu);
        if (full) ppl_cc_collect();
        PPL_POLL();
        return;
    }
#endif
    if (PPL_DEC(o->rc) == 0) {
        ppl_cc_forget(o);
        ppl_obj_free(o);
        return;
    }
    if (!o->cls->cyclic) return;
    if (ppl_cc_add(o)) ppl_cc_collect();
}

/* The same for an object that no other thread can reach: its count needs
 * no atomic operations. The list of candidates is still shared. */
PPL_UNUSED static ppl_obj *ppl_obj_rt1(ppl_obj *o) {
    PPL_USED(o);
    if (o) o->rc++;
    return o;
}

PPL_UNUSED static void ppl_obj_rl1(ppl_obj *o) {
    if (!o) return;
    PPL_USED(o);
    if (o->cls->cyclic) {
        ppl_obj_rl(o);
    } else if (--o->rc == 0) {
        ppl_obj_free(o);
    }
}

PPL_UNUSED static void ppl_rt_obj1(void *p) { ppl_obj_rt1(*(ppl_obj **)p); }

PPL_UNUSED static void ppl_rl_obj1(void *p) {
    ppl_obj *o = *(ppl_obj **)p;
    *(ppl_obj **)p = NULL;
    ppl_obj_rl1(o);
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
    if (!e || PPL_DEC(e->rc) > 0) return;
    if (e->on_stack) e->drop(e);
    else ppl_free_deep(ppl_env_free, e);
}

PPL_UNUSED static void ppl_rt_fnv(void *p) { ppl_fn_rt(*(ppl_fn *)p); }

PPL_UNUSED static void ppl_rl_fnv(void *p) {
    ppl_fn f = *(ppl_fn *)p;
    *(ppl_fn *)p = (ppl_fn){NULL, NULL};
    ppl_fn_rl(f);
}

/* An array, map or closure with more than one holder, which the walk of a
 * cycle check has met. It stands for that block among the objects: its
 * count is a copy of the block's, and `trace` visits what the block holds.
 * Its class has no `drop`, which tells it from an object. */
typedef struct {
    ppl_obj o;
    void *block;
    void (*trace)(void *block, ppl_visit v);
} ppl_cc_blk;
/* Those of the running check, by the address of the block. */
PPL_STATE ppl_cc_blk **ppl_cc_tab;
PPL_STATE int64_t ppl_cc_tn, ppl_cc_tc;

PPL_UNUSED static void ppl_cc_blk_trace(ppl_obj *o, ppl_visit v) {
    ((ppl_cc_blk *)o)->trace(((ppl_cc_blk *)o)->block, v);
}
PPL_UNUSED static const ppl_class ppl_cls_blk = {.name = "", .trace = ppl_cc_blk_trace, .size = sizeof(ppl_cc_blk)};

/* The place of `block` in the table, or the free one where it goes. */
static ppl_cc_blk **ppl_cc_find(ppl_cc_blk **tab, int64_t cap, const void *block) {
    uint64_t at = ((uint64_t)(uintptr_t)block >> 4) * UINT64_C(0x9e3779b97f4a7c15);
    at ^= at >> 32;
    for (;; at++) {
        ppl_cc_blk **p = &tab[at & (uint64_t)(cap - 1)];
        if (!*p || (*p)->block == block) return p;
    }
}

/* Visits a block that has `rc` holders, more than one. */
PPL_UNUSED static void ppl_cc_block(void *block, int64_t rc, void (*trace)(void *, ppl_visit), ppl_visit v) {
    if (2 * ppl_cc_tn >= ppl_cc_tc) {
        int64_t cap = ppl_cc_tc ? ppl_cc_tc * 2 : 64;
        ppl_cc_blk **tab = calloc((size_t)cap, sizeof *tab);
        if (!tab) ppl_oom();
        for (int64_t i = 0; i < ppl_cc_tc; i++)
            if (ppl_cc_tab[i]) *ppl_cc_find(tab, cap, ppl_cc_tab[i]->block) = ppl_cc_tab[i];
        free(ppl_cc_tab);
        ppl_cc_tab = tab;
        ppl_cc_tc = cap;
    }
    ppl_cc_blk **p = ppl_cc_find(ppl_cc_tab, ppl_cc_tc, block);
    if (!*p) {
        ppl_cc_blk *b = calloc(1, sizeof *b);
        if (!b) ppl_oom();
        b->o.cls = &ppl_cls_blk;
        b->o.rc = rc;
        b->block = block;
        b->trace = trace;
        *p = b;
        ppl_cc_tn++;
    }
    v(&(*p)->o);
}

/* Visits the objects in a closure's captures. */
PPL_UNUSED static void ppl_tr_fnv(void *p, ppl_visit v) {
    ppl_env *e = ((ppl_fn *)p)->env;
    if (!e) return;
    if (e->rc == 1) e->trace(e, v);
    else ppl_cc_block(e, e->rc, e->trace, v);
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
    ppl_cc_seen++;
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
    ppl_cc_alive++;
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
    o->color = PPL_DEAD;
    if (!o->cls->drop) {
        /* A block goes when its last holder does. */
        ppl_cc_push(o);
        return;
    }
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

#ifdef PPL_THREADS
static void ppl_cc_done(void) {
    pthread_mutex_lock(&ppl_halt_mu);
    __atomic_store_n(&ppl_cc_busy, 0, __ATOMIC_SEQ_CST);
    pthread_cond_broadcast(&ppl_go_cv);
    pthread_mutex_unlock(&ppl_halt_mu);
}

/* Another thread is checking, or freeing what it found, and it is already
 * time for the next check: waits for it, so threads that make garbage do
 * not run ahead of the one that frees it. Only for a while, since the
 * garbage may hold a thread, which is waited for before it is freed. */
static void ppl_cc_wait(void) {
    if (ppl_cc_freeing) return;
    struct timespec at = ppl_deadline(PPL_HALT_NS);
    ppl_still_in();
    pthread_mutex_lock(&ppl_halt_mu);
    while (__atomic_load_n(&ppl_cc_busy, __ATOMIC_SEQ_CST) &&
           pthread_cond_timedwait(&ppl_go_cv, &ppl_halt_mu, &at) != ETIMEDOUT) {}
    pthread_mutex_unlock(&ppl_halt_mu);
    ppl_still_out();
}
#endif

#ifdef PPL_PROFILE
/* The cycle check, counted and timed for the profile. */
static void ppl_cc_collect_in(void);
static void ppl_cc_collect(void) {
    int64_t t = ppl_prof_clock(CLOCK_MONOTONIC);
    ppl_cc_collect_in();
    __atomic_add_fetch(&ppl_prof_cc_runs, 1, __ATOMIC_RELAXED);
    __atomic_add_fetch(&ppl_prof_cc_ns, ppl_prof_clock(CLOCK_MONOTONIC) - t, __ATOMIC_RELAXED);
}
#define ppl_cc_collect ppl_cc_collect_in
#endif
static void ppl_cc_collect(void) {
#ifdef PPL_THREADS
    if (__atomic_exchange_n(&ppl_cc_busy, 1, __ATOMIC_ACQ_REL)) {
        ppl_cc_wait();
        return;
    }
    if (!ppl_halt()) {
        pthread_mutex_lock(&ppl_cc_mu);
        if (ppl_cc_late < 20) ppl_cc_late++;
        pthread_mutex_unlock(&ppl_cc_mu);
        ppl_cc_done();
        return;
    }
#else
    if (ppl_cc_busy) return;
    ppl_cc_busy = 1;
#endif
    ppl_cc_seen = ppl_cc_n;
    ppl_cc_alive = 0;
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
    ppl_cc_total = 0;
    ppl_cc_late = 0;
    /* A reference followed costs about as much as asking for 512 bytes. */
    ppl_cc_room = PPL_CC_ROOM(ppl_cc_alive);
    ppl_cc_next = ppl_cc_seen > PPL_CC_ALLOC / 512 ? ppl_cc_seen * 512 : PPL_CC_ALLOC;
    /* Put back the counts the trial took from what the garbage holds,
     * hold each piece of garbage once more so none is freed while the
     * others let go of it, release the fields, then free them all. Blocks
     * that then wait to be freed may hold a piece, so they go first.
     * Nothing else can reach the garbage, so once the counts are back the
     * other threads can go on. */
    for (int64_t i = 0; i < ppl_cc_nw; i++) ppl_cc_white[i]->cls->trace(ppl_cc_white[i], ppl_cc_restore);
    for (int64_t i = 0; i < ppl_cc_tc; i++)
        if (ppl_cc_tab[i] && ppl_cc_tab[i]->o.color == PPL_DEAD) ppl_cc_blk_trace(&ppl_cc_tab[i]->o, ppl_cc_restore);
    for (int64_t i = 0; i < ppl_cc_tc; i++) free(ppl_cc_tab[i]);
    free(ppl_cc_tab);
    ppl_cc_tab = NULL;
    ppl_cc_tn = ppl_cc_tc = 0;
    for (int64_t i = 0; i < ppl_cc_nw; i++) ppl_cc_white[i]->rc++;
#ifdef PPL_THREADS
    ppl_go_on();
    ppl_cc_freeing = true;
#endif
    int64_t waiting = ppl_nwfree;
    for (int64_t i = 0; i < ppl_cc_nw; i++) ppl_cc_white[i]->cls->drop(ppl_cc_white[i]);
    ppl_free_waiting(waiting);
    for (int64_t i = 0; i < ppl_cc_nw; i++) ppl_obj_gone(ppl_cc_white[i]);
    ppl_cc_nw = 0;
#ifdef PPL_THREADS
    ppl_cc_freeing = false;
    ppl_cc_done();
#else
    ppl_cc_busy = 0;
#endif
}
#ifdef PPL_PROFILE
#undef ppl_cc_collect
#endif

/* ---- groups that go as a whole (section 12.2, tiers 1 and 2)
 * Their objects never leave the function that makes them. Each has one
 * count more than its holders, so letting go of it never frees it; when
 * the block ends that has the group's variables, every object lets go of
 * what it holds, and then their memory goes at once. `root` says that such
 * an object is never a candidate for the cycle check. */
#define PPL_IN_GROUP UINT32_MAX

typedef struct ppl_ablock {
    struct ppl_ablock *next;
    size_t used, size;
    int64_t pad; /* what follows is aligned to 16 bytes */
} ppl_ablock;

/* The blocks of an arena, the newest first. */
typedef struct {
    ppl_ablock *blocks;
} ppl_arena;

PPL_UNUSED static ppl_obj *ppl_group_obj(void *p, const ppl_class *cls) {
    ppl_obj *o = p;
    memset(o, 0, cls->size);
    o->cls = cls;
    o->rc = 2;
    o->root = PPL_IN_GROUP;
    return o;
}

PPL_UNUSED static size_t ppl_arena_step(const ppl_class *cls) { return ((size_t)cls->size + 15) & ~(size_t)15; }

PPL_UNUSED static ppl_obj *ppl_arena_new(ppl_arena *a, const ppl_class *cls) {
#ifdef PPL_CHECK
    /* Each object in memory of its own: the blocks keep the pointers. */
    size_t n = sizeof(ppl_obj *);
#else
    size_t n = ppl_arena_step(cls);
#endif
    ppl_ablock *b = a->blocks;
    if (!b || b->size - b->used < n) {
        size_t size = b ? b->size * 2 : 1024;
        if (size > 65536) size = 65536;
        if (size < n) size = n;
        ppl_ablock *x = ppl_alloc(sizeof *x + size);
        x->next = b;
        x->used = 0;
        x->size = size;
        a->blocks = b = x;
    }
    char *at = (char *)(b + 1) + b->used;
    b->used += n;
#ifdef PPL_CHECK
    ppl_obj *o = ppl_group_obj(ppl_alloc(cls->size), cls);
    *(ppl_obj **)at = o;
    return o;
#else
    return ppl_group_obj(at, cls);
#endif
}

/* Ends a group: the `n` objects on the stack that were made (each in a
 * variable that is then NULL) and those of the arena, if it has one. */
PPL_UNUSED static void ppl_group_end(ppl_obj **const *on_stack, int n, ppl_arena *a, int64_t line) {
    int was = ppl_draining;
    ppl_draining = 1;
    (void)line;
    for (int i = 0; i < n; i++)
        if (*on_stack[i]) (*on_stack[i])->cls->drop(*on_stack[i]);
    for (ppl_ablock *b = a ? a->blocks : NULL; b; b = b->next) {
        for (size_t at = 0; at < b->used;) {
#ifdef PPL_CHECK
            ppl_obj *o = *(ppl_obj **)((char *)(b + 1) + at);
            at += sizeof(ppl_obj *);
#else
            ppl_obj *o = (ppl_obj *)((char *)(b + 1) + at);
            at += ppl_arena_step(o->cls);
#endif
            o->cls->drop(o);
        }
    }
    /* What the group held goes before its memory does: it may lead back. */
    while (ppl_ndead || ppl_nwfree) {
        while (ppl_ndead) {
            ppl_obj *d = ppl_dead[--ppl_ndead];
            d->cls->drop(d);
            ppl_obj_gone(d);
        }
        ppl_free_waiting(0);
    }
    ppl_draining = was;
    for (int i = 0; i < n; i++) *on_stack[i] = NULL;
    if (!a) return;
    ppl_ablock *b = a->blocks;
    a->blocks = NULL;
    while (b) {
        ppl_ablock *next = b->next;
#ifdef PPL_CHECK
        for (size_t at = 0; at < b->used; at += sizeof(ppl_obj *)) {
            ppl_obj *o = *(ppl_obj **)((char *)(b + 1) + at);
            if (o->rc != 1) ppl_freed_early(line);
            ppl_obj_gone(o);
        }
#endif
        ppl_free(b);
        b = next;
    }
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

/* What a test looks at outside of the program, for a runner that asks for it
 * (`--note`): a line `id kind what` in the file `<report>.notes`. `f` is a file
 * or a folder, `e` a variable of the environment, `p` a program that it
 * starts, `l` a port or socket that it listens on and `n` one that it
 * connects to. */
PPL_UNUSED static void ppl_test_note(char kind, const char *what, size_t n) {
    static _Thread_local char last[256];
    if (!ppl_test_notes || n > 4096) return;
    int err = errno;
    char line[8400], dir[4097];
    bool here = (kind == 'f' || (kind == 'p' && memchr(what, '/', n))) && n && what[0] != '/' && !(n > 1 && what[1] == ':');
    size_t h = (size_t)snprintf(line, sizeof line, "%" PRId64 " %c %s%s", ppl_test_id, kind, here && getcwd(dir, sizeof dir) ? dir : "", here ? "/" : "");
    memcpy(line + h, what, n);
    h += n;
    line[h++] = '\n';
    /* Not the same one again and again, as in a loop. */
    if (h > sizeof last || memcmp(last, line, h) != 0) {
        if (h <= sizeof last) memcpy(last, line, h);
        fwrite(line, 1, h, ppl_test_notes);
        fflush(ppl_test_notes);
    }
    errno = err;
}

PPL_UNUSED static void ppl_test_at(const char *kind, int64_t pos, ppl_str msg) {
    const char *f = PPL_POS_FILE(pos);
    ppl_test_rec(kind, (ppl_str){f, (int64_t)strlen(f)}, PPL_POS_LINE(pos), "", msg);
}

#ifdef _WIN32
PPL_UNUSED static int ppl_rm_tree(const char *path) { return ppl_w_rm_tree(path); }
#else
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
#endif

/* The folders `test.temp_dir()` made for the running test. */
PPL_STATE char **ppl_test_dirs;
PPL_STATE int64_t ppl_test_ndirs, ppl_test_cdirs;

PPL_UNUSED static void ppl_test_cleanup(void) {
    for (int64_t i = 0; i < ppl_test_ndirs; i++) ppl_rm_tree(ppl_test_dirs[i]);
    ppl_test_ndirs = 0;
}

PPL_UNUSED static ppl_str ppl_test_temp_dir(int64_t pos) {
#ifdef _WIN32
    static char *base;
    if (!base) base = ppl_w_folder(false);
#else
    const char *base = getenv("TMPDIR");
    if (!base || !*base) base = "/tmp";
#endif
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

/* The locks this thread holds. Locks are not re-entrant (section 11.4). The
 * checker refuses a `lock` written inside another; a function that a `lock`
 * block calls may still name the same value, which is found here. */
typedef struct ppl_shared ppl_shared;
PPL_STATE _Thread_local ppl_shared **ppl_held;
PPL_STATE _Thread_local int64_t ppl_nheld, ppl_cheld;
/* What ppl_std.c keeps for this thread (ppl_std_local), made when it is
 * first used; a light thread has its own. */
PPL_STATE _Thread_local void *ppl_std_cur;

/* ------------------------------------------------------- light threads
 * A light thread is a stack of its own that runs on one of a few OS
 * threads, the carriers. A call that would block parks the light thread,
 * and its carrier runs another one. (spec/ocak.md, Light threads.)
 *
 * - A light thread stays on the carrier that it started on. What the
 *   runtime keeps per thread therefore stays where the C compiler thinks it
 *   is; the few values that belong to one light thread (ppl_lt_tls) are put
 *   back at every switch.
 * - A carrier waits in one epoll set: for the descriptors its light threads
 *   wait for, for its timers, and for light threads that other threads made
 *   ready (its inbox).
 * - PPL_STILL on a light thread moves it to a helper OS thread for the
 *   length of the call, so a C call that blocks holds a helper and not the
 *   carrier. The waits that are hot have a way of their own: descriptors
 *   (ppl_lt_poll), sleeping, `lock`, channels and `wait`.
 * - Without PPL_LIGHT (another system or processor), and with PPL_LIGHT=0
 *   in the environment, `spawn` starts an OS thread as it always did. */
#ifdef PPL_LIGHT

typedef struct ppl_lt ppl_lt;
typedef struct ppl_carrier ppl_carrier;

/* What the runtime keeps per thread that belongs to one light thread. */
typedef struct {
    jmp_buf *call_jb;
    bool thread_spent;
    char *stack_top;
    size_t stack_size;
    int still, inside;
    ppl_shared **held;
    int64_t nheld, cheld;
    ppl_obj **dead;
    int64_t ndead, cdead;
    int draining;
    ppl_waiting *wfree;
    int64_t nwfree, cwfree;
    bool wfreeing;
    ppl_echo_buf echo_to;
    bool cc_freeing;
    void *std; /* ppl_std.c's values (ppl_std_local), made when first used */
    void *prof; /* with PPL_PROFILE: its list of running functions */
} ppl_lt_tls;

enum { PPL_LT_RUN, PPL_LT_PARKED, PPL_LT_READY };
enum { PPL_REQ_NONE, PPL_REQ_PARK, PPL_REQ_YIELD, PPL_REQ_DONE, PPL_REQ_AWAY, PPL_REQ_HOME };

struct ppl_lt {
    void *sp;     /* where it stopped */
    void **back;  /* the stack pointer of the OS thread that runs it */
    char *stack;  /* the mapping: a guard page, then the stack */
    size_t stack_len;
    ppl_carrier *home;
    ppl_lt *next;
    int state, notified; /* atomic */
    int req;
    bool away;           /* on a helper thread */
    int cancelled;       /* ended at a safe point past its deadline: 1, or 2 with a lock held */
    bool timed_out;
    int err;
    void (*run)(void *);
    void *arg;
    void (*done)(void *); /* called by the carrier once the stack is left */
    void *done_arg;
    int64_t wake_at;     /* monotonic ns, when in the heap */
    int heap_i;          /* -1: not in the heap */
    int base_inside;     /* ppl_inside when its own code runs */
    int64_t deadline;    /* monotonic ns, or 0: checked at safe points */
    int64_t tag;         /* the host's: which controller it runs */
    void *user;          /* the host's: what it runs for */
    ppl_lt_tls tls;
};

typedef int ppl_spin;

PPL_UNUSED static void ppl_spin_lock(ppl_spin *s) {
    for (int i = 0; __atomic_exchange_n(s, 1, __ATOMIC_ACQUIRE); i++) {
        if (i < 64) {
#if defined(__x86_64__)
            __builtin_ia32_pause();
#else
            __asm__ volatile("yield");
#endif
        } else {
            sched_yield();
        }
    }
}

PPL_UNUSED static void ppl_spin_unlock(ppl_spin *s) { __atomic_store_n(s, 0, __ATOMIC_RELEASE); }

struct ppl_carrier {
    pthread_t id;
    int ep, ev, index;
    void *sp;
    ppl_lt *cur;
    ppl_lt *rq_head, *rq_tail; /* only the carrier itself */
    int64_t rq_n;
    ppl_spin in_lock;          /* the inbox: any thread */
    ppl_lt *in_head, *in_tail;
    int sleeping;              /* atomic */
    /* Light threads that have not run yet. They have no stack and no
     * frames, so any carrier may take them: one without work takes them
     * from one that has a line. */
    ppl_spin fresh_lock;
    ppl_lt *fresh_head, *fresh_tail;
    int64_t fresh_n;           /* atomic */
    ppl_lt **heap;
    int nheap, cheap;
    char *stacks[64];          /* stacks to use again, all of ppl_lt_stack_len */
    int nstacks;
    int64_t switches;          /* atomic: the watchdog reads it */
    int preempt;               /* atomic: the watchdog sets it */
    int64_t seen_switches;     /* the watchdog's */
    ppl_lt *seen_cur;
    int64_t live;              /* atomic: light threads that live here */
    bool ext_stop;
    __attribute__((aligned(64))) char pad[1];
};

PPL_STATE ppl_carrier *ppl_carriers;
PPL_STATE int ppl_ncarriers;
PPL_STATE int ppl_light_state; /* 0 not decided, 1 on, -1 off */
PPL_STATE pthread_mutex_t ppl_light_mu PPL_INIT(PTHREAD_MUTEX_INITIALIZER);
PPL_STATE int64_t ppl_lt_stack_len PPL_INIT(1 << 20);
PPL_STATE int64_t ppl_lt_slice_ns PPL_INIT(10000000);
PPL_STATE int64_t ppl_lt_next_carrier;
PPL_STATE int64_t ppl_lt_overruns; /* slices used up, in all */
/* Told about a light thread that used a whole slice (its tag), from its
 * carrier, at the safe point where it gives way. */
PPL_STATE void (*ppl_lt_on_overrun)(int64_t tag);
/* Non-zero while a thread must look up at its next safe point: 1 for the
 * cycle check (ppl_halted), 2 for a carrier whose light thread used up its
 * slice or passed its deadline. */
PPL_STATE int ppl_attn;
PPL_STATE _Thread_local ppl_lt *ppl_lt_cur;
PPL_STATE _Thread_local ppl_carrier *ppl_car;

static int64_t ppl_mono(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}

/* Saves the callee-saved registers on the stack, keeps the stack pointer
 * in *save and goes on where `load` stopped. */
void ppl_ctx_switch(void **save, void *load) __asm__("ppl_ctx_switch_l");
#if defined(__x86_64__)
__asm__(".text\n"
        ".p2align 4\n"
        ".local ppl_ctx_switch_l\n"
        ".type ppl_ctx_switch_l,@function\n"
        "ppl_ctx_switch_l:\n"
        "    pushq %rbp\n"
        "    pushq %rbx\n"
        "    pushq %r12\n"
        "    pushq %r13\n"
        "    pushq %r14\n"
        "    pushq %r15\n"
        "    movq %rsp, (%rdi)\n"
        "    movq %rsi, %rsp\n"
        "    popq %r15\n"
        "    popq %r14\n"
        "    popq %r13\n"
        "    popq %r12\n"
        "    popq %rbx\n"
        "    popq %rbp\n"
        "    ret\n"
        ".size ppl_ctx_switch_l,.-ppl_ctx_switch_l\n");
#define PPL_CTX_WORDS 8 /* six registers, where to go, and a caller's place */
#define PPL_CTX_ENTRY 6
#else
__asm__(".text\n"
        ".p2align 4\n"
        ".local ppl_ctx_switch_l\n"
        ".type ppl_ctx_switch_l,%function\n"
        "ppl_ctx_switch_l:\n"
        "    sub sp, sp, #176\n"
        "    stp x19, x20, [sp, #0]\n"
        "    stp x21, x22, [sp, #16]\n"
        "    stp x23, x24, [sp, #32]\n"
        "    stp x25, x26, [sp, #48]\n"
        "    stp x27, x28, [sp, #64]\n"
        "    stp x29, x30, [sp, #80]\n"
        "    stp d8, d9, [sp, #96]\n"
        "    stp d10, d11, [sp, #112]\n"
        "    stp d12, d13, [sp, #128]\n"
        "    stp d14, d15, [sp, #144]\n"
        "    mov x9, sp\n"
        "    str x9, [x0]\n"
        "    mov sp, x1\n"
        "    ldp x19, x20, [sp, #0]\n"
        "    ldp x21, x22, [sp, #16]\n"
        "    ldp x23, x24, [sp, #32]\n"
        "    ldp x25, x26, [sp, #48]\n"
        "    ldp x27, x28, [sp, #64]\n"
        "    ldp x29, x30, [sp, #80]\n"
        "    ldp d8, d9, [sp, #96]\n"
        "    ldp d10, d11, [sp, #112]\n"
        "    ldp d12, d13, [sp, #128]\n"
        "    ldp d14, d15, [sp, #144]\n"
        "    add sp, sp, #176\n"
        "    ret\n"
        ".size ppl_ctx_switch_l,.-ppl_ctx_switch_l\n");
#define PPL_CTX_WORDS 22
#define PPL_CTX_ENTRY 11 /* x30 */
#endif

/* Leaves the light thread for the OS thread that runs it. */
PPL_APART static void ppl_lt_out(ppl_lt *lt) { ppl_ctx_switch(&lt->sp, *lt->back); }

static void ppl_lt_tls_save(ppl_lt_tls *t);
static void ppl_lt_tls_load(const ppl_lt_tls *t);
static void ppl_lt_unmark(ppl_carrier *c);

/* The first frame of a light thread. */
static void ppl_lt_boot(void) {
    ppl_lt *lt = ppl_lt_cur;
    lt->run(lt->arg);
    lt->req = PPL_REQ_DONE;
    ppl_lt_out(lt);
    abort();
}

static void ppl_lt_wake_fd(ppl_carrier *c) {
    uint64_t one = 1;
    (void)!write(c->ev, &one, sizeof one);
}

/* Puts a light thread that is ready on its carrier's list. */
static void ppl_lt_ready(ppl_lt *lt) {
    ppl_carrier *c = lt->home;
    lt->next = NULL;
    if (!lt->stack) {
        /* It has not run yet: where every carrier can find it. */
        ppl_carrier *me = ppl_car;
        bool line = c == me && (c->cur || c->rq_n || __atomic_load_n(&c->fresh_n, __ATOMIC_RELAXED));
        ppl_spin_lock(&c->fresh_lock);
        if (c->fresh_tail) c->fresh_tail->next = lt;
        else c->fresh_head = lt;
        c->fresh_tail = lt;
        __atomic_add_fetch(&c->fresh_n, 1, __ATOMIC_SEQ_CST);
        ppl_spin_unlock(&c->fresh_lock);
        if (c != me) {
            if (__atomic_load_n(&c->sleeping, __ATOMIC_SEQ_CST)) ppl_lt_wake_fd(c);
            return;
        }
        /* This carrier has work already: one that sleeps is woken to take
         * it, and is not counted as sleeping by the next one that asks. */
        if (line)
            for (int i = 0; i < ppl_ncarriers; i++) {
                int one = 1;
                if (&ppl_carriers[i] != c && __atomic_compare_exchange_n(&ppl_carriers[i].sleeping, &one, 0, false, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST)) {
                    ppl_lt_wake_fd(&ppl_carriers[i]);
                    break;
                }
            }
        return;
    }
    if (c == ppl_car) {
        if (c->rq_tail) c->rq_tail->next = lt;
        else c->rq_head = lt;
        c->rq_tail = lt;
        c->rq_n++;
        return;
    }
    ppl_spin_lock(&c->in_lock);
    if (c->in_tail) c->in_tail->next = lt;
    else c->in_head = lt;
    c->in_tail = lt;
    ppl_spin_unlock(&c->in_lock);
    /* The carrier says that it sleeps and then looks into its inbox. This
     * side does the two the other way round, so what it put there must be
     * seen before it asks: without the fence both can miss the other, and
     * `lt` would lie in the inbox for ever. */
    __atomic_thread_fence(__ATOMIC_SEQ_CST);
    if (__atomic_load_n(&c->sleeping, __ATOMIC_SEQ_CST)) ppl_lt_wake_fd(c);
}

/* Wakes a parked light thread, or keeps the one that is about to park
 * from doing so. From any thread. */
PPL_UNUSED static void ppl_lt_wake(ppl_lt *lt) {
    if (__atomic_exchange_n(&lt->notified, 1, __ATOMIC_SEQ_CST)) return;
    int was = PPL_LT_PARKED;
    if (__atomic_compare_exchange_n(&lt->state, &was, PPL_LT_READY, false, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST)) ppl_lt_ready(lt);
}

/* The timers of a carrier: a heap by wake_at. */
static void ppl_heap_set(ppl_carrier *c, int i, ppl_lt *lt) {
    c->heap[i] = lt;
    lt->heap_i = i;
}

static void ppl_heap_up(ppl_carrier *c, int i) {
    ppl_lt *lt = c->heap[i];
    while (i > 0 && c->heap[(i - 1) / 2]->wake_at > lt->wake_at) {
        ppl_heap_set(c, i, c->heap[(i - 1) / 2]);
        i = (i - 1) / 2;
    }
    ppl_heap_set(c, i, lt);
}

static void ppl_heap_down(ppl_carrier *c, int i) {
    ppl_lt *lt = c->heap[i];
    for (;;) {
        int k = 2 * i + 1;
        if (k >= c->nheap) break;
        if (k + 1 < c->nheap && c->heap[k + 1]->wake_at < c->heap[k]->wake_at) k++;
        if (c->heap[k]->wake_at >= lt->wake_at) break;
        ppl_heap_set(c, i, c->heap[k]);
        i = k;
    }
    ppl_heap_set(c, i, lt);
}

static void ppl_heap_add(ppl_carrier *c, ppl_lt *lt) {
    if (c->nheap == c->cheap) {
        c->cheap = c->cheap ? c->cheap * 2 : 64;
        c->heap = realloc(c->heap, (size_t)c->cheap * sizeof *c->heap);
        if (!c->heap) ppl_oom();
    }
    c->heap[c->nheap] = lt;
    lt->heap_i = c->nheap++;
    ppl_heap_up(c, lt->heap_i);
}

static void ppl_heap_del(ppl_carrier *c, ppl_lt *lt) {
    int i = lt->heap_i;
    if (i < 0) return;
    lt->heap_i = -1;
    ppl_lt *last = c->heap[--c->nheap];
    if (i == c->nheap) return;
    ppl_heap_set(c, i, last);
    ppl_heap_up(c, i);
    ppl_heap_down(c, last->heap_i);
}

/* Parks the light thread until it is woken; with `at` (monotonic ns, 0 for
 * none) also until then: true when that time came first. Whoever is to
 * wake it must learn of it only after ppl_lt_arm. */
PPL_UNUSED static void ppl_lt_arm(ppl_lt *lt) { __atomic_store_n(&lt->notified, 0, __ATOMIC_SEQ_CST); }

PPL_UNUSED PPL_APART static bool ppl_lt_park(ppl_lt *lt, int64_t at) {
    lt->timed_out = false;
    if (at) {
        lt->wake_at = at;
        ppl_heap_add(lt->home, lt);
    }
    lt->req = PPL_REQ_PARK;
    ppl_lt_out(lt);
    if (lt->heap_i >= 0) ppl_heap_del(lt->home, lt);
    return lt->timed_out;
}

/* Lets the other light threads of the carrier run first. */
PPL_UNUSED PPL_APART static void ppl_lt_yield(ppl_lt *lt) {
    lt->req = PPL_REQ_YIELD;
    ppl_lt_out(lt);
}

static char *ppl_lt_stack_new(size_t len) {
    size_t page = (size_t)sysconf(_SC_PAGESIZE);
    char *m = mmap(NULL, len + page, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE | MAP_STACK, -1, 0);
    if (m == MAP_FAILED) return NULL;
    mprotect(m, page, PROT_NONE);
    return m;
}

/* Gives a light thread its stack, with the frame that starts it. Only on
 * its carrier, whose spare stacks it takes first. */
static void ppl_lt_stack_give(ppl_carrier *c, ppl_lt *lt) {
    size_t page = (size_t)sysconf(_SC_PAGESIZE);
    size_t len = lt->stack_len;
    if (c->nstacks && len == (size_t)ppl_lt_stack_len) lt->stack = c->stacks[--c->nstacks];
    else lt->stack = ppl_lt_stack_new(len);
    if (!lt->stack) ppl_oom();
    lt->tls.stack_top = lt->stack + page + len;
    lt->tls.stack_size = len;
    void **top = (void **)(void *)(lt->stack + page + len);
    void **sp = top - PPL_CTX_WORDS;
    memset(sp, 0, PPL_CTX_WORDS * sizeof *sp);
    sp[PPL_CTX_ENTRY] = (void *)ppl_lt_boot;
    lt->sp = sp;
}

/* A light thread that will run `run(arg)` on carrier `c`; not yet ready.
 * From any thread: its stack comes when its carrier first runs it. */
static ppl_lt *ppl_lt_new(ppl_carrier *c, void (*run)(void *), void *arg, size_t len) {
    ppl_lt *lt = calloc(1, sizeof *lt);
    if (!lt) return NULL;
    lt->stack_len = len;
    lt->home = c;
    lt->run = run;
    lt->arg = arg;
    lt->heap_i = -1;
    lt->state = PPL_LT_READY;
    lt->base_inside = 1;
    lt->tls.inside = 1;
    __atomic_add_fetch(&c->live, 1, __ATOMIC_RELAXED);
    return lt;
}

/* The carrier is done with a light thread that ended. */
static void ppl_lt_free(ppl_carrier *c, ppl_lt *lt) {
    size_t page = (size_t)sysconf(_SC_PAGESIZE);
    free(lt->tls.std);
    __atomic_sub_fetch(&c->live, 1, __ATOMIC_RELAXED);
    if (lt->stack) {
        if (c->nstacks < 64 && lt->stack_len == (size_t)ppl_lt_stack_len) c->stacks[c->nstacks++] = lt->stack;
        else munmap(lt->stack, lt->stack_len + page);
    }
#ifdef PPL_PROFILE
    free(lt->tls.prof);
#endif
    free(lt);
}

/* The helper threads: they run light threads that are in a C call that may
 * block (PPL_STILL). */
PPL_STATE pthread_mutex_t ppl_hp_mu PPL_INIT(PTHREAD_MUTEX_INITIALIZER);
PPL_STATE pthread_cond_t ppl_hp_cv PPL_INIT(PTHREAD_COND_INITIALIZER);
PPL_STATE ppl_lt *ppl_hp_head, *ppl_hp_tail;
PPL_STATE int ppl_hp_idle, ppl_hp_n;
PPL_STATE int ppl_hp_line; /* light threads in the list */
#define PPL_HP_MAX 512

static void *ppl_hp_main(void *p) {
    (void)p;
    void *sp = NULL;
    pthread_mutex_lock(&ppl_hp_mu);
    for (;;) {
        while (!ppl_hp_head) {
            struct timespec at = ppl_deadline(INT64_C(10000000000));
            ppl_hp_idle++;
            int e = pthread_cond_timedwait(&ppl_hp_cv, &ppl_hp_mu, &at);
            ppl_hp_idle--;
            if (e == ETIMEDOUT && !ppl_hp_head) {
                ppl_hp_n--;
                pthread_mutex_unlock(&ppl_hp_mu);
                return NULL;
            }
        }
        ppl_lt *lt = ppl_hp_head;
        ppl_hp_head = lt->next;
        if (!ppl_hp_head) ppl_hp_tail = NULL;
        ppl_hp_line--;
        pthread_mutex_unlock(&ppl_hp_mu);
        ppl_lt_cur = lt;
        lt->back = &sp;
        ppl_ctx_switch(&sp, lt->sp);
        ppl_lt_cur = NULL;
        /* It asked to go home. */
        ppl_lt_ready(lt);
        pthread_mutex_lock(&ppl_hp_mu);
    }
}

static void ppl_hp_give(ppl_lt *lt) {
    pthread_mutex_lock(&ppl_hp_mu);
    lt->next = NULL;
    if (ppl_hp_tail) ppl_hp_tail->next = lt;
    else ppl_hp_head = lt;
    ppl_hp_tail = lt;
    ppl_hp_line++;
    /* Each needs a helper of its own: one that was signalled counts as idle
     * until it runs, and the call it takes may wait for what the next one
     * in the list does, as a read of a pipe for a write to another. */
    bool start = ppl_hp_line > ppl_hp_idle && ppl_hp_n < PPL_HP_MAX;
    if (start) ppl_hp_n++;
    pthread_cond_signal(&ppl_hp_cv);
    pthread_mutex_unlock(&ppl_hp_mu);
    if (start) {
        pthread_t id;
        pthread_attr_t a;
        pthread_attr_init(&a);
        pthread_attr_setdetachstate(&a, PTHREAD_CREATE_DETACHED);
        if (pthread_create(&id, &a, ppl_hp_main, NULL) != 0) {
            pthread_mutex_lock(&ppl_hp_mu);
            ppl_hp_n--;
            pthread_mutex_unlock(&ppl_hp_mu);
        }
        pthread_attr_destroy(&a);
    }
}

/* PPL_STILL on a light thread: from here to ppl_lt_home it runs on a
 * helper thread. Nothing between the two may read what the runtime keeps
 * per thread: only the C call is there. */
PPL_APART static bool ppl_lt_away(void) {
    ppl_lt *lt = ppl_lt_cur;
    if (!lt || lt->away) return false;
    lt->away = true;
    lt->req = PPL_REQ_AWAY;
    ppl_lt_out(lt);
    return true;
}

PPL_APART static void ppl_lt_home_go(ppl_lt *lt, int e) {
    lt->err = e;
    lt->req = PPL_REQ_HOME;
    ppl_lt_out(lt);
}

PPL_APART static void ppl_lt_home_done(ppl_lt *lt) {
    lt->away = false;
    errno = lt->err;
}

PPL_APART static ppl_lt *ppl_lt_here(void) { return ppl_lt_cur; }
PPL_APART static int ppl_errno_here(void) { return errno; }

PPL_APART static void ppl_lt_home(void) {
    ppl_lt *lt = ppl_lt_here();
    ppl_lt_home_go(lt, ppl_errno_here());
    ppl_lt_home_done(lt);
}

/* One turn of a light thread on its carrier. */
static void ppl_carrier_run(ppl_carrier *c, ppl_lt *lt) {
    __atomic_store_n(&lt->state, PPL_LT_RUN, __ATOMIC_SEQ_CST);
    if (!lt->stack) ppl_lt_stack_give(c, lt);
    c->cur = lt;
    ppl_lt_cur = lt;
    lt->back = &c->sp;
#ifdef PPL_PROFILE
    if (!lt->tls.prof) lt->tls.prof = calloc(1, sizeof(ppl_prof_stack));
#endif
    ppl_lt_tls_load(&lt->tls);
    /* It counts as moving while it is in PPL code and not still, as an OS
     * thread does (ppl_enter, ppl_still_in). */
    if (lt->tls.inside && !lt->tls.still) ppl_move();
    if (__atomic_load_n(&c->preempt, __ATOMIC_RELAXED)) ppl_lt_unmark(c);
    __atomic_add_fetch(&c->switches, 1, __ATOMIC_RELAXED);
    ppl_ctx_switch(&c->sp, lt->sp);
    ppl_lt_tls_save(&lt->tls);
    if (lt->tls.inside && !lt->tls.still) ppl_stop_moving();
    ppl_lt_cur = NULL;
    c->cur = NULL;
    switch (lt->req) {
    case PPL_REQ_PARK: {
        __atomic_store_n(&lt->state, PPL_LT_PARKED, __ATOMIC_SEQ_CST);
        if (__atomic_load_n(&lt->notified, __ATOMIC_SEQ_CST)) {
            int was = PPL_LT_PARKED;
            if (__atomic_compare_exchange_n(&lt->state, &was, PPL_LT_READY, false, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST)) ppl_lt_ready(lt);
        }
        break;
    }
    case PPL_REQ_YIELD:
        __atomic_store_n(&lt->state, PPL_LT_READY, __ATOMIC_SEQ_CST);
        ppl_lt_ready(lt);
        break;
    case PPL_REQ_AWAY:
        ppl_hp_give(lt);
        break;
    case PPL_REQ_DONE: {
        void (*done)(void *) = lt->done;
        void *arg = lt->done_arg;
        ppl_lt_free(c, lt);
        if (done) done(arg);
        break;
    }
    default:
        abort();
    }
}

/* A descriptor of the host's that the carriers watch: `fn(ctx)` runs on
 * a carrier whenever it can be read, and reads all of it. */
typedef struct {
    void (*fn)(void *);
    void *ctx;
} ppl_lt_source;

static void ppl_carrier_inbox(ppl_carrier *c) {
    if (!__atomic_load_n(&c->in_head, __ATOMIC_RELAXED)) return;
    ppl_spin_lock(&c->in_lock);
    ppl_lt *h = c->in_head, *t = c->in_tail;
    c->in_head = c->in_tail = NULL;
    ppl_spin_unlock(&c->in_lock);
    if (!h) return;
    int64_t n = 0;
    for (ppl_lt *x = h; x; x = x->next) n++;
    if (c->rq_tail) c->rq_tail->next = h;
    else c->rq_head = h;
    c->rq_tail = t;
    c->rq_n += n;
}

/* What the epoll set of a carrier says. ms: how long to wait. */
static void ppl_carrier_events(ppl_carrier *c, int ms) {
    struct epoll_event ev[128];
    int n = epoll_wait(c->ep, ev, 128, ms);
    for (int i = 0; i < n; i++) {
        void *p = ev[i].data.ptr;
        if (p == (void *)c) {
            uint64_t v;
            (void)!read(c->ev, &v, sizeof v);
        } else if ((uintptr_t)p & 1) {
            /* A source of work from outside (ppl_lt_watch). */
            ppl_lt_source *src = (ppl_lt_source *)((uintptr_t)p & ~(uintptr_t)1);
            src->fn(src->ctx);
        } else {
            ppl_lt_wake(p);
        }
    }
}

/* A light thread that has not run yet: this carrier's own, or one that
 * waits in another carrier's line, which then lives here. */
static ppl_lt *ppl_carrier_fresh(ppl_carrier *c) {
    for (int k = 0; k < ppl_ncarriers; k++) {
        ppl_carrier *o = k == 0 ? c : &ppl_carriers[(c->index + k) % ppl_ncarriers];
        if (!__atomic_load_n(&o->fresh_n, __ATOMIC_RELAXED)) continue;
        ppl_spin_lock(&o->fresh_lock);
        ppl_lt *lt = o->fresh_head;
        if (lt) {
            o->fresh_head = lt->next;
            if (!o->fresh_head) o->fresh_tail = NULL;
            __atomic_sub_fetch(&o->fresh_n, 1, __ATOMIC_SEQ_CST);
        }
        ppl_spin_unlock(&o->fresh_lock);
        if (!lt) continue;
        if (o != c) {
            __atomic_sub_fetch(&o->live, 1, __ATOMIC_RELAXED);
            __atomic_add_fetch(&c->live, 1, __ATOMIC_RELAXED);
            lt->home = c;
        }
        lt->next = NULL;
        return lt;
    }
    return NULL;
}

static void ppl_carrier_loop(ppl_carrier *c) {
    int turns = 0;
    while (!c->ext_stop) {
        ppl_carrier_inbox(c);
        if (c->nheap) {
            int64_t now = ppl_mono();
            while (c->nheap && c->heap[0]->wake_at <= now) {
                ppl_lt *lt = c->heap[0];
                ppl_heap_del(c, lt);
                lt->timed_out = true;
                ppl_lt_wake(lt);
            }
        }
        ppl_lt *lt = c->rq_head;
        /* Those that have started go first, but a new one gets a turn
         * among them now and then. */
        if (lt && (turns & 7) == 7 && __atomic_load_n(&c->fresh_n, __ATOMIC_RELAXED)) lt = NULL;
        if (lt) {
            c->rq_head = lt->next;
            if (!c->rq_head) c->rq_tail = NULL;
            c->rq_n--;
        } else {
            lt = ppl_carrier_fresh(c);
        }
        if (lt) {
            ppl_carrier_run(c, lt);
            /* Descriptors and the host get a look between turns too. */
            if (++turns >= 32) {
                turns = 0;
                ppl_carrier_events(c, 0);
            }
            continue;
        }
        turns = 0;
        int ms = -1;
        if (c->nheap) {
            int64_t left = c->heap[0]->wake_at - ppl_mono();
            ms = left <= 0 ? 0 : (int)((left + 999999) / 1000000);
        }
        __atomic_store_n(&c->sleeping, 1, __ATOMIC_SEQ_CST);
        if (__atomic_load_n(&c->in_head, __ATOMIC_SEQ_CST) || c->rq_head) ms = 0;
        for (int i = 0; i < ppl_ncarriers && ms; i++)
            if (__atomic_load_n(&ppl_carriers[i].fresh_n, __ATOMIC_SEQ_CST)) ms = 0;
        ppl_carrier_events(c, ms);
        __atomic_store_n(&c->sleeping, 0, __ATOMIC_SEQ_CST);
    }
}

static void ppl_carrier_init(ppl_carrier *c, int index) {
    memset(c, 0, sizeof *c);
    c->index = index;
    c->ep = epoll_create1(EPOLL_CLOEXEC);
    c->ev = eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK);
    struct epoll_event e = {.events = EPOLLIN, .data.ptr = c};
    epoll_ctl(c->ep, EPOLL_CTL_ADD, c->ev, &e);
}

static void *ppl_carrier_main(void *p) {
    char here;
    ppl_carrier *c = p;
    ppl_car = c;
    ppl_stack_watch(&here, 0);
    ppl_carrier_loop(c);
    return NULL;
}

/* The watchdog: marks a carrier whose light thread has run for a slice
 * without giving way, so that it does at its next safe point. */
static void *ppl_watchdog_main(void *p) {
    (void)p;
    for (;;) {
        int64_t half = __atomic_load_n(&ppl_lt_slice_ns, __ATOMIC_RELAXED) / 2;
        if (half < 500000) half = 500000;
        struct timespec nap = {.tv_sec = (time_t)(half / 1000000000), .tv_nsec = (long)(half % 1000000000)};
        nanosleep(&nap, NULL);
        for (int i = 0; i < ppl_ncarriers; i++) {
            ppl_carrier *c = &ppl_carriers[i];
            ppl_lt *cur = __atomic_load_n(&c->cur, __ATOMIC_RELAXED);
            int64_t sw = __atomic_load_n(&c->switches, __ATOMIC_RELAXED);
            /* The same turn as two looks ago: it has had its slice. */
            if (cur && cur == c->seen_cur && sw == c->seen_switches) {
                if (!__atomic_exchange_n(&c->preempt, 1, __ATOMIC_SEQ_CST)) __atomic_fetch_or(&ppl_attn, 2, __ATOMIC_SEQ_CST);
                continue;
            }
            c->seen_cur = cur;
            c->seen_switches = sw;
        }
    }
    return NULL;
}

/* Whether `spawn` starts light threads; decided once. Not in a C library,
 * unless the program that has it started the carriers: they and the watchdog
 * never end, and such a program may take the library away (`dlclose`) with
 * the code that they run. */
PPL_UNUSED static bool ppl_light_on(void) {
    int s = __atomic_load_n(&ppl_light_state, __ATOMIC_ACQUIRE);
    if (s) return s > 0;
#if defined(PPL_LIB) && !defined(PPL_LIB_STAYS)
    return false;
#endif
    pthread_mutex_lock(&ppl_light_mu);
    if (!ppl_light_state) {
        const char *v = getenv("PPL_LIGHT");
        __atomic_store_n(&ppl_light_state, v && v[0] == '0' ? -1 : 2, __ATOMIC_RELEASE);
    }
    s = ppl_light_state;
    pthread_mutex_unlock(&ppl_light_mu);
    return s > 0;
}

/* Makes the carriers, once. `own`: how many of them are OS threads started
 * here; the rest belong to the host, which runs ppl_carrier_enter on
 * threads of its own. */
PPL_UNUSED static void ppl_light_start(int n, int own) {
    pthread_mutex_lock(&ppl_light_mu);
    if (ppl_carriers) {
        pthread_mutex_unlock(&ppl_light_mu);
        return;
    }
    if (n <= 0) {
        const char *v = getenv("PPL_CARRIERS");
        n = v ? atoi(v) : 0;
        if (n <= 0) {
            /* The processors this program may run on. */
            unsigned long mask[16] = {0};
            long got = syscall(SYS_sched_getaffinity, 0, sizeof mask, mask);
            for (long i = 0; i * (long)sizeof mask[0] < got; i++) n += __builtin_popcountl(mask[i]);
            if (n <= 0) n = 1;
        }
        own = n;
    }
    if (n > 256) n = 256;
    if (own > n) own = n;
    const char *st = getenv("PPL_LIGHT_STACK");
    if (st && atoll(st) >= 16384) ppl_lt_stack_len = (atoll(st) + 4095) / 4096 * 4096;
    ppl_carrier *cs = aligned_alloc(64, (size_t)n * sizeof *cs);
    if (!cs) ppl_oom();
    for (int i = 0; i < n; i++) ppl_carrier_init(&cs[i], i);
    ppl_ncarriers = n;
    __atomic_store_n(&ppl_carriers, cs, __ATOMIC_RELEASE);
    pthread_attr_t a;
    pthread_attr_init(&a);
    pthread_attr_setdetachstate(&a, PTHREAD_CREATE_DETACHED);
    for (int i = 0; i < own; i++)
        if (pthread_create(&cs[i].id, &a, ppl_carrier_main, &cs[i]) != 0) ppl_panic_c(0, "cannot start a thread");
    pthread_t w;
    (void)pthread_create(&w, &a, ppl_watchdog_main, NULL);
    pthread_attr_destroy(&a);
    __atomic_store_n(&ppl_light_state, 1, __ATOMIC_RELEASE);
    pthread_mutex_unlock(&ppl_light_mu);
}

/* A new light thread that runs `run(arg)`, on the next carrier in turn;
 * `done(done_arg)` is called on that carrier once it has ended. False when
 * there is no memory for its stack. */
PPL_UNUSED static ppl_lt *ppl_lt_make(void (*run)(void *), void *arg, void (*done)(void *), void *done_arg, bool here) {
    if (!__atomic_load_n(&ppl_carriers, __ATOMIC_ACQUIRE)) ppl_light_start(0, 0);
    ppl_carrier *c = &ppl_carriers[(uint64_t)__atomic_fetch_add(&ppl_lt_next_carrier, 1, __ATOMIC_RELAXED) % (uint64_t)ppl_ncarriers];
    /* What the host's source starts on a carrier runs there, with no other
     * thread to wake. */
    if (here && ppl_car) c = ppl_car;
    ppl_lt *lt = ppl_lt_new(c, run, arg, (size_t)ppl_lt_stack_len);
    if (!lt) return NULL;
    lt->done = done;
    lt->done_arg = done_arg;
    return lt;
}

PPL_UNUSED static bool ppl_lt_start(void (*run)(void *), void *arg, void (*done)(void *), void *done_arg) {
    ppl_lt *lt = ppl_lt_make(run, arg, done, done_arg, false);
    if (lt) ppl_lt_ready(lt);
    return lt != NULL;
}

/* Has every carrier watch `fd`: one of those that wait is woken when it can
 * be read, and calls `fn(ctx)`, which starts light threads with
 * ppl_lt_make on the carrier it is on. */
PPL_UNUSED static bool ppl_lt_watch(int fd, void (*fn)(void *), void *ctx) {
    if (!__atomic_load_n(&ppl_carriers, __ATOMIC_ACQUIRE)) return false;
    ppl_lt_source *src = malloc(sizeof *src);
    if (!src) return false;
    src->fn = fn;
    src->ctx = ctx;
    bool any = false;
    for (int i = 0; i < ppl_ncarriers; i++) {
        struct epoll_event e = {.events = EPOLLIN | EPOLLEXCLUSIVE, .data.ptr = (void *)((uintptr_t)src | 1)};
        any = epoll_ctl(ppl_carriers[i].ep, EPOLL_CTL_ADD, fd, &e) == 0 || any;
    }
    return any;
}

/* poll() for a light thread: it parks while none of the descriptors is
 * ready. On an OS thread this is poll itself. */
PPL_UNUSED static int ppl_lt_poll(struct pollfd *p, nfds_t n, int ms) {
    ppl_lt *lt = ppl_lt_cur;
    if (!lt || lt->away) return poll(p, n, ms);
    int r = poll(p, n, 0);
    if (r != 0 || ms == 0) return r;
    ppl_carrier *c = lt->home;
    int64_t at = ms > 0 ? ppl_mono() + (int64_t)ms * 1000000 : 0;
    for (;;) {
        nfds_t added = 0;
        bool plain = false;
        ppl_lt_arm(lt);
        for (; added < n; added++) {
            if (p[added].fd < 0) continue;
            struct epoll_event e = {.events = EPOLLONESHOT | EPOLLRDHUP, .data.ptr = lt};
            if (p[added].events & (POLLIN | POLLPRI)) e.events |= EPOLLIN;
            if (p[added].events & POLLOUT) e.events |= EPOLLOUT;
            if (epoll_ctl(c->ep, EPOLL_CTL_ADD, p[added].fd, &e) != 0) {
                /* A file is always ready (EPERM). Two light threads of this
                 * carrier on one descriptor (EEXIST): the wait goes to a
                 * helper thread instead. */
                plain = true;
                break;
            }
        }
        bool late = false;
        if (!plain) late = ppl_lt_park(lt, at);
        for (nfds_t i = 0; i < added; i++)
            if (p[i].fd >= 0) epoll_ctl(c->ep, EPOLL_CTL_DEL, p[i].fd, NULL);
        if (plain) {
            int left = ms;
            if (at) {
                int64_t ns = at - ppl_mono();
                left = ns <= 0 ? 0 : (int)((ns + 999999) / 1000000);
            }
            bool moved = ppl_lt_away();
            r = poll(p, n, left);
            if (moved) ppl_lt_home();
            return r;
        }
        r = poll(p, n, 0);
        if (r != 0 || late) return r;
    }
}

/* Sleeps; a light thread parks. */
PPL_UNUSED static void ppl_lt_sleep(int64_t ns) {
    ppl_lt *lt = ppl_lt_cur;
    if (!lt || lt->away) {
        struct timespec t = {.tv_sec = (time_t)(ns / 1000000000), .tv_nsec = (long)(ns % 1000000000)};
        while (nanosleep(&t, &t) != 0 && errno == EINTR) {}
        return;
    }
    int64_t at = ppl_mono() + (ns > 0 ? ns : 0);
    for (;;) {
        ppl_lt_arm(lt);
        if (ppl_lt_park(lt, at) || ppl_mono() >= at) return;
    }
}

/* ---- waiting for another thread: a light thread parks, an OS thread
 * sleeps on a futex. A waiter is on the stack of the thread that waits; the
 * one who wakes it does so under the lock that guards the list it is on. */
typedef struct ppl_waiter {
    struct ppl_waiter *next;
    ppl_lt *lt;
    int fut;     /* atomic */
    int kind;
    bool granted;
} ppl_waiter;

PPL_UNUSED static void ppl_waiter_init(ppl_waiter *w) {
    w->next = NULL;
    w->lt = ppl_lt_cur;
    if (w->lt && w->lt->away) w->lt = NULL;
    w->fut = 0;
    w->kind = 0;
    w->granted = false;
    if (w->lt) ppl_lt_arm(w->lt);
}

/* Waits to be woken, at most until `at` (monotonic ns; 0 for ever). It may
 * return early: the caller looks at what it waits for. */
PPL_UNUSED static void ppl_waiter_wait(ppl_waiter *w, int64_t at) {
    if (w->lt) {
        (void)ppl_lt_park(w->lt, at);
        ppl_lt_arm(w->lt);
        return;
    }
    if (__atomic_load_n(&w->fut, __ATOMIC_SEQ_CST)) return;
    if (!at) {
        syscall(SYS_futex, &w->fut, FUTEX_WAIT_PRIVATE, 0, NULL, NULL, 0);
        return;
    }
    int64_t left = at - ppl_mono();
    if (left <= 0) return;
    struct timespec t = {.tv_sec = (time_t)(left / 1000000000), .tv_nsec = (long)(left % 1000000000)};
    syscall(SYS_futex, &w->fut, FUTEX_WAIT_PRIVATE, 0, &t, NULL, 0);
}

PPL_UNUSED static void ppl_waiter_wake(ppl_waiter *w) {
    if (w->lt) {
        ppl_lt_wake(w->lt);
        return;
    }
    __atomic_store_n(&w->fut, 1, __ATOMIC_SEQ_CST);
    syscall(SYS_futex, &w->fut, FUTEX_WAKE_PRIVATE, 1, NULL, NULL, 0);
}

/* Takes `w` off a list, if it is still there. */
PPL_UNUSED static void ppl_waiter_drop(ppl_waiter **head, ppl_waiter *w) {
    for (ppl_waiter **at = head; *at; at = &(*at)->next)
        if (*at == w) {
            *at = w->next;
            return;
        }
}

/* A lock for readers and writers that a light thread can wait for. Waiters
 * are served in the order they came, so a writer is not kept out by
 * readers that keep coming. */
typedef struct {
    ppl_spin sp;
    int32_t readers;
    bool writer;
    ppl_waiter *head, *tail;
} ppl_rw;

static void ppl_rw_grant(ppl_rw *l) {
    while (l->head) {
        ppl_waiter *w = l->head;
        if (w->kind) { /* a writer */
            if (l->readers || l->writer) return;
            l->writer = true;
        } else {
            if (l->writer) return;
            l->readers++;
        }
        l->head = w->next;
        if (!l->head) l->tail = NULL;
        w->granted = true;
        ppl_waiter_wake(w);
        if (w->kind) return;
    }
}

/* 0 when it has the lock; ETIMEDOUT at `at` (monotonic ns, 0: no end; -1:
 * no waiting at all). */
PPL_UNUSED static int ppl_rw_lock(ppl_rw *l, bool read, int64_t at) {
    ppl_spin_lock(&l->sp);
    if (!l->head && !l->writer && (read || !l->readers)) {
        if (read) l->readers++;
        else l->writer = true;
        ppl_spin_unlock(&l->sp);
        return 0;
    }
    if (at < 0) {
        ppl_spin_unlock(&l->sp);
        return EBUSY;
    }
    ppl_waiter w;
    ppl_waiter_init(&w);
    w.kind = read ? 0 : 1;
    if (l->tail) l->tail->next = &w;
    else l->head = &w;
    l->tail = &w;
    for (;;) {
        ppl_spin_unlock(&l->sp);
        ppl_waiter_wait(&w, at);
        ppl_spin_lock(&l->sp);
        if (w.granted) {
            ppl_spin_unlock(&l->sp);
            return 0;
        }
        if (at && ppl_mono() >= at) {
            ppl_waiter_drop(&l->head, &w);
            l->tail = NULL;
            for (ppl_waiter *x = l->head; x; x = x->next) l->tail = x;
            /* Those behind it may be able to go now. */
            ppl_rw_grant(l);
            ppl_spin_unlock(&l->sp);
            return ETIMEDOUT;
        }
    }
}

PPL_UNUSED static void ppl_rw_unlock(ppl_rw *l) {
    ppl_spin_lock(&l->sp);
    if (l->writer) l->writer = false;
    else if (l->readers > 0) l->readers--;
    ppl_rw_grant(l);
    ppl_spin_unlock(&l->sp);
}

/* The time `ns` from now on the clock the waits use; 0 (no end) for a
 * negative `ns`. */
PPL_UNUSED static int64_t ppl_mono_in(int64_t ns) { return ns < 0 ? 0 : ppl_mono() + ns; }

#endif /* PPL_LIGHT */

#ifdef PPL_LIGHT
static void ppl_lt_tls_save(ppl_lt_tls *t) {
#ifdef PPL_LIB
    t->call_jb = ppl_call_jb;
    t->thread_spent = ppl_thread_spent;
#endif
    t->stack_top = ppl_stack_top;
    t->stack_size = ppl_stack_size;
    t->still = ppl_still;
    t->inside = ppl_inside;
    t->held = ppl_held;
    t->nheld = ppl_nheld;
    t->cheld = ppl_cheld;
    t->dead = ppl_dead;
    t->ndead = ppl_ndead;
    t->cdead = ppl_cdead;
    t->draining = ppl_draining;
    t->wfree = ppl_wfree;
    t->nwfree = ppl_nwfree;
    t->cwfree = ppl_cwfree;
    t->wfreeing = ppl_wfreeing;
    t->echo_to = ppl_echo_to;
    t->cc_freeing = ppl_cc_freeing;
    t->std = ppl_std_cur;
#ifdef PPL_PROFILE
    t->prof = ppl_prof_cur;
#endif
    /* The carrier itself holds nothing. */
    static const ppl_lt_tls none;
    ppl_lt_tls_load(&none);
}

static void ppl_lt_tls_load(const ppl_lt_tls *t) {
#ifdef PPL_LIB
    ppl_call_jb = t->call_jb;
    ppl_thread_spent = t->thread_spent;
#endif
    ppl_stack_top = t->stack_top;
    ppl_stack_size = t->stack_size;
    ppl_still = t->still;
    ppl_inside = t->inside;
    ppl_held = t->held;
    ppl_nheld = t->nheld;
    ppl_cheld = t->cheld;
    ppl_dead = t->dead;
    ppl_ndead = t->ndead;
    ppl_cdead = t->cdead;
    ppl_draining = t->draining;
    ppl_wfree = t->wfree;
    ppl_nwfree = t->nwfree;
    ppl_cwfree = t->cwfree;
    ppl_wfreeing = t->wfreeing;
    ppl_echo_to = t->echo_to;
    ppl_cc_freeing = t->cc_freeing;
    ppl_std_cur = t->std;
#ifdef PPL_PROFILE
    ppl_prof_cur = t->prof;
#endif
}

/* Takes the watchdog's mark off this carrier; the sign for everyone goes
 * out when no carrier has one. */
static void ppl_lt_unmark(ppl_carrier *c) {
    __atomic_store_n(&c->preempt, 0, __ATOMIC_SEQ_CST);
    for (int k = 0; k < 2; k++) {
        bool any = false;
        for (int i = 0; i < ppl_ncarriers; i++) any = any || __atomic_load_n(&ppl_carriers[i].preempt, __ATOMIC_SEQ_CST);
        if (any) {
            __atomic_fetch_or(&ppl_attn, 2, __ATOMIC_SEQ_CST);
            return;
        }
        if (k == 0) __atomic_fetch_and(&ppl_attn, ~2, __ATOMIC_SEQ_CST);
    }
}

/* A safe point of a light thread whose carrier the watchdog marked: it has
 * run for a slice, and lets the others go first. Not in the middle of a
 * call from C, where its C frames may hold a lock of a library. */
PPL_APART static void ppl_lt_tick(void) {
    ppl_lt *lt = ppl_lt_cur;
    if (!lt) return;
    ppl_carrier *c = lt->home;
    if (!__atomic_load_n(&c->preempt, __ATOMIC_RELAXED)) return;
    if (ppl_still || ppl_inside != lt->base_inside || lt->away) return;
    ppl_lt_unmark(c);
    __atomic_add_fetch(&ppl_lt_overruns, 1, __ATOMIC_RELAXED);
    if (ppl_lt_on_overrun) ppl_lt_on_overrun(lt->tag);
#ifdef PPL_LIB
    if (lt->deadline && ppl_mono() >= lt->deadline && ppl_call_jb) {
        /* Past its time in pure computation: the call from the host ends
         * here, as it does for a panic, but no hook hears of it: nothing is
         * wrong with the program. Its frames are left as they are, so with
         * a `lock` held the host must still count it as a panic (2). */
        lt->deadline = 0;
        lt->cancelled = ppl_nheld ? 2 : 1;
        jmp_buf *jb = ppl_call_jb;
        ppl_call_jb = NULL;
        ppl_thread_spent = true;
        longjmp(*jb, 1);
    }
#endif
    ppl_lt_yield(lt);
}
#endif

typedef struct ppl_thread {
    pthread_t id;
    int64_t roff;    /* where the result is, from the head */
    ppl_share_fn rl; /* releases the result, or NULL */
    void *(*run)(void *);
#ifdef PPL_LIGHT
    bool light;      /* a light thread: the rest tells when it has ended */
    int done;
    ppl_spin sp;
    ppl_waiter *joiner;
#endif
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
    ppl_inside = 1; /* ppl_thread_start has counted it */
    ppl_stack_watch(&here, size);
    void *r = ((ppl_thread *)p)->run(p);
    ppl_stack_unwatch();
    return r;
}

#ifdef PPL_LIGHT
static void ppl_thread_light_run(void *p) { (void)((ppl_thread *)p)->run(p); }

/* On the carrier, once the light thread has left its stack. */
static void ppl_thread_light_done(void *p) {
    ppl_thread *t = p;
    ppl_spin_lock(&t->sp);
    __atomic_store_n(&t->done, 1, __ATOMIC_SEQ_CST);
    if (t->joiner) ppl_waiter_wake(t->joiner);
    ppl_spin_unlock(&t->sp);
}
#endif

PPL_UNUSED static void ppl_thread_start(ppl_thread *t, void *(*run)(void *), int64_t line) {
    PPL_INC(ppl_threads_live);
    t->run = run;
#ifdef PPL_LIGHT
    t->light = false;
    if (ppl_light_on()) {
        t->light = true;
        t->done = 0;
        t->sp = 0;
        t->joiner = NULL;
        /* Its carrier counts it as moving while it runs. */
        if (ppl_lt_start(ppl_thread_light_run, t, ppl_thread_light_done, t)) return;
        t->light = false;
    }
#endif
    __atomic_add_fetch(&ppl_moving, 1, __ATOMIC_SEQ_CST);
    if (pthread_create(&t->id, NULL, ppl_thread_main, t) != 0) {
        PPL_DEC(ppl_threads_live);
        ppl_stop_moving();
        ppl_panic_c(line, "cannot start a thread");
    }
}

/* Frees the runtime's own tables of this thread. */
PPL_UNUSED static void ppl_tables_end(void) {
    free(ppl_dead);
    ppl_dead = NULL;
    ppl_cdead = 0;
    free(ppl_wfree);
    ppl_wfree = NULL;
    ppl_cwfree = 0;
    free(ppl_held);
    ppl_held = NULL;
    ppl_cheld = 0;
}

/* A thread's last step. */
PPL_UNUSED static void ppl_thread_end(void) {
    ppl_tables_end();
    ppl_still_in();
    PPL_DEC(ppl_threads_live);
}

/* Waits for the thread to finish; its result. */
PPL_UNUSED static void *ppl_thread_join(ppl_thread *t) {
#ifdef PPL_LIGHT
    if (t->light) {
        ppl_still_in();
        ppl_spin_lock(&t->sp);
        if (!__atomic_load_n(&t->done, __ATOMIC_SEQ_CST)) {
            ppl_waiter w;
            ppl_waiter_init(&w);
            t->joiner = &w;
            while (!__atomic_load_n(&t->done, __ATOMIC_SEQ_CST)) {
                ppl_spin_unlock(&t->sp);
                ppl_waiter_wait(&w, 0);
                ppl_spin_lock(&t->sp);
            }
            t->joiner = NULL;
        }
        ppl_spin_unlock(&t->sp);
        ppl_still_out();
        return (char *)t + t->roff;
    }
#endif
    (void)PPL_STILL(pthread_join(t->id, NULL));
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
#ifdef PPL_LIGHT
    ppl_rw lk;
#else
    pthread_rwlock_t lk;
#endif
    ppl_share_fn rl; /* releases the value, or NULL */
    __attribute__((aligned(16))) unsigned char data[];
};

/* The lock in an object of a shared class (section 11.11). It is in the struct of
 * the class, and its `rl` is PPL_OF_OBJ once the constructor has run: until then
 * no other thread has the object, and its methods take no lock. */
#define PPL_OF_OBJ ((ppl_share_fn)(uintptr_t)1)
#define PPL_LOCK_IN(o) ((ppl_shared *)((char *)(o) + (o)->cls->lock))

PPL_UNUSED static void ppl_obj_made(ppl_obj *o) {
#ifndef PPL_LIGHT
    pthread_rwlock_init(&PPL_LOCK_IN(o)->lk, NULL);
#endif
    PPL_LOCK_IN(o)->rl = PPL_OF_OBJ;
}

PPL_UNUSED static ppl_shared *ppl_shared_new(size_t n, ppl_share_fn rl) {
    ppl_shared *s = ppl_alloc(sizeof *s + n);
#ifdef PPL_LIGHT
    memset(&s->lk, 0, sizeof s->lk);
#else
    pthread_rwlock_init(&s->lk, NULL);
#endif
    s->rl = rl;
    memset(s->data, 0, n);
    return s;
}

PPL_UNUSED static void ppl_shared_free(ppl_shared *s) {
    if (!s) return;
    if (s->rl) s->rl(s->data);
#ifndef PPL_LIGHT
    pthread_rwlock_destroy(&s->lk);
#endif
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
#ifdef PPL_LIGHT
    ppl_rw_unlock(&s->lk);
#else
    pthread_rwlock_unlock(&s->lk);
#endif
}

/* Whether taking these now could make two threads wait for each other for ever: this
 * one holds a lock already, and one of them all is in an object of a shared class,
 * whose methods lock where no one sees it (section 11.11). */
static bool ppl_lock_nested(ppl_shared **s, int n) {
    if (ppl_nheld == 0) return false;
    for (int64_t i = 0; i < ppl_nheld; i++)
        if (ppl_held[i]->rl == PPL_OF_OBJ) return true;
    for (int i = 0; i < n; i++)
        if (s[i]->rl == PPL_OF_OBJ) return true;
    return false;
}

PPL_UNUSED static void ppl_lock_n(ppl_shared **s, int n, bool read, int64_t line) {
    ppl_lock_order(s, n);
    if (ppl_nheld && !(n == 1 && ppl_lock_held(s[0])) && ppl_lock_nested(s, n))
        ppl_panic_c(line, "lock: this thread already holds another lock, and a lock inside a lock could deadlock");
    for (int i = 0; i < n; i++) {
        if (i && s[i] == s[i - 1]) continue;
        if (ppl_lock_held(s[i]))
            ppl_panic_c(line, "lock: this thread already holds the lock, and locks are not re-entrant");
#ifdef PPL_LIGHT
        ppl_still_in();
        int e = ppl_rw_lock(&s[i]->lk, read, 0);
        ppl_still_out();
#else
        int e = PPL_STILL(read ? pthread_rwlock_rdlock(&s[i]->lk) : pthread_rwlock_wrlock(&s[i]->lk));
#endif
        if (e) ppl_panic_at(line, "lock: ", (ppl_str){strerror(e), (int64_t)strlen(strerror(e)), NULL});
        ppl_lock_note(s[i]);
    }
}

/* A method of a shared class begins: takes the lock of its object, unless this thread
 * holds it. Gives the lock to let go of at the end, or NULL. */
PPL_UNUSED static ppl_shared *ppl_obj_enter(ppl_obj *o, int64_t line) {
    ppl_shared *s = PPL_LOCK_IN(o);
    if (s->rl != PPL_OF_OBJ || (ppl_nheld && ppl_lock_held(s))) return NULL;
    ppl_shared *one[1] = {s};
    ppl_lock_n(one, 1, false, line);
    return s;
}

PPL_UNUSED static void ppl_obj_leave(ppl_shared *s) {
    if (s) ppl_unlock(s);
}

PPL_UNUSED static void ppl_unlock_n(ppl_shared **s, int n) {
    for (int i = n - 1; i >= 0; i--) {
        if (i && s[i] == s[i - 1]) continue;
        ppl_unlock(s[i]);
    }
}

/* `lock nowait` / `lock wait`: 0 when every lock was taken (the case `acquired`), 1 when
 * one was held (`busy`), 2 when `timeout` passed first (`timed_out`). A
 * negative timeout tries once. A lock this thread holds already could only
 * be waited for in vain, so that gives up at once. */
PPL_UNUSED static int32_t ppl_trylock_n(ppl_shared **s, int n, bool read, int64_t timeout) {
    ppl_lock_order(s, n);
    if (ppl_lock_nested(s, n)) return timeout < 0 ? 1 : 2;
#ifdef PPL_LIGHT
    int64_t at = timeout < 0 ? -1 : ppl_mono() + timeout;
#else
    struct timespec at = ppl_deadline(timeout);
#endif
    for (int i = 0; i < n; i++) {
        if (i && s[i] == s[i - 1]) continue;
        int e;
        if (ppl_lock_held(s[i])) e = EDEADLK;
#ifdef PPL_LIGHT
        else {
            ppl_still_in();
            e = ppl_rw_lock(&s[i]->lk, read, at);
            ppl_still_out();
        }
#else
        else if (timeout < 0) e = read ? pthread_rwlock_tryrdlock(&s[i]->lk) : pthread_rwlock_trywrlock(&s[i]->lk);
        else e = PPL_STILL(read ? pthread_rwlock_timedrdlock(&s[i]->lk, &at) : pthread_rwlock_timedwrlock(&s[i]->lk, &at));
#endif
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

#ifdef PPL_LIGHT
PPL_STATE ppl_spin ppl_chan_sp;
PPL_STATE ppl_waiter *ppl_chan_wq;
#define PPL_CHAN_LOCK() ppl_spin_lock(&ppl_chan_sp)
#define PPL_CHAN_UNLOCK() ppl_spin_unlock(&ppl_chan_sp)
#define PPL_CHAN_WAKE() ppl_chan_wake_all()
#define PPL_CHAN_WAIT() ((void)ppl_chan_wait(0))
#define PPL_CHAN_AT(timeout) int64_t at = ppl_mono() + ((timeout) > 0 ? (timeout) : 0)
#define PPL_CHAN_WAIT_AT() ppl_chan_wait(at)

/* Called with the channels' lock held, which it gives up while it waits;
 * true when `at` (0: no end) came. It may also return early. */
static bool ppl_chan_wait(int64_t at) {
    ppl_waiter w;
    ppl_waiter_init(&w);
    w.next = ppl_chan_wq;
    ppl_chan_wq = &w;
    ppl_spin_unlock(&ppl_chan_sp);
    ppl_waiter_wait(&w, at);
    ppl_spin_lock(&ppl_chan_sp);
    if (w.granted) return false;
    ppl_waiter_drop(&ppl_chan_wq, &w);
    return at && ppl_mono() >= at;
}

static void ppl_chan_wake_all(void) {
    ppl_waiter *w = ppl_chan_wq;
    ppl_chan_wq = NULL;
    while (w) {
        ppl_waiter *next = w->next;
        w->granted = true;
        ppl_waiter_wake(w);
        w = next;
    }
}
#else
PPL_STATE pthread_mutex_t ppl_chan_mu PPL_INIT(PTHREAD_MUTEX_INITIALIZER);
PPL_STATE pthread_cond_t ppl_chan_cv PPL_INIT(PTHREAD_COND_INITIALIZER);
#define PPL_CHAN_LOCK() pthread_mutex_lock(&ppl_chan_mu)
#define PPL_CHAN_UNLOCK() pthread_mutex_unlock(&ppl_chan_mu)
#define PPL_CHAN_WAKE() pthread_cond_broadcast(&ppl_chan_cv)
#define PPL_CHAN_WAIT() pthread_cond_wait(&ppl_chan_cv, &ppl_chan_mu)
#define PPL_CHAN_AT(timeout) struct timespec at = ppl_deadline(timeout)
#define PPL_CHAN_WAIT_AT() (pthread_cond_timedwait(&ppl_chan_cv, &ppl_chan_mu, &at) == ETIMEDOUT)
#endif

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
    PPL_CHAN_UNLOCK();
    ppl_panic_c(line, "send on a closed channel");
}

/* A thread stands still for the cycle check during a whole channel
 * operation: it moves a value without changing a count, and so never
 * stops while it holds the lock, which another one may be waiting for. */

/* Blocks while the channel is full; the channel takes over the value. */
PPL_UNUSED static void ppl_chan_send(ppl_chan *c, const void *v, int64_t line) {
    ppl_still_in();
    PPL_CHAN_LOCK();
    while (!c->closed && c->n == c->cap) PPL_CHAN_WAIT();
    if (c->closed) ppl_chan_closed(line);
    ppl_chan_put(c, v);
    PPL_CHAN_WAKE();
    PPL_CHAN_UNLOCK();
    ppl_still_out();
}

/* Blocks while the channel is empty and open; false once it is closed
 * and empty. */
PPL_UNUSED static bool ppl_chan_recv(ppl_chan *c, void *out) {
    ppl_still_in();
    PPL_CHAN_LOCK();
    while (!c->closed && c->n == 0) PPL_CHAN_WAIT();
    bool got = c->n > 0;
    if (got) {
        ppl_chan_take(c, out);
        PPL_CHAN_WAKE();
    }
    PPL_CHAN_UNLOCK();
    ppl_still_out();
    return got;
}

PPL_UNUSED static void ppl_chan_close(ppl_chan *c) {
    PPL_CHAN_LOCK();
    c->closed = true;
    PPL_CHAN_WAKE();
    PPL_CHAN_UNLOCK();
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
    PPL_CHAN_AT(timeout);
    ppl_still_in();
    PPL_CHAN_LOCK();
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
                    PPL_CHAN_WAKE();
                    PPL_CHAN_UNLOCK();
                    ppl_still_out();
                    return i;
                }
            } else if (c->n > 0 || c->closed) {
                a[i].ok = c->n > 0;
                if (a[i].ok) {
                    ppl_chan_take(c, a[i].v);
                    PPL_CHAN_WAKE();
                }
                PPL_CHAN_UNLOCK();
                ppl_still_out();
                return i;
            }
        }
        if (timeout == -2) break;
        if (timeout == -1) PPL_CHAN_WAIT();
        else if (PPL_CHAN_WAIT_AT()) break;
    }
    PPL_CHAN_UNLOCK();
    ppl_still_out();
    return -1;
}

#endif
