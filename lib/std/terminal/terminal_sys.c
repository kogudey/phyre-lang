/* The C side of std.terminal; terminal_sys.h says what each function does. */
#if defined(__linux__) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE 1
#endif
#include "terminal_sys.h"

#ifdef _WIN32
#include "terminal_win.h"
#else

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <spawn.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <termios.h>
#include <unistd.h>
#ifdef __linux__
#include <linux/kd.h>
#endif

/* What a signal handler reads is set before the handlers are. */
static int tty = -1;
static int news[2] = {-1, -1};
static struct termios before;
static uint8_t *enter_codes, *leave_codes;
static size_t enter_len, leave_len;
/* Whether the terminal is this program's now. Changed by a signal too. */
static volatile sig_atomic_t taken;
/* Whether another program has it, for `terminal_run`. */
static volatile sig_atomic_t lent;
void (*volatile terminal_at_death)(void);
static int news_bits;

/* Standard output and standard error: where they went, and the file without a
   name that holds what is written to them meanwhile. */
static int held = -1;
static int real_out = -1, real_err = -1;

static const int DEADLY[] = {SIGHUP, SIGINT, SIGQUIT, SIGTERM, SIGABRT, SIGSEGV, SIGBUS, SIGFPE, SIGILL};
enum { DEADLY_N = sizeof DEADLY / sizeof DEADLY[0] };
static struct sigaction old_deadly[DEADLY_N], old_stop, old_go, old_size;
static bool ours[DEADLY_N];
static bool at_exit;

/* The most of the held text that is shown. */
#define MOST_HELD 65536

/* All of these are for signal handlers too: no locks, no memory. */

static void write_all(int fd, const uint8_t *p, size_t n) {
    int tries = 0;
    while (n > 0) {
        ssize_t w = write(fd, p, n);
        if (w > 0) {
            p += w;
            n -= (size_t)w;
            continue;
        }
        if (w < 0 && errno == EINTR) continue;
        if (w < 0 && (errno == EAGAIN || errno == EWOULDBLOCK) && tries++ < 20) {
            struct pollfd f = {.fd = fd, .events = POLLOUT};
            (void)poll(&f, 1, 100);
            continue;
        }
        return;
    }
}

static void raw(void) {
    struct termios t = before;
    t.c_iflag &= (tcflag_t)~(BRKINT | ICRNL | INLCR | IGNCR | INPCK | ISTRIP | IXON | PARMRK);
    t.c_oflag &= (tcflag_t)~OPOST;
    t.c_cflag |= CS8;
    t.c_lflag &= (tcflag_t)~(ECHO | ECHONL | ICANON | IEXTEN | ISIG);
    t.c_cc[VMIN] = 1;
    t.c_cc[VTIME] = 0;
    (void)tcsetattr(tty, TCSAFLUSH, &t);
}

static void hold(void) {
    if (held < 0) return;
    if (real_out >= 0) (void)dup2(held, 1);
    if (real_err >= 0) (void)dup2(held, 2);
}

/* Shows what was held, and has what comes go where it went before. */
static void let_go(void) {
    if (held < 0) return;
    if (real_out >= 0) (void)dup2(real_out, 1);
    if (real_err >= 0) (void)dup2(real_err, 2);
    off_t end = lseek(held, 0, SEEK_END);
    if (end <= 0) return;
    off_t at = end > MOST_HELD ? end - MOST_HELD : 0;
    int to = real_err >= 0 ? real_err : real_out;
    uint8_t part[1024];
    while (at < end) {
        ssize_t n = pread(held, part, sizeof part, at);
        if (n <= 0) break;
        write_all(to, part, (size_t)n);
        at += n;
    }
    (void)!ftruncate(held, 0);
    (void)lseek(held, 0, SEEK_SET);
}

static void take(void) {
    if (taken) return;
    taken = 1;
    raw();
    hold();
    write_all(tty, enter_codes, enter_len);
}

static void give_back(void) {
    if (!taken) return;
    taken = 0;
    write_all(tty, leave_codes, leave_len);
    (void)tcsetattr(tty, TCSAFLUSH, &before);
    let_go();
}

static void tell(int bits) {
    __atomic_fetch_or(&news_bits, bits, __ATOMIC_ACQ_REL);
    (void)!write(news[1], "x", 1);
}

/* ---- signals ------------------------------------------------------------- */

static void on_deadly(int sig, siginfo_t *info, void *context) {
    int e = errno;
    /* Ctrl+C is for the program that has the terminal. */
    if (lent && (sig == SIGINT || sig == SIGQUIT)) return;
    give_back();
    if (terminal_at_death) terminal_at_death();
    struct sigaction *old = NULL;
    for (int i = 0; i < DEADLY_N; i++)
        if (DEADLY[i] == sig) old = &old_deadly[i];
    if (old && (old->sa_flags & SA_SIGINFO) && old->sa_sigaction) {
        /* The runtime's, which tells about a full stack. */
        old->sa_sigaction(sig, info, context);
        errno = e;
        return;
    }
    signal(sig, SIG_DFL);
    /* It comes when the handler returns; a fault comes again by itself. */
    raise(sig);
    errno = e;
}

static void on_size(int sig) {
    (void)sig;
    int e = errno;
    tell(1);
    errno = e;
}

static void on_go(int sig) {
    (void)sig;
    if (lent) return;
    int e = errno;
    /* The shell may have changed the terminal while the program was stopped,
       also by SIGSTOP, which nobody hears. */
    taken = 0;
    take();
    tell(2 | 1);
    errno = e;
}

static void on_stop(int sig) {
    (void)sig;
    int e = errno;
    give_back();
    /* Nothing can hold SIGSTOP; on_go runs after it. */
    raise(SIGSTOP);
    errno = e;
}

static void on_exit_too(void) {
    fflush(stdout);
    fflush(stderr);
    give_back();
}

static void listen_to(int sig, void (*call)(int), struct sigaction *old) {
    struct sigaction act;
    memset(&act, 0, sizeof act);
    act.sa_handler = call;
    act.sa_flags = SA_RESTART;
    sigemptyset(&act.sa_mask);
    sigaction(sig, &act, old);
}

static void listen_all(void) {
    for (int i = 0; i < DEADLY_N; i++) {
        struct sigaction act;
        ours[i] = false;
        if (sigaction(DEADLY[i], NULL, &old_deadly[i]) != 0) continue;
        bool fault = DEADLY[i] == SIGSEGV || DEADLY[i] == SIGBUS;
        /* A handler of the program's own, as that of process.on_stop, stays. */
        if (!fault && (old_deadly[i].sa_flags & SA_SIGINFO || old_deadly[i].sa_handler != SIG_DFL)) continue;
        memset(&act, 0, sizeof act);
        act.sa_sigaction = on_deadly;
        act.sa_flags = SA_SIGINFO | SA_ONSTACK;
        sigemptyset(&act.sa_mask);
        ours[i] = sigaction(DEADLY[i], &act, NULL) == 0;
    }
    listen_to(SIGWINCH, on_size, &old_size);
    listen_to(SIGCONT, on_go, &old_go);
    listen_to(SIGTSTP, on_stop, &old_stop);
}

static void listen_no_more(void) {
    for (int i = 0; i < DEADLY_N; i++) {
        struct sigaction now;
        /* Unless the program set one meanwhile. */
        if (ours[i] && sigaction(DEADLY[i], NULL, &now) == 0 && (now.sa_flags & SA_SIGINFO) && now.sa_sigaction == on_deadly)
            sigaction(DEADLY[i], &old_deadly[i], NULL);
    }
    sigaction(SIGWINCH, &old_size, NULL);
    sigaction(SIGCONT, &old_go, NULL);
    sigaction(SIGTSTP, &old_stop, NULL);
}

/* ---- opening ------------------------------------------------------------- */

/* The device itself: macOS cannot poll /dev/tty. A descriptor of its own
   does not make those of the shell non-blocking. */
static int open_tty(void) {
    for (int i = 0; i < 3; i++) {
        const char *name = isatty(i) ? ttyname(i) : NULL;
        if (!name) continue;
        int fd = open(name, O_RDWR | O_NOCTTY | O_NONBLOCK | O_CLOEXEC);
        if (fd >= 0) return fd;
    }
    return open("/dev/tty", O_RDWR | O_NOCTTY | O_NONBLOCK | O_CLOEXEC);
}

static uint8_t *copy_of(const uint8_t *p, int64_t n) {
    uint8_t *out = malloc((size_t)n + 1);
    if (out && n > 0) memcpy(out, p, (size_t)n);
    return out;
}

static void set_flags(int fd) {
    fcntl(fd, F_SETFD, fcntl(fd, F_GETFD) | FD_CLOEXEC);
    fcntl(fd, F_SETFL, fcntl(fd, F_GETFL) | O_NONBLOCK);
}

/* A copy that programs which are started do not get. */
static int copy_fd(int fd) {
    return fcntl(fd, F_DUPFD_CLOEXEC, 3);
}

static int nameless_file(void) {
    const char *dir = getenv("TMPDIR");
    char name[1024];
    int n = snprintf(name, sizeof name, "%s/ppl-terminal.XXXXXX", dir && *dir ? dir : "/tmp");
    if (n < 0 || (size_t)n >= sizeof name) return -1;
    int fd = mkstemp(name);
    if (fd < 0) return -1;
    unlink(name);
    fcntl(fd, F_SETFD, fcntl(fd, F_GETFD) | FD_CLOEXEC);
    fcntl(fd, F_SETFL, fcntl(fd, F_GETFL) | O_APPEND);
    return fd;
}

static void close_all(void) {
    int *all[] = {&tty, &news[0], &news[1], &held, &real_out, &real_err};
    for (size_t i = 0; i < sizeof all / sizeof all[0]; i++) {
        if (*all[i] >= 0) close(*all[i]);
        *all[i] = -1;
    }
    free(enter_codes);
    free(leave_codes);
    enter_codes = leave_codes = NULL;
}

int32_t terminal_open(const uint8_t *enter, int64_t enter_n, const uint8_t *leave, int64_t leave_n) {
    if (tty >= 0) return -2;
    tty = open_tty();
    if (tty < 0 || tcgetattr(tty, &before) != 0) {
        int e = errno;
        close_all();
        return e == EACCES || e == EMFILE || e == ENFILE ? e : -1;
    }
    enter_codes = copy_of(enter, enter_n);
    leave_codes = copy_of(leave, leave_n);
    enter_len = (size_t)enter_n;
    leave_len = (size_t)leave_n;
    if (!enter_codes || !leave_codes || pipe(news) != 0) {
        int e = errno ? errno : ENOMEM;
        close_all();
        return e;
    }
    set_flags(news[0]);
    set_flags(news[1]);
    fflush(stdout);
    fflush(stderr);
    /* Only what goes to a terminal would spoil the screen. */
    if (isatty(1)) real_out = copy_fd(1);
    if (isatty(2)) real_err = copy_fd(2);
    if (real_out >= 0 || real_err >= 0) held = nameless_file();
    news_bits = 0;
    if (!at_exit) at_exit = atexit(on_exit_too) == 0;
    listen_all();
    take();
    return 0;
}

void terminal_close(void) {
    if (tty < 0) return;
    fflush(stdout);
    fflush(stderr);
    give_back();
    listen_no_more();
    close_all();
}

/* ---- using it ------------------------------------------------------------ */

int32_t terminal_fd(void) {
    return tty;
}

int32_t terminal_news_fd(void) {
    return news[0];
}

int32_t terminal_news(void) {
    uint8_t part[64];
    while (read(news[0], part, sizeof part) > 0) {
    }
    return __atomic_exchange_n(&news_bits, 0, __ATOMIC_ACQ_REL);
}

void terminal_wake(void) {
    if (news[1] >= 0) tell(4);
}

int32_t terminal_size(int32_t *width, int32_t *height) {
    struct winsize s;
    memset(&s, 0, sizeof s);
    if (ioctl(tty, TIOCGWINSZ, &s) != 0 || s.ws_col == 0 || s.ws_row == 0) return 0;
    *width = s.ws_col;
    *height = s.ws_row;
    return 1;
}

static uint8_t came[65536];

int64_t terminal_read(void) {
    for (;;) {
        ssize_t n = read(tty, came, sizeof came);
        if (n > 0) return n;
        if (n < 0 && errno == EINTR) continue;
        if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) return 0;
        return -1;
    }
}

void *terminal_data(void) {
    return came;
}

int64_t terminal_write(const uint8_t *from, int64_t n) {
    for (;;) {
        ssize_t w = write(tty, from, (size_t)n);
        if (w >= 0) return w;
        if (errno == EINTR) continue;
        if (errno == EAGAIN || errno == EWOULDBLOCK) return 0;
        return -1;
    }
}

void terminal_stop(void) {
    /* The programs that the shell started with this one stop too. */
    if (tty >= 0) kill(0, SIGTSTP);
}

int64_t terminal_signs(void) {
#ifdef __linux__
    enum { MOST = sizeof came / 2 };
    struct unipair *all = malloc(MOST * sizeof *all);
    struct unimapdesc font = { MOST, all };
    int64_t n = all && tty >= 0 && ioctl(tty, GIO_UNIMAP, &font) == 0 ? font.entry_ct : 0;
    for (int64_t i = 0; i < n; i++) {
        came[2 * i] = (uint8_t)(all[i].unicode >> 8);
        came[2 * i + 1] = (uint8_t)all[i].unicode;
    }
    free(all);
    return n;
#else
    return 0;
#endif
}

/* Here a program that shares the terminal with others has the clipboard only by
   codes. */
int32_t terminal_copy(const char *text) {
    (void)text;
    return 0;
}

int32_t terminal_run(const uint8_t *args, int64_t length, const char *dir) {
    (void)dir;
    extern char **environ;
    const char *name = tty >= 0 ? ttyname(tty) : NULL;
    if (!name) return -ENOTTY;
    size_t count = 0;
    for (int64_t i = 0; i < length; i++) count += args[i] == 0;
    char **list = calloc(count + 1, sizeof *list);
    if (!list || count == 0) {
        free(list);
        return -ENOMEM;
    }
    const uint8_t *at = args;
    for (size_t i = 0; i < count; i++) {
        list[i] = (char *)at;
        at += strlen(list[i]) + 1;
    }
    posix_spawn_file_actions_t files;
    posix_spawn_file_actions_init(&files);
    posix_spawn_file_actions_addopen(&files, 0, name, O_RDWR, 0);
    posix_spawn_file_actions_adddup2(&files, 0, 1);
    posix_spawn_file_actions_adddup2(&files, 0, 2);
    posix_spawnattr_t how;
    posix_spawnattr_init(&how);
    sigset_t none, usual;
    sigemptyset(&none);
    sigemptyset(&usual);
    sigaddset(&usual, SIGPIPE);
    posix_spawnattr_setsigmask(&how, &none);
    posix_spawnattr_setsigdefault(&how, &usual);
    posix_spawnattr_setflags(&how, POSIX_SPAWN_SETSIGMASK | POSIX_SPAWN_SETSIGDEF);
    fflush(stdout);
    fflush(stderr);
    lent = 1;
    give_back();
    pid_t pid = 0;
    int e = posix_spawnp(&pid, list[0], &files, &how, list, environ);
    int status = 0;
    if (e == 0) {
        while (waitpid(pid, &status, 0) < 0) {
            if (errno == EINTR) continue;
            e = errno;
            break;
        }
    }
    posix_spawnattr_destroy(&how);
    posix_spawn_file_actions_destroy(&files);
    free(list);
    /* What it may have left as it was: how keys come is for `before`. */
    take();
    lent = 0;
    tell(2 | 1);
    if (e != 0) return -e;
    return WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status);
}
#endif
