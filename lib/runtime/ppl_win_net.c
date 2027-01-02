/* Sockets over Winsock: see ppl_win_net.h. */

#define WIN32_LEAN_AND_MEAN
#define UNICODE
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#include <winsock2.h>
#include <ws2tcpip.h>
#include <iphlpapi.h>
#include <windows.h>
#include <pthread.h>
/* These differ there, and are not used here. */
#undef POLLIN
#undef POLLOUT
#undef POLLERR
#undef POLLHUP
#undef POLLNVAL
#include "ppl_win.h"

/* The types are Winsock's in this file; ppl_win_net.h has the same shapes. */
#define TO_SOCKET(fd) ((SOCKET)(uint32_t)((fd) - PPL_W_SOCKET))
#define NO_WAIT 0x40000000 /* MSG_DONTWAIT there */
#ifndef SIO_UDP_CONNRESET
#define SIO_UDP_CONNRESET _WSAIOW(IOC_VENDOR, 12)
#endif
#define TCP_FIRST_WAIT _WSAIOW(IOC_VENDOR, 17) /* SIO_TCP_INITIAL_RTO */

static pthread_once_t once = PTHREAD_ONCE_INIT;
static int close_socket(int fd);
static int poll_sockets(struct pollfd *all, unsigned n, int ms);
ssize_t ppl_w_recv(int fd, void *to, size_t n, int flags);
ssize_t ppl_w_send(int fd, const void *from, size_t n, int flags);
static void start(void) {
    WSADATA d;
    WSAStartup(MAKEWORD(2, 2), &d);
    ppl_w_net = (struct ppl_w_net){close_socket, poll_sockets, ppl_w_recv, ppl_w_send};
}

static int why(int e) {
    switch (e) {
    case WSAEINTR: return EINTR;
    case WSAEBADF: case WSAENOTSOCK: return EBADF;
    case WSAEACCES: return EACCES;
    case WSAEFAULT: return EFAULT;
    case WSAEINVAL: return EINVAL;
    case WSAEMFILE: return EMFILE;
    case WSAEWOULDBLOCK: return EAGAIN;
    case WSAEINPROGRESS: case WSAEALREADY: return EINPROGRESS;
    case WSAEDESTADDRREQ: return EDESTADDRREQ;
    case WSAEMSGSIZE: return EMSGSIZE;
    case WSAEPROTOTYPE: return EPROTOTYPE;
    case WSAENOPROTOOPT: return ENOPROTOOPT;
    case WSAEPROTONOSUPPORT: case WSAESOCKTNOSUPPORT: return EPROTONOSUPPORT;
    case WSAEOPNOTSUPP: return EOPNOTSUPP;
    case WSAEPFNOSUPPORT: case WSAEAFNOSUPPORT: return EAFNOSUPPORT;
    case WSAEADDRINUSE: return EADDRINUSE;
    case WSAEADDRNOTAVAIL: return EADDRNOTAVAIL;
    case WSAENETDOWN: return ENETDOWN;
    case WSAENETUNREACH: return ENETUNREACH;
    case WSAENETRESET: return ENETRESET;
    case WSAECONNABORTED: return ECONNABORTED;
    case WSAECONNRESET: return ECONNRESET;
    case WSAENOBUFS: return ENOBUFS;
    case WSAEISCONN: return EISCONN;
    case WSAENOTCONN: return ENOTCONN;
    case WSAESHUTDOWN: return EPIPE;
    case WSAETIMEDOUT: return ETIMEDOUT;
    case WSAECONNREFUSED: return ECONNREFUSED;
    case WSAEHOSTDOWN: case WSAEHOSTUNREACH: return EHOSTUNREACH;
    }
    return EIO;
}

static int fails(void) {
    errno = why(WSAGetLastError());
    return -1;
}

/* A new socket that never waits, as a descriptor. */
static int own(SOCKET s) {
    if (s > 0x3FFFFFFF) {
        closesocket(s);
        errno = EMFILE;
        return -1;
    }
    u_long on = 1;
    ioctlsocket(s, FIONBIO, &on);
    SetHandleInformation((HANDLE)s, HANDLE_FLAG_INHERIT, 0);
    return PPL_W_SOCKET + (int)s;
}

/* Whether a datagram that nobody took is told as an error of the socket,
 * as it is for one that is connected. */
static void tell_refused(SOCKET s, BOOL tell) {
    DWORD n;
    WSAIoctl(s, SIO_UDP_CONNRESET, &tell, sizeof tell, NULL, 0, &n, NULL, NULL);
}

int ppl_w_new_socket(int family, int type, int protocol) {
    pthread_once(&once, start);
    SOCKET s = WSASocketW(family, type, protocol, NULL, 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT);
    if (s == INVALID_SOCKET) return fails();
    if (type == SOCK_DGRAM) tell_refused(s, FALSE);
    return own(s);
}

static int close_socket(int fd) { return closesocket(TO_SOCKET(fd)) == 0 ? 0 : fails(); }

int64_t ppl_w_socket_of(int fd) { return fd < PPL_W_SOCKET ? -1 : (int64_t)TO_SOCKET(fd); }

int ppl_w_socket_fd(int64_t socket) {
    pthread_once(&once, start);
    if (socket < 0 || socket > 0x3FFFFFFF) {
        errno = EBADF;
        return -1;
    }
    return PPL_W_SOCKET + (int)socket;
}

void ppl_w_socket_ours(int fd) {
    u_long on = 1;
    ioctlsocket(TO_SOCKET(fd), FIONBIO, &on);
    SetHandleInformation((HANDLE)TO_SOCKET(fd), HANDLE_FLAG_INHERIT, 0);
}

int ppl_w_socketpair(int fds[2]) {
    pthread_once(&once, start);
    struct sockaddr_in at = {0}, mine = {0}, from = {0};
    int n = sizeof at, on = 1;
    at.sin_family = AF_INET;
    at.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    SOCKET a = INVALID_SOCKET, b = INVALID_SOCKET;
    SOCKET l = WSASocketW(AF_INET, SOCK_STREAM, 0, NULL, 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT);
    if (l == INVALID_SOCKET) return fails();
    /* Nobody else may listen there, and of those that connect only the one
     * made here is taken: any program of this machine can reach the port. */
    setsockopt(l, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, (char *)&on, sizeof on);
    if (bind(l, (struct sockaddr *)&at, sizeof at) != 0 || listen(l, 4) != 0 || getsockname(l, (struct sockaddr *)&at, &n) != 0) goto failed;
    a = WSASocketW(AF_INET, SOCK_STREAM, 0, NULL, 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT);
    if (a == INVALID_SOCKET || connect(a, (struct sockaddr *)&at, sizeof at) != 0) goto failed;
    n = sizeof mine;
    if (getsockname(a, (struct sockaddr *)&mine, &n) != 0) goto failed;
    for (int tries = 0; tries < 16 && b == INVALID_SOCKET; tries++) {
        n = sizeof from;
        b = accept(l, (struct sockaddr *)&from, &n);
        if (b == INVALID_SOCKET) goto failed;
        if (from.sin_port != mine.sin_port || from.sin_addr.s_addr != mine.sin_addr.s_addr) {
            closesocket(b);
            b = INVALID_SOCKET;
        }
    }
    if (b == INVALID_SOCKET) {
        WSASetLastError(WSAECONNREFUSED);
        goto failed;
    }
    closesocket(l);
    setsockopt(a, IPPROTO_TCP, TCP_NODELAY, (char *)&on, sizeof on);
    setsockopt(b, IPPROTO_TCP, TCP_NODELAY, (char *)&on, sizeof on);
    fds[0] = own(a);
    fds[1] = fds[0] < 0 ? -1 : own(b);
    if (fds[1] >= 0) return 0;
    if (fds[0] >= 0) closesocket(a);
    else closesocket(b);
    return -1;
failed:;
    int e = WSAGetLastError();
    closesocket(l);
    if (a != INVALID_SOCKET) closesocket(a);
    if (b != INVALID_SOCKET) closesocket(b);
    errno = why(e);
    return -1;
}

int ppl_w_bind(int fd, const struct sockaddr *at, int n) { return bind(TO_SOCKET(fd), at, n) == 0 ? 0 : fails(); }
int ppl_w_listen(int fd, int backlog) {
    /* More than 200 waiting connections have to be asked for in a way of its
     * own (SOMAXCONN_HINT): the system refuses what does not fit. */
    if (backlog > 200) backlog = -(backlog > 65535 ? 65535 : backlog);
    if (listen(TO_SOCKET(fd), backlog) == 0) return 0;
    if (backlog < 0 && listen(TO_SOCKET(fd), SOMAXCONN) == 0) return 0;
    return fails();
}

void ppl_w_listen_alone(int fd, int family) {
    int on = 1, off = 0;
    setsockopt(TO_SOCKET(fd), SOL_SOCKET, SO_EXCLUSIVEADDRUSE, (char *)&on, sizeof on);
    if (family == AF_INET6) setsockopt(TO_SOCKET(fd), IPPROTO_IPV6, IPV6_V6ONLY, (char *)&off, sizeof off);
}

/* ---- waiting */

/* select() for any number of sockets: only the count and the list matter to
 * Windows. It is used because WSAPoll did not tell of a connection that
 * failed before Windows 10 of 2020. */
static int poll_sockets(struct pollfd *all, unsigned n, int ms) {
    typedef struct { u_int n; SOCKET s[]; } set;
    size_t each = sizeof(SOCKET) * ((size_t)n + 1);
    char few[3 * sizeof(SOCKET) * 17], *room = n <= 16 ? few : malloc(3 * each);
    if (!room) {
        errno = ENOMEM;
        return -1;
    }
    set *in = (set *)(void *)room, *out = (set *)(void *)(room + each), *bad = (set *)(void *)(room + 2 * each);
    in->n = out->n = bad->n = 0;
    for (unsigned i = 0; i < n; i++) {
        if (all[i].fd < PPL_W_SOCKET) continue;
        all[i].revents = 0;
        SOCKET s = TO_SOCKET(all[i].fd);
        if (all[i].events & POLLIN) in->s[in->n++] = s;
        if (all[i].events & POLLOUT) out->s[out->n++] = s;
        bad->s[bad->n++] = s;
    }
    struct timeval t = {ms / 1000, ms % 1000 * 1000};
    int r = select(0, in->n ? (fd_set *)in : NULL, out->n ? (fd_set *)out : NULL, (fd_set *)bad, ms < 0 ? NULL : &t);
    int some = r;
    if (r > 0) {
        some = 0;
        for (unsigned i = 0; i < n; i++) {
            if (all[i].fd < PPL_W_SOCKET) continue;
            SOCKET s = TO_SOCKET(all[i].fd);
            short got = 0;
            for (u_int k = 0; k < in->n; k++) if (in->s[k] == s) got |= all[i].events & POLLIN;
            for (u_int k = 0; k < out->n; k++) if (out->s[k] == s) got |= all[i].events & POLLOUT;
            for (u_int k = 0; k < bad->n; k++) if (bad->s[k] == s) got |= POLLERR | (all[i].events & POLLOUT);
            all[i].revents = got;
            if (got) some++;
        }
    } else if (r < 0) {
        fails();
        if (errno == EBADF) {
            /* One of them is closed, or no socket at all. */
            some = 0;
            for (unsigned i = 0; i < n; i++) {
                if (all[i].fd < PPL_W_SOCKET) continue;
                int type, size = sizeof type;
                if (getsockopt(TO_SOCKET(all[i].fd), SOL_SOCKET, SO_TYPE, (char *)&type, &size) != 0) {
                    all[i].revents = POLLNVAL;
                    some++;
                }
            }
        }
    }
    if (room != few) free(room);
    return some;
}

/* After a call that failed: whether to call again, having waited. */
static bool again(int fd, short what, int flags) {
    int e = WSAGetLastError();
    if (e != WSAEWOULDBLOCK || (flags & NO_WAIT)) {
        errno = why(e);
        return false;
    }
    struct pollfd p = {fd, what, 0};
    return poll_sockets(&p, 1, -1) >= 0;
}

/* ---- connections */

int ppl_w_accept(int fd, struct sockaddr *from, int *n) {
    for (;;) {
        SOCKET s = accept(TO_SOCKET(fd), from, n);
        if (s != INVALID_SOCKET) return own(s);
        if (!again(fd, POLLIN, 0)) return -1;
    }
}

static bool is_loopback(const struct sockaddr *to) {
    if (to->sa_family == AF_INET) return (ntohl(((const struct sockaddr_in *)to)->sin_addr.s_addr) >> 24) == 127;
    return to->sa_family == AF_INET6 && IN6_IS_ADDR_LOOPBACK(&((const struct sockaddr_in6 *)to)->sin6_addr);
}

int ppl_w_connect_start(int fd, const struct sockaddr *to, int n) {
    SOCKET s = TO_SOCKET(fd);
    int type = SOCK_STREAM, size = sizeof type;
    getsockopt(s, SOL_SOCKET, SO_TYPE, (char *)&type, &size);
    struct sockaddr_storage none;
    if (type == SOCK_DGRAM) {
        tell_refused(s, to->sa_family != AF_UNSPEC);
        if (to->sa_family == AF_UNSPEC) {
            /* An address of zeros ends the connection here. */
            struct sockaddr_storage at;
            int an = sizeof at;
            memset(&at, 0, sizeof at);
            memset(&none, 0, sizeof none);
            getsockname(s, (struct sockaddr *)&at, &an);
            none.ss_family = at.ss_family == AF_INET6 ? AF_INET6 : AF_INET;
            to = (struct sockaddr *)&none;
            n = none.ss_family == AF_INET6 ? sizeof(struct sockaddr_in6) : sizeof(struct sockaddr_in);
        }
    } else if (is_loopback(to)) {
        /* The system asks again for two seconds when nobody listens, which
         * for this computer itself is known at once. */
        struct { USHORT wait; UCHAR more; } first = {0xFFFF, 0xFE};
        DWORD got;
        WSAIoctl(s, TCP_FIRST_WAIT, &first, sizeof first, NULL, 0, &got, NULL, NULL);
    }
    if (connect(s, to, n) == 0) return 0;
    int e = WSAGetLastError();
    errno = e == WSAEWOULDBLOCK ? EINPROGRESS : why(e);
    if (to->sa_family == AF_UNIX && errno != EINPROGRESS) {
        struct stat st;
        if (lstat(to->sa_data, &st) != 0) errno = ENOENT;
    }
    return -1;
}

int ppl_w_connect(int fd, const struct sockaddr *to, int n) {
    int r = ppl_w_connect_start(fd, to, n);
    if (r == 0 || errno != EINPROGRESS) return r;
    struct pollfd p = {fd, POLLOUT, 0};
    if (poll_sockets(&p, 1, -1) < 0) return -1;
    int e = 0, size = sizeof e;
    if (getsockopt(TO_SOCKET(fd), SOL_SOCKET, SO_ERROR, (char *)&e, &size) != 0) return fails();
    if (!e) return 0;
    errno = why(e);
    return -1;
}

static int part(size_t n) { return n > (1u << 30) ? 1 << 30 : (int)n; }

ssize_t ppl_w_recv(int fd, void *to, size_t n, int flags) {
    for (;;) {
        int r = recv(TO_SOCKET(fd), to, part(n), flags & ~NO_WAIT);
        if (r >= 0) return r;
        if (!again(fd, POLLIN, flags)) {
            if (errno == ECONNABORTED || errno == ENETRESET) errno = ECONNRESET;
            return -1;
        }
    }
}

ssize_t ppl_w_send(int fd, const void *from, size_t n, int flags) {
    size_t done = 0;
    for (;;) {
        int r = send(TO_SOCKET(fd), (const char *)from + done, part(n - done), flags & ~NO_WAIT);
        if (r >= 0) {
            done += (size_t)r;
            /* A call that may wait sends all of it. */
            if (done >= n || (flags & NO_WAIT)) return (ssize_t)done;
            continue;
        }
        if (!again(fd, POLLOUT, flags)) {
            if (errno == ECONNABORTED || errno == ENETRESET) errno = EPIPE;
            return -1;
        }
    }
}

ssize_t ppl_w_recvfrom(int fd, void *to, size_t n, int flags, struct sockaddr *from, int *size) {
    for (;;) {
        int r = recvfrom(TO_SOCKET(fd), to, part(n), flags & ~NO_WAIT, from, size);
        if (r >= 0) return r;
        /* Longer than the room for it: the rest is dropped. */
        if (WSAGetLastError() == WSAEMSGSIZE) return (ssize_t)n;
        if (!again(fd, POLLIN, flags)) {
            if (errno == ECONNRESET) errno = ECONNREFUSED;
            return -1;
        }
    }
}

ssize_t ppl_w_sendto(int fd, const void *from, size_t n, int flags, const struct sockaddr *to, int size) {
    for (;;) {
        int r = sendto(TO_SOCKET(fd), from, part(n), flags & ~NO_WAIT, to, size);
        if (r >= 0) return r;
        if (!again(fd, POLLOUT, flags)) {
            if (errno == ECONNRESET) errno = ECONNREFUSED;
            return -1;
        }
    }
}

int ppl_w_shutdown(int fd, int how) { return shutdown(TO_SOCKET(fd), how) == 0 ? 0 : fails(); }

int ppl_w_getsockopt(int fd, int level, int name, void *to, int *n) {
    if (getsockopt(TO_SOCKET(fd), level, name, to, n) != 0) return fails();
    if (level == SOL_SOCKET && name == SO_ERROR && *(int *)to) *(int *)to = why(*(int *)to);
    return 0;
}

int ppl_w_setsockopt(int fd, int level, int name, const void *from, int n) {
    int v = n == 1 ? *(const unsigned char *)from : 0;
    return setsockopt(TO_SOCKET(fd), level, name, n == 1 ? (const char *)&v : from, n == 1 ? (int)sizeof v : n) == 0 ? 0 : fails();
}

int ppl_w_getsockname(int fd, struct sockaddr *to, int *n) { return getsockname(TO_SOCKET(fd), to, n) == 0 ? 0 : fails(); }
int ppl_w_getpeername(int fd, struct sockaddr *to, int *n) { return getpeername(TO_SOCKET(fd), to, n) == 0 ? 0 : fails(); }

/* ---- names */

int ppl_w_getaddrinfo(const char *host, const char *port, const void *hints, void **to) {
    pthread_once(&once, start);
    wchar_t h[1025], p[32];
    if (host && !MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, host, -1, h, 1025)) return EAI_NONAME;
    if (port && !MultiByteToWideChar(CP_UTF8, 0, port, -1, p, 32)) return EAI_NONAME;
    /* The shape is the same but for the canonical name, which is not asked for. */
    int e = GetAddrInfoW(host ? h : NULL, port ? p : NULL, hints, (ADDRINFOW **)to);
    return e == WSANO_DATA ? EAI_NONAME : e;
}

void ppl_w_freeaddrinfo(void *all) { FreeAddrInfoW(all); }

const char *ppl_w_gai_strerror(int e) {
    switch (e) {
    case EAI_NONAME: return "Name or service not known";
    case EAI_AGAIN: return "Temporary failure in name resolution";
    case EAI_FAIL: return "Non-recoverable failure in name resolution";
    case EAI_FAMILY: return "ai_family not supported";
    case EAI_MEMORY: return "Memory allocation failure";
    case EAI_SERVICE: return "Servname not supported for ai_socktype";
    }
    return "System error";
}

const char *ppl_w_inet_ntop(int family, const void *from, char *to, size_t n) {
    pthread_once(&once, start);
    return inet_ntop(family, from, to, n);
}

int ppl_w_inet_pton(int family, const char *from, void *to) {
    pthread_once(&once, start);
    return inet_pton(family, from, to);
}

/* ---- interfaces */

struct ifs {
    struct ifs *next;
    char *name;
    unsigned flags, index;
    struct sockaddr *addr, *mask, *cast;
    __attribute__((aligned(8))) char at[3][128];
};

static void set_mask(struct sockaddr_storage *to, int family, unsigned bits) {
    memset(to, 0, sizeof *to);
    to->ss_family = (short)family;
    unsigned char *p = family == AF_INET ? (unsigned char *)&((struct sockaddr_in *)to)->sin_addr : (unsigned char *)&((struct sockaddr_in6 *)to)->sin6_addr;
    for (unsigned i = 0; i < bits && i < (family == AF_INET ? 32u : 128u); i++) p[i / 8] |= (unsigned char)(0x80 >> i % 8);
}

void ppl_w_freeifaddrs(struct ifs *all) {
    while (all) {
        struct ifs *next = all->next;
        free(all->name);
        free(all);
        all = next;
    }
}

int ppl_w_getifaddrs(struct ifs **to) {
    pthread_once(&once, start);
    ULONG size = 16384, e;
    IP_ADAPTER_ADDRESSES *list = NULL;
    do {
        free(list);
        list = malloc(size);
        if (!list) {
            errno = ENOMEM;
            return -1;
        }
        e = GetAdaptersAddresses(AF_UNSPEC, GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER, NULL, list, &size);
    } while (e == ERROR_BUFFER_OVERFLOW);
    *to = NULL;
    if (e != ERROR_SUCCESS) {
        free(list);
        if (e == ERROR_NO_DATA) return 0;
        errno = EIO;
        return -1;
    }
    struct ifs **end = to;
    for (IP_ADAPTER_ADDRESSES *a = list; a; a = a->Next)
        for (IP_ADAPTER_UNICAST_ADDRESS *u = a->FirstUnicastAddress; u; u = u->Next) {
            int family = u->Address.lpSockaddr->sa_family;
            if ((family != AF_INET && family != AF_INET6) || u->Address.iSockaddrLength > 128) continue;
            struct ifs *i = calloc(1, sizeof *i);
            char name[512];
            if (!WideCharToMultiByte(CP_UTF8, 0, a->FriendlyName, -1, name, sizeof name, NULL, NULL)) name[0] = 0;
            if (!i || !(i->name = _strdup(name))) {
                free(i);
                break;
            }
            i->index = family == AF_INET ? a->IfIndex : a->Ipv6IfIndex;
            bool wide_ = a->IfType == IF_TYPE_ETHERNET_CSMACD || a->IfType == IF_TYPE_IEEE80211;
            i->flags = (a->OperStatus == IfOperStatusUp ? 1u : 0) | (a->IfType == IF_TYPE_SOFTWARE_LOOPBACK ? 8u : 0) | (wide_ ? 2u : 0) | (a->Flags & IP_ADAPTER_NO_MULTICAST ? 0 : 0x1000u);
            memcpy(i->at[0], u->Address.lpSockaddr, (size_t)u->Address.iSockaddrLength);
            i->addr = (struct sockaddr *)i->at[0];
            set_mask((struct sockaddr_storage *)i->at[1], family, u->OnLinkPrefixLength);
            i->mask = (struct sockaddr *)i->at[1];
            if (wide_ && family == AF_INET) {
                memcpy(i->at[2], i->at[0], sizeof(struct sockaddr_in));
                i->cast = (struct sockaddr *)i->at[2];
                ((struct sockaddr_in *)i->cast)->sin_addr.s_addr |= ~((struct sockaddr_in *)i->mask)->sin_addr.s_addr;
            }
            *end = i;
            end = &i->next;
        }
    free(list);
    return 0;
}

unsigned ppl_w_if_nametoindex(const char *name) {
    struct ifs *all;
    unsigned index = 0;
    if (ppl_w_getifaddrs(&all) != 0) return 0;
    for (struct ifs *i = all; i && !index; i = i->next)
        if (strcmp(i->name, name) == 0) index = i->index;
    ppl_w_freeifaddrs(all);
    return index;
}
