/* What the command line needs from the system and `std` does not have; see
 * host_sys.c. */
#ifndef HOST_SYS_H
#define HOST_SYS_H
#include <stdint.h>

int32_t host_is_terminal(int32_t file);
/* The full path with links resolved, to free; NULL for no such file. */
void *host_real_path(const char *path);
/* The file of this program, or "" when the system does not say. */
const char *host_program(void);
int32_t host_make_private_dir(const char *path);
int32_t host_cores(void);
/* Whether this user may run the file. */
int32_t host_may_run(const char *path);
/* More room for the stack of the main thread. */
void host_grow_stack(int64_t to);

/* The signal that asked this program to stop, or 0. */
void host_watch_signals(void);
int32_t host_caught(void);

/* Files: whether `ms` milliseconds bring something to read, and whether a
 * write is taken now. */
int32_t host_can_read(int32_t file, int32_t ms);
int32_t host_can_write(int32_t file);
int64_t host_read(int32_t file, void *to, int64_t size);
/* As much as a pipe takes at once; -1 when it has no reader any more. */
int64_t host_write(int32_t file, const uint8_t *from, int64_t size);
void host_close(int32_t file);
void *host_room(int64_t size);
void host_free(void *p);

/* Programs. `args` holds each argument with a 0 after it, `length` bytes
 * together. A status is -1 for one that runs, -2 for one that is lost, and
 * else a wait status: the signal, plus 256 times the exit code. */
int32_t host_run(const uint8_t *args, int64_t length);
/* Turns this program into another one, whose file is open meanwhile, so it
 * may be removed. It returns when it cannot: 0 when nothing was changed. */
int32_t host_hold(const char *path);
void host_become(int32_t held, const uint8_t *args, int64_t length);
/* The process number, -1 when it may not be run, -2 when it cannot. */
int32_t host_start_group(const uint8_t *args, int64_t length, const char *dir, const char *out, const char *err);
int32_t host_ended(int32_t pid);
void host_stop(int32_t pid, int32_t group);
/* Starts a program with pipes: 0, or -1 and why in host_trouble. */
int32_t host_start_piped(const char *path, int32_t show_errors, int32_t *pid, int32_t *input, int32_t *output);
const char *host_trouble(void);

/* Who may use a file: 0 when it is not there, 1, or 2 for a link. */
int32_t host_access(const char *path, int32_t *mode, int32_t *owner, int32_t *group);
/* Gives a new file to those and writes it out; 0, or 1 for the owner and 2
 * for the rest that went wrong. */
int32_t host_finish(const char *path, int32_t mode, int32_t owner, int32_t group);
#endif
