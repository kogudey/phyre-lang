/* Fonts whose weight, width or slant can be anything (OpenType variations with `glyf`
   shapes), included by ui_sys.c after ui_woff2.h: a font for one place on its axes is
   made as a whole, with the points of its glyphs moved. Nothing in a file is trusted. */

typedef struct { char tag[5]; double least, usual, most; } fv_axis;

/* A table of a font; its length is 0 when it is not there. */
static wf_part fv_table(const unsigned char *d, size_t n, uint32_t start, const char *tag) {
    wf_part none = { NULL, 0 };
    if (start + 12 > n) return none;
    unsigned many = (unsigned)d[start + 4] << 8 | d[start + 5];
    if (start + 12 + (size_t)many * 16 > n) return none;
    for (unsigned i = 0; i < many; i++) {
        const unsigned char *t = d + start + 12 + i * 16;
        size_t at = be32(t + 8), long_n = be32(t + 12);
        if (memcmp(t, tag, 4) == 0 && at <= n && long_n <= n - at) { wf_part out = { d + at, long_n }; return out; }
    }
    return none;
}

static int fv_u16(wf_part t, size_t at) { return at + 2 <= t.n ? t.p[at] << 8 | t.p[at + 1] : 0; }
static int fv_i16(wf_part t, size_t at) { return (int16_t)fv_u16(t, at); }
static uint32_t fv_u32(wf_part t, size_t at) { return at + 4 <= t.n ? be32(t.p + at) : 0; }

/* The axes of a font, 16 at the most; returns how many. */
static int fv_axes(const unsigned char *d, size_t n, uint32_t start, fv_axis *out) {
    wf_part t = fv_table(d, n, start, "fvar");
    if (t.n < 16) return 0;
    size_t at = (size_t)fv_u16(t, 4), wide = (size_t)fv_u16(t, 10);
    int many = fv_u16(t, 8);
    if (many < 1 || many > 16 || wide < 20 || at + (size_t)many * wide > t.n) return 0;
    for (int i = 0; i < many; i++) {
        size_t a = at + (size_t)i * wide;
        memcpy(out[i].tag, t.p + a, 4);
        out[i].tag[4] = 0;
        out[i].least = (int32_t)fv_u32(t, a + 4) / 65536.0;
        out[i].usual = (int32_t)fv_u32(t, a + 8) / 65536.0;
        out[i].most = (int32_t)fv_u32(t, a + 12) / 65536.0;
    }
    return many;
}

/* Where a font is on its axes, from -1 to 1, for "wght 450 wdth 80 ". */
static void fv_place(wf_part avar, const fv_axis *axes, int many, const char *where, double *out) {
    size_t at = 8;
    for (int i = 0; i < many; i++) {
        double v = axes[i].usual;
        const char *s = where;
        while (strlen(s) >= 6) {
            char *e;
            double to = strtod(s + 5, &e);
            if (e == s + 5) break;
            if (memcmp(s, axes[i].tag, 4) == 0) v = to;
            s = e;
            while (*s == ' ') s++;
        }
        v = v < axes[i].least ? axes[i].least : (v > axes[i].most ? axes[i].most : v);
        v = v < axes[i].usual ? (axes[i].usual > axes[i].least ? (v - axes[i].usual) / (axes[i].usual - axes[i].least) : 0) : (axes[i].most > axes[i].usual ? (v - axes[i].usual) / (axes[i].most - axes[i].usual) : 0);
        if (avar.n >= 8 && fv_u16(avar, 0) == 1 && i < fv_u16(avar, 6)) {
            int n = fv_u16(avar, at);
            double x0 = 0, y0 = 0;
            for (int k = 0; k < n; k++) {
                double x = fv_i16(avar, at + 2 + (size_t)k * 4) / 16384.0, y = fv_i16(avar, at + 4 + (size_t)k * 4) / 16384.0;
                if (k > 0 && v >= x0 && v <= x) { v = x > x0 ? y0 + (v - x0) * (y - y0) / (x - x0) : y; break; }
                x0 = x;
                y0 = y;
            }
            at += 2 + (size_t)n * 4;
        }
        out[i] = v;
    }
}

/* The numbers of the points that a change is for; NULL and -1 for all of them. */
static int *fv_points(wf_part *s, int *many, int *bad) {
    int n = (int)wf_take(s, 1, bad);
    if (n & 128) n = (n & 127) << 8 | (int)wf_take(s, 1, bad);
    *many = n == 0 ? -1 : n;
    if (n == 0 || *bad) return NULL;
    int *out = malloc((size_t)n * sizeof *out), at = 0, last = 0;
    if (!out) { *bad = 1; return NULL; }
    while (at < n && !*bad) {
        int c = (int)wf_take(s, 1, bad), run = (c & 127) + 1;
        for (int i = 0; i < run && at < n; i++) {
            last += (int)wf_take(s, c & 128 ? 2 : 1, bad);
            out[at++] = last;
        }
    }
    while (at < n) out[at++] = 1 << 30;
    return out;
}

static void fv_steps(wf_part *s, double *out, int n, int *bad) {
    int at = 0;
    while (at < n && !*bad) {
        int c = (int)wf_take(s, 1, bad), run = (c & 63) + 1;
        for (int i = 0; i < run && at < n; i++) out[at++] = c & 128 ? 0 : (c & 64 ? (int16_t)wf_take(s, 2, bad) : (int8_t)wf_take(s, 1, bad));
    }
    while (at < n) out[at++] = 0;
}

/* The points between those that move go with them. */
static void fv_between(double *move, const unsigned char *moved, const int *at, int from, int to) {
    int first = -1;
    for (int i = from; i < to; i++) if (moved[i]) { first = i; break; }
    if (first < 0) return;
    int a = first;
    do {
        int z = a + 1 == to ? from : a + 1;
        while (!moved[z]) z = z + 1 == to ? from : z + 1;
        for (int i = a + 1 == to ? from : a + 1; i != z; i = i + 1 == to ? from : i + 1) {
            double pa = at[a], pz = at[z], da = move[a], dz = move[z], p = at[i];
            if (pa > pz) { double t = pa; pa = pz; pz = t; t = da; da = dz; dz = t; }
            move[i] = pa == pz ? (da == dz ? da : 0) : (p <= pa ? da : (p >= pz ? dz : da + (p - pa) * (dz - da) / (pz - pa)));
        }
        a = z;
    } while (a != first);
}

typedef struct {
    wf_part gvar;
    int axes, shared, count, wide;
    size_t shared_at, data_at;
    const double *place;
} fv_moves;

/* Adds up how far the `n` points of a glyph move; the last four are not of its shape. */
static void fv_glyph(const fv_moves *m, int g, int n, const int *xs, const int *ys, const int *ends, int contours, double *dx, double *dy) {
    if (g >= m->count) return;
    size_t a = m->wide ? fv_u32(m->gvar, 20 + (size_t)g * 4) : (size_t)fv_u16(m->gvar, 20 + (size_t)g * 2) * 2;
    size_t z = m->wide ? fv_u32(m->gvar, 24 + (size_t)g * 4) : (size_t)fv_u16(m->gvar, 22 + (size_t)g * 2) * 2;
    if (z <= a || m->data_at > m->gvar.n || z > m->gvar.n - m->data_at) return;
    wf_part all = { m->gvar.p + m->data_at + a, z - a };
    int bad = 0, count = fv_u16(all, 0), data = fv_u16(all, 2), nshared = 0;
    if ((size_t)data > all.n) return;
    wf_part head = { all.p + 4, all.n >= 4 ? all.n - 4 : 0 }, body = { all.p + data, all.n - (size_t)data };
    int *shared = NULL;
    if (count & 0x8000) shared = fv_points(&body, &nshared, &bad);
    double *mx = malloc((size_t)n * sizeof *mx), *my = malloc((size_t)n * sizeof *my), *steps = malloc((size_t)n * 2 * sizeof *steps);
    unsigned char *moved = malloc((size_t)n);
    if (!mx || !my || !steps || !moved) bad = 1;
    for (int i = 0; i < (count & 0xfff) && !bad; i++) {
        size_t long_n = wf_take(&head, 2, &bad);
        int index = (int)wf_take(&head, 2, &bad);
        double peak[16], from[16], to[16], much = 1;
        for (int k = 0; k < m->axes; k++) peak[k] = index & 0x8000 ? (int16_t)wf_take(&head, 2, &bad) / 16384.0 : fv_i16(m->gvar, m->shared_at + ((size_t)(index & 0xfff) * (size_t)m->axes + (size_t)k) * 2) / 16384.0;
        if (!(index & 0x8000) && (index & 0xfff) >= m->shared) bad = 1;
        if (index & 0x4000) {
            for (int k = 0; k < m->axes; k++) from[k] = (int16_t)wf_take(&head, 2, &bad) / 16384.0;
            for (int k = 0; k < m->axes; k++) to[k] = (int16_t)wf_take(&head, 2, &bad) / 16384.0;
        }
        if (bad || long_n > body.n) break;
        wf_part own = { body.p, long_n };
        body.p += long_n;
        body.n -= long_n;
        for (int k = 0; k < m->axes; k++) {
            double c = m->place[k], p = peak[k];
            if (p == 0 || c == p) continue;
            if (index & 0x4000) much *= c <= from[k] || c >= to[k] ? 0 : (c < p ? (c - from[k]) / (p - from[k]) : (to[k] - c) / (to[k] - p));
            else much *= c == 0 || c < (p < 0 ? p : 0) || c > (p > 0 ? p : 0) ? 0 : c / p;
        }
        if (much == 0) continue;
        int nown = nshared;
        int *points = index & 0x2000 ? fv_points(&own, &nown, &bad) : shared;
        int nsteps = nown < 0 || !points ? n : nown;
        if (nsteps > n) { double *more = realloc(steps, (size_t)nsteps * 2 * sizeof *steps); if (more) steps = more; else bad = 1; }
        if (!bad) {
            fv_steps(&own, steps, nsteps, &bad);
            fv_steps(&own, steps + nsteps, nsteps, &bad);
            if (!points) {
                for (int k = 0; k < n; k++) { dx[k] += steps[k] * much; dy[k] += steps[nsteps + k] * much; }
            } else {
                memset(moved, 0, (size_t)n);
                for (int k = 0; k < n; k++) mx[k] = my[k] = 0;
                for (int k = 0; k < nsteps; k++) if (points[k] < n) { moved[points[k]] = 1; mx[points[k]] = steps[k]; my[points[k]] = steps[nsteps + k]; }
                for (int k = 0, start = 0; k < contours; k++) {
                    if (ends[k] >= start) { fv_between(mx, moved, xs, start, ends[k] + 1); fv_between(my, moved, ys, start, ends[k] + 1); }
                    start = ends[k] + 1;
                }
                for (int k = 0; k < n; k++) { dx[k] += mx[k] * much; dy[k] += my[k] * much; }
            }
        }
        if (points != shared) free(points);
    }
    free(shared);
    free(mx);
    free(my);
    free(steps);
    free(moved);
}

static int fv_round(double v) { return (int)floor(v + 0.5); }

static void fv_set16(unsigned char *p, int v) { p[0] = (unsigned char)(v >> 8); p[1] = (unsigned char)v; }

/* The box of a glyph made of others, from the boxes of those. */
static int fv_box(const unsigned char *glyf, size_t n, const uint32_t *at, int count, int g, int deep, double *box) {
    if (g >= count || at[g + 1] <= at[g] || at[g + 1] > n || deep > 6) return 0;
    wf_part s = { glyf + at[g], at[g + 1] - at[g] };
    if (fv_i16(s, 0) >= 0) {
        for (int i = 0; i < 4; i++) box[i] = fv_i16(s, 2 + (size_t)i * 2);
        return 1;
    }
    int bad = 0, any = 0;
    s.p += 10;
    s.n -= s.n < 10 ? s.n : 10;
    for (uint32_t f = 0x20; (f & 0x20) && !bad;) {
        f = wf_take(&s, 2, &bad);
        int of = (int)wf_take(&s, 2, &bad), x = (int16_t)wf_take(&s, 2, &bad), y = (int16_t)wf_take(&s, 2, &bad);
        double m[4] = { 1, 0, 0, 1 }, in[4];
        if (f & 8) m[0] = m[3] = (int16_t)wf_take(&s, 2, &bad) / 16384.0;
        else if (f & 0x40) { m[0] = (int16_t)wf_take(&s, 2, &bad) / 16384.0; m[3] = (int16_t)wf_take(&s, 2, &bad) / 16384.0; }
        else if (f & 0x80) for (int i = 0; i < 4; i++) m[i] = (int16_t)wf_take(&s, 2, &bad) / 16384.0;
        if (bad || !fv_box(glyf, n, at, count, of, deep + 1, in)) continue;
        for (int i = 0; i < 4; i++) {
            double a = in[i & 1 ? 2 : 0], b = in[i & 2 ? 3 : 1];
            double px = a * m[0] + b * m[2] + (f & 2 ? x : 0), py = a * m[1] + b * m[3] + (f & 2 ? y : 0);
            if (!any || px < box[0]) box[0] = px;
            if (!any || py < box[1]) box[1] = py;
            if (!any || px > box[2]) box[2] = px;
            if (!any || py > box[3]) box[3] = py;
            any = 1;
        }
    }
    return any;
}

/* A font at one place of its axes, as "wght 450 wdth 80 "; NULL when it has none. */
static unsigned char *fv_instance(const unsigned char *d, size_t n, uint32_t start, const char *where, size_t *size) {
    fv_axis axes[16];
    double place[16];
    int many = fv_axes(d, n, start, axes), bad = 0;
    wf_part glyf = fv_table(d, n, start, "glyf"), loca = fv_table(d, n, start, "loca"), gvar = fv_table(d, n, start, "gvar"), head = fv_table(d, n, start, "head");
    wf_part maxp = fv_table(d, n, start, "maxp"), hhea = fv_table(d, n, start, "hhea"), hmtx = fv_table(d, n, start, "hmtx");
    int count = fv_u16(maxp, 4), widths = fv_u16(hhea, 34), wide = fv_u16(head, 50);
    if (many < 1 || gvar.n < 20 || head.n < 54 || hhea.n < 36 || count < 1 || widths < 1 || widths > count || fv_u16(gvar, 4) != many) return NULL;
    if (loca.n < ((size_t)count + 1) * (wide ? 4 : 2) || hmtx.n < (size_t)widths * 4 + (size_t)(count - widths) * 2) return NULL;
    fv_place(fv_table(d, n, start, "avar"), axes, many, where, place);
    fv_moves m = { gvar, many, fv_u16(gvar, 6), fv_u16(gvar, 12), fv_u16(gvar, 14) & 1, fv_u32(gvar, 8), fv_u32(gvar, 16), place };
    if (gvar.n < 20 + ((size_t)m.count + 1) * (m.wide ? 4 : 2)) return NULL;
    wf_out shapes = { 0 }, across = { 0 };
    uint32_t *at = calloc((size_t)count + 1, sizeof *at);
    unsigned char *out = NULL, *made_of = calloc(1, (size_t)count);
    int *xs = NULL, *ys = NULL, *ends = NULL;
    double *dx = NULL, *dy = NULL;
    unsigned char *flags = NULL;
    size_t room = 0;
    if (!at || !made_of) goto end;
    for (int g = 0; g < count && !shapes.bad; g++) {
        at[g] = (uint32_t)shapes.n;
        size_t a = wide ? fv_u32(loca, (size_t)g * 4) : (size_t)fv_u16(loca, (size_t)g * 2) * 2, z = wide ? fv_u32(loca, (size_t)g * 4 + 4) : (size_t)fv_u16(loca, (size_t)g * 2 + 2) * 2;
        wf_part s = { glyf.p, 0 };
        if (z > a && z <= glyf.n) { s.p = glyf.p + a; s.n = z - a; }
        wf_part whole = s;
        int kinds = s.n >= 10 ? fv_i16(s, 0) : 0, points = 0, left = s.n >= 10 ? fv_i16(s, 2) : 0;
        int advance = fv_u16(hmtx, (size_t)(g < widths ? g : widths - 1) * 4), bearing = g < widths ? fv_i16(hmtx, (size_t)g * 4 + 2) : fv_i16(hmtx, (size_t)widths * 4 + (size_t)(g - widths) * 2);
        bad = 0;
        s.p += s.n >= 10 ? 10 : 0;
        s.n -= s.n >= 10 ? 10 : 0;
        if (kinds > 0) {
            if (s.n < (size_t)kinds * 2) kinds = 0;
            else points = fv_u16(s, (size_t)kinds * 2 - 2) + 1;
        } else if (kinds < 0) {
            wf_part t = s;
            for (uint32_t f = 0x20; (f & 0x20) && !bad; points++) {
                f = wf_take(&t, 2, &bad);
                wf_take(&t, 2, &bad);
                wf_take(&t, f & 1 ? 4 : 2, &bad);
                if (f & 8) wf_take(&t, 2, &bad);
                else if (f & 0x40) wf_take(&t, 4, &bad);
                else if (f & 0x80) { wf_take(&t, 4, &bad); wf_take(&t, 4, &bad); }
            }
            if (bad) { kinds = 0; points = 0; }
        }
        size_t need = (size_t)points + 4 + (size_t)(kinds > 0 ? kinds : 0);
        if (need > room) {
            room = need * 2;
            free(xs); free(ys); free(ends); free(dx); free(dy); free(flags);
            xs = malloc(room * sizeof *xs); ys = malloc(room * sizeof *ys); ends = malloc(room * sizeof *ends);
            dx = malloc(room * sizeof *dx); dy = malloc(room * sizeof *dy); flags = malloc(room);
            if (!xs || !ys || !ends || !dx || !dy || !flags) goto end;
        }
        bad = 0;
        if (kinds > 0) {
            for (int i = 0; i < kinds; i++) {
                ends[i] = (int)wf_take(&s, 2, &bad);
                if ((i > 0 && ends[i] < ends[i - 1]) || ends[i] >= points) bad = 1;
            }
            size_t orders = wf_take(&s, 2, &bad);
            if (orders > s.n) bad = 1;
            else { s.p += orders; s.n -= orders; }
            for (int i = 0; i < points && !bad;) {
                unsigned char f = (unsigned char)wf_take(&s, 1, &bad);
                int again = f & 8 ? (int)wf_take(&s, 1, &bad) : 0;
                do flags[i++] = f; while (again-- > 0 && i < points);
            }
            for (int side = 0; side < 2 && !bad; side++) {
                int v = 0, *to = side ? ys : xs, small = side ? 4 : 2, same = side ? 32 : 16;
                for (int i = 0; i < points && !bad; i++) {
                    if (flags[i] & small) { int c = (int)wf_take(&s, 1, &bad); v += flags[i] & same ? c : -c; }
                    else if (!(flags[i] & same)) v += (int16_t)wf_take(&s, 2, &bad);
                    to[i] = v;
                }
            }
        } else if (kinds < 0) {
            wf_part t = s;
            for (int i = 0; i < points; i++) {
                uint32_t f = wf_take(&t, 2, &bad);
                wf_take(&t, 2, &bad);
                uint32_t v = wf_take(&t, f & 1 ? 4 : 2, &bad);
                xs[i] = f & 1 ? (int16_t)(v >> 16) : (int8_t)(v >> 8);
                ys[i] = f & 1 ? (int16_t)v : (int8_t)v;
                if (f & 8) wf_take(&t, 2, &bad);
                else if (f & 0x40) wf_take(&t, 4, &bad);
                else if (f & 0x80) { wf_take(&t, 4, &bad); wf_take(&t, 4, &bad); }
            }
        }
        if (bad) { kinds = 0; points = 0; bad = 0; }
        for (int i = 0; i < 4; i++) { xs[points + i] = i == 0 ? left - bearing : (i == 1 ? left - bearing + advance : 0); ys[points + i] = 0; }
        for (int i = 0; i < points + 4; i++) dx[i] = dy[i] = 0;
        fv_glyph(&m, g, points + 4, xs, ys, ends, kinds > 0 ? kinds : 0, dx, dy);
        double from = dx[points];
        int went = fv_round(advance + dx[points + 1] - from);
        int least = 0;
        if (kinds > 0) {
            unsigned char *p = wf_more(&shapes, 12 + (size_t)kinds * 2 + (size_t)points * 5);
            if (!p) goto end;
            int box[4] = { 0, 0, 0, 0 }, x = 0, y = 0;
            fv_set16(p, kinds);
            for (int i = 0; i < kinds; i++) fv_set16(p + 10 + i * 2, ends[i]);
            unsigned char *f = p + 12 + kinds * 2, *px = f + points, *py = px + points * 2;
            for (int i = 0; i < points; i++) {
                int nx = fv_round(xs[i] + dx[i] - from), ny = fv_round(ys[i] + dy[i]);
                f[i] = flags[i] & 0x41;
                fv_set16(px + i * 2, nx - x);
                fv_set16(py + i * 2, ny - y);
                x = nx;
                y = ny;
                if (i == 0 || x < box[0]) box[0] = x;
                if (i == 0 || y < box[1]) box[1] = y;
                if (i == 0 || x > box[2]) box[2] = x;
                if (i == 0 || y > box[3]) box[3] = y;
            }
            for (int i = 0; i < 4; i++) fv_set16(p + 2 + i * 2, box[i]);
            least = box[0];
        } else if (kinds < 0) {
            made_of[g] = 1;
            unsigned char *p = wf_more(&shapes, 10);
            if (!p) goto end;
            memcpy(p, whole.p, 10);
            wf_part t = s;
            for (int i = 0; i < points; i++) {
                uint32_t f = wf_take(&t, 2, &bad), of = wf_take(&t, 2, &bad);
                wf_take(&t, f & 1 ? 4 : 2, &bad);
                size_t more = f & 8 ? 2 : (f & 0x40 ? 4 : (f & 0x80 ? 8 : 0));
                p = wf_more(&shapes, 8 + more);
                if (!p || bad) goto end;
                fv_set16(p, (int)((f | 1) & ~0x100u));
                fv_set16(p + 2, (int)of);
                fv_set16(p + 4, f & 2 ? fv_round(xs[i] + dx[i]) : (f & 1 ? xs[i] : xs[i] & 255));
                fv_set16(p + 6, f & 2 ? fv_round(ys[i] + dy[i]) : (f & 1 ? ys[i] : ys[i] & 255));
                memcpy(p + 8, t.p, more);
                t.p += more;
                t.n -= more;
            }
            least = left;
        }
        wf_more(&shapes, (4 - (shapes.n & 3)) & 3);
        wf_put16(&across, went < 0 ? 0 : went);
        wf_put16(&across, least);
    }
    if (shapes.bad || across.bad) goto end;
    at[count] = (uint32_t)shapes.n;
    for (int g = 0; g < count; g++) {
        double box[4] = { 0, 0, 0, 0 };
        if (!made_of[g] || !fv_box(shapes.p, shapes.n, at, count, g, 0, box)) continue;
        for (int i = 0; i < 4; i++) fv_set16(shapes.p + at[g] + 2 + i * 2, (int)(i < 2 ? floor(box[i]) : ceil(box[i])));
        fv_set16(across.p + (size_t)g * 4 + 2, (int)floor(box[0]));
    }
    static const char gone[] = "gvarfvaravarHVARMVARSTATcvarfpgmprepcvt gasphdmxLTSHVDMXDSIG";
    int tables = d[start + 4] << 8 | d[start + 5], kept = 0;
    size_t total = 12 + (size_t)tables * 16;
    for (int pass = 0; pass < 2; pass++) {
        size_t to = total;
        kept = 0;
        for (int i = 0; i < tables; i++) {
            const unsigned char *t = d + start + 12 + i * 16;
            int skip = 0;
            for (int k = 0; gone[k]; k += 4) skip = skip || memcmp(gone + k, t, 4) == 0;
            size_t from = be32(t + 8), long_n = be32(t + 12);
            if (skip || from > n || long_n > n - from) continue;
            int which = memcmp(t, "glyf", 4) == 0 ? 1 : (memcmp(t, "loca", 4) == 0 ? 2 : (memcmp(t, "hmtx", 4) == 0 ? 3 : 0));
            size_t w = which == 1 ? shapes.n : (which == 2 ? ((size_t)count + 1) * 4 : (which == 3 ? across.n : long_n));
            if (pass) {
                unsigned char *o = out + 12 + kept * 16;
                memcpy(o, t, 4);
                put32(o + 8, (uint32_t)to);
                put32(o + 12, (uint32_t)w);
                if (which == 2) for (int k = 0; k <= count; k++) put32(out + to + (size_t)k * 4, at[k]);
                else if (w) memcpy(out + to, which == 1 ? shapes.p : (which == 3 ? across.p : d + from), w);
                if (memcmp(t, "head", 4) == 0 && w >= 54) fv_set16(out + to + 50, 1);
                if (memcmp(t, "hhea", 4) == 0 && w >= 36) fv_set16(out + to + 34, count);
            }
            kept++;
            to += (w + 3) & ~(size_t)3;
        }
        if (!pass && (to > (size_t)512 << 20 || !(out = calloc(1, to + 4)))) goto end;
        if (pass && size) *size = to;
    }
    memcpy(out, d + start, 4);
    fv_set16(out + 4, kept);
end:
    free(xs); free(ys); free(ends); free(dx); free(dy); free(flags);
    free(at);
    free(made_of);
    free(shapes.p);
    free(across.p);
    return out;
}
