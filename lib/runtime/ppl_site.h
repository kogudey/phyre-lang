/* ------------------------------------------------------------ site libraries
 *
 * The boundary between a site library (`pplc -c . --site`) and the program
 * that loads it, such as ocak's worker (spec/ocak.md, The entry point).
 * Everything crosses as plain C data, so the host and each site keep their
 * own runtime. A host includes this file; the runtime of every program
 * holds it too, for the code of `std.http` that reads it.
 *
 *   uint32_t    ppl_site_abi(void);                  PPL_SITE_ABI
 *   const char *ppl_site_info(void);                 JSON, read once
 *   int32_t     ppl_site_init(const ppl_host *host); 0 when init() passed
 *   void        ppl_site_handle(const ppl_req *req, const ppl_resp *resp);
 *   void        ppl_site_shutdown(void);
 *   int32_t     ppl_site_deploy(const ppl_host *host); where the site has
 *               deploy(): once for each deployment, in a process of its
 *               own, before the library answers; 0 when it passed
 *
 * and, as for every library (section 15.6), ppl_site_set_panic_hook,
 * ppl_site_panicked, ppl_site_set_allocator and ppl_site_end.
 *
 * A text is a pointer and a length, not ended by a 0. What a request
 * points to stays valid until ppl_site_handle returns; the site copies
 * what it keeps. The fields `size` let a later version add fields at the
 * end: a host sets it to sizeof of its struct, and a site reads no field
 * past it. */
#ifndef PPL_SITE_H
#define PPL_SITE_H
#include <stddef.h>
#include <stdint.h>

#define PPL_SITE_ABI 1

/* What a request slot holds an event for (ppl_req.kind). */
#define PPL_SITE_HTTP 0
#define PPL_SITE_WS_OPEN 1
#define PPL_SITE_WS_MESSAGE 2
#define PPL_SITE_WS_CLOSE 3

/* What a WebSocket call asks the host to do (ppl_resp.ws). */
#define PPL_SITE_WS_SEND 1          /* a: unused; b: the text */
#define PPL_SITE_WS_SEND_BYTES 2    /* b: the bytes */
#define PPL_SITE_WS_CLOSE_NOW 3     /* a: the reason; code in the first 2 bytes of b */
#define PPL_SITE_WS_SUBSCRIBE 4     /* a: the topic */
#define PPL_SITE_WS_UNSUBSCRIBE 5   /* a: the topic */
#define PPL_SITE_WS_PUBLISH 6       /* a: the topic; b: the text */
#define PPL_SITE_WS_PUBLISH_BYTES 7 /* a: the topic; b: the bytes */
#define PPL_SITE_WS_DATA_SET 8      /* a: the key; b: the value */
#define PPL_SITE_WS_DATA_REMOVE 9   /* a: the key */

typedef struct ppl_site_text {
    const char *ptr;
    size_t len;
} ppl_site_text;

typedef struct ppl_site_field {
    ppl_site_text name;  /* in lower case */
    ppl_site_text value;
} ppl_site_field;

typedef struct ppl_req {
    uint32_t size;               /* sizeof (ppl_req) as the host knows it */
    uint32_t kind;               /* PPL_SITE_HTTP or a WebSocket event */
    ppl_site_text method;        /* "GET" */
    ppl_site_text target;        /* the path and query as sent, not decoded */
    ppl_site_text path;          /* the path, decoded once by the host */
    ppl_site_text query;         /* the text after `?`, not decoded */
    ppl_site_text version;       /* "HTTP/1.1" or "HTTP/1.0" */
    ppl_site_text scheme;        /* "http" or "https" */
    ppl_site_text remote_address;
    ppl_site_text local_address;
    int32_t remote_port;
    int32_t local_port;
    const ppl_site_field *headers;
    size_t header_count;
    const uint8_t *body;         /* the body when it is in memory */
    size_t body_length;
    int32_t body_fd;             /* or -1: a file that holds the body from offset 0 */
    int32_t reserved;
    int64_t body_fd_length;
    int64_t deadline;            /* CLOCK_MONOTONIC in nanoseconds; 0 for none */
    /* WebSocket events (PPL_SITE_WS_*): the socket's id, its data as
     * name and value pairs, the message, and the close code. */
    ppl_site_text ws_id;
    const ppl_site_field *ws_data;
    size_t ws_data_count;
    const uint8_t *ws_message;
    size_t ws_message_length;
    int32_t ws_text;             /* 1 for a text message */
    int32_t ws_code;             /* on_close's code */
    int64_t ws_opened;           /* Unix time in nanoseconds */
} ppl_req;

typedef struct ppl_resp {
    uint32_t size;               /* sizeof (ppl_resp) as the host knows it */
    void *ctx;                   /* given back to every call below */
    void (*status)(void *ctx, int32_t status);
    void (*header)(void *ctx, const char *name, size_t name_len, const char *value, size_t value_len);
    /* Body bytes. 0, or -1 when the client is gone and nothing more is
     * wanted. */
    int32_t (*write)(void *ctx, const uint8_t *data, size_t len);
    /* The status and headers are final and the body is sent while it is
     * written (a streamed response, or a page after http.flush). */
    int32_t (*flush)(void *ctx);
    /* A file to send as the body, which the host takes over: it closes
     * `fd` when it is done with it. */
    int32_t (*file)(void *ctx, int32_t fd, int64_t offset, int64_t length);
    /* What a WebSocket call does with its socket (PPL_SITE_WS_*), in
     * order; NULL for a host without WebSockets. */
    int32_t (*ws)(void *ctx, int32_t action, const char *a, size_t a_len, const uint8_t *b, size_t b_len);
} ppl_resp;

typedef struct ppl_host {
    uint32_t size;               /* sizeof (ppl_host) as the host knows it */
    int32_t log_fd;              /* where std.log writes, or -1 to leave it */
    int64_t log_line;            /* the longest line in bytes */
    int64_t log_day;             /* the most bytes in a day, or 0 for no cap */
    void *ctx;
    /* http.publish from any controller: a message for every socket of a
     * topic of this vhost. NULL for a host without WebSockets. */
    int32_t (*publish)(void *ctx, const char *topic, size_t topic_len, const uint8_t *data, size_t len, int32_t binary);
    /* Pages only: the most bytes a page may write before http.flush, or 0
     * for 8 MB (the vhost's page_buffer). */
    int64_t page_buffer;
    /* http.limiter: counts one for `key`, of which `burst` may come at once
     * and then one in `each` nanoseconds. `what` is 0 to count, 1 to ask how
     * many are left, 2 to forget the key. Gives how many nanoseconds to wait
     * (0: counted), or what is left. NULL for a host without it: the site
     * counts in its own memory then. */
    int64_t (*limit)(void *ctx, const char *key, size_t key_len, int64_t each, int64_t burst, int32_t what);
    /* http.forget: answers kept for this path, or for all that begin so when
     * it ends with `*`, are to go. NULL for a host that keeps none. */
    void (*forget)(void *ctx, const char *path, size_t path_len);
    /* mail.send: JSON with the `folder` in whose `new` the host takes
     * messages, the `domains` that they may be from, and `max_waiting`,
     * `max_size` and `max_recipients`. NULL for a host without mail. */
    const char *mail;
} ppl_host;

/* Light threads (boundary version 2; spec/ocak.md, Light threads). A site
 * built by a compiler that has them exports
 *
 *   int32_t ppl_site_light(ppl_light_api *api);      1 when it filled `api`
 *
 * and a host that finds it may run requests as light threads of the site's
 * own runtime, in place of calling ppl_site_handle on a thread per request:
 * `start` once, then `post` for each request. A site without the entry, or
 * one that returns 0, runs as before. */
typedef struct ppl_light_api {
    uint32_t size; /* sizeof (ppl_light_api) as the host knows it */
    /* Starts the site's carriers: `carriers` OS threads (0: one for each
     * processor), light threads with `stack` bytes each (0: the default),
     * and `slice_ns` as the time a light thread may run before it gives
     * way at a safe point (0: 10 ms). The number of carriers, or 0. */
    int32_t (*start)(int32_t carriers, int64_t stack, int64_t slice_ns);
    /* Runs handle(req, resp) on a light thread, from any thread (see
     * `watch`). `req` and `resp` stay valid until `done(ctx, how)` is
     * called, on a carrier, after the light thread has left its stack:
     * `how` is 0 when it returned, 1 when it panicked, and 2 when it was
     * ended at a safe point because it computed past `req->deadline`. `tag`
     * comes back from `on_overrun`. 0 when it was taken. */
    int32_t (*post)(void (*handle)(const ppl_req *, const ppl_resp *), const ppl_req *req, const ppl_resp *resp,
                    void (*done)(void *ctx, int32_t panicked), void *ctx, int64_t tag);
    /* On a light thread, inside a function of ppl_resp: parks it until `fd`
     * is ready for `events` (as poll's) or `ms` passed (-1: no limit). As
     * poll: above 0 when it is ready, 0 at the end of the time. */
    int32_t (*wait_fd)(int32_t fd, int32_t events, int32_t ms);
    /* The `ctx` of the request whose light thread runs on the calling
     * thread, or NULL: for the panic hook. */
    void *(*current)(void);
    /* `fn(tag)` is called, on a carrier, whenever a light thread used a
     * whole slice without parking. */
    void (*on_overrun)(void (*fn)(int64_t tag));
    /* Has the carriers watch `fd`, where the host's requests arrive: when
     * it can be read, one carrier that waits calls `fn(ctx)`, which reads
     * all of it and calls `post` for each request. A request posted there
     * runs on that carrier, with no other thread to wake. 0 when it is
     * watched. */
    int32_t (*watch)(int32_t fd, void (*fn)(void *ctx), void *ctx);
} ppl_light_api;

#endif
