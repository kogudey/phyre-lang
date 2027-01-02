/* Uses a library, ends it and looks at what it still holds. With `late` it
 * calls the library once more after that. */
#include "libnotes.h"
#include <stdio.h>
#include <stdlib.h>

static long blocks;

static void *get(void *ctx, size_t size) {
    (void)ctx;
    blocks++;
    return malloc(size);
}

static void *resize(void *ctx, void *block, size_t size) {
    (void)ctx;
    if (!block) blocks++;
    return realloc(block, size);
}

static void give(void *ctx, void *block) {
    (void)ctx;
    if (block) blocks--;
    free(block);
}

int main(int argc, char **argv) {
    (void)argv;
    if (!notes_set_allocator(get, resize, give, NULL)) return 2;
    for (int i = 0; i < 2; i++) {
        long n = (long)use_it();
        printf("%ld\n", n);
        fflush(stdout);
    }
    puts("ending");
    fflush(stdout);
    notes_end();
    fflush(stdout);
    printf("%ld blocks left\n", blocks);
    if (argc > 1) use_it();
    return 0;
}
