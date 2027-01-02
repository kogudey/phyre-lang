/* Sockets with the names and types of POSIX, for Windows (section 15.4);
 * ppl_win_net.c has the functions. The numbers and the shapes of the types
 * are those of Winsock, whose headers are not read here: they bring all of
 * windows.h. Read a second time, this file takes its names back, so that a
 * program's own C headers can read Winsock's.
 *
 * A socket's descriptor is PPL_W_SOCKET + its handle, so it is never one of
 * the C library's. No socket waits by itself: the functions here wait for
 * it, unless they are told not to (MSG_DONTWAIT). */
#ifndef PPL_WIN_NET_H
#define PPL_WIN_NET_H

typedef int ppl_w_socklen;
struct ppl_w_sockaddr { uint16_t sa_family; char sa_data[14]; };
struct ppl_w_in_addr { uint32_t s_addr; };
struct ppl_w_in6_addr { _Alignas(2) uint8_t s6_addr[16]; };
struct ppl_w_sockaddr_in { uint16_t sin_family, sin_port; struct ppl_w_in_addr sin_addr; char sin_zero[8]; };
struct ppl_w_sockaddr_in6 { uint16_t sin6_family, sin6_port; uint32_t sin6_flowinfo; struct ppl_w_in6_addr sin6_addr; uint32_t sin6_scope_id; };
struct ppl_w_sockaddr_storage { _Alignas(8) uint16_t ss_family; char ss_rest[126]; };
struct ppl_w_sockaddr_un { uint16_t sun_family; char sun_path[108]; };
struct ppl_w_ip_mreq { struct ppl_w_in_addr imr_multiaddr, imr_interface; };
struct ppl_w_ipv6_mreq { struct ppl_w_in6_addr ipv6mr_multiaddr; unsigned ipv6mr_interface; };
struct ppl_w_addrinfo {
    int ai_flags, ai_family, ai_socktype, ai_protocol;
    size_t ai_addrlen;
    void *ai_canonname;
    struct ppl_w_sockaddr *ai_addr;
    struct ppl_w_addrinfo *ai_next;
};
struct ppl_w_ifaddrs {
    struct ppl_w_ifaddrs *ifa_next;
    char *ifa_name;
    unsigned ifa_flags, index;
    struct ppl_w_sockaddr *ifa_addr, *ifa_netmask, *ifa_broadaddr;
    struct ppl_w_sockaddr_storage at[3];
};

int ppl_w_new_socket(int family, int type, int protocol);
/* The SOCKET of a descriptor, for a program's own C code, and the descriptor
 * of a SOCKET that such code made; -1 with EBADF for one that cannot be. */
int64_t ppl_w_socket_of(int fd);
int ppl_w_socket_fd(int64_t socket);
/* From now on it is as the sockets made here: it never waits by itself, and
 * a program that this one starts does not get it. */
void ppl_w_socket_ours(int fd);
/* Two stream sockets that are connected to each other, as socketpair: over
 * 127.0.0.1, since Windows has no such call. */
int ppl_w_socketpair(int fds[2]);
int ppl_w_bind(int fd, const struct ppl_w_sockaddr *at, ppl_w_socklen n);
int ppl_w_listen(int fd, int backlog);
/* Only this program listens there, and an IPv6 socket takes IPv4 too. */
void ppl_w_listen_alone(int fd, int family);
int ppl_w_accept(int fd, struct ppl_w_sockaddr *from, ppl_w_socklen *n);
int ppl_w_connect(int fd, const struct ppl_w_sockaddr *to, ppl_w_socklen n);
/* Does not wait: EINPROGRESS, and then the socket can be written to. */
int ppl_w_connect_start(int fd, const struct ppl_w_sockaddr *to, ppl_w_socklen n);
ssize_t ppl_w_recv(int fd, void *to, size_t n, int flags);
ssize_t ppl_w_send(int fd, const void *from, size_t n, int flags);
ssize_t ppl_w_recvfrom(int fd, void *to, size_t n, int flags, struct ppl_w_sockaddr *from, ppl_w_socklen *size);
ssize_t ppl_w_sendto(int fd, const void *from, size_t n, int flags, const struct ppl_w_sockaddr *to, ppl_w_socklen size);
int ppl_w_shutdown(int fd, int how);
int ppl_w_getsockopt(int fd, int level, int name, void *to, ppl_w_socklen *n);
int ppl_w_setsockopt(int fd, int level, int name, const void *from, ppl_w_socklen n);
int ppl_w_getsockname(int fd, struct ppl_w_sockaddr *to, ppl_w_socklen *n);
int ppl_w_getpeername(int fd, struct ppl_w_sockaddr *to, ppl_w_socklen *n);
int ppl_w_getaddrinfo(const char *host, const char *port, const struct ppl_w_addrinfo *hints, struct ppl_w_addrinfo **to);
void ppl_w_freeaddrinfo(struct ppl_w_addrinfo *all);
const char *ppl_w_gai_strerror(int e);
const char *ppl_w_inet_ntop(int family, const void *from, char *to, size_t n);
int ppl_w_inet_pton(int family, const char *from, void *to);
int ppl_w_getifaddrs(struct ppl_w_ifaddrs **to);
void ppl_w_freeifaddrs(struct ppl_w_ifaddrs *all);
/* The names of interfaces are those that Windows shows, as "Ethernet". */
unsigned ppl_w_if_nametoindex(const char *name);

#endif

#ifndef PPL_WIN_NET_NAMES
#define PPL_WIN_NET_NAMES
#define socklen_t ppl_w_socklen
#define sockaddr ppl_w_sockaddr
#define in_addr ppl_w_in_addr
#define in6_addr ppl_w_in6_addr
#define sockaddr_in ppl_w_sockaddr_in
#define sockaddr_in6 ppl_w_sockaddr_in6
#define sockaddr_storage ppl_w_sockaddr_storage
#define sockaddr_un ppl_w_sockaddr_un
#define ip_mreq ppl_w_ip_mreq
#define ipv6_mreq ppl_w_ipv6_mreq
#define addrinfo ppl_w_addrinfo
#define ifaddrs ppl_w_ifaddrs
#define socket ppl_w_new_socket
#define bind ppl_w_bind
#define listen ppl_w_listen
#define accept ppl_w_accept
#define connect ppl_w_connect
#define recv ppl_w_recv
#define send ppl_w_send
#define recvfrom ppl_w_recvfrom
#define sendto ppl_w_sendto
#define shutdown ppl_w_shutdown
#define getsockopt ppl_w_getsockopt
#define setsockopt ppl_w_setsockopt
#define getsockname ppl_w_getsockname
#define getpeername ppl_w_getpeername
#define getaddrinfo ppl_w_getaddrinfo
#define freeaddrinfo ppl_w_freeaddrinfo
#define gai_strerror ppl_w_gai_strerror
#define inet_ntop ppl_w_inet_ntop
#define inet_pton ppl_w_inet_pton
#define getifaddrs ppl_w_getifaddrs
#define freeifaddrs ppl_w_freeifaddrs
#define if_nametoindex ppl_w_if_nametoindex
#define htons(v) __builtin_bswap16(v)
#define ntohs(v) __builtin_bswap16(v)
#define htonl(v) __builtin_bswap32(v)
#define ntohl(v) __builtin_bswap32(v)
#define AF_UNSPEC 0
#define AF_UNIX 1
#define AF_INET 2
#define AF_INET6 23
#define SOCK_STREAM 1
#define SOCK_DGRAM 2
#define SHUT_WR 1
#define MSG_NOSIGNAL 0
#define MSG_DONTWAIT 0x40000000
#define SOL_SOCKET 0xffff
#define SO_REUSEADDR 0x0004
#define SO_BROADCAST 0x0020
#define SO_SNDBUF 0x1001
#define SO_RCVBUF 0x1002
#define SO_ERROR 0x1007
#define SO_TYPE 0x1008
#define SO_ACCEPTCONN 0x0002
#define IPPROTO_IP 0
#define IPPROTO_IPV6 41
#define IP_TTL 4
#define IP_MULTICAST_IF 9
#define IP_MULTICAST_TTL 10
#define IP_MULTICAST_LOOP 11
#define IP_ADD_MEMBERSHIP 12
#define IP_DROP_MEMBERSHIP 13
#define IPV6_UNICAST_HOPS 4
#define IPV6_MULTICAST_IF 9
#define IPV6_MULTICAST_HOPS 10
#define IPV6_MULTICAST_LOOP 11
#define IPV6_JOIN_GROUP 12
#define IPV6_LEAVE_GROUP 13
#define IPV6_V6ONLY 27
#define INADDR_ANY 0u
#define INET6_ADDRSTRLEN 65
#define IN_MULTICAST(a) (((a) & 0xf0000000u) == 0xe0000000u)
#define IN6_IS_ADDR_MULTICAST(a) ((a)->s6_addr[0] == 0xff)
#define IN6_IS_ADDR_V4MAPPED(a) (memcmp((a)->s6_addr, "\0\0\0\0\0\0\0\0\0\0\xff\xff", 12) == 0)
#define AI_PASSIVE 0x1
#define AI_NUMERICHOST 0x4
#define AI_NUMERICSERV 0x8
#define AI_V4MAPPED 0x800
#define EAI_NONAME 11001
#define EAI_FAMILY 10047
#define IFF_UP 1
#define IFF_BROADCAST 2
#define IFF_LOOPBACK 8
#define IFF_MULTICAST 0x1000
#else
#undef PPL_WIN_NET_NAMES
#undef socklen_t
#undef sockaddr
#undef in_addr
#undef in6_addr
#undef sockaddr_in
#undef sockaddr_in6
#undef sockaddr_storage
#undef sockaddr_un
#undef ip_mreq
#undef ipv6_mreq
#undef addrinfo
#undef ifaddrs
#undef socket
#undef bind
#undef listen
#undef accept
#undef connect
#undef recv
#undef send
#undef recvfrom
#undef sendto
#undef shutdown
#undef getsockopt
#undef setsockopt
#undef getsockname
#undef getpeername
#undef getaddrinfo
#undef freeaddrinfo
#undef gai_strerror
#undef inet_ntop
#undef inet_pton
#undef getifaddrs
#undef freeifaddrs
#undef if_nametoindex
#undef htons
#undef ntohs
#undef htonl
#undef ntohl
#undef AF_UNSPEC
#undef AF_UNIX
#undef AF_INET
#undef AF_INET6
#undef SOCK_STREAM
#undef SOCK_DGRAM
#undef SHUT_WR
#undef MSG_NOSIGNAL
#undef MSG_DONTWAIT
#undef SOL_SOCKET
#undef SO_REUSEADDR
#undef SO_BROADCAST
#undef SO_SNDBUF
#undef SO_RCVBUF
#undef SO_ERROR
#undef IPPROTO_IP
#undef IPPROTO_IPV6
#undef IP_TTL
#undef IP_MULTICAST_IF
#undef IP_MULTICAST_TTL
#undef IP_MULTICAST_LOOP
#undef IP_ADD_MEMBERSHIP
#undef IP_DROP_MEMBERSHIP
#undef IPV6_UNICAST_HOPS
#undef IPV6_MULTICAST_IF
#undef IPV6_MULTICAST_HOPS
#undef IPV6_MULTICAST_LOOP
#undef IPV6_JOIN_GROUP
#undef IPV6_LEAVE_GROUP
#undef IPV6_V6ONLY
#undef INADDR_ANY
#undef INET6_ADDRSTRLEN
#undef IN_MULTICAST
#undef IN6_IS_ADDR_MULTICAST
#undef IN6_IS_ADDR_V4MAPPED
#undef AI_PASSIVE
#undef AI_NUMERICHOST
#undef AI_NUMERICSERV
#undef AI_V4MAPPED
#undef EAI_NONAME
#undef EAI_FAMILY
#undef IFF_UP
#undef IFF_BROADCAST
#undef IFF_LOOPBACK
#undef IFF_MULTICAST
#endif
