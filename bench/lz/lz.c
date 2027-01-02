/* The same as lz.ppl, in C. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

static __attribute__((noinline)) int64_t pack(const uint8_t *src, int64_t n, int32_t *head, int64_t *lit) {
    int64_t i = 0, size = 0;
    while (i + 4 < n) {
        uint32_t v = src[i] | (uint32_t)src[i + 1] << 8 | (uint32_t)src[i + 2] << 16 | (uint32_t)src[i + 3] << 24;
        uint32_t h = ((v ^ (v >> 15)) & 0xFFFFu) * 40503u;
        int64_t at = head[h & 32767], len = 0;
        head[h & 32767] = (int32_t)i;
        if (at > 0 && i - at < 32768)
            while (len < 258 && i + len < n && src[at + len] == src[i + len]) len++;
        if (len >= 4) {
            lit[len & 255]++;
            size += 3;
            i += len;
        } else {
            lit[src[i]]++;
            size++;
            i++;
        }
    }
    return size;
}

int main(void) {
    int64_t n = 8000000, best = INT64_MAX, size = 0;
    uint8_t *src = malloc((size_t)n);
    if (!src) return 1;
    uint32_t x = 12345;
    for (int64_t i = 0; i < n; i++) {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        if (i > 4096 && x % 8) src[i] = src[i - 1 - (x >> 8) % 3 - (int64_t)((x >> 20) & 1) * 1021];
        else src[i] = (uint8_t)((x >> 5) % 64 + 32);
    }
    for (int r = 0; r < 15; r++) {
        int32_t *head = calloc(32768, sizeof *head);
        int64_t *lit = calloc(256, sizeof *lit);
        struct timespec a, b;
        if (!head || !lit) return 1;
        clock_gettime(CLOCK_MONOTONIC, &a);
        size = pack(src, n, head, lit);
        clock_gettime(CLOCK_MONOTONIC, &b);
        int64_t took = (b.tv_sec - a.tv_sec) * 1000000 + (b.tv_nsec - a.tv_nsec) / 1000;
        if (took < best) best = took;
        free(head);
        free(lit);
    }
    free(src);
    printf("%lld %lld\n", (long long)size, (long long)best);
    return 0;
}
