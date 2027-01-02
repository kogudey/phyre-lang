#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#include "counter.h"

struct counter { int n; };
static long long live;

int counter_open(int start, counter **out) {
    if (start < 0) { *out = NULL; return -1; }
    counter *c = malloc(sizeof *c);
    c->n = start;
    live++;
    *out = c;
    return 0;
}
int counter_add(counter *c, int k) { c->n += k; return c->n; }
int counter_get(const counter *c, int *value) { *value = c->n; return 0; }
void counter_free(counter *c) { if (c) { live--; free(c); } }
const char *counter_name(void) { return "counter v1"; }
int counter_sum(const char *s) { int t = 0; while (*s) t += (unsigned char)*s++; return t; }
long long counter_live(void) { return live; }
int counter_fill(char *buf, unsigned long size) { return snprintf(buf, size, "filled %d", 42); }
