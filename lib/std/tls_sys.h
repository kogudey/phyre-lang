/* TLS for Windows, over the system's own (Schannel): see tls_sys.c. */
#ifndef PPL_TLS_SYS_H
#define PPL_TLS_SYS_H
#include <stdint.h>

/* What a call gives when it has to be made again, after waiting. */
#define PPL_TLS_WANT_READ (-2)
#define PPL_TLS_WANT_WRITE (-3)

/* A connection over the socket `fd` to `host`; with `address`, that is an
 * IP address. The certificates in `only` (PEM), when it is not "", are used
 * instead of the system's, and those in `more` beside them. */
void *ppl_tls_new(int fd, const char *host, int address, const char *only, const char *more);
/* From here on, no call waits for the socket. */
void ppl_tls_unblock(int fd);
/* 1 when the connection is up and the certificate checked. */
int ppl_tls_start(void *t);
/* How many bytes came, now at ppl_tls_data; 0 at the end. */
int ppl_tls_read(void *t, int max);
void *ppl_tls_data(void *t);
/* How many bytes of `from` went out. */
int ppl_tls_write(void *t, const void *from, int n);
void ppl_tls_wait(void *t, int read, int ms);
/* What failed last, "" when there are no words for it, and whether it was
 * the certificate. */
const char *ppl_tls_why(void *t);
int ppl_tls_distrust(void *t);
void ppl_tls_free(void *t);
#endif
