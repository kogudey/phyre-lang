/* See css_sums.c. */
#ifndef PPL_CSS_SUMS_H
#define PPL_CSS_SUMS_H
#include <stdint.h>
int32_t css_sum_put(const char *text, int32_t plain, double part, double more, double share);
void css_sum_moving(int32_t on);
int32_t css_sum_passed(void);
const char *css_sum_get(int32_t at);
int32_t css_sum_plain(int32_t at, double *part, double *more, double *share);
#endif
