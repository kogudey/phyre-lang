/* What std.ui paints beside boxes, text and lines: shapes with round edges and
   gradients, and groups, which are painted apart and then put into the picture
   turned, clipped, blended or through filters. A part of ui_sys.c.

   std.ui.draw says both as text: letters for what comes, each with its
   numbers after it. Places are CSS pixels.

   A path:  M x y  L x y  C x1 y1 x2 y2 x y  Z
            R x y w h                         a rectangle
            E x y w h  8 radii                one with round corners
   A shape: e                                 where two parts overlap is a hole
            n                                 edges go to whole pixels
            b sigma                           with a soft edge
            s color                           what fills it: a color,
            l x0 y0 x1 y1 repeats n (at color)…       a gradient along a line,
            r cx cy rx ry repeats n (at color)…       from a middle outwards,
            c cx cy degrees repeats n (at color)…     or around it
            | path
   A group: T a b c d e f                     moves and turns
            Q x y w h  16 numbers             the same in space: of the box
            O part                            how much of it is seen
            B number                          how it blends, see BLENDS
            A                                 by itself, whatever is behind
            P e|z path ;                      only inside this
            K l|a|o                           it is the mask of what is around:
                                              by light, or by how full or
                                              empty it is
            F filters ;                       see `filter_layer`
            G filters ;                       the same for what is behind it
            W x y w h  sx sy  X Y W H         one tile of a pattern in X Y W H
*/

typedef struct { double x, y; } pt;

typedef struct {
    pt *p;     /* the corners of all parts */
    int n, cap;
    int *ends; /* where each part ends */
    int parts, parts_cap;
} path;

static void path_free(path *a) {
    free(a->p);
    free(a->ends);
    memset(a, 0, sizeof *a);
}

/* The farthest place of a corner, in pixels: beyond it a path is cut off. */
static inline double in_reach(double v) { return v > -1e8 ? (v < 1e8 ? v : 1e8) : (v != v ? 0 : -1e8); }

static void path_add(path *a, double x, double y) {
    if (a->n == a->cap) {
        int cap = a->cap ? a->cap * 2 : 64;
        pt *p = realloc(a->p, (size_t)cap * sizeof(pt));
        if (!p) return;
        a->p = p;
        a->cap = cap;
    }
    a->p[a->n++] = (pt){ in_reach(x), in_reach(y) };
}

static void path_end(path *a) {
    int from = a->parts ? a->ends[a->parts - 1] : 0;
    if (a->n - from < 2) {
        a->n = from;
        return;
    }
    if (a->parts == a->parts_cap) {
        int cap = a->parts_cap ? a->parts_cap * 2 : 16;
        int *e = realloc(a->ends, (size_t)cap * sizeof(int));
        if (!e) return;
        a->ends = e;
        a->parts_cap = cap;
    }
    a->ends[a->parts++] = a->n;
}

/* Reading. */
static void blanks(const char **s) { while (**s == ' ' || **s == ',') (*s)++; }

static double number_of(const char **s) {
    blanks(s);
    const char *p = *s;
    int minus = *p == '-';
    if (minus) p++;
    double v = 0;
    while (*p >= '0' && *p <= '9') v = v * 10 + (*p++ - '0');
    if (*p == '.') {
        double k = 0.1;
        p++;
        while (*p >= '0' && *p <= '9') { v += (*p++ - '0') * k; k /= 10; }
    }
    if (*p == 'e' && (p[1] == '-' || p[1] == '+' || (p[1] >= '0' && p[1] <= '9'))) {
        char *end;
        v = strtod(*s, &end);
        *s = end;
        return v;
    }
    if (p == *s + minus) { if (*p) p++; }
    *s = p;
    return minus ? -v : v;
}

static inline pt moved(const double m[6], double x, double y) {
    return (pt){ m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5] };
}

static void matrix_mul(double out[6], const double a[6], const double b[6]) {
    double r[6] = {
        a[0] * b[0] + a[2] * b[1], a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3], a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4], a[1] * b[4] + a[3] * b[5] + a[5],
    };
    memcpy(out, r, sizeof r);
}

static bool matrix_inv(double out[6], const double m[6]) {
    double d = m[0] * m[3] - m[1] * m[2];
    if (fabs(d) < 1e-12) return false;
    double r[6] = { m[3] / d, -m[1] / d, -m[2] / d, m[0] / d, 0, 0 };
    r[4] = -(r[0] * m[4] + r[2] * m[5]);
    r[5] = -(r[1] * m[4] + r[3] * m[5]);
    memcpy(out, r, sizeof r);
    return true;
}

static void curve(path *a, pt p0, pt p1, pt p2, pt p3) {
    double far = fabs(p1.x - p0.x) + fabs(p1.y - p0.y) + fabs(p2.x - p1.x) + fabs(p2.y - p1.y) + fabs(p3.x - p2.x) + fabs(p3.y - p2.y);
    int n = ceil_int(sqrt(in_reach(far)) * 1.6) + 2;
    if (n > 200) n = 200;
    for (int i = 1; i <= n; i++) {
        double t = (double)i / n, u = 1 - t;
        double a0 = u * u * u, a1 = 3 * u * u * t, a2 = 3 * u * t * t, a3 = t * t * t;
        path_add(a, a0 * p0.x + a1 * p1.x + a2 * p2.x + a3 * p3.x, a0 * p0.y + a1 * p1.y + a2 * p2.y + a3 * p3.y);
    }
}

#define KAPPA 0.5522847498307936

/* To the nearest whole pixel. What is half way but for the last digits goes up too, so
   that it is the same in a part of the window, whose layer begins elsewhere. */
static double snapped(double v) { return floor(v + 0.5 + 1e-6); }

/* A rounded rectangle; radii are x and y of each corner from the top left one
   on, clockwise. With `snap` its sides go to whole pixels. */
static void round_box(path *a, const double m[6], double x, double y, double w, double h, const double *r, bool snap) {
    double x1 = x + w, y1 = y + h;
    double k[6];
    memcpy(k, m, sizeof k);
    if (snap && m[1] == 0 && m[2] == 0) {
        double ax = snapped(m[0] * x + m[4]), bx = snapped(m[0] * x1 + m[4]);
        double ay = snapped(m[3] * y + m[5]), by = snapped(m[3] * y1 + m[5]);
        x = ax; x1 = bx; y = ay; y1 = by;
        double kx = fabs(m[0]), ky = fabs(m[3]);
        static double q[8];
        if (r) {
            for (int i = 0; i < 8; i++) q[i] = r[i] * (i % 2 ? ky : kx);
            r = q;
        }
        k[0] = k[3] = 1;
        k[4] = k[5] = 0;
    }
    bool round = false;
    if (r) for (int i = 0; i < 8; i++) round |= r[i] > 0;
#define AT(px, py) moved(k, px, py)
#define TO(px, py) do { pt q_ = AT(px, py); path_add(a, q_.x, q_.y); } while (0)
    if (!round) {
        TO(x, y); TO(x1, y); TO(x1, y1); TO(x, y1);
        path_end(a);
        return;
    }
    TO(x + r[0], y);
    TO(x1 - r[2], y);
    if (r[2] > 0 && r[3] > 0) curve(a, AT(x1 - r[2], y), AT(x1 - r[2] * (1 - KAPPA), y), AT(x1, y + r[3] * (1 - KAPPA)), AT(x1, y + r[3]));
    else { TO(x1, y); }
    TO(x1, y1 - r[5]);
    if (r[4] > 0 && r[5] > 0) curve(a, AT(x1, y1 - r[5]), AT(x1, y1 - r[5] * (1 - KAPPA)), AT(x1 - r[4] * (1 - KAPPA), y1), AT(x1 - r[4], y1));
    else { TO(x1, y1); }
    TO(x + r[6], y1);
    if (r[6] > 0 && r[7] > 0) curve(a, AT(x + r[6], y1), AT(x + r[6] * (1 - KAPPA), y1), AT(x, y1 - r[7] * (1 - KAPPA)), AT(x, y1 - r[7]));
    else { TO(x, y1); }
    TO(x, y + r[1]);
    if (r[0] > 0 && r[1] > 0) curve(a, AT(x, y + r[1]), AT(x, y + r[1] * (1 - KAPPA)), AT(x + r[0] * (1 - KAPPA), y), AT(x + r[0], y));
    else { TO(x, y); }
    path_end(a);
#undef AT
#undef TO
}

/* Reads a path up to `;` or the end. */
static path path_read(const char **s, const double m[6], bool snap) {
    path a = { 0 };
    pt at = { 0, 0 };
    while (**s && **s != ';') {
        char c = *(*s)++;
        if (c == 'M' || c == 'L') {
            if (c == 'M') path_end(&a);
            double x = number_of(s), y = number_of(s);
            at = moved(m, x, y);
            path_add(&a, at.x, at.y);
        } else if (c == 'C') {
            double v[6];
            for (int i = 0; i < 6; i++) v[i] = number_of(s);
            pt p1 = moved(m, v[0], v[1]), p2 = moved(m, v[2], v[3]), p3 = moved(m, v[4], v[5]);
            curve(&a, at, p1, p2, p3);
            at = p3;
        } else if (c == 'Z') {
            int from = a.parts ? a.ends[a.parts - 1] : 0;
            if (a.n > from) at = a.p[from];
            path_end(&a);
        } else if (c == 'R' || c == 'E') {
            path_end(&a);
            double v[4], r[8];
            for (int i = 0; i < 4; i++) v[i] = number_of(s);
            if (c == 'E') for (int i = 0; i < 8; i++) r[i] = number_of(s);
            round_box(&a, m, v[0], v[1], v[2], v[3], c == 'E' ? r : NULL, snap);
        }
    }
    path_end(&a);
    return a;
}

/* How much of each pixel in a rectangle a path covers, 0 to 255. */
typedef struct {
    ui_rect r;
    uint8_t *a;
} cover;

typedef struct { double x0, y0, x1, y1; int way; } edge;
typedef struct { double x; int way; } cross;

static int edge_order(const void *a, const void *b) {
    double d = ((const edge *)a)->y0 - ((const edge *)b)->y0;
    return d < 0 ? -1 : d > 0;
}

static ui_rect rect_both(ui_rect a, ui_rect b) {
    ui_rect r = { a.x0 > b.x0 ? a.x0 : b.x0, a.y0 > b.y0 ? a.y0 : b.y0, a.x1 < b.x1 ? a.x1 : b.x1, a.y1 < b.y1 ? a.y1 : b.y1 };
    if (r.x1 < r.x0) r.x1 = r.x0;
    if (r.y1 < r.y0) r.y1 = r.y0;
    return r;
}

static ui_rect path_bounds(const path *a) {
    if (a->n == 0) return (ui_rect){ 0, 0, 0, 0 };
    double x0 = 1e9, y0 = 1e9, x1 = -1e9, y1 = -1e9;
    for (int i = 0; i < a->n; i++) {
        pt p = a->p[i];
        if (p.x < x0) x0 = p.x;
        if (p.x > x1) x1 = p.x;
        if (p.y < y0) y0 = p.y;
        if (p.y > y1) y1 = p.y;
    }
    double lim = 1e8;
    x0 = x0 < -lim ? -lim : x0; y0 = y0 < -lim ? -lim : y0; x1 = x1 > lim ? lim : x1; y1 = y1 > lim ? lim : y1;
    if (!(x1 >= x0) || !(y1 >= y0)) return (ui_rect){ 0, 0, 0, 0 };
    return (ui_rect){ floor_int(x0), floor_int(y0), ceil_int(x1), ceil_int(y1) };
}

#define STEPS 16

static cover path_cover(const path *a, ui_rect clip, bool even) {
    cover out = { rect_both(path_bounds(a), clip), NULL };
    ui_rect r = out.r;
    int w = r.x1 - r.x0, h = r.y1 - r.y0;
    if (w <= 0 || h <= 0 || a->n == 0) return out;
    edge *e = malloc((size_t)a->n * sizeof(edge));
    cross *x = malloc((size_t)(a->n + 1) * sizeof(cross));
    float *row = malloc((size_t)(w + 2) * sizeof(float));
    out.a = calloc((size_t)w * h, 1);
    if (!e || !x || !row || !out.a) {
        free(e); free(x); free(row); free(out.a);
        out.a = NULL;
        return out;
    }
    int n = 0;
    for (int k = 0, from = 0; k < a->parts; from = a->ends[k++]) {
        int count = a->ends[k] - from;
        for (int i = 0; i < count; i++) {
            pt p = a->p[from + i], q = a->p[from + (i + 1) % count];
            if (p.y == q.y) continue;
            edge s = p.y < q.y ? (edge){ p.x, p.y, q.x, q.y, 1 } : (edge){ q.x, q.y, p.x, p.y, -1 };
            if (s.y1 <= r.y0 || s.y0 >= r.y1) continue;
            e[n++] = s;
        }
    }
    qsort(e, (size_t)n, sizeof(edge), edge_order);
    int first = 0;
    /* Where the last row was crossed, when nothing changed in it, and what it
       was then: most rows of a box are as the one before. */
    cross *was = malloc((size_t)(n + 1) * sizeof(cross));
    const edge **in = malloc((size_t)(n + 1) * 2 * sizeof *in), **aside = in + n + 1;
    int here = 0;
    if (!in) n = 0;
    int was_m = -1;
    memset(row, 0, (size_t)(w + 2) * sizeof(float));
    for (int py = 0; py < h; py++) {
        /* Where in it something changes, from the first pixel to the last. */
        int lo = w + 2, hi = -1;
        bool any = false;
        double top = r.y0 + py;
        /* Those that are in this row, as they were crossed last. */
        int left = 0;
        for (int i = 0; i < here; i++) if (in[i]->y1 > top) in[left++] = in[i];
        here = left;
        for (; first < n && e[first].y0 < top + 1; first++) if (e[first].y1 > top) in[here++] = &e[first];
        /* When nothing changes in this row one step says it all. */
        int steps = 1;
        for (int i = 0; i < here; i++) {
            if (in[i]->x0 != in[i]->x1 || in[i]->y0 > top || in[i]->y1 < top + 1) { steps = STEPS; break; }
        }
        bool again = false;
        for (int t = 0; t < steps; t++) {
            double y = top + (t + 0.5) / steps;
            int m = 0, out = 0;
            for (int i = 0; i < here; i++) {
                const edge *q = in[i];
                if (q->y0 > y || q->y1 <= y) {
                    aside[out++] = q;
                    continue;
                }
                double cx = q->x0 + (q->x1 - q->x0) * (y - q->y0) / (q->y1 - q->y0) - r.x0;
                int k = m++;
                while (k > 0 && x[k - 1].x > cx) { x[k] = x[k - 1]; in[k] = in[k - 1]; k--; }
                x[k] = (cross){ cx, q->way };
                in[k] = q;
            }
            /* In this order they are nearly sorted the next time. */
            memcpy(in + m, aside, (size_t)out * sizeof *in);
            if (steps == 1 && was) {
                again = m == was_m;
                for (int i = 0; again && i < m; i++) again = x[i].x == was[i].x && x[i].way == was[i].way;
                if (again) break;
                memcpy(was, x, (size_t)m * sizeof(cross));
                was_m = m;
            }
            int wind = 0;
            for (int i = 0; i + 1 < m; i++) {
                wind += x[i].way;
                if (even ? (i % 2 == 1) : wind == 0) continue;
                double x0 = x[i].x, x1 = x[i + 1].x;
                x0 = x0 < 0 ? 0 : x0;
                x1 = x1 > w ? w : x1;
                if (x1 <= x0) continue;
                any = true;
                int i0 = (int)x0, i1 = (int)x1;
                if (i0 < lo) lo = i0;
                if (i1 + 1 > hi) hi = i1 + 1;
                /* `row` has the changes from one pixel to the next. */
                if (i0 == i1) {
                    double part = x1 - x0;
                    row[i0] += (float)part;
                    row[i0 + 1] -= (float)part;
                } else {
                    double part = i0 + 1 - x0;
                    row[i0] += (float)part;
                    row[i0 + 1] += (float)(1 - part);
                    double last = x1 - i1;
                    row[i1] -= (float)(1 - last);
                    row[i1 + 1] -= (float)last;
                }
            }
        }
        uint8_t *to = out.a + (size_t)py * w;
        if (again) {
            memcpy(to, to - w, (size_t)w);
            continue;
        }
        if (steps != 1) was_m = -1;
        if (!any) continue;
        float sum = 0;
        float k = 255.0f / (float)steps;
        for (int px = lo; px < w && px <= hi; px++) {
            sum += row[px];
            float v = sum * k + 0.5f;
            uint8_t c = v <= 0 ? 0 : (v >= 255 ? 255 : (uint8_t)v);
            to[px] = c;
            /* Up to the next change it stays so. */
            int end = px + 1;
            while (end + 1 < w && end + 1 <= hi && row[end] == 0 && row[end + 1] == 0) end += 2;
            if (end > px + 1) {
                memset(to + px + 1, c, (size_t)(end - px - 1));
                px = end - 1;
            }
        }
        memset(row + lo, 0, (size_t)(hi - lo + 1) * sizeof(float));
    }
    free(e);
    free(x);
    free(row);
    free(was);
    free(in);
    return out;
}

/* ---- soft edges: three passes of a mean, as SVG has it ---- */

/* The softest edge, in pixels: what Skia has too, so that the mean is of at most a
   thousand pixels, as in WebKit and Firefox. */
#define MOST_BLUR 532
static inline double blur_of(double sigma) { return sigma > 0 ? (sigma < MOST_BLUR ? sigma : MOST_BLUR) : 0; }

static int blur_width(double sigma) { return floor_int(sigma * 3 * sqrt(2 * 3.14159265358979) / 4 + 0.5); }

/* How many lines beside one another are made soft at once: they are together in the
   cache, and each gets the same as by itself. */
#define BLUR_LINES 8

/* One pass over `n` values of `lines` lines, of width d; `off` moves an even one to a
   side. */
static inline __attribute__((always_inline)) void blur_pass(const float *restrict from, float *restrict to, int n, int d, int off, int lines) {
    int half = d / 2;
    int lo = d % 2 ? -half : -half + off, hi = lo + d; /* from lo up to hi */
    double sum[BLUR_LINES] = { 0 };
    for (int i = lo < 0 ? 0 : lo; i < hi && i < n; i++) for (int l = 0; l < lines; l++) sum[l] += from[(size_t)i * lines + l];
    for (int i = 0; i < n; i++) {
        for (int l = 0; l < lines; l++) to[(size_t)i * lines + l] = (float)(sum[l] / d);
        int out = i + lo, in = i + hi;
        if (out >= 0 && out < n) for (int l = 0; l < lines; l++) sum[l] -= from[(size_t)out * lines + l];
        if (in >= 0 && in < n) for (int l = 0; l < lines; l++) sum[l] += from[(size_t)in * lines + l];
    }
}

static inline __attribute__((always_inline)) void blur_some(float *v, float *tmp, int n, size_t step, double sigma, int lines) {
    int d = blur_width(sigma);
    float *a = tmp, *b = tmp + (size_t)n * lines;
    for (int i = 0; i < n; i++) for (int l = 0; l < lines; l++) a[(size_t)i * lines + l] = v[(size_t)i * step + l];
    if (d < 2) {
        if (sigma < 0.05) return;
        /* Too little for a mean of whole pixels: the bell itself. */
        double k1 = exp(-0.5 / (sigma * sigma)), k2 = exp(-2 / (sigma * sigma)), sum = 1 + 2 * k1 + 2 * k2;
        for (int i = 0; i < n; i++) {
            for (int l = 0; l < lines; l++) {
                const float *at = a + (size_t)i * lines + l;
                double s = at[0];
                if (i > 0) s += k1 * at[-lines];
                if (i + 1 < n) s += k1 * at[lines];
                if (i > 1) s += k2 * at[-2 * lines];
                if (i + 2 < n) s += k2 * at[2 * lines];
                b[(size_t)i * lines + l] = (float)(s / sum);
            }
        }
    } else if (d % 2) {
        blur_pass(a, b, n, d, 0, lines);
        blur_pass(b, a, n, d, 0, lines);
        blur_pass(a, b, n, d, 0, lines);
    } else {
        blur_pass(a, b, n, d, 0, lines);
        blur_pass(b, a, n, d, 1, lines);
        blur_pass(a, b, n, d + 1, 0, lines);
    }
    for (int i = 0; i < n; i++) for (int l = 0; l < lines; l++) v[(size_t)i * step + l] = b[(size_t)i * lines + l];
}

/* `n` values that are `step` apart, of 8, 4 or 1 lines; `tmp` has room for two times
   that. */
static void blur_lines(float *v, float *tmp, int n, size_t step, double sigma, int lines) {
    if (lines == 8) blur_some(v, tmp, n, step, sigma, 8);
    else if (lines == 4) blur_some(v, tmp, n, step, sigma, 4);
    else for (int l = 0; l < lines; l++) blur_some(v + l, tmp, n, step, sigma, 1);
}

static void blur_planes(float *v, int w, int h, int planes, double sx, double sy, bool shared);

/* A very soft one from the means of `k` by `k` pixels: nothing small is left in it. */
static bool blur_coarse(float *v, int w, int h, int planes, double sigma, bool shared) {
    int k = (int)(sigma / 32), sw = (w + k - 1) / k, sh = (h + k - 1) / k;
    size_t line = (size_t)sw * planes;
    float *s = calloc(line * (size_t)sh, sizeof(float));
    if (!s) return false;
    for (int y = 0; y < h; y++) {
        const float *from = v + (size_t)y * w * planes;
        float *to = s + (size_t)(y / k) * line;
        for (int x = 0; x < w; x++) for (int p = 0; p < planes; p++) to[x / k * planes + p] += from[(size_t)x * planes + p];
    }
    for (size_t i = 0; i < line * (size_t)sh; i++) s[i] /= (float)(k * k);
    blur_planes(s, sw, sh, planes, sigma / k, sigma / k, shared);
    for (int y = 0; y < h; y++) {
        double at = (y + 0.5) / k - 0.5;
        int y0 = at < 0 ? 0 : (int)at, y1 = y0 + 1 < sh ? y0 + 1 : y0;
        float ty = (float)(at < 0 ? 0 : at - y0);
        const float *a = s + (size_t)y0 * line, *b = s + (size_t)y1 * line;
        float *to = v + (size_t)y * w * planes;
        for (int x = 0; x < w; x++) {
            double u = (x + 0.5) / k - 0.5;
            int x0 = u < 0 ? 0 : (int)u, x1 = x0 + 1 < sw ? x0 + 1 : x0;
            float tx = (float)(u < 0 ? 0 : u - x0);
            for (int p = 0; p < planes; p++) {
                float up = a[x0 * planes + p] * (1 - tx) + a[x1 * planes + p] * tx;
                float down = b[x0 * planes + p] * (1 - tx) + b[x1 * planes + p] * tx;
                to[(size_t)x * planes + p] = up * (1 - ty) + down * ty;
            }
        }
    }
    free(s);
    return true;
}

typedef struct {
    float *v;
    int w, h, planes;
    double sx, sy;
    unsigned char *same; /* which columns are as the one before */
    pthread_mutex_t lock;
} blur_args;

/* Each line. One that is the same as the one before looks the same after it: most of
   them do in a box, whatever its corners are. */
static void blur_rows(const blur_args *a, int y0, int y1, float *tmp) {
    size_t wide = (size_t)a->w * a->planes;
    float *last = malloc(wide * sizeof(float));
    for (int y = y0; y < y1; y++) {
        float *row = a->v + y * wide;
        if (last && y > y0 && memcmp(row, last, wide * sizeof(float)) == 0) {
            memcpy(row, row - wide, wide * sizeof(float));
            continue;
        }
        if (last) memcpy(last, row, wide * sizeof(float));
        blur_lines(row, tmp, a->w, (size_t)a->planes, a->sx, a->planes);
    }
    free(last);
}

/* Which of the columns are the same as the one before in these lines. */
static void blur_look(const blur_args *a, int y0, int y1, unsigned char *same) {
    size_t wide = (size_t)a->w * a->planes, planes = (size_t)a->planes;
    memset(same, 0, planes);
    memset(same + planes, 1, wide - planes);
    for (int y = y0; y < y1; y++) {
        const float *row = a->v + y * wide;
        for (size_t x = planes; x < wide; x++) same[x] &= row[x] == row[x - planes];
    }
}

static void blur_columns(const blur_args *a, int from, int to, float *tmp) {
    size_t wide = (size_t)a->w * a->planes;
    for (int x = from; x < to; x += BLUR_LINES) {
        int n = to - x < BLUR_LINES ? to - x : BLUR_LINES;
        bool any = false;
        for (int l = 0; l < n; l++) any = any || !a->same[x + l];
        if (any) blur_lines(a->v + x, tmp, a->h, wide, a->sy, n);
    }
}

static void blur_copies(const blur_args *a, int y0, int y1) {
    size_t wide = (size_t)a->w * a->planes, planes = (size_t)a->planes;
    for (int y = y0; y < y1; y++) {
        float *row = a->v + y * wide;
        for (size_t x = planes; x < wide; x++) if (a->same[x]) row[x] = row[x - planes];
    }
}

static float *blur_room(const blur_args *a) {
    size_t most = (size_t)(a->w * a->planes > a->h * BLUR_LINES ? a->w * a->planes : a->h * BLUR_LINES);
    return malloc(most * 2 * sizeof(float));
}

/* The same four steps, a part for each painter. */
#define BLUR_PART 32
static bool blur_part(int *from, int *to, int end) {
    *from = __atomic_fetch_add(&painters.next, 1, __ATOMIC_RELAXED) * BLUR_PART;
    *to = *from + BLUR_PART < end ? *from + BLUR_PART : end;
    return *from < end;
}

static void work_blur_rows(void) {
    const blur_args *a = painters.with;
    float *tmp = blur_room(a);
    for (int y0, y1; blur_part(&y0, &y1, a->h);) if (tmp) blur_rows(a, y0, y1, tmp);
    free(tmp);
}

static void work_blur_look(void) {
    blur_args *a = (blur_args *)(uintptr_t)painters.with;
    size_t wide = (size_t)a->w * a->planes;
    unsigned char *same = malloc(wide);
    for (int y0, y1; blur_part(&y0, &y1, a->h);) {
        if (same) blur_look(a, y0, y1, same);
        pthread_mutex_lock(&a->lock);
        for (size_t x = 0; x < wide; x++) a->same[x] &= same ? same[x] : 0;
        pthread_mutex_unlock(&a->lock);
    }
    free(same);
}

static void work_blur_columns(void) {
    const blur_args *a = painters.with;
    float *tmp = blur_room(a);
    for (int x0, x1; blur_part(&x0, &x1, a->w * a->planes);) if (tmp) blur_columns(a, x0, x1, tmp);
    free(tmp);
}

static void work_blur_copies(void) {
    const blur_args *a = painters.with;
    for (int y0, y1; blur_part(&y0, &y1, a->h);) blur_copies(a, y0, y1);
}

/* `planes` values for each pixel, w by h. `shared`: the painters may help, as they have
   nothing else to do. */
static void blur_planes(float *v, int w, int h, int planes, double sx, double sy, bool shared) {
    if (w < 1 || h < 1) return;
    if (sx >= 96 && sx == sy && blur_coarse(v, w, h, planes, sx, shared)) return;
    size_t wide = (size_t)w * planes;
    blur_args a = { .v = v, .w = w, .h = h, .planes = planes, .sx = sx, .sy = sy, .same = malloc(wide), .lock = PTHREAD_MUTEX_INITIALIZER };
    float *tmp = blur_room(&a);
    double pixels = (double)w * h * planes * 2;
    shared = shared && painters.threads > 0 && pixels >= WORTH_SHARING;
    if (!tmp || !a.same) {
        free(tmp);
        free(a.same);
        return;
    }
    memset(a.same, 1, wide);
    if (shared) {
        painters.with = &a;
        if (sx > 0) together(work_blur_rows, 0, pixels);
        if (sy > 0) {
            together(work_blur_look, 0, pixels);
            together(work_blur_columns, 0, pixels);
            together(work_blur_copies, 0, pixels);
        }
    } else {
        if (sx > 0) blur_rows(&a, 0, h, tmp);
        if (sy > 0) {
            blur_look(&a, 0, h, a.same);
            blur_columns(&a, 0, (int)wide, tmp);
            blur_copies(&a, 0, h);
        }
    }
    free(tmp);
    free(a.same);
}

/* The same as long as there is some of what may be made soft in one picture. */
static void blur_all(float *v, int w, int h, int planes, double sx, double sy) {
    if (w < 1 || h < 1 || soft_left <= 0) return;
    soft_left -= (double)w * h * planes;
    double from = painters.threads < 0 ? now_ms() : 0;
    blur_planes(v, w, h, planes, sx, sy, true);
    if (from > 0) alone_ms += now_ms() - from;
}

/* ---- what fills a shape ---- */

typedef struct { double at; pm c; } color_stop;

typedef struct {
    char kind;       /* s, l, r, c */
    pm c;
    double v[4];
    bool repeats;
    int n;
    color_stop *stops;
    double inv[6];   /* from the window to where the gradient is */
} fill;

static pm stop_at(const fill *f, double t) {
    const color_stop *s = f->stops;
    int n = f->n;
    double a = s[0].at, z = s[n - 1].at;
    if (f->repeats && z - a > 1e-9) {
        t = a + fmod(t - a, z - a);
        if (t < a) t += z - a;
    }
    if (!(t >= a)) return s[0].c;
    if (t == a) {
        int i = 0;
        while (i + 1 < n && s[i + 1].at <= t) i++;
        return s[i].c;
    }
    if (t >= z) return s[n - 1].c;
    int lo = 0, hi = n - 1;
    while (hi - lo > 1) {
        int mid = (lo + hi) / 2;
        if (s[mid].at <= t) lo = mid;
        else hi = mid;
    }
    double d = s[hi].at - s[lo].at;
    return d <= 0 ? s[hi].c : mix(s[lo].c, s[hi].c, (t - s[lo].at) / d);
}

static pm fill_at(const fill *f, double px, double py) {
    if (f->kind == 's') return f->c;
    pt p = moved(f->inv, px, py);
    double t = 0;
    if (f->kind == 'l') {
        double dx = f->v[2] - f->v[0], dy = f->v[3] - f->v[1], l = dx * dx + dy * dy;
        t = l > 0 ? ((p.x - f->v[0]) * dx + (p.y - f->v[1]) * dy) / l : 1;
    } else if (f->kind == 'r') {
        double dx = f->v[2] > 0 ? (p.x - f->v[0]) / f->v[2] : 1e9, dy = f->v[3] > 0 ? (p.y - f->v[1]) / f->v[3] : 1e9;
        t = sqrt(dx * dx + dy * dy);
    } else {
        double deg = atan2(p.x - f->v[0], f->v[1] - p.y) * 180 / 3.14159265358979323846 - f->v[2];
        deg = fmod(deg, 360);
        t = (deg < 0 ? deg + 360 : deg) / 360;
    }
    return stop_at(f, t);
}

/* A run of pixels that is all inside of a shape with a linear gradient of colors that
   nothing shows through: the same as `fill_at` and `blend` for each, only sooner. */
static void shade_run(uint32_t *to, int x0, int n, int y, const fill *f) {
    const double *m = f->inv;
    double dx = f->v[2] - f->v[0], dy = f->v[3] - f->v[1], l = dx * dx + dy * dy, py = y + 0.5;
    double my = m[2] * py, ny = m[3] * py;
    const color_stop *s = f->stops;
    double a = s[0].at, z = s[f->n - 1].at, d = z - a;
    bool two = f->n == 2 && !f->repeats && d > 0;
    pm c = s[0].c, e = s[f->n - 1].c;
    double r = e.r - c.r, g = e.g - c.g, b = e.b - c.b;
    /* Along a line the place in the gradient is a straight line of x: t = at + by * x.
       Both are worked out from where the pixel is in the window, not from where the run
       starts, so that a part of a line gets the colors that the whole line gets. */
    double by = l > 0 ? (m[0] * dx + m[1] * dy) / l : 0;
    double at = l > 0 ? ((my + m[4] - f->v[0]) * dx + (ny + m[5] - f->v[1]) * dy) / l : 1;
    /* Between two stops the color is a straight line of t too, with 255 in it. */
    double kr = two ? r * 255 / d : 0, kg = two ? g * 255 / d : 0, kb = two ? b * 255 / d : 0;
    double cr = c.r * 255 + 0.5, cg = c.g * 255 + 0.5, cb = c.b * 255 + 0.5;
    for (int i = 0; i < n; i++) {
        double t = at + by * (x0 + i + 0.5);
        int nr, ng, nb;
        if (two && t > a && t < z) {
            double k = t - a;
            nr = (int)(cr + kr * k);
            ng = (int)(cg + kg * k);
            nb = (int)(cb + kb * k);
        } else {
            pm q = stop_at(f, t);
            nr = (int)(q.r * 255 + 0.5);
            ng = (int)(q.g * 255 + 0.5);
            nb = (int)(q.b * 255 + 0.5);
        }
        to[i] = 0xff000000u | (uint32_t)(nr > 255 ? 255 : nr) << 16 | (uint32_t)(ng > 255 ? 255 : ng) << 8 | (uint32_t)(nb > 255 ? 255 : nb);
    }
}

/* ---- groups ---- */

enum {
    B_NORMAL, B_MULTIPLY, B_SCREEN, B_OVERLAY, B_DARKEN, B_LIGHTEN, B_DODGE, B_BURN, B_HARD, B_SOFT, B_DIFFERENCE,
    B_EXCLUSION, B_HUE, B_SATURATION, B_COLOR, B_LUMINOSITY, B_PLUS,
};

typedef struct ui_group {
    struct ui_group *under;
    bool empty;
    /* Of one that is kept: its key, its matrix, and the layer when it is there. */
    int32_t key;
    double at[6];
    struct ui_kept *kept;
    /* What it was before. */
    uint32_t *px;
    int pw, ph;
    double scale, m[6];
    bool turned, layered, zoomed;
    ui_rect clip[UI_CLIPS];
    int nclip;
    /* The layer: where it is in the one below. */
    bool layer;
    int ox, oy;
    double part;      /* opacity */
    int blend;
    cover inside;     /* a path that clips */
    bool clips, hole; /* and whether that has holes */
    char *filters;
    char mask;        /* l or a */
    bool space, tile;
    double box[4], h[9], step[2], to[4];
    double tile_scale[2];
    int tile_from[2]; /* which part of a tile the layer has */
    /* The jobs of its layer: the first of them, when there was no flush since, and
       whether they are done before those that wait. */
    int down, start;
    uint64_t flushes;
    bool alone;
} ui_group;

static double lum(const double c[3]) { return 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]; }

static void set_lum(double c[3], double l) {
    double d = l - lum(c);
    for (int i = 0; i < 3; i++) c[i] += d;
    double k = lum(c), n = fmin(c[0], fmin(c[1], c[2])), x = fmax(c[0], fmax(c[1], c[2]));
    if (n < 0) for (int i = 0; i < 3; i++) c[i] = k + (c[i] - k) * k / (k - n);
    if (x > 1) for (int i = 0; i < 3; i++) c[i] = k + (c[i] - k) * (1 - k) / (x - k);
}

static double sat(const double c[3]) { return fmax(c[0], fmax(c[1], c[2])) - fmin(c[0], fmin(c[1], c[2])); }

static void set_sat(double c[3], double s) {
    double n = fmin(c[0], fmin(c[1], c[2])), x = fmax(c[0], fmax(c[1], c[2]));
    for (int i = 0; i < 3; i++) c[i] = x > n ? (c[i] - n) * s / (x - n) : 0;
}

static double blended(int how, double b, double s) {
    switch (how) {
    case B_MULTIPLY: return b * s;
    case B_SCREEN: return b + s - b * s;
    case B_OVERLAY: return b <= 0.5 ? 2 * b * s : 1 - 2 * (1 - b) * (1 - s);
    case B_DARKEN: return b < s ? b : s;
    case B_LIGHTEN: return b > s ? b : s;
    case B_DODGE: return b <= 0 ? 0 : (s >= 1 ? 1 : fmin(1, b / (1 - s)));
    case B_BURN: return b >= 1 ? 1 : (s <= 0 ? 0 : 1 - fmin(1, (1 - b) / s));
    case B_HARD: return s <= 0.5 ? 2 * b * s : 1 - 2 * (1 - b) * (1 - s);
    case B_SOFT: {
        if (s <= 0.5) return b - (1 - 2 * s) * b * (1 - b);
        double d = b <= 0.25 ? ((16 * b - 12) * b + 4) * b : sqrt(b);
        return b + (2 * s - 1) * (d - b);
    }
    case B_DIFFERENCE: return fabs(b - s);
    case B_EXCLUSION: return b + s - 2 * b * s;
    default: return s;
    }
}

/* Puts a premultiplied color over a pixel in one of the ways of blending. */
static void blend_as(uint32_t *d, pm s, int how, bool layered) {
    if (how == B_NORMAL) {
        if (layered) blend_over(d, s.r, s.g, s.b, s.a);
        else blend(d, layered, s.r, s.g, s.b, s.a);
        return;
    }
    uint32_t p = *d;
    double ba = layered ? ((p >> 24) & 255) / 255.0 : 1;
    double b[3] = { ((p >> 16) & 255) / 255.0, ((p >> 8) & 255) / 255.0, (p & 255) / 255.0 };
    double c[3] = { s.r, s.g, s.b }, o[3];
    if (how == B_PLUS) {
        for (int i = 0; i < 3; i++) o[i] = fmin(1, b[i] + c[i]);
        ba = fmin(1, ba + s.a);
    } else {
        if (s.a <= 0) return;
        double bs[3], ss[3], m[3];
        for (int i = 0; i < 3; i++) {
            bs[i] = ba > 0 ? fmin(1, b[i] / ba) : 0;
            ss[i] = fmin(1, c[i] / s.a);
        }
        if (how < B_HUE) {
            for (int i = 0; i < 3; i++) m[i] = blended(how, bs[i], ss[i]);
        } else {
            if (how == B_HUE) { memcpy(m, ss, sizeof m); set_sat(m, sat(bs)); set_lum(m, lum(bs)); }
            else if (how == B_SATURATION) { memcpy(m, bs, sizeof m); set_sat(m, sat(ss)); set_lum(m, lum(bs)); }
            else if (how == B_COLOR) { memcpy(m, ss, sizeof m); set_lum(m, lum(bs)); }
            else { memcpy(m, bs, sizeof m); set_lum(m, lum(ss)); }
        }
        for (int i = 0; i < 3; i++) o[i] = (1 - s.a) * b[i] + s.a * ((1 - ba) * ss[i] + ba * m[i]);
        ba = s.a + ba * (1 - s.a);
    }
    uint32_t out = layered ? (uint32_t)(ba * 255 + 0.5) << 24 : 0xff000000u;
    for (int i = 0; i < 3; i++) out |= (uint32_t)(clamp01(o[i]) * 255 + 0.5) << (16 - 8 * i);
    *d = out;
}

static inline pm pixel(uint32_t p) {
    return (pm){ ((p >> 16) & 255) / 255.0, ((p >> 8) & 255) / 255.0, (p & 255) / 255.0, ((p >> 24) & 255) / 255.0 };
}

/* Work for one shape: its path, which the job owns, or the soft edges that were made of
   it already. */
typedef struct {
    path a;
    fill f;
    const prep *soft;
    ui_rect at; /* of what that makes */
    ui_rect r;
    const ui_group *g;
    bool even;
} shape_args;

static void shape_rows(const paint_job *j, int from_y, int to_y) {
    const shape_args *s = (const shape_args *)(const void *)j->args;
    const fill *f = &s->f;
    const ui_group *g = s->g;
    const float *soft = s->soft ? s->soft->soft : NULL;
    if (s->soft && !soft) return;
    ui_rect r = { s->r.x0, from_y, s->r.x1, to_y };
    cover c = { s->at, NULL };
    if (!soft) {
        c = path_cover(&s->a, r, s->even);
        if (!c.a) return;
        r = c.r;
    }
    int cw = c.r.x1 - c.r.x0;
    bool solid = f->kind == 's';
    /* One that goes straight down has one color for each line. */
    bool level = f->kind == 'l' && f->v[0] == f->v[2] && f->inv[1] == 0;
    bool shades = f->kind == 'l' && !level && !soft;
    for (int i = 0; i < f->n && shades; i++) shades = f->stops[i].c.a == 1;
    for (int y = r.y0; y < r.y1; y++) {
        uint32_t *row = j->px + (size_t)y * j->pw;
        size_t at = (size_t)(y - c.r.y0) * cw - c.r.x0;
        const uint8_t *shows = NULL;
        int s0 = 0, s1 = 0;
        if (g) {
            ui_rect i = g->inside.r;
            int fy = y + g->oy;
            if (fy < i.y0 || fy >= i.y1) continue;
            shows = g->inside.a + (size_t)(fy - i.y0) * (i.x1 - i.x0) + g->ox - i.x0;
            s0 = i.x0 - g->ox;
            s1 = i.x1 - g->ox;
        }
        /* What came out last: the next pixel is often the same. */
        double had_k = -1;
        uint32_t had = 0, made = 0;
        pm line = level && r.x1 > r.x0 ? fill_at(f, r.x0 + 0.5, y + 0.5) : f->c;
        for (int x = r.x0; x < r.x1; x++) {
            if (shows && (x < s0 || x >= s1 || !shows[x])) {
                uint64_t eight;
                while (x >= s0 && x + 8 <= s1 && (memcpy(&eight, shows + x, 8), !eight)) x += 8;
                if (x < s0 || x >= s1 || !shows[x]) continue;
                if (x >= r.x1) break;
            }
            double k = soft ? soft[at + x] : c.a[at + x] / 255.0;
            if (k <= 0) continue;
            if (solid && k >= 1 && !soft) {
                int to = x + 1;
                while (to < r.x1 && c.a[at + to] == 255) to++;
                blend_run(row + x, j->layered, to - x, f->c);
                x = to - 1;
                continue;
            }
            if (shades && k >= 1) {
                int to = x + 1;
                while (to < r.x1 && c.a[at + to] == 255) to++;
                shade_run(row + x, x, to - x, y, f);
                x = to - 1;
                continue;
            }
            if ((solid || level) && k == had_k && row[x] == had) {
                row[x] = made;
                continue;
            }
            pm q = solid || level ? line : fill_at(f, x + 0.5, y + 0.5);
            had_k = k;
            had = row[x];
            blend(row + x, j->layered, q.r * k, q.g * k, q.b * k, q.a * k);
            made = row[x];
        }
    }
    free(c.a);
}

/* The soft edges of a shape. */
typedef struct {
    prep p;
    path a;
    ui_rect more, at;
    double sigma;
    bool even;
} soft_prep;

static void soft_make(prep *p) {
    const soft_prep *s = (const soft_prep *)(const void *)p;
    int cw = s->at.x1 - s->at.x0, ch = s->at.y1 - s->at.y0;
    cover in = path_cover(&s->a, s->more, s->even);
    float *soft = in.a ? calloc((size_t)cw * ch, sizeof(float)) : NULL;
    if (soft) {
        size_t iw = (size_t)(in.r.x1 - in.r.x0);
        for (int y = in.r.y0; y < in.r.y1; y++) {
            float *to = soft + (size_t)(y - s->at.y0) * cw + (in.r.x0 - s->at.x0);
            const uint8_t *from = in.a + (size_t)(y - in.r.y0) * iw;
            if (y > in.r.y0 && memcmp(from, from - iw, iw) == 0) {
                memcpy(to, to - cw, iw * sizeof(float));
                continue;
            }
            for (size_t x = 0; x < iw; x++) to[x] = from[x] / 255.0f;
        }
        blur_planes(soft, cw, ch, 1, s->sigma, s->sigma, p->shared);
    }
    free(in.a);
    p->soft = soft;
}

/* Paints a path; its points go with the job. */
static void path_paint(ui_win *w, const path *a, bool even, const fill *f, double sigma) {
    ui_rect clip = w->clip[w->nclip - 1];
    shape_args s = { .even = even };
    if (a->n == 0) return;
    ui_rect all = path_bounds(a), more = clip;
    sigma = soft_left > 0 ? blur_of(sigma) : 0;
    if (sigma > 0) {
        int far = blur_width(sigma) * 3 / 2 + 3;
        more = (ui_rect){ clip.x0 - far, clip.y0 - far, clip.x1 + far, clip.y1 + far };
        ui_rect in = rect_both(all, more);
        s.at = rect_both((ui_rect){ all.x0 - far, all.y0 - far, all.x1 + far, all.y1 + far }, more);
        if (in.x1 <= in.x0 || in.y1 <= in.y0 || s.at.x1 <= s.at.x0 || s.at.y1 <= s.at.y0) return;
        soft_left -= (double)(s.at.x1 - s.at.x0) * (s.at.y1 - s.at.y0);
        s.r = rect_both(s.at, clip);
    } else {
        s.r = rect_both(all, clip);
    }
    if (s.r.x1 <= s.r.x0 || s.r.y1 <= s.r.y0) return;
    s.f = *f;
    /* Past that many pixels with a gradient the first color stands for all of it. */
    if (f->kind != 's') {
        if (fills_left <= 0 && f->n > 0) s.f = (fill){ .kind = 's', .c = f->stops[0].c };
        else fills_left -= (double)(s.r.x1 - s.r.x0) * (s.r.y1 - s.r.y0);
    }
    /* What the group around it cuts off needs no color, as the inside of a box
       under its shadow. */
    const ui_group *g = w->group;
    s.g = g && sigma > 0 && g->hole && g->layer && g->clips && g->inside.a && !g->filters && !g->space && !g->tile && w->px != g->px ? g : NULL;
    /* The colors and the points in one block. */
    size_t stops = s.f.kind != 's' ? (size_t)s.f.n * sizeof(color_stop) : 0, points = (size_t)a->n * sizeof *a->p, ends = (size_t)a->parts * sizeof *a->ends;
    char *own = malloc(stops + points + ends + 1);
    soft_prep *soft = sigma > 0 ? calloc(1, sizeof *soft) : NULL;
    if (!own || (sigma > 0 && !soft)) {
        free(own);
        free(soft);
        return;
    }
    if (stops) s.f.stops = memcpy(own, f->stops, stops);
    s.a = *a;
    s.a.p = memcpy(own + stops, a->p, points);
    s.a.ends = memcpy(own + stops + points, a->ends, ends);
    if (soft) {
        *soft = (soft_prep){ .p = { .make = soft_make, .pixels = (double)(s.at.x1 - s.at.x0) * (s.at.y1 - s.at.y0) }, .a = s.a, .more = more, .at = s.at, .sigma = sigma, .even = even };
        s.soft = &soft->p;
    }
    LATER(w, s.r, shape_rows, s, .first = soft ? &soft->p : NULL, .own = { own });
}

void ui_shape(void *p, const char *s, double alpha) {
    ui_win *w = p;
    fill f = { .kind = 's' };
    bool even = false, snap = false;
    double sigma = 0;
    matrix_inv(f.inv, w->m);
    while (*s && *s != '|') {
        char c = *s++;
        if (c == 'e') even = true;
        else if (c == 'n') snap = true;
        else if (c == 'b') sigma = number_of(&s) * sqrt(fabs(w->m[0] * w->m[3] - w->m[1] * w->m[2]));
        else if (c == 's') f.c = premul((uint32_t)(int64_t)number_of(&s), alpha);
        else if (c == 'l' || c == 'r' || c == 'c') {
            f.kind = c;
            int n = c == 'c' ? 3 : 4;
            for (int i = 0; i < n; i++) f.v[i] = number_of(&s);
            f.repeats = number_of(&s) != 0;
            f.n = (int)number_of(&s);
            f.stops = f.n > 0 ? calloc((size_t)f.n, sizeof(color_stop)) : NULL;
            for (int i = 0; i < f.n && f.stops; i++) {
                f.stops[i].at = number_of(&s);
                f.stops[i].c = premul((uint32_t)(int64_t)number_of(&s), alpha);
            }
            if (!f.stops) return;
        }
    }
    if (*s == '|') s++;
    path a = path_read(&s, w->m, snap);
    path_paint(w, &a, even, &f, sigma);
    path_free(&a);
    free(f.stops);
}

/* ---- filters ---- */

/* A layer as four values for each pixel, premultiplied. */
static float *layer_floats(const uint32_t *px, int n) {
    float *v = malloc((size_t)n * 4 * sizeof(float));
    if (!v) return NULL;
    for (int i = 0; i < n; i++) {
        uint32_t p = px[i];
        v[i * 4] = ((p >> 16) & 255) / 255.0f;
        v[i * 4 + 1] = ((p >> 8) & 255) / 255.0f;
        v[i * 4 + 2] = (p & 255) / 255.0f;
        v[i * 4 + 3] = (p >> 24) / 255.0f;
    }
    return v;
}

static void color_matrix(float *v, int n, const double k[20]) {
    for (int i = 0; i < n; i++, v += 4) {
        double a = v[3];
        if (a <= 0 && k[19] == 0) continue;
        double c[4] = { a > 0 ? v[0] / a : 0, a > 0 ? v[1] / a : 0, a > 0 ? v[2] / a : 0, a }, o[4];
        for (int j = 0; j < 4; j++) o[j] = clamp01(k[j * 5] * c[0] + k[j * 5 + 1] * c[1] + k[j * 5 + 2] * c[2] + k[j * 5 + 3] * c[3] + k[j * 5 + 4]);
        for (int j = 0; j < 3; j++) v[j] = (float)(o[j] * o[3]);
        v[3] = (float)o[3];
    }
}

/* Filters: b sigma (blur), l k (brightness), c k (contrast), g k
   (grayscale), h degrees, i k (invert), o k (opacity), s k (saturate),
   e k (sepia), d x y sigma color (a shadow). */
static void filter_layer(uint32_t *px, int w, int h, const char *s, const double m[6]) {
    int n = w * h;
    float *v = layer_floats(px, n);
    if (!v) return;
    soft_left -= (double)n;
    double zoom = sqrt(fabs(m[0] * m[3] - m[1] * m[2]));
    while (*s) {
        char c = *s++;
        if (c == ' ') continue;
        if (c == 'b') {
            double g = blur_of(number_of(&s) * zoom);
            blur_all(v, w, h, 4, g, g);
            continue;
        }
        if (c == 'd') {
            double dx = number_of(&s), dy = number_of(&s), g = blur_of(number_of(&s) * zoom);
            pm q = premul((uint32_t)(int64_t)number_of(&s), 1);
            int mx = floor_int(m[0] * dx + m[2] * dy + 0.5), my = floor_int(m[1] * dx + m[3] * dy + 0.5);
            if (mx >= w || my >= h || mx <= -w || my <= -h) continue;
            float *a = calloc((size_t)n, sizeof(float));
            if (!a) break;
            for (int y = 0; y < h; y++)
                for (int x = 0; x < w; x++) {
                    int fx = x - mx, fy = y - my;
                    if (fx >= 0 && fy >= 0 && fx < w && fy < h) a[y * w + x] = v[(fy * w + fx) * 4 + 3];
                }
            blur_all(a, w, h, 1, g, g);
            for (int i = 0; i < n; i++) {
                double k = a[i], u = 1 - v[i * 4 + 3];
                v[i * 4] += (float)(q.r * k * u);
                v[i * 4 + 1] += (float)(q.g * k * u);
                v[i * 4 + 2] += (float)(q.b * k * u);
                v[i * 4 + 3] += (float)(q.a * k * u);
            }
            free(a);
            continue;
        }
        double k = number_of(&s);
        double t[20] = { 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0 };
        if (c == 'l') t[0] = t[6] = t[12] = k;
        else if (c == 'c') { t[0] = t[6] = t[12] = k; t[4] = t[9] = t[14] = 0.5 - 0.5 * k; }
        else if (c == 'i') { t[0] = t[6] = t[12] = 1 - 2 * k; t[4] = t[9] = t[14] = k; }
        else if (c == 'o') t[18] = k;
        else if (c == 'g' || c == 's') {
            double z = c == 'g' ? 1 - k : k;
            double a[9] = { 0.2126 + 0.7874 * z, 0.7152 - 0.7152 * z, 0.0722 - 0.0722 * z, 0.2126 - 0.2126 * z, 0.7152 + 0.2848 * z, 0.0722 - 0.0722 * z, 0.2126 - 0.2126 * z, 0.7152 - 0.7152 * z, 0.0722 + 0.9278 * z };
            for (int j = 0; j < 3; j++) for (int l = 0; l < 3; l++) t[j * 5 + l] = a[j * 3 + l];
        } else if (c == 'e') {
            double z = 1 - k;
            double a[9] = { 0.393 + 0.607 * z, 0.769 - 0.769 * z, 0.189 - 0.189 * z, 0.349 - 0.349 * z, 0.686 + 0.314 * z, 0.168 - 0.168 * z, 0.272 - 0.272 * z, 0.534 - 0.534 * z, 0.131 + 0.869 * z };
            for (int j = 0; j < 3; j++) for (int l = 0; l < 3; l++) t[j * 5 + l] = a[j * 3 + l];
        } else if (c == 'h') {
            double q = cos(k * 3.14159265358979 / 180), z = sin(k * 3.14159265358979 / 180);
            double a[9] = {
                0.213 + q * 0.787 - z * 0.213, 0.715 - q * 0.715 - z * 0.715, 0.072 - q * 0.072 + z * 0.928,
                0.213 - q * 0.213 + z * 0.143, 0.715 + q * 0.285 + z * 0.140, 0.072 - q * 0.072 - z * 0.283,
                0.213 - q * 0.213 - z * 0.787, 0.715 - q * 0.715 + z * 0.715, 0.072 + q * 0.928 + z * 0.072,
            };
            for (int j = 0; j < 3; j++) for (int l = 0; l < 3; l++) t[j * 5 + l] = a[j * 3 + l];
        } else continue;
        color_matrix(v, n, t);
    }
    for (int i = 0; i < n; i++) {
        float *q = v + i * 4;
        uint32_t a = (uint32_t)(clamp01(q[3]) * 255 + 0.5), o = a << 24;
        for (int j = 0; j < 3; j++) {
            uint32_t k = (uint32_t)(clamp01(q[j]) * 255 + 0.5);
            o |= (k > a ? a : k) << (16 - 8 * j);
        }
        px[i] = o;
    }
    free(v);
}

/* How far filters reach out of what they are for. */
static int filter_reach(const char *s, double zoom, int *many) {
    double far = 0;
    int n = 0;
    while (*s) {
        char c = *s++;
        if (c == ' ') continue;
        if (c == 'b') {
            n++;
            far += 3 * blur_of(number_of(&s) * zoom) + 2;
        }
        else if (c == 'd') {
            n++;
            double x = fabs(number_of(&s)), y = fabs(number_of(&s)), g = number_of(&s);
            number_of(&s);
            double by = (x > y ? x : y) * zoom;
            /* One that is farther away is not seen. */
            if (by < 4000) far += by + 3 * blur_of(g * zoom) + 2;
        } else number_of(&s);
    }
    *many = n > 1 ? n : 1;
    return far < 4000 ? ceil_int(far) : 4000;
}

/* How many pixels one layer may have with what filters need around it, and all that are
   open at a time. A group that would need more is painted without one. */
#define MOST_LAYER ((size_t)16 << 20)
#define MOST_LAYERS ((size_t)192 << 20)
static size_t open_layers;

static uint32_t *layer_new(int w, int h) {
    size_t n = (size_t)w * (size_t)h;
    uint32_t *px = open_layers + n > MOST_LAYERS ? NULL : calloc(n, 4);
    if (px) open_layers += n;
    return px;
}

static void layer_done(int w, int h) { open_layers -= (size_t)w * (size_t)h; }

/* Of one way of a tile that is `size` long, what is seen when that is a part of one
   only: a place that starts at `at` in the row of tiles and is `wide`. */
static void part_seen(int *from, int *size, double at, int wide, double step) {
    double k = floor((at - 2) / step), low = at - 2 - k * step, high = low + wide + 4;
    if (!(high < step) || wide + 4 >= *size) return;
    *from = floor_int(low);
    *size = ceil_int(high) - *from;
}

/* In place of a layer that is too large: one in which nothing is painted. */
static uint32_t *layer_none(void) {
    uint32_t *px = calloc(1, 4);
    if (px) open_layers++;
    return px;
}

/* ---- entering and leaving a group ---- */

static char *text_until(const char **s) {
    const char *from = *s;
    while (**s && **s != ';') (*s)++;
    size_t n = (size_t)(*s - from);
    char *out = malloc(n + 1);
    if (out) {
        memcpy(out, from, n);
        out[n] = 0;
    }
    if (**s) (*s)++;
    return out;
}

/* Says how the matrix is for the other ways to paint. */
static void set_matrix(ui_win *w, const double m[6]) {
    memmove(w->m, m, 6 * sizeof(double));
    w->turned = m[1] != 0 || m[2] != 0 || m[0] <= 0 || fabs(m[0] - m[3]) > 1e-9;
    double z = sqrt(fabs(m[0] * m[3] - m[1] * m[2]));
    w->scale = w->turned ? z : m[0];
}

/* The matrix of a square to four corners, and back. */
static bool to_plane(double out[9], const double h[9]) {
    double a = h[4] * h[8] - h[5] * h[7], b = h[5] * h[6] - h[3] * h[8], c = h[3] * h[7] - h[4] * h[6];
    double d = h[0] * a + h[1] * b + h[2] * c;
    if (fabs(d) < 1e-12) return false;
    double r[9] = {
        a / d, (h[2] * h[7] - h[1] * h[8]) / d, (h[1] * h[5] - h[2] * h[4]) / d,
        b / d, (h[0] * h[8] - h[2] * h[6]) / d, (h[2] * h[3] - h[0] * h[5]) / d,
        c / d, (h[1] * h[6] - h[0] * h[7]) / d, (h[0] * h[4] - h[1] * h[3]) / d,
    };
    memcpy(out, r, sizeof r);
    return true;
}

double ui_zoom(void *p) { return ((ui_win *)p)->scale; }

/* The part of `r` where a path lets something through. */
static ui_rect shown_part(const cover *k, ui_rect r) {
    ui_rect out = { r.x1, r.y1, r.x0, r.y0 }, i = k->r;
    size_t wide = (size_t)(i.x1 - i.x0);
    if (!k->a) return (ui_rect){ r.x0, r.y0, r.x0, r.y0 };
    r = rect_both(r, i);
    for (int y = r.y0; y < r.y1; y++) {
        const uint8_t *q = k->a + (size_t)(y - i.y0) * wide - i.x0;
        int x = r.x0, z = r.x1;
        uint64_t eight;
        while (x + 8 <= z && (memcpy(&eight, q + x, 8), !eight)) x += 8;
        while (x < z && !q[x]) x++;
        if (x == z) continue;
        while (z > x && !q[z - 1]) z--;
        if (x < out.x0) out.x0 = x;
        if (z > out.x1) out.x1 = z;
        if (y < out.y0) out.y0 = y;
        out.y1 = y + 1;
    }
    if (out.x1 <= out.x0) return (ui_rect){ r.x0, r.y0, r.x0, r.y0 };
    return out;
}

/* Where `i` is in a row of `n` that goes on as in a mirror at both ends. */
static int mirrored(int i, int n) {
    int k = i % (2 * n);
    if (k < 0) k += 2 * n;
    return k < n ? k : 2 * n - 1 - k;
}

/* Paints into `px`, which is for `r` of a frame, what is there in the frame, filtered. What
   is beside it does not shine in, as the specification of CSS has it: a filter that looks
   further sees the same pixels again, mirrored at the edge. */
static void filter_behind(uint32_t *px, int lw, int lh, ui_rect r, const uint32_t *from, int pw, int ph, const char *how, const double m[6], double zoom) {
    ui_rect in = rect_both(r, (ui_rect){ 0, 0, pw, ph });
    if (in.x1 <= in.x0 || in.y1 <= in.y0) return;
    int many = 1, more = filter_reach(how, zoom, &many);
    while (more > 0 && (size_t)(lw + 2 * more) * (size_t)(lh + 2 * more) > MOST_LAYER / (size_t)many) more = more * 3 / 4;
    int w = lw + 2 * more, h = lh + 2 * more;
    uint32_t *all = more > 0 ? layer_new(w, h) : NULL;
    if (!all) {
        more = 0;
        w = lw;
        h = lh;
    }
    uint32_t *to = all ? all : px;
    for (int y = 0; y < h; y++) {
        const uint32_t *row = from + (size_t)(in.y0 + mirrored(y - more + r.y0 - in.y0, in.y1 - in.y0)) * pw + in.x0;
        for (int x = 0; x < w; x++) to[(size_t)y * w + x] = row[mirrored(x - more + r.x0 - in.x0, in.x1 - in.x0)];
    }
    filter_layer(to, w, h, how, m);
    if (!all) return;
    for (int y = 0; y < lh; y++) memcpy(px + (size_t)y * lw, all + (size_t)(y + more) * w + more, (size_t)lw * 4);
    free(all);
    layer_done(w, h);
}

/* Whether filters do nothing but blur, and all that is behind them has one color:
   then they change nothing. */
static bool blurs_one_color(const char *s, const uint32_t *px, int pw, int ph, ui_rect r) {
    for (; *s; s++) if (*s != 'b' && *s != ' ' && *s != '.' && !(*s >= '0' && *s <= '9')) return false;
    r = rect_both(r, (ui_rect){ 0, 0, pw, ph });
    if (r.x1 <= r.x0 || r.y1 <= r.y0) return true;
    const uint32_t *first = px + (size_t)r.y0 * pw + r.x0;
    size_t wide = (size_t)(r.x1 - r.x0);
    if (*first >> 24 != 255) return false;
    for (size_t x = 1; x < wide; x++) if (first[x] != *first) return false;
    for (int y = r.y0 + 1; y < r.y1; y++) if (memcmp(first, px + (size_t)y * pw + r.x0, wide * 4)) return false;
    return true;
}

/* The jobs from here on paint in the layer of `g`, whose first row is the row `y` of what
   is under it. */
static void layer_begins(ui_win *w, ui_group *g, bool alone, int y) {
    g->alone = alone;
    g->start = njobs;
    g->flushes = flushes;
    w->down = alone ? 0 : w->down + y;
}

void ui_group_push(void *p, const char *s) {
    ui_win *w = p;
    ui_group *g = calloc(1, sizeof *g);
    int32_t key = w->keep;
    w->keep = 0;
    if (!g) return;
    g->under = w->group;
    w->group = g;
    g->px = w->px;
    g->pw = w->pw;
    g->ph = w->ph;
    g->scale = w->scale;
    memcpy(g->m, w->m, sizeof g->m);
    g->turned = w->turned;
    g->layered = ui_layered;
    g->zoomed = w->zoomed;
    memcpy(g->clip, w->clip, sizeof(ui_rect) * (size_t)w->nclip);
    g->nclip = w->nclip;
    g->down = w->down;
    g->part = 1;
    double m[6];
    memcpy(m, w->m, sizeof m);
    double zoom = sqrt(fabs(m[0] * m[3] - m[1] * m[2]));
    char *behind = NULL;
    ui_rect clip = w->clip[w->nclip - 1], region = clip;
    int reach = 0;
    int many = 1;
    while (*s) {
        char c = *s++;
        if (c == 'T') {
            double t[6];
            for (int i = 0; i < 6; i++) t[i] = number_of(&s);
            matrix_mul(m, m, t);
            w->zoomed = true;
        } else if (c == 'O') {
            g->part = number_of(&s);
            g->layer = true;
        } else if (c == 'B') {
            g->blend = (int)number_of(&s);
            g->layer = true;
        } else if (c == 'A') g->layer = true;
        else if (c == 'P') {
            bool even = false;
            while (*s == ' ') s++;
            if (*s == 'e' || *s == 'z') even = *s++ == 'e';
            path a = path_read(&s, m, true);
            if (*s) s++;
            /* A rectangle of whole pixels is what the others do too. */
            bool plain = a.parts == 1 && a.n == 4 && a.p[0].y == a.p[1].y && a.p[1].x == a.p[2].x && a.p[2].y == a.p[3].y && a.p[3].x == a.p[0].x;
            for (int i = 0; i < 4 && plain; i++) plain = a.p[i].x == floor(a.p[i].x) && a.p[i].y == floor(a.p[i].y);
            region = rect_both(region, path_bounds(&a));
            if (!plain || g->clips) {
                cover k = path_cover(&a, clip, even);
                if (g->clips && g->inside.a && k.a) {
                    /* Inside of both. */
                    int kw = k.r.x1 - k.r.x0, gw = g->inside.r.x1 - g->inside.r.x0;
                    for (int y = k.r.y0; y < k.r.y1; y++)
                        for (int x = k.r.x0; x < k.r.x1; x++) {
                            ui_rect i = g->inside.r;
                            uint8_t *q = k.a + (size_t)(y - k.r.y0) * kw + (x - k.r.x0);
                            int o = x >= i.x0 && x < i.x1 && y >= i.y0 && y < i.y1 ? g->inside.a[(size_t)(y - i.y0) * gw + (x - i.x0)] : 0;
                            *q = (uint8_t)(*q * o / 255);
                        }
                    free(g->inside.a);
                }
                g->inside = k;
                g->clips = true;
                g->hole = g->hole || even;
                g->layer = true;
            }
            path_free(&a);
        } else if (c == 'K') {
            while (*s == ' ') s++;
            g->mask = *s ? *s++ : 'a';
            g->layer = true;
        } else if (c == 'F') {
            g->filters = text_until(&s);
            g->layer = true;
            if (g->filters) reach = filter_reach(g->filters, zoom, &many);
        } else if (c == 'G') {
            behind = text_until(&s);
            g->layer = true;
        } else if (c == 'W') {
            for (int i = 0; i < 4; i++) g->box[i] = number_of(&s);
            for (int i = 0; i < 2; i++) g->step[i] = number_of(&s);
            for (int i = 0; i < 4; i++) g->to[i] = number_of(&s);
            g->tile = true;
            g->layer = true;
        } else if (c == 'Q') {
            for (int i = 0; i < 4; i++) g->box[i] = number_of(&s);
            double t[16];
            for (int i = 0; i < 16; i++) t[i] = number_of(&s);
            /* Rows of what x, y and 1 give for x, y and the depth. */
            double k[9] = { t[0], t[4], t[12], t[1], t[5], t[13], t[3], t[7], t[15] };
            memcpy(g->h, k, sizeof k);
            g->space = true;
            g->layer = true;
        }
    }
    if (g->space || g->tile) {
        /* Painted by itself from its corner on, as large as it will be seen. */
        double sx, sy;
        if (g->tile) {
            sx = hypot(m[0], m[1]);
            sy = hypot(m[2], m[3]);
            double tw = g->box[2] * sx, th = g->box[3] * sy;
            if (fabs(tw - floor(tw + 0.5)) < 0.02) sx = g->box[2] > 0 ? floor(tw + 0.5) / g->box[2] : sx;
            if (fabs(th - floor(th + 0.5)) < 0.02) sy = g->box[3] > 0 ? floor(th + 0.5) / g->box[3] : sy;
        } else {
            sx = sy = zoom;
        }
        int margin = g->tile ? 0 : 2;
        int lw = ceil_int(g->box[2] * sx - 1e-6) + 2 * margin, lh = ceil_int(g->box[3] * sy - 1e-6) + 2 * margin;
        /* Of a tile that is larger than what is seen of its place, only that. */
        bool unseen = false;
        if (g->tile && m[1] == 0 && m[2] == 0 && m[0] > 0 && m[3] > 0 && g->step[0] > 0 && g->step[1] > 0) {
            path a = { 0 };
            round_box(&a, m, g->to[0], g->to[1], g->to[2], g->to[3], NULL, true);
            ui_rect seen = rect_both(path_bounds(&a), clip);
            path_free(&a);
            unseen = seen.x1 <= seen.x0 || seen.y1 <= seen.y0;
            part_seen(&g->tile_from[0], &lw, seen.x0 - (m[0] * g->box[0] + m[4]), seen.x1 - seen.x0, g->step[0] * sx);
            part_seen(&g->tile_from[1], &lh, seen.y0 - (m[3] * g->box[1] + m[5]), seen.y1 - seen.y0, g->step[1] * sy);
        }
        lw = lw < 1 ? 1 : (lw > 4096 ? 4096 : lw);
        lh = lh < 1 ? 1 : (lh > 4096 ? 4096 : lh);
        uint32_t *px = unseen ? NULL : layer_new(lw, lh);
        bool none = !px;
        if (none) {
            px = layer_none();
            lw = lh = 1;
        }
        if (!px) { free(behind); g->layer = g->space = g->tile = false; return; }
        g->tile_scale[0] = sx;
        g->tile_scale[1] = sy;
        g->ox = margin;
        layer_begins(w, g, true, 0);
        w->px = px;
        w->pw = lw;
        w->ph = lh;
        w->nclip = 1;
        w->clip[0] = none ? (ui_rect){ 0, 0, 0, 0 } : (ui_rect){ 0, 0, lw, lh };
        /* A tile that is smaller than a pixel fills one, as in other browsers. */
        if (g->tile && g->box[2] > 0 && g->box[2] * sx < 1) sx = 1 / g->box[2];
        if (g->tile && g->box[3] > 0 && g->box[3] * sy < 1) sy = 1 / g->box[3];
        double t[6] = { sx, 0, 0, sy, margin - g->tile_from[0] - g->box[0] * sx, margin - g->tile_from[1] - g->box[1] * sy };
        /* Where a tile goes needs the matrix that was there. */
        if (g->tile) memcpy(g->h, m, sizeof m);
        set_matrix(w, t);
        ui_layered = true;
        free(behind);
        return;
    }
    if (g->layer) {
        /* What its paths leave nothing of is not painted, as the shadow inside of its box. */
        if (g->clips && !behind) region = shown_part(&g->inside, region);
        if (behind) paint_flush();
        if (behind && blurs_one_color(behind, g->px, g->pw, g->ph, region)) region.x1 = region.x0;
        if (soft_left <= 0) reach = 0;
        while (reach > 0 && (size_t)(region.x1 - region.x0 + 2 * reach) * (size_t)(region.y1 - region.y0 + 2 * reach) > MOST_LAYER / (size_t)many) reach = reach * 3 / 4;
        if (reach > 0) region = (ui_rect){ region.x0 - reach, region.y0 - reach, region.x1 + reach, region.y1 + reach };
        int lw = region.x1 - region.x0, lh = region.y1 - region.y0;
        /* Nothing of it shows. */
        g->empty = lw < 1 || lh < 1;
        if (lw < 1) lw = 1;
        if (lh < 1) lh = 1;
        if (key && !behind && !g->mask) {
            g->key = key;
            memcpy(g->at, m, sizeof g->at);
            for (int i = 0; i < UI_KEPT; i++) {
                struct ui_kept *k = &w->kept[i];
                if (k->px && k->key == key && k->w == lw && k->h == lh && k->ox == region.x0 && k->oy == region.y0 && memcmp(k->m, m, sizeof k->m) == 0) g->kept = k;
            }
        }
        uint32_t *px = g->kept ? g->kept->px : layer_new(lw, lh);
        if (!px) {
            /* What cuts or fades it cannot be done without; what is inside is seen. */
            free(behind);
            g->layer = false;
            w->nclip = 1;
            w->clip[0] = g->mask ? (ui_rect){ 0, 0, 0, 0 } : rect_both(region, clip);
            set_matrix(w, m);
            return;
        }
        if (behind) {
            filter_behind(px, lw, lh, region, g->px, g->pw, g->ph, behind, m, zoom);
        }
        g->ox = region.x0;
        g->oy = region.y0;
        layer_begins(w, g, g->filters != NULL, region.y0);
        w->px = px;
        w->pw = lw;
        w->ph = lh;
        w->nclip = 1;
        w->clip[0] = (ui_rect){ 0, 0, region.x1 - region.x0, region.y1 - region.y0 };
        m[4] -= region.x0;
        m[5] -= region.y0;
        ui_layered = true;
    } else {
        w->nclip = 1;
        w->clip[0] = region;
    }
    free(behind);
    set_matrix(w, m);
}

/* The pixel of a layer at a place, from the four around it. */
static pm sample(const uint32_t *px, int w, int h, double x, double y, bool wraps) {
    x -= 0.5;
    y -= 0.5;
    int x0 = floor_int(x), y0 = floor_int(y);
    double tx = x - x0, ty = y - y0;
    pm c[4];
    for (int i = 0; i < 4; i++) {
        int qx = x0 + i % 2, qy = y0 + i / 2;
        if (wraps) {
            qx = ((qx % w) + w) % w;
            qy = ((qy % h) + h) % h;
        }
        c[i] = qx < 0 || qy < 0 || qx >= w || qy >= h ? (pm){ 0, 0, 0, 0 } : pixel(px[(size_t)qy * w + qx]);
    }
    return mix(mix(c[0], c[1], tx), mix(c[2], c[3], tx), ty);
}

/* The rows of a group that comes back to what is under it: a pattern of tiles, one in
   space, and any other. */
typedef struct {
    const ui_group *g;
    const uint32_t *px;
    cover c;
    double inv[6], sx, sy, dx, dy, from_x, from_y;
    int lw, lh, nx, ny;
    bool exact, wraps;
} tile_args;

static void tile_rows(const paint_job *j, int y0, int y1) {
    const tile_args *a = (const tile_args *)(const void *)j->args;
    const ui_group *g = a->g;
    const uint32_t *px = a->px;
    cover c = a->c;
    const double *inv = a->inv;
    double sx = a->sx, sy = a->sy, dx = a->dx, dy = a->dy, from_x = a->from_x, from_y = a->from_y;
    int lw = a->lw, lh = a->lh, nx = a->nx, ny = a->ny, cw = c.r.x1 - c.r.x0;
    bool exact = a->exact, wraps = a->wraps;
    for (int y = y0; y < y1; y++) {
        uint32_t *row = j->px + (size_t)y * j->pw;
        const uint32_t *line = NULL;
        int next = 0;
        if (nx > 0 && ny > 0) {
            next = (c.r.x0 - (int)from_x) % nx;
            next = next < 0 ? next + nx : next;
            int v = (y - (int)from_y) % ny;
            v = (v < 0 ? v + ny : v) - g->tile_from[1];
            if (v < 0 || v >= lh) continue;
            line = px + (size_t)v * lw;
        }
        const uint8_t *in = c.a + (size_t)(y - c.r.y0) * cw - c.r.x0;
        for (int x = c.r.x0; x < c.r.x1; x++) {
            int step = next - g->tile_from[0];
            next = next + 1 == nx ? 0 : next + 1;
            if (!in[x]) continue;
            double k = in[x] / 255.0;
            if (line) {
                if (step < 0 || step >= lw) continue;
                if (in[x] == 255 && line[step] >> 24 == 255) {
                    /* Nothing shows through. */
                    row[x] = line[step];
                    continue;
                }
            }
            double u, v;
            if (exact) {
                u = x + 0.5 - from_x;
                v = y + 0.5 - from_y;
            } else {
                pt q = moved(inv, x + 0.5, y + 0.5);
                u = (q.x - g->box[0]) * sx;
                v = (q.y - g->box[1]) * sy;
            }
            u -= floor(u / dx) * dx;
            v -= floor(v / dy) * dy;
            u -= g->tile_from[0];
            v -= g->tile_from[1];
            if (u < 0 || v < 0) continue;
            if (u >= lw + 0.5 || v >= lh + 0.5) continue;
            pm q;
            if (exact) {
                int iu = floor_int(u), iv = floor_int(v);
                if (iu >= lw || iv >= lh) continue;
                q = pixel(px[(size_t)iv * lw + iu]);
            } else q = sample(px, lw, lh, u, v, wraps);
            if (q.a > 0) blend(row + x, j->layered, q.r * k, q.g * k, q.b * k, q.a * k);
        }
    }
}

typedef struct { const ui_group *g; const uint32_t *px; double inv[9]; int lw, lh, x0, x1; } space_args;

static void space_rows(const paint_job *j, int y0, int y1) {
    const space_args *a = (const space_args *)(const void *)j->args;
    const ui_group *g = a->g;
    const uint32_t *px = a->px;
    const double *inv = a->inv, *h = g->h;
    int lw = a->lw, lh = a->lh;
    double sx = g->tile_scale[0], sy = g->tile_scale[1];
    for (int y = y0; y < y1; y++) {
        uint32_t *row = j->px + (size_t)y * j->pw;
        for (int x = a->x0; x < a->x1; x++) {
            double cx = x + 0.5, cy = y + 0.5;
            double z = inv[6] * cx + inv[7] * cy + inv[8];
            if (fabs(z) < 1e-12) continue;
            double u = (inv[0] * cx + inv[1] * cy + inv[2]) / z, v = (inv[3] * cx + inv[4] * cy + inv[5]) / z;
            /* Not what is behind the eye. */
            if (h[6] * u + h[7] * v + h[8] <= 1e-9) continue;
            double lx = (u - g->box[0]) * sx + g->ox, ly = (v - g->box[1]) * sy + g->ox;
            if (lx < 0 || ly < 0 || lx > lw || ly > lh) continue;
            pm q = sample(px, lw, lh, lx, ly, false);
            q = (pm){ q.r * g->part, q.g * g->part, q.b * g->part, q.a * g->part };
            if (q.a > 0) blend_as(row + x, q, g->blend, j->layered);
        }
    }
}

typedef struct { const ui_group *g; const uint32_t *px; int lw, x0, x1; } layer_args;

static void layer_rows(const paint_job *j, int y0, int y1) {
    const layer_args *t = (const layer_args *)(const void *)j->args;
    const ui_group *g = t->g;
    const uint32_t *px = t->px;
    int lw = t->lw, iw = g->inside.r.x1 - g->inside.r.x0;
    for (int y = y0; y < y1; y++) {
        uint32_t *row = j->px + (size_t)y * j->pw;
        const uint32_t *line = px + (size_t)(y - g->oy) * lw - g->ox;
        /* What came out last: the next pixel is often the same. */
        uint32_t had_s = 0, had_d = 0, made = 0;
        double had_k = -1;
        for (int x = t->x0; x < t->x1; x++) {
            uint32_t s = line[x];
            if (!s && !g->mask) {
                uint64_t two;
                while (x + 3 < t->x1 && (memcpy(&two, line + x + 1, 8), !two)) x += 2;
                continue;
            }
            double k = g->part;
            if (!g->mask && !g->clips && s == had_s && had_k >= 0) {
                /* As far as it goes on in the same way, two at a time. */
                uint64_t s2 = (uint64_t)s << 32 | s, d2 = (uint64_t)had_d << 32 | had_d, m2 = (uint64_t)made << 32 | made, a, b;
                while (x + 1 < t->x1 && (memcpy(&a, line + x, 8), a == s2) && (memcpy(&b, row + x, 8), b == d2)) {
                    memcpy(row + x, &m2, 8);
                    x += 2;
                }
                if (x >= t->x1) break;
                s = line[x];
            }
            if (g->clips) {
                ui_rect i = g->inside.r;
                k *= g->inside.a && x >= i.x0 && x < i.x1 && y >= i.y0 && y < i.y1 ? g->inside.a[(size_t)(y - i.y0) * iw + (x - i.x0)] / 255.0 : 0;
            }
            if (s >> 24 == 255 && k == 1 && !g->mask && g->blend == B_NORMAL) {
                /* Nothing shows through. */
                row[x] = s;
                continue;
            }
            if (!g->mask && s == had_s && row[x] == had_d && k == had_k) {
                row[x] = made;
                continue;
            }
            pm q = pixel(s);
            if (g->mask) {
                double by = g->mask == 'l' ? 0.2126 * q.r + 0.7152 * q.g + 0.0722 * q.b : (g->mask == 'o' ? 1 - q.a : q.a);
                uint32_t d = row[x], o = 0;
                for (int n = 0; n < 4; n++) o |= (uint32_t)(((d >> (8 * n)) & 255) * by * k + 0.5) << (8 * n);
                row[x] = o;
                continue;
            }
            had_s = s;
            had_d = row[x];
            had_k = k;
            if (q.a > 0 && k > 0) blend_as(row + x, (pm){ q.r * k, q.g * k, q.b * k, q.a * k }, g->blend, j->layered);
            made = row[x];
        }
    }
}

/* Leaves the rows of a layer to be put into what is under it. */
static void layer_goes(ui_win *w, ui_rect at, void (*rows)(const paint_job *, int, int), const void *args, size_t size, owned o, int lw, int lh) {
    _Static_assert(sizeof(tile_args) <= JOB_ARGS && sizeof(space_args) <= JOB_ARGS && sizeof(layer_args) <= JOB_ARGS, "JOB_ARGS is too small");
    paint_later(w, at, rows, args, size, o);
    layers_wait += (size_t)lw * (size_t)lh;
    /* One core does it while the layer is still at hand. */
    if (layers_wait > LAYERS_WAIT || painters.threads <= 0) paint_flush();
}

void ui_group_pop(void *p) {
    ui_win *w = p;
    ui_group *g = w->group;
    if (!g) return;
    uint32_t *px = w->px;
    int lw = w->pw, lh = w->ph;
    double lm[6];
    memcpy(lm, w->m, sizeof lm);
    w->group = g->under;
    w->down = g->down;
    w->px = g->px;
    w->pw = g->pw;
    w->ph = g->ph;
    w->zoomed = g->zoomed;
    memcpy(w->m, g->m, sizeof g->m);
    w->turned = g->turned;
    w->scale = g->scale;
    memcpy(w->clip, g->clip, sizeof(ui_rect) * (size_t)g->nclip);
    w->nclip = g->nclip;
    ui_layered = g->layered;
    if (g->layer && !g->kept) layer_done(lw, lh);
    ui_rect clip = w->clip[w->nclip - 1];
    if (!g->layer) {
        free(g->inside.a);
        free(g->filters);
        free(g);
        return;
    }
    int start = g->flushes == flushes ? g->start : 0;
    if (g->alone) jobs_done(start);
    /* What puts the layer in, and what goes with it when that is done. */
    owned o = { .own = { px, g->inside.a, g } };
    if (g->key) o = (owned){ 0 };
    if (g->filters && !g->tile && !g->kept) filter_layer(px, lw, lh, g->filters, lm);
    if (g->tile) {
        double inv[6];
        path a = { 0 };
        round_box(&a, g->h, g->to[0], g->to[1], g->to[2], g->to[3], NULL, true);
        cover c = path_cover(&a, clip, false);
        path_free(&a);
        double sx = g->tile_scale[0], sy = g->tile_scale[1];
        if (c.a && matrix_inv(inv, g->h) && g->step[0] > 0 && g->step[1] > 0) {
            double dx = g->step[0] * sx, dy = g->step[1] * sy;
            /* Whole pixels are taken as they are. */
            bool exact = !g->turned && g->h[1] == 0 && g->h[2] == 0 && g->h[0] > 0 && g->h[3] > 0;
            double from_x = g->h[0] * g->box[0] + g->h[4], from_y = g->h[3] * g->box[1] + g->h[5];
            if (exact) {
                from_x = floor(from_x + 0.5);
                from_y = floor(from_y + 0.5);
                if (fabs(dx - floor(dx + 0.5)) < 0.02) dx = floor(dx + 0.5);
                if (fabs(dy - floor(dy + 0.5)) < 0.02) dy = floor(dy + 0.5);
            }
            bool wraps = !g->tile_from[0] && !g->tile_from[1] && fabs(dx - lw) < 0.01 && fabs(dy - lh) < 0.01;
            /* Steps of whole pixels too: nothing is between two. */
            int nx = exact && dx == floor(dx) && dx < 1e6 ? (int)dx : 0, ny = exact && dy == floor(dy) && dy < 1e6 ? (int)dy : 0;
            tile_args t = { .g = g, .px = px, .lw = lw, .lh = lh, .c = c, .sx = sx, .sy = sy, .dx = dx, .dy = dy, .from_x = from_x, .from_y = from_y, .exact = exact, .wraps = wraps, .nx = nx, .ny = ny };
            memcpy(t.inv, inv, sizeof inv);
            o.own[3] = c.a;
            free(g->filters);
            layer_goes(w, c.r, tile_rows, &t, sizeof t, o, lw, lh);
            return;
        }
        free(c.a);
    } else if (g->space) {
        /* From the window back to the plane: the matrix of the window with the
           one in space. */
        double k[9], inv[9];
        const double *m = g->m, *h = g->h;
        for (int j = 0; j < 3; j++) {
            k[j] = m[0] * h[j] + m[2] * h[3 + j] + m[4] * h[6 + j];
            k[3 + j] = m[1] * h[j] + m[3] * h[3 + j] + m[5] * h[6 + j];
            k[6 + j] = h[6 + j];
        }
        if (to_plane(inv, k)) {
            space_args t = { .g = g, .px = px, .lw = lw, .lh = lh, .x0 = clip.x0, .x1 = clip.x1 };
            memcpy(t.inv, inv, sizeof inv);
            free(g->filters);
            layer_goes(w, clip, space_rows, &t, sizeof t, o, lw, lh);
            return;
        }
    } else if (!g->empty) {
        ui_rect r = rect_both((ui_rect){ g->ox, g->oy, g->ox + lw, g->oy + lh }, clip);
        layer_args t = { g, px, lw, r.x0, r.x1 };
        if (!g->key && r.x1 > r.x0 && r.y1 > r.y0) {
            free(g->filters);
            layer_goes(w, r, layer_rows, &t, sizeof t, o, lw, lh);
            return;
        }
        if (g->key) LATER(w, r, layer_rows, t, 0);
    }
    /* A layer that is kept is there from now on; any other shows nothing. */
    if (g->key) paint_flush();
    else jobs_drop(start);
    if (g->kept) {
        g->kept->used = true;
        px = NULL;
    } else if (g->key) {
        struct ui_kept *to = NULL;
        size_t all = (size_t)lw * lh;
        for (int i = 0; i < UI_KEPT; i++) {
            struct ui_kept *k = &w->kept[i];
            if (k->px && k->key == g->key) { to = k; continue; }
            if (k->px) all += (size_t)k->w * k->h;
            else if (!to) to = k;
        }
        if (to && all <= UI_KEPT_PIXELS) {
            free(to->px);
            *to = (struct ui_kept){ g->key, px, lw, lh, g->ox, g->oy, { 0 }, true };
            memcpy(to->m, g->at, sizeof to->m);
            px = NULL;
        }
    }
    free(px);
    free(g->inside.a);
    free(g->filters);
    free(g);
}

/* Begins a group whose layer is kept under `key`; whether that is there, so that
   nothing is to be painted in it. */
int32_t ui_group_keep(void *p, const char *s, int32_t key) {
    ui_win *w = p;
    ui_group *had = w->group;
    w->keep = key;
    ui_group_push(w, s);
    w->keep = 0;
    return w->group && w->group != had && w->group->kept != NULL;
}

/* ---- the other ways to paint, when the matrix turns ---- */

static void turned_line(ui_win *w, double x1, double y1, double x2, double y2, double width, uint32_t color) {
    double dx = x2 - x1, dy = y2 - y1, l = hypot(dx, dy);
    double ux = l > 0 ? dx / l * width / 2 : width / 2, uy = l > 0 ? dy / l * width / 2 : 0;
    pt q[4] = { { x1 - uy, y1 + ux }, { x2 - uy, y2 + ux }, { x2 + uy, y2 - ux }, { x1 + uy, y1 - ux } };
    path a = { 0 };
    for (int i = 0; i < 4; i++) {
        pt o = moved(w->m, q[i].x, q[i].y);
        path_add(&a, o.x, o.y);
    }
    path_end(&a);
    fill f = { .kind = 's', .c = premul(color, 1) };
    path_paint(w, &a, false, &f, 0);
    path_free(&a);
}

static void turned_box(ui_win *w, const ui_box_paint *b) {
    double r[4], x = b->x, y = b->y, bw = b->w, bh = b->h;
    if (bw <= 0 || bh <= 0) return;
    for (int i = 0; i < 4; i++) r[i] = b->radius[i];
    fit_radii(r, bw, bh);
    double r8[8];
    if ((b->shadow_color >> 24) != 0) {
        double e = b->shadow_spread;
        for (int i = 0; i < 8; i++) r8[i] = r[i / 2] > 0 ? fmax(0, r[i / 2] + e) : 0;
        path a = { 0 };
        round_box(&a, w->m, x + b->shadow_x - e, y + b->shadow_y - e, bw + 2 * e, bh + 2 * e, r8, false);
        fill f = { .kind = 's', .c = premul(b->shadow_color, b->alpha) };
        path_paint(w, &a, false, &f, b->shadow_blur / 2 * w->scale);
        path_free(&a);
    }
    for (int i = 0; i < 8; i++) r8[i] = r[i / 2];
    path a = { 0 };
    round_box(&a, w->m, x, y, bw, bh, r8, false);
    fill f = { .kind = 's', .c = premul(b->top, b->alpha) };
    color_stop two[2] = { { 0, premul(b->top, b->alpha) }, { 1, premul(b->bottom, b->alpha) } };
    if (b->top != b->bottom) {
        f.kind = 'l';
        f.v[0] = x; f.v[1] = y; f.v[2] = x; f.v[3] = y + bh;
        f.n = 2;
        f.stops = two;
        matrix_inv(f.inv, w->m);
    }
    path_paint(w, &a, false, &f, 0);
    path_free(&a);
    double t = b->border[0], ri = b->border[1], bo = b->border[2], l = b->border[3];
    for (int i = 0; i < 4; i++) {
        if (b->border[i] <= 0) continue;
        pt q[4];
        pt o0 = { x, y }, o1 = { x + bw, y }, o2 = { x + bw, y + bh }, o3 = { x, y + bh };
        pt i0 = { x + l, y + t }, i1 = { x + bw - ri, y + t }, i2 = { x + bw - ri, y + bh - bo }, i3 = { x + l, y + bh - bo };
        if (i == 0) { q[0] = o0; q[1] = o1; q[2] = i1; q[3] = i0; }
        else if (i == 1) { q[0] = o1; q[1] = o2; q[2] = i2; q[3] = i1; }
        else if (i == 2) { q[0] = o2; q[1] = o3; q[2] = i3; q[3] = i2; }
        else { q[0] = o3; q[1] = o0; q[2] = i0; q[3] = i3; }
        path e = { 0 };
        for (int j = 0; j < 4; j++) {
            pt o = moved(w->m, q[j].x, q[j].y);
            path_add(&e, o.x, o.y);
        }
        path_end(&e);
        fill g = { .kind = 's', .c = premul(b->border_color[i], b->alpha) };
        path_paint(w, &e, false, &g, 0);
        path_free(&e);
    }
}

/* The outline of a letter, whose pen stands at (x, y). */
static void glyph_path(path *a, ui_font *f, uint32_t cp, double k, double x, double y, const double m[6]) {
    stbtt_vertex *v = NULL;
    if (f->nthen || after_all >= 0) {
        ui_font *o = holder(f, cp);
        k = scale_as(f, o, k);
        f = o;
    }
    int n = stbtt_GetGlyphShape(&f->info, glyph_of(f, cp), &v);
    pt at = { 0, 0 };
#define GO(px, py) moved(m, x + (px) * k, y - (py) * k)
    for (int i = 0; i < n; i++) {
        pt to = GO(v[i].x, v[i].y);
        if (v[i].type == STBTT_vmove) {
            path_end(a);
            path_add(a, to.x, to.y);
        } else if (v[i].type == STBTT_vline) {
            path_add(a, to.x, to.y);
        } else if (v[i].type == STBTT_vcurve) {
            pt c = GO(v[i].cx, v[i].cy);
            pt c1 = { at.x + (c.x - at.x) * 2 / 3, at.y + (c.y - at.y) * 2 / 3 }, c2 = { to.x + (c.x - to.x) * 2 / 3, to.y + (c.y - to.y) * 2 / 3 };
            curve(a, at, c1, c2, to);
        } else {
            curve(a, at, GO(v[i].cx, v[i].cy), GO(v[i].cx1, v[i].cy1), to);
        }
        at = to;
    }
#undef GO
    path_end(a);
    stbtt_FreeShape(&f->info, v);
}

/* How far the letters of a text go below the line that they stand on. */
double ui_ink_below(int32_t font, double size, const char *text) {
    ui_font *f = font_at(font);
    double k = em_scale(f, size), low = 0;
    const unsigned char *t = (const unsigned char *)text;
    while (*t) {
        uint32_t cp = next_unit(f, &t);
        ui_font *o = holder(f, cp);
        int x0, y0, x1, y1;
        if (stbtt_GetGlyphBox(&o->info, glyph_of(o, cp), &x0, &y0, &x1, &y1) && -y0 * scale_as(f, o, k) > low) low = -y0 * scale_as(f, o, k);
    }
    return low;
}

static double ink_gaps[256];

int32_t ui_ink_gaps(int32_t font, double size, const char *text, double y0, double y1) {
    ui_font *f = font_at(font);
    double k = em_scale(f, size), base = em_scale(f, size * text_scale), pen = 0;
    const unsigned char *t = (const unsigned char *)text;
    const double unit[6] = { 1, 0, 0, 1, 0, 0 };
    int n = 0;
    uint32_t before = 0;
    while (*t && n + 2 <= 256) {
        uint32_t cp = next_unit(f, &t);
        pen += kern(f, base, before, cp) / text_scale;
        before = cp;
        path a = { 0 };
        if (cp != ' ' && !is_unseen(cp)) glyph_path(&a, f, cp, k, pen, 0, unit);
        double from = 1e9, to = -1e9;
        for (int i = 0, part = 0; part < a.parts; part++) {
            for (int j = i; j < a.ends[part]; j++) {
                pt p = a.p[j], q = a.p[j + 1 < a.ends[part] ? j + 1 : i];
                double lo = fmin(p.y, q.y), hi = fmax(p.y, q.y);
                if (hi <= y0 || lo >= y1) continue;
                double d = q.y - p.y;
                for (int e = 0; e < 2; e++) {
                    double y = e ? (q.y < y0 ? y0 : (q.y > y1 ? y1 : q.y)) : (p.y < y0 ? y0 : (p.y > y1 ? y1 : p.y));
                    double x = fabs(d) < 1e-9 ? (e ? q.x : p.x) : p.x + (q.x - p.x) * (y - p.y) / d;
                    if (x < from) from = x;
                    if (x > to) to = x;
                }
            }
            i = a.ends[part];
        }
        path_free(&a);
        if (to >= from) {
            ink_gaps[n++] = from;
            ink_gaps[n++] = to;
        }
        pen += advance(f, base, cp) / text_scale;
    }
    return n;
}

double ui_ink_gap(int32_t i) { return i >= 0 && i < 256 ? ink_gaps[i] : 0; }

/* A picture whose pixels do not go to those of the window. */
typedef struct { const unsigned char *data; cover c; double inv[6], x, y, wide, high, alpha; int pw, ph, nearest; } into_args;

static void into_rows(const paint_job *j, int y0, int y1) {
    const into_args *a = (const into_args *)(const void *)j->args;
    const unsigned char *px = a->data;
    cover c = a->c;
    const double *inv = a->inv;
    double x = a->x, y = a->y, wide = a->wide, high = a->high, alpha = a->alpha;
    int pw = a->pw, ph = a->ph, nearest = a->nearest, cw = c.r.x1 - c.r.x0;
    for (int py = y0; py < y1; py++) {
        uint32_t *row = j->px + (size_t)py * j->pw;
        for (int qx = c.r.x0; qx < c.r.x1; qx++) {
            double k = c.a[(size_t)(py - c.r.y0) * cw + (qx - c.r.x0)] / 255.0 * alpha;
            if (k <= 0) continue;
            pt o = moved(inv, qx + 0.5, py + 0.5);
            double u = (o.x - x) / wide * pw, v = (o.y - y) / high * ph;
            double s[4] = { 0, 0, 0, 0 };
            if (!nearest) { u -= 0.5; v -= 0.5; }
            int u0 = floor_int(u), v0 = floor_int(v);
            double tx = nearest ? 0 : u - u0, ty = nearest ? 0 : v - v0;
            for (int i = 0; i < 4; i++) {
                double part = (i % 2 ? tx : 1 - tx) * (i / 2 ? ty : 1 - ty);
                if (part <= 0) continue;
                int ix = u0 + i % 2, iy = v0 + i / 2;
                ix = ix < 0 ? 0 : (ix >= pw ? pw - 1 : ix);
                iy = iy < 0 ? 0 : (iy >= ph ? ph - 1 : iy);
                const unsigned char *q = px + ((size_t)iy * pw + ix) * 4;
                for (int n = 0; n < 4; n++) s[n] += part * q[n] / 255.0;
            }
            blend(row + qx, j->layered, s[0] * k, s[1] * k, s[2] * k, s[3] * k);
        }
    }
}

void ui_picture_in(void *p, const void *data, int32_t pw, int32_t ph, double x, double y, double wide, double high, double alpha, int32_t nearest) {
    ui_win *w = p;
    double inv[6];
    if (pw < 1 || ph < 1 || wide <= 0 || high <= 0 || !matrix_inv(inv, w->m)) return;
    path a = { 0 };
    round_box(&a, w->m, x, y, wide, high, NULL, true);
    cover c = path_cover(&a, w->clip[w->nclip - 1], false);
    path_free(&a);
    if (!c.a) return;
    into_args in = { .data = data, .c = c, .pw = pw, .ph = ph, .x = x, .y = y, .wide = wide, .high = high, .alpha = alpha, .nearest = nearest };
    memcpy(in.inv, inv, sizeof inv);
    NOW(w, c.r, into_rows, in);
    free(c.a);
}

/* A part with its corners in one direction, so that parts over each other add
   up. */
static void path_part(path *a, const pt *q, int n) {
    double area = 0;
    for (int i = 0; i < n; i++) area += q[i].x * q[(i + 1) % n].y - q[(i + 1) % n].x * q[i].y;
    if (fabs(area) < 1e-12) return;
    for (int i = 0; i < n; i++) path_add(a, q[area > 0 ? i : n - 1 - i].x, q[area > 0 ? i : n - 1 - i].y);
    path_end(a);
}

/* The line along the edges of a path, `half` to each side, with sharp corners. */
static path path_outline(const path *a, double half) {
    path out = { 0 };
    for (int k = 0, from = 0; k < a->parts; from = a->ends[k++]) {
        int count = a->ends[k] - from, n = 0;
        pt *p = malloc((size_t)count * sizeof(pt));
        if (!p) return out;
        for (int i = 0; i < count; i++) {
            pt q = a->p[from + i];
            if (n == 0 || hypot(q.x - p[n - 1].x, q.y - p[n - 1].y) > 1e-4) p[n++] = q;
        }
        while (n > 1 && hypot(p[0].x - p[n - 1].x, p[0].y - p[n - 1].y) <= 1e-4) n--;
        for (int i = 0; i < n && n > 1; i++) {
            pt u = p[(i + n - 1) % n], v = p[i], w = p[(i + 1) % n];
            double l = hypot(w.x - v.x, w.y - v.y), l0 = hypot(v.x - u.x, v.y - u.y);
            double nx = -(w.y - v.y) / l * half, ny = (w.x - v.x) / l * half;
            double mx = -(v.y - u.y) / l0 * half, my = (v.x - u.x) / l0 * half;
            pt q[4] = { { v.x + nx, v.y + ny }, { w.x + nx, w.y + ny }, { w.x - nx, w.y - ny }, { v.x - nx, v.y - ny } };
            path_part(&out, q, 4);
            /* The corner, on the outer side. */
            double turn = mx * ny - my * nx, side = turn > 0 ? -1 : 1;
            double sx = nx + mx, sy = ny + my, dot = sx * sx + sy * sy;
            pt j[4] = { v, { v.x + side * mx, v.y + side * my }, { v.x, v.y }, { v.x + side * nx, v.y + side * ny } };
            if (dot > half * half * 4 / 16.0) {
                double t = side * 2 * half * half / dot;
                j[2] = (pt){ v.x + sx * t, v.y + sy * t };
                path_part(&out, j, 4);
            } else {
                j[2] = j[3];
                path_part(&out, j, 3);
            }
        }
        free(p);
    }
    return out;
}

/* Letters by their outlines: turned, or with a soft edge or only their
   lines. `each` is how far apart they stand beside their own width, and
   `slant` how much they lean. */
void ui_letters(void *p, int32_t font, double size, double x, double baseline, const char *text, const char *how, double alpha) {
    ui_win *w = p;
    ui_font *f = font_at(font);
    double k = em_scale(f, size), base = em_scale(f, size * text_scale);
    double slant = 0, bold = 0, outline = 0, sigma = 0, letter = 0, word = 0, turn = 0, stretch = 1;
    fill q = { .kind = 's' };
    q.c = premul(0xff000000u, alpha);
    const char *s = how;
    while (*s) {
        char c = *s++;
        if (c == 'k') slant = number_of(&s);
        else if (c == 'w') bold = number_of(&s);
        else if (c == 'o') outline = number_of(&s);
        else if (c == 'b') sigma = number_of(&s);
        else if (c == 'g') { letter = number_of(&s); word = number_of(&s); }
        else if (c == 'z') stretch = number_of(&s);
        else if (c == 'u') turn = number_of(&s);
        else if (c == 's') q.c = premul((uint32_t)(int64_t)number_of(&s), alpha);
    }
    (void)turn;
    path a = { 0 };
    const unsigned char *t = (const unsigned char *)text;
    double pen = 0;
    double m[6];
    /* Leaning is around the baseline. */
    double lean[6] = { stretch, 0, -slant * stretch, 1, x + slant * baseline * stretch, 0 };
    matrix_mul(m, w->m, lean);
    uint32_t before = 0;
    while (*t) {
        uint32_t cp = next_unit(f, &t);
        pen += kern(f, base, before, cp) / text_scale * stretch;
        before = cp;
        int many = 0;
        ui_font *of = holder(f, cp);
        const unsigned char *layer = sigma > 0 || outline > 0 ? NULL : layers_of(of, cp, &many);
        for (int i = 0; layer && i < many; i++, layer += 4) {
            path b = { 0 };
            fill own = q;
            uint32_t which = be16(layer + 2);
            if (which < (uint32_t)of->ncolors) own.c = premul(of->colors[which], q.c.a);
            glyph_path(&b, of, UNIT_GLYPH | be16(layer), scale_as(f, of, k), pen / stretch, baseline, m);
            path_paint(w, &b, false, &own, 0);
            path_free(&b);
        }
        const bits *pic = of->bits && !(sigma > 0) && !(outline > 0) && cp != ' ' && !is_unseen(cp) ? bits_whole(of, (uint32_t)glyph_of(of, cp)) : NULL;
        if (pic) {
            double each = bits_em(f, of, k) / pic->em;
            ui_picture_in(w, pic->px, pic->w, pic->h, x + pen + pic->left * each * stretch, baseline - pic->top * each, pic->w * each * stretch, pic->h * each, q.c.a, 0);
        } else if (!many && cp != ' ' && !is_unseen(cp)) glyph_path(&a, f, cp, k, pen / stretch, baseline, m);
        pen += advance(f, base, cp) / text_scale * stretch + letter + (cp == ' ' || cp == 0xa0 ? word : 0);
    }
    if (bold > 0) {
        /* Heavier letters than the font has: a second time beside. */
        path b = { 0 };
        t = (const unsigned char *)text;
        pen = bold;
        before = 0;
        while (*t) {
            uint32_t cp = next_unit(f, &t);
            pen += kern(f, base, before, cp) / text_scale * stretch;
            before = cp;
            if (cp != ' ' && !is_unseen(cp)) glyph_path(&b, f, cp, k, pen / stretch, baseline, m);
            pen += advance(f, base, cp) / text_scale * stretch + letter + (cp == ' ' || cp == 0xa0 ? word : 0);
        }
        path_paint(w, &b, false, &q, sigma * w->scale);
        path_free(&b);
    }
    if (outline > 0) {
        path b = path_outline(&a, outline / 2 * w->scale);
        path_free(&a);
        a = b;
    }
    path_paint(w, &a, false, &q, sigma * w->scale);
    path_free(&a);
}
