/* See gzip_sys.c. */
#ifndef PPL_GZIP_SYS_H
#define PPL_GZIP_SYS_H
#include <stdint.h>
/* DEFLATE (RFC 1951): the memory that it gives is of malloc, and `*n` its length;
 * NULL when there is no room. `level` is from 0, which only wraps, to 9. */
void *ppl_deflate(const char *from, int64_t from_n, int32_t level, int64_t *n);
/* The other way: at most `most` bytes. `*used` is how much of `from` it read. NULL with
 * `*why` 1 for data that is none or is cut, 2 for more than `most`, 3 for no room. */
void *ppl_inflate(const char *from, int64_t from_n, int64_t most, int64_t *n, int64_t *used, int32_t *why);
uint32_t ppl_crc32(uint32_t crc, const char *from, int64_t n);
void ppl_gzip_free(void *p);
#endif
