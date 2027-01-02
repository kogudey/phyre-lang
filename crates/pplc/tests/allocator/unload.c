/* A thread that used the library ends after the library is gone. */
#include <dirent.h>
#include <dlfcn.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <unistd.h>

static int64_t (*run)(int64_t n);
static pthread_barrier_t ready;

static void *work(void *p) {
    *(int64_t *)p = run(10);
    pthread_barrier_wait(&ready);
    /* Here main takes the library away. */
    pthread_barrier_wait(&ready);
    return NULL;
}

/* How many threads this program has. */
static int threads(void) {
    int n = 0;
    DIR *d = opendir("/proc/self/task");
    if (!d) return -1;
    for (struct dirent *e; (e = readdir(d));) n += e->d_name[0] != '.';
    closedir(d);
    return n;
}

int main(int argc, char **argv) {
    void *lib = argc > 1 ? dlopen(argv[1], RTLD_NOW) : NULL;
    if (!lib) return 2;
    *(void **)&run = dlsym(lib, "words_run");
    if (!run) return 3;
    pthread_t t;
    int64_t sum = 0;
    pthread_barrier_init(&ready, NULL, 2);
    if (pthread_create(&t, NULL, work, &sum) != 0) return 4;
    pthread_barrier_wait(&ready);
    /* This one and `t`: a thread that the library left behind would run code
     * that is gone. One that was joined may still be listed for a moment. */
    for (int i = 0; threads() != 2; i++) {
        if (i == 1000) return 7;
        usleep(1000);
    }
    if (dlclose(lib) != 0) return 5;
    pthread_barrier_wait(&ready);
    pthread_join(t, NULL);
    puts(dlopen(argv[1], RTLD_NOW | RTLD_NOLOAD) ? "still loaded" : "gone");
    return sum > 0 ? 0 : 6;
}
