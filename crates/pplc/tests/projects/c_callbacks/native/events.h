#ifndef EVENTS_H
#define EVENTS_H

#include <stdint.h>

/* Calls f(0) … f(n - 1) and adds up the results. */
int32_t ev_each(int32_t n, int32_t (*f)(int32_t));
/* Remembers f, and calls it on each ev_fire. */
void ev_listen(void (*f)(int32_t));
void ev_fire(int32_t k);
/* Passes data through to f, as C libraries do with a "user data" pointer. */
int32_t ev_with(void *data, int32_t (*f)(void *));
/* Calls the PPL program's exported functions from C. */
int32_t ev_use_exports(int32_t x);

#endif
