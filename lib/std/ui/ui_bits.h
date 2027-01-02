/* Letters that are pictures, as the emoji of Noto Color Emoji are: PNG files in the
   tables CBLC and CBDT of a font. A font may come from the web, so nothing in it is
   believed: `need` says for each read whether the font goes that far. */

static const unsigned char *need(const ui_font *f, size_t at, size_t n) {
    return at <= f->size && n <= f->size - at ? f->info.data + at : NULL;
}

/* The table `tag` of a font and how long it is; 0 when it has none. */
static size_t bits_table(const ui_font *f, const char *tag, size_t *n) {
    const unsigned char *head = need(f, (size_t)f->info.fontstart, 12);
    if (!head) return 0;
    for (uint32_t i = 0, many = be16(head + 4); i < many; i++) {
        const unsigned char *t = need(f, (size_t)f->info.fontstart + 12 + i * 16, 16);
        if (!t) return 0;
        if (memcmp(t, tag, 4) == 0) {
            *n = be32(t + 12);
            return be32(t + 8);
        }
    }
    return 0;
}

/* Finds out whether a font has pictures, and which set of them is the largest. */
static void font_bits(ui_font *f) {
    size_t n = 0, at = bits_table(f, "CBLC", &n), data = 0;
    f->bits = 0;
    if (!at || !bits_table(f, "CBDT", &data)) return;
    const unsigned char *h = need(f, at, 8);
    uint32_t many = h ? be32(h + 4) : 0;
    int most = 0;
    for (uint32_t i = 0; i < many && i < 64; i++) {
        const unsigned char *s = need(f, at + 8 + (size_t)i * 48, 48);
        if (s && s[46] == 32 && s[45] > most) {
            most = s[45];
            f->bits = (int32_t)i + 1;
        }
    }
}

/* Where the picture of glyph `g` is, with how far its left top corner is from the pen
   and how many pixels an em has. */
static const unsigned char *bits_of(const ui_font *f, uint32_t g, size_t *size, int *left, int *top, int *em) {
    size_t n = 0, d = 0, at = bits_table(f, "CBLC", &n), data = bits_table(f, "CBDT", &d);
    const unsigned char *s = f->bits > 0 && at && data ? need(f, at + 8 + (size_t)(f->bits - 1) * 48, 48) : NULL;
    if (!s) return NULL;
    *em = s[45];
    size_t list = at + be32(s);
    for (uint32_t i = 0, many = be32(s + 8); i < many && i < 65536; i++) {
        const unsigned char *r = need(f, list + (size_t)i * 8, 8);
        if (!r) return NULL;
        uint32_t first = be16(r), last = be16(r + 2);
        if (g < first || g > last) continue;
        size_t sub = list + be32(r + 4);
        const unsigned char *h = need(f, sub, 8);
        if (!h) return NULL;
        uint32_t kind = be16(h), form = be16(h + 2), k = g - first;
        size_t from = data + be32(h + 4), low = 0, high = 0;
        const unsigned char *big = NULL, *t;
        if (kind == 1) {
            if (!(t = need(f, sub + 8 + (size_t)k * 4, 8))) return NULL;
            low = be32(t);
            high = be32(t + 4);
        } else if (kind == 3) {
            if (!(t = need(f, sub + 8 + (size_t)k * 2, 4))) return NULL;
            low = be16(t);
            high = be16(t + 2);
        } else if (kind == 2 || kind == 5) {
            if (!(t = need(f, sub + 8, 12))) return NULL;
            size_t one = be32(t);
            big = t + 4;
            if (kind == 5) {
                uint32_t all = 0;
                if (!(t = need(f, sub + 20, 4))) return NULL;
                all = be32(t);
                if (all > 65536 || !(t = need(f, sub + 24, (size_t)all * 2))) return NULL;
                for (k = 0; k < all && be16(t + k * 2) != g; k++) {}
                if (k == all) continue;
            }
            low = one * k;
            high = low + one;
        } else if (kind == 4) {
            if (!(t = need(f, sub + 8, 4))) return NULL;
            uint32_t all = be32(t);
            if (all > 65536 || !(t = need(f, sub + 12, (size_t)(all + 1) * 4))) return NULL;
            for (k = 0; k < all && be16(t + k * 4) != g; k++) {}
            if (k == all) continue;
            low = be16(t + k * 4 + 2);
            high = be16(t + k * 4 + 6);
        } else return NULL;
        size_t skip = form == 17 ? 5 : (form == 18 ? 8 : 0);
        if (high <= low || high - low < skip + 4 || (form < 17 || form > 19) || !(t = need(f, from + low, high - low))) return NULL;
        const unsigned char *how = form == 19 ? big : t;
        if (!how) return NULL;
        *left = (signed char)how[2];
        *top = (signed char)how[3];
        *size = be32(t + skip);
        return *size <= high - low - skip - 4 ? t + skip + 4 : NULL;
    }
    return NULL;
}

/* One picture, as it is in the font or as large as it is painted. */
typedef struct {
    unsigned char *px; /* NULL where there is none */
    int32_t font, w, h, size64; /* `size64` is 0 for that of the font */
    int left, top, em;
    uint32_t g, used;
} bits;

#define UI_BITS 256
static bits all_bits[UI_BITS];
static uint32_t bits_time;

static bits *bits_kept(int32_t font, uint32_t g, int32_t size64, int *made) {
    bits *old = &all_bits[0];
    *made = 0;
    for (int i = 0; i < UI_BITS; i++) {
        bits *b = &all_bits[i];
        if (b->used && b->font == font && b->g == g && b->size64 == size64) {
            b->used = ++bits_time;
            return b;
        }
        if (b->used < old->used) old = b;
    }
    free(old->px);
    *old = (bits){ .font = font, .g = g, .size64 = size64, .used = ++bits_time };
    *made = 1;
    return old;
}

/* The picture of a glyph with its own size, red, green, blue and alpha in bytes, the
   colors times alpha; NULL when there is none. */
static bits *bits_whole(ui_font *f, uint32_t g) {
    int made, w = 0, h = 0, parts = 0;
    bits *b = bits_kept((int32_t)(f - fonts), g, 0, &made);
    if (!made) return b->px ? b : NULL;
    size_t n = 0;
    const unsigned char *d = bits_of(f, g, &n, &b->left, &b->top, &b->em);
    if (!d || n > 1 << 24 || b->em < 1 || !stbi_info_from_memory(d, (int)n, &w, &h, &parts) || w < 1 || h < 1 || w > 1024 || h > 1024) return NULL;
    unsigned char *px = stbi_load_from_memory(d, (int)n, &w, &h, &parts, 4);
    if (!px) return NULL;
    for (size_t i = 0; i < (size_t)w * h; i++) {
        unsigned char *q = px + i * 4;
        for (int k = 0; k < 3; k++) q[k] = (unsigned char)((q[k] * q[3] + 127) / 255);
    }
    b->px = px;
    b->w = w;
    b->h = h;
    return b;
}

/* The same for an em of `size` pixels. */
static bits *bits_for(ui_font *f, uint32_t g, double size) {
    int made;
    int32_t size64 = size < 4096 ? (int32_t)(size * 64 + 0.5) : 4096 * 64;
    if (size64 < 1) return NULL;
    bits *b = bits_kept((int32_t)(f - fonts), g, size64, &made);
    if (!made) return b->px ? b : NULL;
    bits *own = bits_whole(f, g);
    if (!own) return NULL;
    double k = size64 / 64.0 / own->em;
    int w = (int)(own->w * k + 0.5), h = (int)(own->h * k + 0.5);
    w = w < 1 ? 1 : (w > 4096 ? 4096 : w);
    h = h < 1 ? 1 : (h > 4096 ? 4096 : h);
    unsigned char *px = ui_picture_scale(own->px, own->w, own->h, w, h);
    if (!px || !(b->px = malloc((size_t)w * h * 4))) return NULL;
    memcpy(b->px, px, (size_t)w * h * 4);
    b->w = w;
    b->h = h;
    b->left = floor_int(own->left * k + 0.5);
    b->top = floor_int(own->top * k + 0.5);
    b->em = own->em;
    return b;
}

/* How many pixels an em of font `o` has, for letters as large as those that `k` makes
   of `f`. */
static double bits_em(ui_font *f, ui_font *o, double k) { return scale_as(f, o, k) / stbtt_ScaleForMappingEmToPixels(&o->info, 1); }

/* Whether a character is shown as a picture where nothing says how: those with
   Emoji_Presentation in Unicode's emoji-data.txt. */
static int is_emoji(uint32_t cp) {
    static const uint32_t of[] = {
        0x231a, 0x231b, 0x23e9, 0x23ec, 0x23f0, 0x23f0, 0x23f3, 0x23f3, 0x25fd, 0x25fe, 0x2614, 0x2615, 0x2648, 0x2653, 0x267f, 0x267f, 0x2693, 0x2693,
        0x26a1, 0x26a1, 0x26aa, 0x26ab, 0x26bd, 0x26be, 0x26c4, 0x26c5, 0x26ce, 0x26ce, 0x26d4, 0x26d4, 0x26ea, 0x26ea, 0x26f2, 0x26f3, 0x26f5, 0x26f5,
        0x26fa, 0x26fa, 0x26fd, 0x26fd, 0x2705, 0x2705, 0x270a, 0x270b, 0x2728, 0x2728, 0x274c, 0x274c, 0x274e, 0x274e, 0x2753, 0x2755, 0x2757, 0x2757,
        0x2795, 0x2797, 0x27b0, 0x27b0, 0x27bf, 0x27bf, 0x2b1b, 0x2b1c, 0x2b50, 0x2b50, 0x2b55, 0x2b55, 0x1f004, 0x1f004, 0x1f0cf, 0x1f0cf, 0x1f18e, 0x1f18e,
        0x1f191, 0x1f19a, 0x1f1e6, 0x1f1ff, 0x1f201, 0x1f201, 0x1f21a, 0x1f21a, 0x1f22f, 0x1f22f, 0x1f232, 0x1f236, 0x1f238, 0x1f23a, 0x1f250, 0x1f251,
        0x1f300, 0x1f320, 0x1f32d, 0x1f335, 0x1f337, 0x1f37c, 0x1f37e, 0x1f393, 0x1f3a0, 0x1f3ca, 0x1f3cf, 0x1f3d3, 0x1f3e0, 0x1f3f0, 0x1f3f4, 0x1f3f4,
        0x1f3f8, 0x1f43e, 0x1f440, 0x1f440, 0x1f442, 0x1f4fc, 0x1f4ff, 0x1f53d, 0x1f54b, 0x1f54e, 0x1f550, 0x1f567, 0x1f57a, 0x1f57a, 0x1f595, 0x1f596,
        0x1f5a4, 0x1f5a4, 0x1f5fb, 0x1f64f, 0x1f680, 0x1f6c5, 0x1f6cc, 0x1f6cc, 0x1f6d0, 0x1f6d2, 0x1f6d5, 0x1f6d8, 0x1f6dc, 0x1f6df, 0x1f6eb, 0x1f6ec,
        0x1f6f4, 0x1f6fc, 0x1f7e0, 0x1f7eb, 0x1f7f0, 0x1f7f0, 0x1f90c, 0x1f93a, 0x1f93c, 0x1f945, 0x1f947, 0x1f9ff, 0x1fa70, 0x1faff,
    };
    int lo = 0, hi = (int)(sizeof of / sizeof *of / 2) - 1;
    while (lo <= hi) {
        int mid = (lo + hi) / 2;
        if (cp < of[mid * 2]) hi = mid - 1;
        else if (cp > of[mid * 2 + 1]) lo = mid + 1;
        else return 1;
    }
    return 0;
}
