/* A small host for site libraries (lib/runtime/ppl_site.h), as ocak's
 * worker is one: it loads every library named on the command line into
 * this one process, starts each, and answers the requests that standard
 * input lists, one per line:
 *
 *   <library number> <method> <target> [<body>]
 *
 * and for each prints what the site answered. A library is also called
 * from several threads at once when a line is `threads <library> <n>`.
 * `form <library> <target>` sends a form with a file, whose body is in memory
 * and then in a file. `info` prints each library's ppl_site_info. */
#include <dlfcn.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#include "../../../../lib/runtime/ppl_site.h"

typedef struct {
    void *dl;
    uint32_t (*abi)(void);
    const char *(*info)(void);
    int32_t (*init)(const ppl_host *);
    void (*handle)(const ppl_req *, const ppl_resp *);
    void (*shutdown)(void);
    bool (*set_panic_hook)(void (*)(const char *, const char *, void *), void *);
    bool (*panicked)(void);
} site;

static site sites[8];
static int nsites;

typedef struct {
    char out[65536];
    size_t len;
    int status;
} answer;

static void add(answer *a, const char *fmt, ...) __attribute__((format(printf, 2, 3)));
#include <stdarg.h>
static void add(answer *a, const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    int n = vsnprintf(a->out + a->len, sizeof a->out - a->len, fmt, ap);
    va_end(ap);
    if (n > 0) a->len += (size_t)n < sizeof a->out - a->len ? (size_t)n : sizeof a->out - a->len - 1;
}

static void on_status(void *ctx, int32_t status) {
    answer *a = ctx;
    a->status = status;
    add(a, "status %d\n", status);
}

static void on_header(void *ctx, const char *n, size_t nl, const char *v, size_t vl) {
    answer *a = ctx;
    if (nl == 4 && memcmp(n, "date", 4) == 0) return;
    add(a, "header %.*s: %.*s\n", (int)nl, n, (int)vl, v);
}

static int32_t on_write(void *ctx, const uint8_t *d, size_t n) {
    answer *a = ctx;
    add(a, "body %.*s", (int)n, (const char *)d);
    if (n == 0 || d[n - 1] != '\n') add(a, "\n");
    return 0;
}

static int32_t on_flush(void *ctx) {
    add(ctx, "flush\n");
    return 0;
}

static int32_t on_file(void *ctx, int32_t fd, int64_t off, int64_t len) {
    answer *a = ctx;
    char buf[256];
    ssize_t got = pread(fd, buf, len < (int64_t)sizeof buf ? (size_t)len : sizeof buf, off);
    add(a, "file %lld bytes: %.*s", (long long)len, got > 0 ? (int)got : 0, buf);
    close(fd);
    return 0;
}

static void on_panic(const char *message, const char *trace, void *ctx) {
    (void)ctx;
    const char *at = strstr(trace, "shop.ppl:");
    fprintf(stdout, "panic: %s at %s\n", message, at ? "shop.ppl" : "?");
}

static char *decoded(const char *s, size_t n) {
    char *out = malloc(n + 1);
    size_t j = 0;
    for (size_t i = 0; i < n; i++) {
        if (s[i] == '%' && i + 2 < n) {
            char h[3] = {s[i + 1], s[i + 2], 0};
            out[j++] = (char)strtol(h, NULL, 16);
            i += 2;
        } else {
            out[j++] = s[i];
        }
    }
    out[j] = 0;
    return out;
}

static ppl_site_text text(const char *s) { return (ppl_site_text){s, strlen(s)}; }

static int64_t mono(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}

/* A form with a value and a file, in memory or, with `in_file`, in a file
 * of its own. */
static const char *form_type;
static bool in_file;
/* A request that a page of another site makes. */
static bool foreign;

static void ask(int which, const char *method, const char *target, const char *body, answer *a) {
    const char *q = strchr(target, '?');
    size_t plen = q ? (size_t)(q - target) : strlen(target);
    char *path = decoded(target, plen);
    ppl_site_field headers[3] = {
        {text("host"), text("example.test")},
        {text(foreign ? "sec-fetch-site" : "cookie"), text(foreign ? "cross-site" : "sid=abc; theme=dark")},
        {text("content-type"), text("application/x-www-form-urlencoded")},
    };
    ppl_req r;
    memset(&r, 0, sizeof r);
    r.size = sizeof r;
    r.kind = PPL_SITE_HTTP;
    r.method = text(method);
    r.target = text(target);
    r.path = text(path);
    r.query = text(q ? q + 1 : "");
    r.version = text("HTTP/1.1");
    r.scheme = text("https");
    r.remote_address = text("192.0.2.7");
    r.local_address = text("198.51.100.1");
    r.remote_port = 50123;
    r.local_port = 443;
    r.headers = headers;
    r.header_count = body ? 3 : 2;
    r.body = (const uint8_t *)(body ? body : "");
    r.body_length = body ? strlen(body) : 0;
    r.body_fd = -1;
    FILE *tmp = NULL;
    if (body && form_type) headers[2].value = text(form_type);
    if (body && in_file) {
        tmp = tmpfile();
        fputs(body, tmp);
        fflush(tmp);
        r.body = NULL;
        r.body_length = 0;
        r.body_fd = fileno(tmp);
        r.body_fd_length = (int64_t)strlen(body);
        /* Its position stays at its end. */
    }
    r.deadline = mono() + 5000000000LL;
    ppl_resp resp = {sizeof resp, a, on_status, on_header, on_write, on_flush, on_file, NULL};
    sites[which].handle(&r, &resp);
    if (tmp) fclose(tmp);
    free(path);
}

typedef struct {
    int which, n;
    int ok;
} job;

static void *many(void *p) {
    job *j = p;
    for (int i = 0; i < j->n; i++) {
        answer a = {.len = 0};
        ask(j->which, "GET", j->which == 0 ? "/products/7?tab=x" : "/post.ppl?id=1", NULL, &a);
        if (a.status == 200) j->ok++;
    }
    return NULL;
}

typedef struct {
    int which;
    const char *method, *target;
    answer a;
    bool spent;
} alone_job;

static void *alone(void *p) {
    alone_job *j = p;
    ask(j->which, j->method, j->target, NULL, &j->a);
    j->spent = sites[j->which].panicked();
    return NULL;
}

int main(int argc, char **argv) {
    for (int i = 1; i < argc && nsites < 8; i++) {
        site *s = &sites[nsites];
        s->dl = dlopen(argv[i], RTLD_NOW | RTLD_LOCAL);
        if (!s->dl) {
            fprintf(stderr, "host: %s\n", dlerror());
            return 2;
        }
        s->abi = (uint32_t (*)(void))dlsym(s->dl, "ppl_site_abi");
        s->info = (const char *(*)(void))dlsym(s->dl, "ppl_site_info");
        s->init = (int32_t (*)(const ppl_host *))dlsym(s->dl, "ppl_site_init");
        s->handle = (void (*)(const ppl_req *, const ppl_resp *))dlsym(s->dl, "ppl_site_handle");
        s->shutdown = (void (*)(void))dlsym(s->dl, "ppl_site_shutdown");
        s->set_panic_hook = (bool (*)(void (*)(const char *, const char *, void *), void *))dlsym(s->dl, "ppl_site_set_panic_hook");
        s->panicked = (bool (*)(void))dlsym(s->dl, "ppl_site_panicked");
        if (!s->abi || !s->info || !s->init || !s->handle || !s->shutdown || !s->set_panic_hook || !s->panicked) {
            fprintf(stderr, "host: %s lacks an entry point\n", argv[i]);
            return 2;
        }
        if (s->abi() != PPL_SITE_ABI) {
            fprintf(stderr, "host: %s speaks boundary %u\n", argv[i], s->abi());
            return 2;
        }
        if (!s->set_panic_hook(on_panic, NULL)) printf("the panic hook of %s was not taken\n", argv[i]);
        ppl_host h = {.size = sizeof h, .log_fd = 2, .log_line = 4096};
        printf("init %d: %d\n", nsites, s->init(&h));
        nsites++;
    }
    fflush(stdout);
    char line[4096];
    while (fgets(line, sizeof line, stdin)) {
        line[strcspn(line, "\n")] = 0;
        if (line[0] == 0 || line[0] == '#') continue;
        if (strcmp(line, "info") == 0) {
            /* The build id and the memory manager differ from build to
             * build. */
            for (int i = 0; i < nsites; i++) {
                char info[8192];
                snprintf(info, sizeof info, "%s", sites[i].info());
                const char *keys[] = {"\"build\":\"", "\"memory\":\""};
                for (int k = 0; k < 2; k++) {
                    char *at = strstr(info, keys[k]);
                    char *end = at ? strchr(at + strlen(keys[k]), '"') : NULL;
                    if (at && end) {
                        char *v = at + strlen(keys[k]);
                        memmove(v + 1, end, strlen(end) + 1);
                        *v = '*';
                    }
                }
                printf("info %d: %s\n", i, info);
            }
            continue;
        }
        int which, n;
        if (sscanf(line, "threads %d %d", &which, &n) == 2) {
            pthread_t t[8];
            job jobs[8];
            for (int i = 0; i < 8; i++) {
                jobs[i] = (job){which, n, 0};
                pthread_create(&t[i], NULL, many, &jobs[i]);
            }
            int ok = 0;
            for (int i = 0; i < 8; i++) {
                pthread_join(t[i], NULL);
                ok += jobs[i].ok;
            }
            printf("== threads %d: %d of %d answered 200\n", which, ok, 8 * n);
            continue;
        }
        char method[32], target[2048];
        int used = 0;
        if (strncmp(line, "foreign", 7) == 0 || strncmp(line, "home", 4) == 0) {
            foreign = line[0] == 'f';
            continue;
        }
        if (sscanf(line, "form %d %2047s", &which, target) == 2 && which >= 0 && which < nsites) {
            form_type = "multipart/form-data; boundary=b";
            for (int i = 0; i < 2; i++) {
                answer a = {.len = 0};
                in_file = i == 1;
                ask(which, "POST", target, "--b\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\npen\r\n--b\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"p.txt\"\r\n\r\na photo\r\n--b--\r\n", &a);
                printf("== form %d %s%s\n%s", which, target, in_file ? " in a file" : "", a.out);
            }
            form_type = NULL;
            in_file = false;
            fflush(stdout);
            continue;
        }
        if (sscanf(line, "alone %d %31s %2047s", &which, method, target) == 3 && which >= 0 && which < nsites) {
            /* A request on a thread of its own, which a panic may spend. */
            alone_job j = {which, method, target, {.len = 0}, false};
            pthread_t t;
            pthread_create(&t, NULL, alone, &j);
            pthread_join(t, NULL);
            printf("== alone %d %s %s\n%s%s", which, method, target, j.a.out, j.spent ? "(that thread is spent)\n" : "");
            fflush(stdout);
            continue;
        }
        if (sscanf(line, "%d %31s %2047s %n", &which, method, target, &used) < 3 || which < 0 || which >= nsites) {
            printf("bad line: %s\n", line);
            continue;
        }
        const char *body = used > 0 && line[used] ? line + used : NULL;
        answer a = {.len = 0};
        ask(which, method, target, body, &a);
        printf("== %d %s %s\n%s", which, method, target, a.out);
        if (sites[which].panicked()) printf("(the thread is spent)\n");
        fflush(stdout);
    }
    for (int i = 0; i < nsites; i++) sites[i].shutdown();
    return 0;
}
