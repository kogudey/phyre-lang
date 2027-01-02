/* Gives two libraries an allocator each, and checks that every block goes
 * back to the one it came from and that the blocks in use stay as many. */
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "libother.h"
#include "libwords.h"

typedef struct {
    long live, made, resized;
    size_t bytes, limit;
} heap;

typedef struct {
    heap *from;
    size_t size;
} head;

static void fail(const char *what) {
    fprintf(stderr, "%s\n", what);
    exit(1);
}

static head *head_of(heap *h, void *block) {
    if (!block) fail("a NULL block");
    if ((size_t)block % _Alignof(max_align_t) != 0) fail("a block that is not aligned");
    head *x = (head *)((char *)block - sizeof(max_align_t) * 1);
    if (x->from != h) fail("a block of another allocator");
    return x;
}

static void *heap_alloc(void *ctx, size_t size) {
    heap *h = ctx;
    head *x = malloc(sizeof(max_align_t) + size);
    if (!x) return NULL;
    x->from = h;
    x->size = size;
    __atomic_add_fetch(&h->live, 1, __ATOMIC_SEQ_CST);
    __atomic_add_fetch(&h->made, 1, __ATOMIC_SEQ_CST);
    __atomic_add_fetch(&h->bytes, size, __ATOMIC_SEQ_CST);
    return (char *)x + sizeof(max_align_t);
}

static void heap_free(void *ctx, void *block) {
    heap *h = ctx;
    head *x = head_of(h, block);
    __atomic_sub_fetch(&h->live, 1, __ATOMIC_SEQ_CST);
    __atomic_sub_fetch(&h->bytes, x->size, __ATOMIC_SEQ_CST);
    memset(x, 0xdd, sizeof(max_align_t) + x->size);
    free(x);
}

static void *heap_resize(void *ctx, void *block, size_t size) {
    heap *h = ctx;
    head *x = head_of(h, block);
    void *to = heap_alloc(ctx, size);
    if (!to) return NULL;
    memcpy(to, block, x->size < size ? x->size : size);
    heap_free(ctx, block);
    __atomic_add_fetch(&h->resized, 1, __ATOMIC_SEQ_CST);
    return to;
}

static void *calls(void *p) {
    for (int i = 0; i < 50; i++) *(long *)p += (long)words_run(40);
    return NULL;
}

int main(void) {
    _Static_assert(sizeof(head) <= sizeof(max_align_t), "the head fits");
    static heap one, two;
    /* Only some of the functions: refused. */
    if (words_set_allocator(heap_alloc, NULL, heap_free, &one)) fail("took two functions");
    /* The last one before the first call counts. */
    if (!words_set_allocator(heap_alloc, heap_resize, heap_free, &two)) fail("refused the first");
    if (!words_set_allocator(NULL, NULL, NULL, NULL)) fail("refused malloc");
    if (!words_set_allocator(heap_alloc, heap_resize, heap_free, &one)) fail("refused the second");
    if (!other_set_allocator(heap_alloc, heap_resize, heap_free, &two)) fail("refused the other");
    if (one.made != 0 || two.made != 0) fail("used before the first call");

    long first = (long)words_run(40);
    /* Too late now: nothing changes. */
    if (words_set_allocator(NULL, NULL, NULL, NULL)) fail("changed after the first call");

    pthread_t t[4];
    long sums[4] = {0};
    for (int i = 0; i < 4; i++)
        if (pthread_create(&t[i], NULL, calls, &sums[i]) != 0) fail("no thread");
    for (int i = 0; i < 4; i++) pthread_join(t[i], NULL);
    for (int i = 0; i < 4; i++)
        if (sums[i] != 50 * first) fail("a wrong result");

    long before = one.live;
    long kept = (long)words_keep(100);
    if (kept != 101) fail("a wrong number of words");
    if (one.live < before + 200) fail("what is kept is not in the allocator");
    if (two.made != 0) fail("the other library ran");
    if (other_run(40) != first) fail("another result");
    if (two.made == 0 || one.resized == 0) fail("an allocator was not used");
    /* 201 runs made about 100 blocks each; only the dead cycles of the last
     * ones may still be there. */
    if (one.made < 20000 || before > 5000) {
        fprintf(stderr, "made %ld, live %ld\n", one.made, before);
        return 1;
    }
    puts("ok");
    return 0;
}
