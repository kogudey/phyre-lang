/* See secret_sys.c. */
#ifndef PPL_SECRET_SYS_H
#define PPL_SECRET_SYS_H
#include <stdint.h>
/* `text` and then its tag of 16 bytes, made unreadable with a key of 32 bytes and a nonce of 24;
 * `also` is not hidden, and a change of it is noticed as well. For `ppl_secret_free`; NULL
 * without memory. */
void *ppl_secret_seal(const char *key, const char *nonce, const char *also, int64_t also_n, const char *text, int64_t text_n);
/* The text again, `sealed_n - 16` bytes, or NULL when one of them is not as it was. */
void *ppl_secret_open(const char *key, const char *nonce, const char *also, int64_t also_n, const char *sealed, int64_t sealed_n);
void ppl_secret_free(void *p, int64_t n);
#endif
