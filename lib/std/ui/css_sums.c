/* The amounts of CSS that depend on what a percentage is of, as
   `min(50%, 20em)`, each once, by its number. A part of std.ui.css_sums. */
#include "css_sums.h"
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>

static atomic_flag css_sums_busy = ATOMIC_FLAG_INIT;
typedef struct { char *text; double part, more, share; int plain; } css_sum_one;
static css_sum_one *css_sums_all;
static int32_t css_sums_count, css_sums_room;

/* Those of what moves by itself are others in each frame, so only the last ones
   stay: their numbers are from CSS_SUMS_LATE on. */
#define CSS_SUMS_LATE (1 << 30)
#define CSS_SUMS_KEPT 4096
static css_sum_one css_sums_late[CSS_SUMS_KEPT];
static int32_t css_sums_next, css_sums_moving, css_sums_passed;

void css_sum_moving(int32_t on) { css_sums_moving = on; }

/* How many of those there were, for who still uses an older one. */
int32_t css_sum_passed(void) { return css_sums_passed; }

static css_sum_one css_sums_of(int32_t at) {
    if (at >= CSS_SUMS_LATE && at < CSS_SUMS_LATE + CSS_SUMS_KEPT) return css_sums_late[at - CSS_SUMS_LATE];
    return at >= 0 && at < css_sums_count ? css_sums_all[at] : (css_sum_one){ 0 };
}

/* `plain` ones are a part of what percentages are of, `more` pixels, and a share of what
   `size` is in `calc-size()`. */
int32_t css_sum_put(const char *text, int32_t plain, double part, double more, double share) {
    while (atomic_flag_test_and_set_explicit(&css_sums_busy, memory_order_acquire)) {}
    int32_t at = -1;
    for (int32_t i = 0; i < css_sums_count && at < 0; i++)
        if (strcmp(css_sums_all[i].text, text) == 0) at = i;
    if (at < 0 && css_sums_moving) {
        size_t n = strlen(text) + 1;
        char *copy = malloc(n);
        if (copy) {
            css_sum_one *one = &css_sums_late[css_sums_next];
            memcpy(copy, text, n);
            free(one->text);
            *one = (css_sum_one){ copy, part, more, share, plain };
            at = CSS_SUMS_LATE + css_sums_next;
            css_sums_next = (css_sums_next + 1) % CSS_SUMS_KEPT;
            css_sums_passed = (css_sums_passed + 1) & 0x3fffffff;
        }
    } else if (at < 0) {
        if (css_sums_count == css_sums_room) {
            int32_t room = css_sums_room ? css_sums_room * 2 : 16;
            css_sum_one *all = realloc(css_sums_all, (size_t)room * sizeof *all);
            if (all) { css_sums_all = all; css_sums_room = room; }
        }
        size_t n = strlen(text) + 1;
        char *copy = css_sums_count < css_sums_room ? malloc(n) : NULL;
        if (copy) {
            memcpy(copy, text, n);
            at = css_sums_count;
            css_sums_all[css_sums_count++] = (css_sum_one){ copy, part, more, share, plain };
        }
    }
    atomic_flag_clear_explicit(&css_sums_busy, memory_order_release);
    return at;
}

/* A text stays where it is once it is there, or for a frame when it moves. */
const char *css_sum_get(int32_t at) {
    while (atomic_flag_test_and_set_explicit(&css_sums_busy, memory_order_acquire)) {}
    const char *out = css_sums_of(at).text;
    out = out ? out : "0px";
    atomic_flag_clear_explicit(&css_sums_busy, memory_order_release);
    return out;
}

int32_t css_sum_plain(int32_t at, double *part, double *more, double *share) {
    while (atomic_flag_test_and_set_explicit(&css_sums_busy, memory_order_acquire)) {}
    css_sum_one x = css_sums_of(at);
    atomic_flag_clear_explicit(&css_sums_busy, memory_order_release);
    *part = x.part;
    *more = x.more;
    *share = x.share;
    return x.plain;
}
