#include "ad.h"
#ifdef _WIN32
#include <winsock2.h>
#include <ws2tcpip.h>
typedef SOCKET sock;
#define CLOSE closesocket
#else
#include <arpa/inet.h>
#include <netinet/in.h>
#include <sys/socket.h>
#include <unistd.h>
typedef int sock;
#define CLOSE close
#define INVALID_SOCKET (-1)
#endif
#include <string.h>

/* Winsock is started by each part of a program that uses it. */
static void start(void) {
#ifdef _WIN32
    static int done;
    WSADATA d;
    if (!done) done = WSAStartup(MAKEWORD(2, 2), &d) == 0;
#endif
}

/* A listening socket of the system's own kind, on a port that it chooses. */
int64_t c_listen(void) {
    struct sockaddr_in at;
    memset(&at, 0, sizeof at);
    at.sin_family = AF_INET;
    at.sin_addr.s_addr = htonl(0x7f000001);
    start();
    sock s = socket(AF_INET, SOCK_STREAM, 0);
    if (s == INVALID_SOCKET) return -1;
    if (bind(s, (struct sockaddr *)&at, sizeof at) != 0 || listen(s, 4) != 0) return -2;
    return (int64_t)s;
}

/* Connects to that port, with the system's own calls. */
int64_t c_connect(int32_t port) {
    struct sockaddr_in at;
    memset(&at, 0, sizeof at);
    at.sin_family = AF_INET;
    at.sin_addr.s_addr = htonl(0x7f000001);
    at.sin_port = htons((unsigned short)port);
    start();
    sock s = socket(AF_INET, SOCK_STREAM, 0);
    if (s == INVALID_SOCKET) return -1;
    if (connect(s, (struct sockaddr *)&at, sizeof at) != 0) return -2;
    return (int64_t)s;
}

/* Writes to a socket that PPL owns, and reads from one, as C code does. */
int32_t c_send(int64_t s, const char *text) { return (int32_t)send((sock)s, text, (int)strlen(text), 0); }
int64_t c_datagram(void) { start(); return (int64_t)socket(AF_INET, SOCK_DGRAM, 0); }
int32_t c_port(int64_t s) {
    struct sockaddr_in at;
#ifdef _WIN32
    int n = sizeof at;
#else
    socklen_t n = sizeof at;
#endif
    return getsockname((sock)s, (struct sockaddr *)&at, &n) == 0 ? ntohs(at.sin_port) : -1;
}
void c_close(int64_t s) { CLOSE((sock)s); }
