/* The C side of std.terminal: everything that asks the system for something
   is here, so a new system means changes in this one file. It is POSIX, the
   same on Linux, the BSDs and macOS, and terminal_win.h for Windows. One terminal for each program. */
#ifndef TERMINAL_SYS_H
#define TERMINAL_SYS_H

#include <stdint.h>

/* Takes the terminal of the program: raw keys, and `enter`, the codes that
   prepare it. `leave` is written when it is given back, however the program
   ends but by SIGKILL. Until then what is written to standard output and
   standard error is held, and shown after `leave`. 0, or the errno; -1 for
   no terminal and -2 for one that is taken already. */
int32_t terminal_open(const uint8_t *enter, int64_t enter_n, const uint8_t *leave, int64_t leave_n);
void terminal_close(void);

/* Descriptors to wait on: the terminal's, and one that has something to read
   when the size changed, the program went on after a stop, or `terminal_wake`
   was called. */
int32_t terminal_fd(void);
int32_t terminal_news_fd(void);
/* What came to the second one, as bits: 1 size, 2 went on, 4 woken. */
int32_t terminal_news(void);
void terminal_wake(void);

/* 1 with the size, 0 when the system does not know it. */
int32_t terminal_size(int32_t *width, int32_t *height);

/* Reads without waiting: how much came, which is at `terminal_data` until the
   next call; 0 for nothing now, and -1 when the terminal is gone. */
int64_t terminal_read(void);
void *terminal_data(void);
/* How many bytes were written, without waiting, or -1 when it is gone. */
int64_t terminal_write(const uint8_t *from, int64_t n);

/* Gives the terminal back and stops the program, as Ctrl+Z does in a shell;
   it returns when the program goes on, with the terminal taken again. */
void terminal_stop(void);

/* Gives the terminal to another program until that ends, and takes it again.
   `args` holds each argument with a 0 after it. The exit code, 128 and more
   for a signal, or the errno below 0 when it could not start. On Windows it runs in `dir`,
   when that is not "". */
int32_t terminal_run(const uint8_t *args, int64_t length, const char *dir);

/* Puts a text on the clipboard of the system; 0 where the terminal has to do
   that. */
int32_t terminal_copy(const char *text);

/* How many characters the font of the console of Linux has, which are at
   `terminal_data`, each as two bytes, the higher one first; 0 for a terminal
   that does not say. */
int64_t terminal_signs(void);

/* When set, it is called in the handler of a signal that ends the program. */
extern void (*volatile terminal_at_death)(void);

#endif
