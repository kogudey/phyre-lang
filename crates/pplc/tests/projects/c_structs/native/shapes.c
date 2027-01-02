#include "shapes.h"
#include <stddef.h>
#include <stdlib.h>

int shape_size(void) {
    return (int)sizeof(struct shape);
}

void shape_init(struct shape *s, int64_t id) {
    s->corner.x = 1;
    s->corner.y = 2;
    s->scale = 1.5;
    for (int i = 0; i < 4; i++) {
        s->tags[i] = (uint8_t)(10 + i);
    }
    s->filled = true;
    s->id = id;
}

void shape_move(struct shape *s, int32_t dx, int32_t dy) {
    s->corner.x += dx;
    s->corner.y += dy;
}

double shape_area(const struct shape *s, int32_t w, int32_t h) {
    return s->scale * w * h;
}

void points_shift(struct point *ps, int n, int32_t d) {
    for (int i = 0; i < n; i++) {
        ps[i].x += d;
        ps[i].y -= d;
    }
}

void fill_squares(int64_t *xs, int n) {
    for (int i = 0; i < n; i++) {
        xs[i] = (int64_t)i * i;
    }
}

void point_scale(struct point *p, int32_t k) {
    p->x *= k;
    p->y *= k;
}

/* C's own answers, to compare with PPL's `c_size`, `c_align` and `c_offset`. */
int64_t layout_of(int which) {
    switch (which) {
    case 0: return (int64_t)sizeof(struct shape);
    case 1: return (int64_t)_Alignof(struct shape);
    case 2: return (int64_t)offsetof(struct shape, scale);
    case 3: return (int64_t)offsetof(struct shape, tags[2]);
    case 4: return (int64_t)offsetof(struct shape, id);
    case 5: return (int64_t)sizeof(struct poly);
    case 6: return (int64_t)offsetof(struct poly, pts[2].y);
    default: return (int64_t)offsetof(struct poly, flags[1]);
    }
}

void poly_fill(struct poly *p, int32_t n) {
    p->count = n;
    for (int i = 0; i < n && i < 3; i++) {
        p->pts[i].x = i;
        p->pts[i].y = i * 10;
        p->flags[i] = (uint8_t)(i + 1);
    }
}

/* A C-owned array of structs, for reading and writing them whole. */
struct point *points_make(int n) {
    struct point *ps = malloc(sizeof(struct point) * (size_t)n);
    for (int i = 0; i < n; i++) {
        ps[i].x = i + 1;
        ps[i].y = (i + 1) * 100;
    }
    return ps;
}

int64_t points_sum(const struct point *ps, int n) {
    int64_t t = 0;
    for (int i = 0; i < n; i++) {
        t += ps[i].x + ps[i].y;
    }
    return t;
}

void points_free(struct point *ps) {
    free(ps);
}
