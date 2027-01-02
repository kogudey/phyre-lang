/* The POSIX that the runtime uses, for Windows (section 15.6). ppl_win.c
 * has the functions; this file has their names and types, and no name of the
 * Windows API, which would clash with those of a program.
 *
 * - Paths are UTF-8 with `/`, as everywhere in PPL; `\` is read too.
 * - A descriptor is one of the C library's. Files are opened so that they
 *   can be renamed and removed while they are open, as on other systems.
 * - Programs that are started are known by their process id, and each is in
 *   a job object of its own with the programs that it starts. */
#ifndef PPL_WIN_H
#define PPL_WIN_H

#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <errno.h>
#include <sys/types.h>
#include <sys/stat.h>
#include <io.h>
#include <fcntl.h>
#include <direct.h>
#include <process.h>
#include <signal.h>
#include <time.h>
#include <pthread_time.h>

/* ---- shared memory and changed files, see ppl_win.c */

int ppl_w_shm(const char *name, int64_t size, void **win, char **p, int64_t *n);
void ppl_w_shm_end(void *win);
void *ppl_w_watch(void);
int ppl_w_watch_add(void *at, const char *path, bool tree);
void ppl_w_watch_remove(void *at, int wd);
char *ppl_w_watch_read(void *at, size_t *n);
void ppl_w_watch_wait(void *at, uint32_t ms);
void ppl_w_watch_end(void *at);

/* ---- files */

struct ppl_w_stat {
    uint64_t st_dev, st_ino;
    uint32_t st_mode, st_uid, st_gid, st_nlink;
    int64_t st_size;
    struct timespec st_mtim;
};
int ppl_w_stat(const char *path, struct ppl_w_stat *st);
int ppl_w_lstat(const char *path, struct ppl_w_stat *st);
int ppl_w_fstat(int fd, struct ppl_w_stat *st);
int ppl_w_open(const char *path, int flags, ...);
FILE *ppl_w_fopen(const char *path, const char *mode);
int ppl_w_close(int fd);
ssize_t ppl_w_read(int fd, void *to, size_t n);
ssize_t ppl_w_write(int fd, const void *from, size_t n);
int ppl_w_unlink(const char *path);
int ppl_w_rmdir(const char *path);
int ppl_w_mkdir(const char *path, int mode);
int ppl_w_rename(const char *from, const char *to);
ssize_t ppl_w_readlink(const char *path, char *to, size_t n);
char *ppl_w_getcwd(char *to, size_t n);
/* The full path with links resolved, from malloc; `to` has to be NULL. */
char *ppl_w_realpath(const char *path, char *to);
int ppl_w_chdir(const char *path);
char *ppl_w_mkdtemp(char *path);
/* Removes path and everything under it; 0 or an errno. */
int ppl_w_rm_tree(const char *path);
int ppl_w_pipe(int ends[2]);
int ppl_w_fcntl(int fd, int what, ...);

struct ppl_w_dirent { char d_name[1024]; };
typedef struct ppl_w_dir ppl_w_dir;
ppl_w_dir *ppl_w_opendir(const char *path);
struct ppl_w_dirent *ppl_w_readdir(ppl_w_dir *d);
int ppl_w_closedir(ppl_w_dir *d);

#undef stat
#undef lstat
#undef fstat
#undef open
#undef close
#undef read
#undef write
#undef fdopen
#define stat ppl_w_stat
#define lstat ppl_w_lstat
#define fstat ppl_w_fstat
#define open ppl_w_open
#define fopen ppl_w_fopen
#define fdopen _fdopen
#define close ppl_w_close
#define read ppl_w_read
#define write ppl_w_write
#define unlink ppl_w_unlink
#define rmdir ppl_w_rmdir
#define mkdir ppl_w_mkdir
#define rename ppl_w_rename
#define readlink ppl_w_readlink
#define getcwd ppl_w_getcwd
#define realpath ppl_w_realpath
#define chdir ppl_w_chdir
#define mkdtemp ppl_w_mkdtemp
#define pipe ppl_w_pipe
#define fcntl ppl_w_fcntl
#define dirent ppl_w_dirent
#define DIR ppl_w_dir
#define opendir ppl_w_opendir
#define readdir ppl_w_readdir
#define closedir ppl_w_closedir
#define fsync _commit
#define fchmod(fd, mode) ((void)(fd), (void)(mode), 0)
#define strdup _strdup
#define gmtime_r(t, tm) (gmtime_s(tm, t) == 0 ? (tm) : NULL)

#ifndef S_IFLNK
#define S_IFLNK 0120000
#endif
#ifndef S_IFSOCK
#define S_IFSOCK 0140000
#endif
#define S_ISLNK(m) (((m) & 0170000) == S_IFLNK)
#define S_ISSOCK(m) (((m) & 0170000) == S_IFSOCK)

/* Bits that open() of the C library does not have. */
#define O_CLOEXEC _O_NOINHERIT
#define O_NOFOLLOW 0x10000000
#define O_DIRECTORY 0x20000000
#define O_NONBLOCK 0x40000000

#define F_GETFD 1
#define F_SETFD 2
#define F_GETFL 3
#define F_SETFL 4
#define F_DUPFD_CLOEXEC 5
#define FD_CLOEXEC 1

/* ---- waiting for descriptors */

struct ppl_w_pollfd {
    int fd;
    short events, revents;
};
#define pollfd ppl_w_pollfd
typedef unsigned nfds_t;
int ppl_w_poll(struct pollfd *all, nfds_t n, int ms);
#define poll ppl_w_poll
#define POLLIN 1
#define POLLOUT 4
#define POLLERR 8
#define POLLHUP 16
#define POLLNVAL 32

/* Descriptors from here on are sockets. What ppl_win_net.c does with them
 * when a program has it: it is linked only for std.net. */
#define PPL_W_SOCKET 0x40000000
struct ppl_w_net {
    int (*shut)(int fd);
    int (*wait)(struct pollfd *all, unsigned n, int ms);
    ssize_t (*get)(int fd, void *to, size_t n, int flags);
    ssize_t (*put)(int fd, const void *from, size_t n, int flags);
};
extern struct ppl_w_net ppl_w_net;
/* strerror, which does not know the errors of sockets here. */
const char *ppl_w_strerror(int e);
#define strerror ppl_w_strerror
ssize_t ppl_w_pread(int fd, void *to, size_t n, int64_t at);
#define pread ppl_w_pread

/* ---- streams: the console takes and gives UTF-16, and what is echoed has
 * to show at once there */

size_t ppl_w_fread(void *to, size_t size, size_t n, FILE *f);
size_t ppl_w_fwrite(const void *from, size_t size, size_t n, FILE *f);
int ppl_w_getc(FILE *f);
int ppl_w_fflush(FILE *f);
/* How many bytes the stream holds read ahead. */
int64_t ppl_w_ahead(FILE *f);
#undef getc
#define fread ppl_w_fread
#define fwrite ppl_w_fwrite
#define getc ppl_w_getc
#define fflush ppl_w_fflush

/* ---- the program and others */

/* To be called first in main: streams without a change of line ends, UTF-8
 * in the console, and `full` for a stack that is used up. It may be called
 * again; NULL changes nothing. */
void ppl_w_start(void (*full)(void));
/* Room for `full` on the stack of a new thread. */
void ppl_w_thread_start(void);
/* The arguments as UTF-8. */
char **ppl_w_args(int *argc);
/* The environment as "NAME=value" in UTF-8, as it was when the program
 * started. */
char **ppl_w_environ(void);
const char *ppl_w_getenv(const char *name);
/* Whether the names of two entries are the same; the system does not look
 * at the case. */
bool ppl_w_same_name(const char *a, const char *b, size_t n);
/* The home folder and the one for temporary files, from malloc. */
char *ppl_w_folder(bool home);
/* 64 bits that cannot be guessed; false when the system gives none. */
bool ppl_w_random(void *to, size_t n);
/* The name of the computer's time zone in the zone database, or NULL and its
 * offset from UTC in seconds. */
const char *ppl_w_zone(int32_t *off);
/* The file of a zone in the database that the program holds, or NULL. */
const char *ppl_w_zone_data(const char *name, size_t *n);
#define getenv ppl_w_getenv

/* What ppl_w_spawn says when it gives -1. */
#define PPL_W_BAD_DIR 1     /* the folder; errno says why */
#define PPL_W_BAD_PROGRAM 2 /* the program; errno says why */
#define PPL_W_BAD_BATCH 3   /* an argument that a batch file would run */
/* Whether it has the console of this program: as a program in the background,
 * not at all, or as the one that the keys go to. */
enum { PPL_W_USUAL, PPL_W_ALONE, PPL_W_FRONT };
/* Starts a program; its process id. A descriptor below 0 is none. */
int ppl_w_spawn(char **argv, char **envp, const char *dir, int in, int out, int err, int with, int *what);
/* Lets go of the console window that was opened for this program alone, when
 * it turns out to have windows of its own. */
void ppl_w_drop_console(void);
/* The file of this program, with `/`. */
void ppl_w_program_path(char *to, size_t n);
int ppl_w_waitpid(int pid, int *status, int how);
int ppl_w_kill(int pid, int sig);
#define waitpid ppl_w_waitpid
#define kill ppl_w_kill
#define getpgid(pid) (pid)
#define WNOHANG 1
/* The status is the exit code. */
#define WIFEXITED(s) 1
#define WEXITSTATUS(s) (s)
#define WIFSIGNALED(s) 0
#define WTERMSIG(s) 0

#define SIGPIPE 13
#define SIGKILL 9
#define SIGSTOP 19
#define SIGCONT 18
#define SA_RESTART 0
typedef struct { int none; } ppl_w_sigset;
struct sigaction {
    void (*sa_handler)(int);
    int sa_flags;
    ppl_w_sigset sa_mask;
};
#define sigemptyset(s) ((void)(s))
/* SIGINT and SIGTERM: Ctrl+C, Ctrl+Break, and the end of the console. */
int ppl_w_sigaction(int sig, const struct sigaction *act, struct sigaction *old);
#define sigaction(sig, act, old) ppl_w_sigaction(sig, act, old)
/* Nothing sends SIGPIPE here; the program that would have ended by it does. */
#define raise(sig) _exit(128 + (sig))
#define signal(sig, how) ((void)(sig))

#endif
