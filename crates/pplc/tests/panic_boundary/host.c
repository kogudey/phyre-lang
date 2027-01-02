/* Calls steps.ppl's library from four threads with a panic hook: the
 * threads whose calls panic stop calling, the others finish, and the
 * program goes on. */
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

int64_t steps(int64_t n);
int64_t ratio(int64_t a, int64_t b);
bool steps_set_panic_hook(void (*hook)(const char *message, const char *trace, void *ctx), void *ctx);
bool steps_panicked(void);

static pthread_mutex_t mu = PTHREAD_MUTEX_INITIALIZER;
static int hooked;
static char last[4][200];

static __thread int who = -1;

static void hook(const char *message, const char *trace, void *ctx) {
    pthread_mutex_lock(&mu);
    hooked += *(int *)ctx;
    if (who >= 0) snprintf(last[who], sizeof last[who], "%s|%s", message, strstr(trace, "steps.ppl:") ? "steps.ppl" : trace);
    pthread_mutex_unlock(&mu);
}

typedef struct {
    int id;
    int64_t sum;
    int calls;
    bool panicked;
    int64_t after;
} job;

static void *work(void *p) {
    job *j = p;
    who = j->id;
    for (int i = 0; i < 200; i++) {
        /* Thread 1 asks for 13 once; thread 3 divides by zero once. */
        int64_t n = j->id == 1 && i == 50 ? 13 : 100;
        int64_t r = j->id == 3 && i == 70 ? ratio(1, 0) : steps(n);
        j->calls++;
        if (steps_panicked()) {
            j->panicked = true;
            /* A later call returns at once. */
            j->after = steps(10);
            break;
        }
        j->sum += r;
    }
    return NULL;
}

int main(void) {
    int one = 1;
    if (!steps_set_panic_hook(hook, &one)) return 2;
    pthread_t t[4];
    job jobs[4];
    memset(jobs, 0, sizeof jobs);
    for (int i = 0; i < 4; i++) {
        jobs[i].id = i;
        if (pthread_create(&t[i], NULL, work, &jobs[i]) != 0) return 2;
    }
    for (int i = 0; i < 4; i++) pthread_join(t[i], NULL);
    for (int i = 0; i < 4; i++)
        printf("%d: %d calls, sum %lld, panicked %d, after %lld, %s\n", i, jobs[i].calls, (long long)jobs[i].sum, jobs[i].panicked, (long long)jobs[i].after, last[i]);
    printf("hooked %d\n", hooked);
    printf("set again: %d\n", steps_set_panic_hook(hook, &one));
    /* A thread that has not panicked still calls. */
    printf("main thread: %lld\n", (long long)steps(4));
    return 0;
}
