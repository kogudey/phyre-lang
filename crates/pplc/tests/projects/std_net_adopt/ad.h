#include <stdint.h>
int64_t c_listen(void);
int64_t c_connect(int32_t port);
int32_t c_send(int64_t s, const char *text);
int64_t c_datagram(void);
int32_t c_port(int64_t s);
void c_close(int64_t s);
