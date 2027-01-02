/* The C side of std.ui (std.ui.platform): a window, its events and a
   pixel buffer that std.ui paints into with boxes and text. SDL3 gives the
   window and the events; the painting is done here, on the CPU, so it looks
   the same on every system.

   Coordinates are CSS pixels as doubles; a window on a screen with more
   pixels per point (HiDPI) has a scale, and the painter multiplies by it. */
#ifndef UI_SYS_H
#define UI_SYS_H

#include <stdint.h>

/* One event, as std.ui.platform's `raw_event` record. */
typedef struct ui_event {
    int32_t kind;    /* UI_EV_* */
    int32_t window;  /* the window's id, 0 for events of the program */
    int32_t button;  /* 0 left, 1 middle, 2 right, as in the DOM */
    int32_t mods;    /* UI_MOD_* */
    int32_t clicks;  /* 1 for a click, 2 for a double click */
    int32_t repeat;  /* 1 when a held key repeats */
    double x, y;     /* the pointer, in CSS pixels */
    double dx, dy;   /* wheel steps */
    int32_t width, height; /* new size, in CSS pixels */
    int32_t code;    /* a file dialog's request number */
} ui_event;

enum {
    UI_EV_NONE = 0,
    UI_EV_QUIT = 1,
    UI_EV_CLOSE = 2,
    UI_EV_RESIZE = 3,
    UI_EV_EXPOSE = 4,
    UI_EV_MOUSE_MOVE = 5,
    UI_EV_MOUSE_DOWN = 6,
    UI_EV_MOUSE_UP = 7,
    UI_EV_WHEEL = 8,
    UI_EV_KEY_DOWN = 9,
    UI_EV_KEY_UP = 10,
    UI_EV_TEXT = 11,
    UI_EV_FOCUS_IN = 12,
    UI_EV_FOCUS_OUT = 13,
    UI_EV_MOUSE_LEAVE = 14,
    UI_EV_WAKE = 15,
    UI_EV_DIALOG = 16,
    UI_EV_READY = 17    /* a peer has something to read, or ended: `code` */
};

enum { UI_MOD_SHIFT = 1, UI_MOD_CTRL = 2, UI_MOD_ALT = 4, UI_MOD_META = 8 };

/* How a box is painted, as std.ui.platform's `box_paint` record. Colors are
   0xAARRGGBB, not premultiplied. Sides and corners go top, right, bottom,
   left and top-left, top-right, bottom-right, bottom-left, as in CSS. */
typedef struct ui_box_paint {
    double x, y, w, h;
    double radius[4];
    double border[4];
    uint32_t border_color[4];
    uint32_t top;     /* the background at the top */
    uint32_t bottom;  /* and at the bottom; the same for a plain color */
    uint32_t shadow_color;
    double shadow_x, shadow_y, shadow_blur, shadow_spread;
    double alpha;     /* opacity, 0 to 1 */
} ui_box_paint;

/* Names the program to the system, as "org.example.contacts"; before
   ui_init. */
void ui_set_app_id(const char *id);
/* The folder that the program is in, with a separator at its end. */
const char *ui_base_path(void);
/* Opens an address in the program that the system has for it; 0 when that
   failed. */
int32_t ui_open_url(const char *url);
/* 1 when SDL could start, else 0 and ui_error() says why. */
/* Which screens the program was built for: 1 windows, 2 a terminal, 3 both. */
int32_t ui_screens(void);
/* 1 for `-desktop`, 2 for `-terminal`, 0 for neither. */
int32_t ui_screen_asked(void);
void ui_set_cells(int32_t on);
int32_t ui_in_cells(void);
int ui_init(void);
const char *ui_error(void);
void ui_quit(void);

void *ui_window_open(const char *title, int32_t width, int32_t height, int32_t resizable);
/* In a docked program, which has none. */
void *ui_no_window(void);
void ui_window_close(void *w);
int32_t ui_window_id(void *w);
void ui_window_set_title(void *w, const char *title);
void ui_window_size(void *w, int32_t *width, int32_t *height);
void ui_window_set_size(void *w, int32_t width, int32_t height);
void ui_window_set_min_size(void *w, int32_t width, int32_t height);
int32_t ui_window_is_maximized(void *w);
int32_t ui_window_is_unseen(void *w);
void ui_window_maximize(void *w);
/* The room on the screen that the window is on, without taskbars; 0 and 0 when
   the system does not say. */
void ui_window_room(void *w, int32_t *width, int32_t *height);
double ui_window_scale(void *w);
void ui_window_show(void *w);

/* Waits up to `timeout_ms` (-1: for ever) for an event; 1 when it filled
   `e`. The text of a text or key event is in ui_event_text(), and the key's
   name, as the DOM's KeyboardEvent.key, in ui_event_key(). */
int32_t ui_next_event(int32_t timeout_ms, ui_event *e);
const char *ui_event_text(void);
const char *ui_event_key(void);
/* A docked program (std.ui.dock). The program that shows it starts it with
   `ui_peer_start` and talks to it over its standard input and output; in the
   docked program `ui_dock` gives the other end and turns the events on
   without any window. Both ends are a number from 1 on, 0 when it failed,
   and carry bytes: two threads read and write, so neither program waits for
   the other. UI_EV_READY says that there is something to read. */
/* `dock` is for PPL_UI_DOCK; "" for a program that is not docked (std.ui.task),
   and with 1 in `errors` what that writes to standard error comes too. With 2
   it is in a session of its own, without a terminal, and ends with all that it
   started. */
int32_t ui_peer_start(const uint8_t *args, int64_t length, const char *dock, int32_t errors);
/* The folder that the next one starts in, on Windows alone; "" for this
   program's. */
void ui_peer_folder(const char *dir);
/* What the next one that starts has in its environment beside what this
   program has: `A=1` and a 0 byte, for each. */
void ui_peer_env(const uint8_t *text, int64_t length);
int32_t ui_dock(void);
/* The number of the other end in a docked program, else 0. */
int32_t ui_docked(void);
/* In a docked program: asks the other end for the text of its clipboard and
   waits for it, a second at most; the text as it was sent. */
const char *ui_dock_paste(void);
/* The value of PPL_UI_DOCK as the program started, or "". */
const char *ui_dock_asked(void);
/* What came since the last call, for `ui_peer_taken` to free. */
void *ui_peer_take(int32_t peer, int64_t *length);
void ui_peer_taken(void *p);
/* 0 when the other end is gone, or takes nothing any more. */
int32_t ui_peer_send(int32_t peer, const uint8_t *data, int64_t length);
/* 0 while the other end is there, else 1 and the exit code. */
int32_t ui_peer_ended(int32_t peer, int32_t *code);
/* Ends it (`force`: at once) and forgets it. */
void ui_peer_stop(int32_t peer, int32_t force);

/* Waits on a thread of its own until the descriptor `fd` can be read, and
   then sends UI_EV_READY with the number that this gives (0: it cannot). It
   waits again after `ui_watch_again`. The descriptor is not read here, and
   may be closed before `ui_watch_stop`. */
int32_t ui_watch_start(int32_t fd);
/* The same for what changes in a folder; 0 where the system does not tell. */
int32_t ui_watch_folder(const char *dir);
void ui_watch_again(int32_t watch);
void ui_watch_stop(int32_t watch);

/* Wakes ui_next_event from another thread. */
void ui_wake(void);
void ui_tell(int32_t code);
int32_t ui_flag_new(void);
void ui_flag_raise(int32_t flag);
int32_t ui_flag_is_up(int32_t flag);
void ui_flag_free(int32_t flag);
uint64_t ui_ticks_ms(void);
/* Another number at each call. */
int32_t ui_new_id(void);

/* How the edges of text are smoothed: with colors on a screen whose pixels
   are stripes side by side, red first or blue first, or with greys. AUTO,
   which a window starts with, is RGB below 1.5 pixels for each CSS pixel
   and grey from there. It is used from the next frame on. */
enum { UI_SMOOTH_AUTO = 0, UI_SMOOTH_GREY = 1, UI_SMOOTH_RGB = 2, UI_SMOOTH_BGR = 3 };
void ui_window_set_smoothing(void *w, int32_t smoothing);

/* Painting: between begin and end, into the window's buffer; end shows it. */
int32_t ui_frame_begin(void *w, uint32_t background, double x, double y, double width, double height);
int32_t ui_frame_shift(void *w, double x, double y, double width, double height, double dx, double dy);
void ui_frame_end(void *w);
void *ui_canvas_open(int32_t pw, int32_t ph, double scale);
void *ui_canvas_read(void *w);
void *ui_canvas_part(void *w, int32_t x, int32_t y, int32_t width, int32_t height);
void ui_canvas_close(void *w);
void ui_clip_push(void *w, double x, double y, double width, double height);
void ui_clip_pop(void *w);
void ui_box(void *w, const ui_box_paint *b);
void ui_line(void *w, double x1, double y1, double x2, double y2, double width, uint32_t color);
/* Shapes, groups and letters by their outlines; ui_shapes.h says what the
   texts are. */
void ui_shape(void *w, const char *what, double alpha);
void ui_group_push(void *w, const char *how);
void ui_group_pop(void *w);
int32_t ui_group_keep(void *w, const char *how, int32_t key);
void ui_letters(void *w, int32_t font, double size, double x, double baseline, const char *text, const char *how, double alpha);
/* A picture in a rectangle in CSS pixels, for a group. */
void ui_picture_in(void *w, const void *px, int32_t pw, int32_t ph, double x, double y, double width, double height, double alpha, int32_t nearest);
/* How many pixels a CSS pixel has now. */
double ui_zoom(void *w);
/* Writes what was painted last to a BMP file; 1 when it could. */
int32_t ui_save_bmp(void *w, const char *path);

/* Fonts: 0 is the built-in regular face, 1 the bold one and 2 the
   monospace one; a file loads as a new number, or -1. */
int32_t ui_font_with(int32_t font, const char *features);
int32_t ui_font_ranged(int32_t font, const char *ranges);
int32_t ui_font_chain(int32_t font, const char *then);
int32_t ui_font_vary(int32_t font, const char *where);
double ui_ink_below(int32_t font, double size, const char *text);
int32_t ui_font_painted(int32_t font, const char *how);
int32_t ui_font_measured(int32_t font, const char *how);
const char *ui_font_axes(int32_t font);
const char *ui_font_names(const char *start);
void ui_font_forget(const char *start);
int32_t ui_font_told(int32_t font);
void ui_font_last(int32_t font);
int32_t ui_font_covers(int32_t font, uint32_t cp);
int32_t ui_font_has(int32_t font, const char *tag);
int32_t ui_font_load(const char *path);
int32_t ui_font_name(const char *key, int32_t font);
int32_t ui_font_named(const char *key);
int32_t ui_font_about(const char *path);
const char *ui_font_family(void);
/* The pixels of the screen for each CSS pixel that the functions below
   measure for: each character is a whole number of them wide. ui_text uses
   its window's own scale. */
void ui_set_text_scale(double scale);
void ui_font_metrics(int32_t font, double size, double *ascent, double *descent, double *gap);
double ui_font_length(int32_t font, double size, int32_t which);
double ui_text_width(int32_t font, double size, const char *text);
/* Where letters reach into a band from y0 to y1 below the baseline: pairs of
   where that begins and ends, from the start of the text. */
int32_t ui_ink_gaps(int32_t font, double size, const char *text, double y0, double y1);
double ui_ink_gap(int32_t i);
/* The width of the first `chars` characters. */
double ui_text_prefix(int32_t font, double size, const char *text, int32_t chars);
/* The character boundary nearest `x`, counted in characters. */
int32_t ui_text_hit(int32_t font, double size, const char *text, double x);
void ui_text(void *w, int32_t font, double size, double x, double baseline, const char *text, uint32_t color);

/* Pictures. ui_picture_decode reads the bytes of a PNG, JPEG or ICO file
   and gives how many pictures it has: 0 when it cannot be read, and then
   ui_picture_error() says why. The pixels are red, green, blue and alpha
   bytes, the colors multiplied by the alpha. They, and those of
   ui_picture_scale, are valid until the next of these calls or
   ui_picture_done. */
#define UI_PICTURE_SIDE 16384
#define UI_PICTURE_MOST 100e6
int32_t ui_picture_decode(const void *data, int64_t length);
const char *ui_picture_error(void);
void *ui_picture_frame(int32_t i, int32_t *width, int32_t *height);
void *ui_picture_scale(const void *px, int32_t w, int32_t h, int32_t to_w, int32_t to_h);
int32_t ui_picture_held(const void *data, int64_t length);
void *ui_picture_turn(const void *px, int32_t w, int32_t h, int32_t held);
void ui_picture_done(void);
/* Paints a picture at (x, y), in pixels of the window and not scaled. */
void ui_picture(void *w, const void *px, int32_t width, int32_t height, int32_t x, int32_t y, double alpha);

/* The icon of windows: a clear, then each size it has, the usual one
   first, then ui_window_set_icon for each window; 0 when it could not. */
void ui_icon_clear(void);
void ui_icon_add(const void *px, int32_t w, int32_t h);
int32_t ui_window_set_icon(void *w);

/* Shows the system's dialog to open files (`mode` 0, `many` for several),
   save one (1) or open a folder (2), for request number `code`. It does
   not wait: a UI_EV_DIALOG event with that code comes later, with the
   chosen paths in ui_event_text(), one per line, "" when none was chosen.
   `filters` holds "name|pattern" lines, a pattern being extensions joined
   with `;` ("zip;tar"), or "*". */
void ui_file_dialog(void *w, int32_t mode, int32_t code, const char *filters, const char *start, int32_t many);

const char *ui_clipboard_get(void);
void ui_clipboard_set(const char *text);
/* 0 arrow, 1 text, 2 pointer (hand), 3 not allowed, 4 wait, 5 move,
   6 ew-resize, 7 ns-resize; -1 for none. */
void ui_set_cursor(int32_t kind);
/* A picture as the pointer, with the place of the mouse in it. `id` is above
   100 and tells it from others, so that it is made once. */
void ui_set_cursor_picture(int32_t id, const void *px, int32_t w, int32_t h, int32_t x, int32_t y);

#endif
