/* A C program that uses the PPL library. */
#include <stdio.h>
#include <pthread.h>

#include "libgreet.h"

static void *worker(void *arg) {
    (void)arg;
    return (void *)(long)twice(100);
}

int main(void) {
    printf("%d\n", twice(21));
    printf("%.2f\n", average(1.0, 2.0));
    printf("%d %d\n", is_even(10), is_even(7));
    say_hello();
    fflush(stdout);
    printf("%d vowels\n", vowels("education"));
    pthread_t t;
    void *r;
    pthread_create(&t, NULL, worker, NULL);
    pthread_join(t, &r);
    printf("from a thread: %ld\n", (long)r);
    return 0;
}
