/* The C side of cli/host.ppl: processes, signals and real paths. Windows has
 * no fork, so what starts programs is there twice. */
#if defined(__linux__) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE 1
#endif
#include "host_sys.h"

#include <errno.h>
#include <pthread.h>
#include <signal.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
/* What of POSIX is used here (section 15.4). */
#include "ppl_win.h"
/* The parser and the checker go deep, and Windows takes the room for the
 * stack from the program's file: 1 GB of addresses, not of memory. */
__asm__(".section .drectve\n\t.ascii \" -stack 0x40000000\"\n\t.text");
#else
#include <fcntl.h>
#include <poll.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
#endif

static char trouble[256];
const char *host_trouble(void) { return trouble; }

/* ---- the system */

int32_t host_is_terminal(int32_t file) { return isatty(file) != 0; }

void *host_real_path(const char *path) { return realpath(path, NULL); }

const char *host_program(void) {
    static char path[4096];
#ifdef _WIN32
    ppl_w_program_path(path, sizeof path);
#elif defined(__linux__)
    ssize_t n = readlink("/proc/self/exe", path, sizeof path - 1);
    path[n > 0 ? n : 0] = 0;
#endif
    return path;
}

int32_t host_make_private_dir(const char *path) { return mkdir(path, 0700) == 0; }

int32_t host_cores(void) {
#ifdef _WIN32
    int n = pthread_num_processors_np();
#else
    int n = (int)sysconf(_SC_NPROCESSORS_ONLN);
#endif
    return n < 1 ? 1 : n;
}

int32_t host_may_run(const char *path) {
#ifdef _WIN32
    struct stat st;
    return stat(path, &st) == 0 && (st.st_mode & 0111) != 0;
#else
    return access(path, X_OK) == 0;
#endif
}

void host_grow_stack(int64_t to) {
#ifdef _WIN32
    (void)to;
#else
    /* Linux lets the main thread's stack grow up to the limit as it is when
     * the room is needed, so this works after the start. When the system
     * refuses, the program goes on with the limit it has. */
    struct rlimit l;
    if (getrlimit(RLIMIT_STACK, &l) != 0 || (l.rlim_cur != RLIM_INFINITY && l.rlim_cur >= (rlim_t)to) || l.rlim_cur == RLIM_INFINITY) return;
    l.rlim_cur = l.rlim_max != RLIM_INFINITY && l.rlim_max < (rlim_t)to ? l.rlim_max : (rlim_t)to;
    (void)setrlimit(RLIMIT_STACK, &l);
#endif
}

/* ---- signals */

static volatile sig_atomic_t caught;
int32_t host_caught(void) { return caught; }

static void note(int sig) {
    /* Asked again: at once, whatever is left behind. */
    if (caught) _exit(128 + sig);
    caught = sig;
}

void host_watch_signals(void) {
    static const int ALL[] = {
#ifndef _WIN32
        SIGHUP,
#endif
        SIGINT, SIGTERM};
    for (size_t i = 0; i < sizeof ALL / sizeof ALL[0]; i++) {
        struct sigaction old, act;
        memset(&old, 0, sizeof old);
        /* One that is ignored already, as under `nohup`, stays ignored. */
        if (sigaction(ALL[i], NULL, &old) != 0 || old.sa_handler == SIG_IGN) continue;
        memset(&act, 0, sizeof act);
        act.sa_handler = note;
        act.sa_flags = SA_RESTART;
        sigemptyset(&act.sa_mask);
        sigaction(ALL[i], &act, NULL);
    }
}

/* ---- files */

int32_t host_can_read(int32_t file, int32_t ms) {
    struct pollfd p = {file, POLLIN, 0};
    return poll(&p, 1, ms) != 0;
}

int32_t host_can_write(int32_t file) {
    struct pollfd p = {file, POLLOUT, 0};
    return poll(&p, 1, 0) > 0;
}

int64_t host_read(int32_t file, void *to, int64_t size) { return read(file, to, (size_t)size); }

int64_t host_write(int32_t file, const uint8_t *from, int64_t size) {
#ifdef _WIN32
    ssize_t n = write(file, from, (size_t)(size > 4096 ? 4096 : size));
    return n < 0 && errno == EAGAIN ? 0 : n;
#else
    /* PIPE_BUF: as much as a pipe with room takes whole. */
#ifdef __APPLE__
    if (size > 512) size = 512;
#else
    if (size > 4096) size = 4096;
#endif
    /* A pipe without a reader must give an error, not end this program. */
    struct sigaction ignore, old;
    memset(&ignore, 0, sizeof ignore);
    ignore.sa_handler = SIG_IGN;
    sigemptyset(&ignore.sa_mask);
    sigaction(SIGPIPE, &ignore, &old);
    ssize_t n = write(file, from, (size_t)size);
    sigaction(SIGPIPE, &old, NULL);
    return n;
#endif
}

void host_close(int32_t file) {
    if (file >= 0) close(file);
}

void *host_room(int64_t size) { return malloc((size_t)size); }
void host_free(void *p) { free(p); }

/* ---- programs */

static char **list_of(const uint8_t *args, int64_t length) {
    size_t count = 0;
    for (int64_t i = 0; i < length; i++) count += args[i] == 0;
    char **list = calloc(count + 1, sizeof *list);
    char *all = malloc((size_t)length + 1);
    if (!list || !all) abort();
    memcpy(all, args, (size_t)length);
    for (size_t i = 0; i < count; i++) {
        list[i] = all;
        all += strlen(all) + 1;
    }
    return list;
}

static void free_list(char **list) {
    free(list[0]);
    free(list);
}

#ifdef _WIN32

/* A program that fell gives a number of the system's, which is no exit code:
 * told as the signal that it is elsewhere. */
static int status_of(int code) {
    if (((unsigned)code & 0xC0000000u) == 0xC0000000u) return 11;
    return (code & 255) << 8;
}

int32_t host_run(const uint8_t *args, int64_t length) {
    char **list = list_of(args, length);
    int what, status = 0;
    int pid = ppl_w_spawn(list, ppl_w_environ(), NULL, 0, 1, 2, PPL_W_FRONT, &what);
    free_list(list);
    if (pid < 0 || waitpid(pid, &status, 0) != pid) return -2;
    return ((unsigned)status & 0xC0000000u) == 0xC0000000u ? 11 : status << 8;
}

int32_t host_hold(const char *path) {
    (void)path;
    return -1;
}

void host_become(int32_t held, const uint8_t *args, int64_t length) {
    (void)held;
    (void)args;
    (void)length;
}

int32_t host_start_group(const uint8_t *args, int64_t length, const char *dir, const char *out, const char *err) {
    char **list = list_of(args, length);
    if (!host_may_run(list[0])) {
        free_list(list);
        return -1;
    }
    int in = open("NUL", O_RDONLY), o = open(out, O_WRONLY | O_APPEND), e = open(err, O_WRONLY | O_APPEND), what;
    int pid = in >= 0 && o >= 0 && e >= 0 ? ppl_w_spawn(list, ppl_w_environ(), strcmp(dir, ".") == 0 || !*dir ? NULL : dir, in, o, e, PPL_W_ALONE, &what) : -1;
    free_list(list);
    host_close(in);
    host_close(o);
    host_close(e);
    return pid < 0 ? -2 : pid;
}

int32_t host_ended(int32_t pid) {
    int status = 0;
    int r = waitpid(pid, &status, WNOHANG);
    return r == 0 ? -1 : r == pid ? status_of(status) : -2;
}

void host_stop(int32_t pid, int32_t group) {
    int status;
    (void)group; /* what it started ends with it */
    kill(pid, SIGKILL);
    waitpid(pid, &status, 0);
}

int32_t host_start_piped(const char *path, int32_t show_errors, int32_t *pid, int32_t *input, int32_t *output) {
    int in[2], out[2], what;
    trouble[0] = 0;
    if (pipe(in) != 0) {
        snprintf(trouble, sizeof trouble, "%s", strerror(errno));
        return -1;
    }
    if (pipe(out) != 0) {
        snprintf(trouble, sizeof trouble, "%s", strerror(errno));
        close(in[0]);
        close(in[1]);
        return -1;
    }
    char *list[] = {(char *)path, NULL};
    int none = show_errors ? -1 : open("NUL", O_WRONLY);
    *pid = ppl_w_spawn(list, ppl_w_environ(), NULL, in[0], out[1], show_errors ? 2 : none, PPL_W_ALONE, &what);
    if (*pid < 0) snprintf(trouble, sizeof trouble, "%s", strerror(errno));
    host_close(none);
    close(in[0]);
    close(out[1]);
    if (*pid < 0) {
        close(in[1]);
        close(out[0]);
        return -1;
    }
    fcntl(in[1], F_SETFL, O_NONBLOCK);
    *input = in[1];
    *output = out[0];
    return 0;
}

int32_t host_access(const char *path, int32_t *mode, int32_t *owner, int32_t *group) {
    struct stat st;
    if (lstat(path, &st) != 0) return 0;
    *mode = st.st_mode & 0777;
    *owner = *group = 0;
    return S_ISLNK(st.st_mode) ? 2 : 1;
}

int32_t host_finish(const char *path, int32_t mode, int32_t owner, int32_t group) {
    (void)mode;
    (void)owner;
    (void)group;
    int h = open(path, O_WRONLY);
    bool safe = h >= 0 && fsync(h) == 0;
    host_close(h);
    return safe ? 0 : 2;
}

#else

int32_t host_run(const uint8_t *args, int64_t length) {
    char **list = list_of(args, length);
    pid_t pid = fork();
    if (pid == 0) {
        execv(list[0], list);
        _exit(127);
    }
    free_list(list);
    if (pid < 0) return -2;
    int status = 0;
    while (waitpid(pid, &status, 0) != pid) {
        /* A signal was noted meanwhile; the program gets it too. */
    }
    return status & 0xFFFF;
}

int32_t host_hold(const char *path) {
#ifdef __linux__
    struct stat st;
    if (stat("/proc/self/fd", &st) == 0) return open(path, O_RDONLY | O_CLOEXEC);
#endif
    (void)path;
    return -1;
}

void host_become(int32_t held, const uint8_t *args, int64_t length) {
    char path[64];
    snprintf(path, sizeof path, "/proc/self/fd/%d", (int)held);
    execv(path, list_of(args, length));
}

int32_t host_start_group(const uint8_t *args, int64_t length, const char *dir, const char *out, const char *err) {
    char **list = list_of(args, length);
    if (access(list[0], X_OK) != 0) {
        free_list(list);
        return -1;
    }
    int in = open("/dev/null", O_RDONLY), o = open(out, O_WRONLY | O_APPEND), e = open(err, O_WRONLY | O_APPEND);
    pid_t pid = fork();
    if (pid == 0) {
        setpgid(0, 0);
        if (chdir(dir) == 0 && dup2(in, 0) == 0 && dup2(o, 1) == 1 && dup2(e, 2) == 2) execv(list[0], list);
        _exit(127);
    }
    free_list(list);
    host_close(in);
    host_close(o);
    host_close(e);
    if (pid < 0) return -2;
    /* Also here, so the group is there before anything else is done. */
    setpgid(pid, pid);
    return pid;
}

int32_t host_ended(int32_t pid) {
    int status = 0;
    pid_t r = waitpid(pid, &status, WNOHANG);
    return r == 0 ? -1 : r == pid ? status & 0xFFFF : -2;
}

void host_stop(int32_t pid, int32_t group) {
    int status;
    kill(group ? -pid : pid, SIGKILL);
    waitpid(pid, &status, 0);
}

/* A pipe that programs started later do not get. */
static bool new_pipe(int ends[2]) {
    if (pipe(ends) != 0) {
        ends[0] = ends[1] = -1;
        return false;
    }
    fcntl(ends[0], F_SETFD, FD_CLOEXEC);
    fcntl(ends[1], F_SETFD, FD_CLOEXEC);
    return true;
}

int32_t host_start_piped(const char *path, int32_t show_errors, int32_t *pid, int32_t *input, int32_t *output) {
    /* This program may have been started with its standard files closed; the
     * pipes must not take their places. */
    int none = open("/dev/null", O_RDWR);
    while (none >= 0 && none < 3) none = open("/dev/null", O_RDWR);
    int in[2] = {-1, -1}, out[2] = {-1, -1}, report[2] = {-1, -1};
    pid_t p = -1;
    if (none >= 0 && new_pipe(in) && new_pipe(out) && new_pipe(report)) {
        p = fork();
        if (p == 0) {
            dup2(in[0], 0);
            dup2(out[1], 1);
            if (!show_errors) dup2(none, 2);
            /* SIGPIPE ends it, as it does every other program. */
            signal(SIGPIPE, SIG_DFL);
            char *list[] = {(char *)path, NULL};
            execv(path, list);
            /* Only a failure comes here; the reason goes to the parent. */
            int e = errno;
            (void)!write(report[1], &e, sizeof e);
            _exit(127);
        }
    }
    host_close(none);
    host_close(in[0]);
    host_close(out[1]);
    host_close(report[1]);
    trouble[0] = 0;
    int e = 0;
    if (p < 0) snprintf(trouble, sizeof trouble, "the system cannot start another program");
    else if (read(report[0], &e, sizeof e) == (ssize_t)sizeof e) snprintf(trouble, sizeof trouble, "%s", strerror(e));
    host_close(report[0]);
    *pid = p;
    if (trouble[0]) {
        host_close(in[1]);
        host_close(out[0]);
        int status;
        if (p > 0) waitpid(p, &status, 0);
        return -1;
    }
    *input = in[1];
    *output = out[0];
    return 0;
}

int32_t host_access(const char *path, int32_t *mode, int32_t *owner, int32_t *group) {
    struct stat st;
    if (lstat(path, &st) != 0) return 0;
    *mode = st.st_mode & 07777;
    *owner = (int32_t)st.st_uid;
    *group = (int32_t)st.st_gid;
    return S_ISLNK(st.st_mode) ? 2 : 1;
}

int32_t host_finish(const char *path, int32_t mode, int32_t owner, int32_t group) {
    struct stat st;
    if (stat(path, &st) != 0) return 2;
    if (((int32_t)st.st_uid != owner || (int32_t)st.st_gid != group) && chown(path, (uid_t)owner, (gid_t)group) != 0) return 1;
    /* Opened first, since the new permissions may forbid it. */
    int h = open(path, O_WRONLY);
    bool kept = chmod(path, (mode_t)mode) == 0;
    bool safe = h >= 0 && fsync(h) == 0;
    host_close(h);
    return kept && safe ? 0 : 2;
}

#endif
