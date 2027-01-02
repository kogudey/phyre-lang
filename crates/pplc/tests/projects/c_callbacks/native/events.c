#include <stdio.h>
#include <string.h>

#include "events.h"
#include "ppl_exports.h"

static void (*handler)(int32_t);

int32_t ev_each(int32_t n, int32_t (*f)(int32_t)) {
    int32_t sum = 0;
    for (int32_t i = 0; i < n; i++) {
        sum += f(i);
    }
    return sum;
}

void ev_listen(void (*f)(int32_t)) {
    handler = f;
}

void ev_fire(int32_t k) {
    if (handler) {
        handler(k);
    }
}

int32_t ev_with(void *data, int32_t (*f)(void *)) {
    return f(data);
}

int32_t ev_use_exports(int32_t x) {
    char word[] = "callback";
    printf("C sees %d letters\n", word_length(word));
    fflush(stdout);
    return squared(x) + 1;
}
