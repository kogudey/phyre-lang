/* See password_sys.c. */
#ifndef PPL_PASSWORD_SYS_H
#define PPL_PASSWORD_SYS_H
#include <stdint.h>
/* The 32 bytes of Argon2id, for `ppl_argon2id_free`; NULL when there is no room for
 * `kib` of memory. Not in memory of the thread: a light thread may make the call on
 * another one, which others use as well. */
void *ppl_argon2id(const char *password, int64_t password_n, const char *salt, int64_t salt_n, const char *key, int64_t key_n,
                         const char *more, int64_t more_n, int32_t kib, int32_t passes, int32_t lanes);
void ppl_argon2id_free(void *sum);
#endif
