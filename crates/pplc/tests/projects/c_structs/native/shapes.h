#include <stdint.h>
#include <stdbool.h>

struct point {
    int32_t x;
    int32_t y;
};

struct shape {
    struct point corner;
    double scale;
    uint8_t tags[4];
    bool filled;
    int64_t id;
};

struct poly {
    int32_t count;
    struct point pts[3];
    uint8_t flags[3];
};

int shape_size(void);
int64_t layout_of(int which);
void poly_fill(struct poly *p, int32_t n);
void shape_init(struct shape *s, int64_t id);
void shape_move(struct shape *s, int32_t dx, int32_t dy);
double shape_area(const struct shape *s, int32_t w, int32_t h);
void points_shift(struct point *ps, int n, int32_t d);
void point_scale(struct point *p, int32_t k);
struct point *points_make(int n);
int64_t points_sum(const struct point *ps, int n);
void points_free(struct point *ps);
void fill_squares(int64_t *xs, int n);
