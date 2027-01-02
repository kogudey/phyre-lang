/* Calls `rings` of library.ppl from four threads that PPL did not start. */
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>

int64_t rings(int64_t n, int64_t seed);

static void *work(void *p) {
    int64_t *sum = p;
    for (int i = 0; i < 100; i++) *sum += rings(3000, 100000);
    return NULL;
}

int main(void) {
    pthread_t t[4];
    int64_t sums[4] = {0};
    for (int i = 0; i < 4; i++)
        if (pthread_create(&t[i], NULL, work, &sums[i]) != 0) return 2;
    for (int i = 0; i < 4; i++) pthread_join(t[i], NULL);
    for (int i = 0; i < 4; i++) printf("%lld\n", (long long)sums[i]);
    return 0;
}
