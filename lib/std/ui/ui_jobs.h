/* Painting on several cores. A part of ui_sys.c.

   What paints works out what goes where, and leaves the loops over the rows of pixels
   as a job. The jobs of a frame run when something needs their pixels: each core takes
   a strip of the window after the other and does all jobs in it, in the order in which
   they came. So every pixel gets what it would get from one core.

   A group paints into a layer first. Where that lies over the window pixel by pixel, its
   jobs are in the strips too: `down` says how much further down a row of the layer is in
   the window, so that a strip has its rows of the layer before it puts them in. Any other
   layer, as one with a filter or a tile of a pattern, is done by itself when it ends (see
   `jobs_of_layer`).

   Threads are made only once the jobs of a frame have taken long: a program with small or
   simple windows never has them, since they need memory and make `malloc` slower. */

#define JOB_ARGS 320
#define JOBS_MOST 4096
/* How many rows a strip has, and how many pixels are worth waking one more for. */
#define STRIP_ROWS 48
#define WORTH_SHARING 300000.0
/* What makes threads worth it: a frame that took so long, or so many pixels at once. */
#define SLOW_MS 4.0
#define MANY_PIXELS 8000000.0
#define PAINTERS_MOST 8
/* How many pixels of layers wait for their jobs at most. */
#define LAYERS_WAIT ((size_t)8 << 20)

/* Work before the rows of a job, which no other job needs. */
typedef struct prep {
    void (*make)(struct prep *p);
    float *soft;   /* what it made */
    double pixels; /* how much work it is */
    bool shared;   /* the painters may help, as they have nothing else to do */
} prep;

typedef struct paint_job paint_job;
struct paint_job {
    void (*rows)(const paint_job *j, int y0, int y1);
    /* Where it paints, and how much further down in the strips. */
    uint32_t *px;
    int pw, down;
    bool layered;
    ui_rect at;
    prep *first;
    void *own[4]; /* freed when it is done */
    _Alignas(16) char args[JOB_ARGS];
};

static paint_job *jobs;
static int njobs;
static size_t layers_wait;
/* How often all jobs were done: what has the number of a job looks whether that still
   holds. */
static uint64_t flushes;
/* How long one core has worked at this frame. */
static double alone_ms;

static struct {
    pthread_mutex_t lock;
    pthread_cond_t begin, done;
    int threads; /* beside the one that paints; -1 before they are worth it */
    int seats; /* how many more may help now */
    int busy;
    void (*work)(void);
    /* Of this round. */
    paint_job *all;
    int n, y1;
    int32_t next;
    const void *with;
} painters = { .lock = PTHREAD_MUTEX_INITIALIZER, .begin = PTHREAD_COND_INITIALIZER, .done = PTHREAD_COND_INITIALIZER, .threads = -1 };

static double now_ms(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (double)t.tv_sec * 1e3 + (double)t.tv_nsec / 1e6;
}

static void *painter_main(void *unused) {
    (void)unused;
    pthread_mutex_lock(&painters.lock);
    while (true) {
        while (painters.seats == 0) pthread_cond_wait(&painters.begin, &painters.lock);
        painters.seats--;
        painters.busy++;
        void (*work)(void) = painters.work;
        pthread_mutex_unlock(&painters.lock);
        work();
        pthread_mutex_lock(&painters.lock);
        if (--painters.busy == 0) pthread_cond_signal(&painters.done);
    }
    return NULL;
}

/* How many cores there are for this program. */
static int cores(void) {
#ifdef _WIN32
    return pthread_num_processors_np(); /* of mingw-w64 */
#else
    long n = sysconf(_SC_NPROCESSORS_ONLN);
    return n > 0 && n < 4096 ? (int)n : 1;
#endif
}

/* What PPL_PAINT_THREADS says; 0 when it says nothing. */
static int painters_asked(void) {
    static int asked = -1;
    if (asked < 0) {
        const char *s = getenv("PPL_PAINT_THREADS");
        asked = s && *s ? atoi(s) : 0;
        if (asked < 0) asked = 0;
    }
    return asked;
}

static void painters_begin(void) {
    int want = painters_asked() > 0 ? painters_asked() : cores();
    want = painters_asked() == 0 && want > PAINTERS_MOST ? PAINTERS_MOST : (want > 64 ? 64 : want);
    painters.threads = 0;
    pthread_attr_t a;
    if (want < 2 || pthread_attr_init(&a)) return;
    pthread_attr_setdetachstate(&a, PTHREAD_CREATE_DETACHED);
    pthread_attr_setstacksize(&a, 256 * 1024);
#ifndef _WIN32
    /* Signals are for the threads of the program. */
    sigset_t none, had;
    sigfillset(&none);
    pthread_sigmask(SIG_SETMASK, &none, &had);
#endif
    for (int i = 1; i < want; i++) {
        pthread_t t;
        if (pthread_create(&t, &a, painter_main, NULL)) break;
        painters.threads++;
    }
#ifndef _WIN32
    pthread_sigmask(SIG_SETMASK, &had, NULL);
#endif
    pthread_attr_destroy(&a);
}

/* Does `work` with some painters more, by how many pixels it is about. It takes parts by
   `painters.next` until none is left, so one that wakes too late is not waited for. */
static void together(void (*work)(void), int from, double pixels) {
    int more = (int)(pixels / WORTH_SHARING);
    more = more < painters.threads ? more : painters.threads;
    pthread_mutex_lock(&painters.lock);
    painters.work = work;
    painters.next = from;
    painters.seats = more;
    pthread_mutex_unlock(&painters.lock);
    for (int i = 0; i < more; i++) pthread_cond_signal(&painters.begin);
    work();
    pthread_mutex_lock(&painters.lock);
    painters.seats = 0;
    while (painters.busy > 0) pthread_cond_wait(&painters.done, &painters.lock);
    pthread_mutex_unlock(&painters.lock);
}

static void work_preps(void) {
    while (true) {
        int i = __atomic_fetch_add(&painters.next, 1, __ATOMIC_RELAXED);
        if (i >= painters.n) return;
        prep *p = painters.all[i].first;
        if (p && !p->shared) p->make(p);
    }
}

static void work_strips(void) {
    int end = painters.y1, n = painters.n;
    while (true) {
        int y0 = __atomic_fetch_add(&painters.next, STRIP_ROWS, __ATOMIC_RELAXED), y1 = y0 + STRIP_ROWS;
        if (y0 >= end) return;
        if (y1 > end) y1 = end;
        for (int i = 0; i < n; i++) {
            const paint_job *j = &painters.all[i];
            int a = j->at.y0 > y0 - j->down ? j->at.y0 : y0 - j->down, b = j->at.y1 < y1 - j->down ? j->at.y1 : y1 - j->down;
            if (a < b) j->rows(j, a, b);
        }
    }
}

static void jobs_run(paint_job *all, int n, double pixels) {
    int y0 = INT_MAX, y1 = INT_MIN, preps = 0;
    for (int i = 0; i < n; i++) {
        int a = all[i].at.y0 + all[i].down, b = all[i].at.y1 + all[i].down;
        if (a < y0) y0 = a;
        if (b > y1) y1 = b;
        preps += all[i].first != NULL;
    }
    bool large = pixels >= WORTH_SHARING && y1 - y0 > STRIP_ROWS;
    if (painters.threads < 0 && large && (pixels >= MANY_PIXELS || painters_asked() > 1)) painters_begin();
    if (!large || painters.threads <= 0) {
        double from = painters.threads < 0 ? now_ms() : 0;
        for (int i = 0; i < n; i++) {
            if (all[i].first) all[i].first->make(all[i].first);
            all[i].rows(&all[i], all[i].at.y0, all[i].at.y1);
        }
        if (from > 0) alone_ms += now_ms() - from;
        return;
    }
    painters.all = all;
    painters.n = n;
    painters.y1 = y1;
    double small = 0;
    for (int i = 0; i < n && preps; i++) {
        prep *p = all[i].first;
        if (!p) continue;
        p->shared = p->pixels > WORTH_SHARING * 1.5;
        if (p->shared) p->make(p);
        else small += p->pixels * 4;
    }
    /* Making them may have used the same fields. */
    painters.all = all;
    painters.n = n;
    painters.y1 = y1;
    if (small > 0) together(work_preps, 0, small);
    together(work_strips, y0, pixels);
}

/* At the end of a frame: whether the next ones need threads. */
static void painters_look(void) {
    if (painters.threads < 0 && alone_ms > SLOW_MS) painters_begin();
    alone_ms = 0;
}

static void job_free(paint_job *j) {
    if (j->first) free(j->first->soft);
    free(j->first);
    for (int i = 0; i < 4; i++) free(j->own[i]);
}

/* Does the jobs from the number `from` on. */
static void jobs_done(int from) {
    int n = njobs - from;
    if (n <= 0) return;
    double pixels = 0;
    for (int i = from; i < njobs; i++) pixels += (double)(jobs[i].at.x1 - jobs[i].at.x0) * (jobs[i].at.y1 - jobs[i].at.y0);
    jobs_run(jobs + from, n, pixels);
    for (int i = from; i < njobs; i++) job_free(&jobs[i]);
    njobs = from;
}

/* Forgets the jobs from the number `from` on, whose layer is not seen. */
static void jobs_drop(int from) {
    while (njobs > from) job_free(&jobs[--njobs]);
}

/* Does all that waits: before anything reads the pixels, or frees what jobs read. */
static void paint_flush(void) {
    flushes++;
    layers_wait = 0;
    jobs_done(0);
}

/* What a job frees, and what goes before it. */
typedef struct {
    prep *first;
    void *own[4];
} owned;

/* Makes the job of a painter ready: where it paints, and its own values. */
static bool job_of(paint_job *j, const ui_win *w, ui_rect at, void (*rows)(const paint_job *, int, int), const void *args, size_t size) {
    if (at.x1 <= at.x0 || at.y1 <= at.y0) return false;
    j->rows = rows;
    j->px = w->px;
    j->pw = w->pw;
    j->down = w->down;
    j->layered = ui_layered;
    j->at = at;
    j->first = NULL;
    memset(j->own, 0, sizeof j->own);
    memcpy(j->args, args, size);
    return true;
}

/* Leaves the rows of `at` to be painted. What the job owns is freed here when nothing is
   to be done. */
static void paint_later(const ui_win *w, ui_rect at, void (*rows)(const paint_job *, int, int), const void *args, size_t size, owned o) {
    if (!jobs) jobs = malloc(JOBS_MOST * sizeof *jobs);
    paint_job one, *j = jobs ? &jobs[njobs] : &one;
    bool some = job_of(j, w, at, rows, args, size);
    if (!some) j = &one;
    j->first = o.first;
    memcpy(j->own, o.own, sizeof j->own);
    if (!some || !jobs) {
        if (some && j->first) j->first->make(j->first);
        if (some) rows(j, at.y0, at.y1);
        job_free(j);
        return;
    }
    if (++njobs == JOBS_MOST) paint_flush();
}

/* The same at once, for what reads something that is gone after it. */
static void paint_now(const ui_win *w, ui_rect at, void (*rows)(const paint_job *, int, int), const void *args, size_t size) {
    paint_job one;
    paint_flush();
    if (job_of(&one, w, at, rows, args, size)) jobs_run(&one, 1, (double)(at.x1 - at.x0) * (at.y1 - at.y0));
}

#define LATER(w, at, rows, args, ...) \
    do { \
        _Static_assert(sizeof(args) <= JOB_ARGS, "JOB_ARGS is too small"); \
        paint_later(w, at, rows, &(args), sizeof(args), (owned){ __VA_ARGS__ }); \
    } while (0)
#define NOW(w, at, rows, args) \
    do { \
        _Static_assert(sizeof(args) <= JOB_ARGS, "JOB_ARGS is too small"); \
        paint_now(w, at, rows, &(args), sizeof(args)); \
    } while (0)

/* Moves `rows` rows of `n` pixels that lie over where they go: each core takes some of
   the columns. */
typedef struct { uint32_t *from; ptrdiff_t to; int n, rows, pw; bool up; } move_args;
#define MOVE_COLUMNS 512

static void work_moves(void) {
    const move_args *a = painters.with;
    while (true) {
        int x = __atomic_fetch_add(&painters.next, 1, __ATOMIC_RELAXED) * MOVE_COLUMNS, n = a->n - x < MOVE_COLUMNS ? a->n - x : MOVE_COLUMNS;
        if (n <= 0) return;
        for (int i = 0; i < a->rows; i++) {
            uint32_t *row = a->from + (ptrdiff_t)(a->up ? i : a->rows - 1 - i) * a->pw + x;
            memcpy(row + a->to, row, (size_t)n * 4);
        }
    }
}
