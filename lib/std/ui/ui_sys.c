/* The C side of std.ui; ui_sys.h says what each function does. */
#include "ui_sys.h"

/* Where the program shows itself, from `screen` in project.ini: 1 in windows,
   2 in a terminal, 3 in either. */
#ifndef PPL_SCREEN
#define PPL_SCREEN 1
#endif
#define UI_WINDOWS (PPL_SCREEN != 2)

#include <errno.h>
#include <limits.h>
#include <math.h>
#include <pthread.h>
#include <signal.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#ifdef _WIN32
/* What of POSIX is used here, over the Windows API. */
#include "ppl_win.h"
#else
#include <dlfcn.h>
#include <fcntl.h>
#include <poll.h>
#include <spawn.h>
#include <sys/wait.h>
#ifdef __linux__
#include <sys/inotify.h>
#endif
#include <unistd.h>
#endif
#ifdef __APPLE__
#include <mach-o/dyld.h>
#endif

#include "ui_sdl.h"

#if UI_WINDOWS
#define STB_TRUETYPE_IMPLEMENTATION
#define STBTT_STATIC
#include "stb_truetype.h"
#include "ui_fonts.h"
#endif

#define STB_IMAGE_IMPLEMENTATION
#define STB_IMAGE_STATIC
#define STBI_ONLY_PNG
#define STBI_ONLY_JPEG
#define STBI_NO_STDIO
#define STBI_NO_THREAD_LOCALS
#include "stb_image.h"

/* ---- windows ------------------------------------------------------------ */

#define UI_CLIPS 64
#define UI_PARTS 16

typedef struct { int x0, y0, x1, y1; } ui_rect;

/* How many layers a window keeps at most, and how many pixels they have in all. */
#define UI_KEPT 4
#define UI_KEPT_PIXELS (4 << 20)

typedef struct ui_win {
    SDL_Window *win;
    SDL_Surface *surf; /* wraps px */
    uint32_t *px;
    int pw, ph;
    double scale;
    int smoothing; /* UI_SMOOTH_* */
    ui_rect clip[UI_CLIPS];
    int nclip;
    SDL_Surface *shown_on; /* what the last frame went to */
    uint32_t background;
    ui_rect parts[UI_PARTS]; /* what this frame painted */
    int nparts;
    struct ui_win *next; /* of open_windows */
    /* From CSS pixels to those of the frame, which `scale` says too unless it
       is `turned`; `zoomed` in a group with a scale of its own. */
    double m[6];
    bool turned, zoomed;
    struct ui_group *group; /* see ui_shapes.h */
    /* The layers of groups that are painted again and again while they fade; one
       that a frame did not need is gone after it. */
    struct ui_kept {
        int32_t key;
        uint32_t *px;
        int w, h, ox, oy;
        double m[6];
        bool used;
    } kept[UI_KEPT];
    int32_t keep; /* the key of the group that begins now, or 0 */
    int down;     /* how much further down in the strips `px` begins, see ui_jobs.h */
} ui_win;

static void kept_drop(ui_win *w, bool all);

/* Whether what is painted goes to a layer, which can be seen through. */
static bool ui_layered;

static char ui_err[512];
static char ui_app_id[256];
/* Whether SDL has started, and its events are the ones to wait for. Read by
   other threads too. */
static bool sdl_on;
/* The first of three kinds of events of our own. */
static uint32_t ui_own_type;

int32_t ui_screens(void) { return PPL_SCREEN; }

/* What the user asked for on the command line (lib/runtime/ppl_std.c). */
int32_t ui_screen_asked(void) {
#if PPL_SCREEN == 3
    extern int ppl_screen_asked;
    return ppl_screen_asked;
#else
    return 0;
#endif
}

void ui_set_app_id(const char *id) { snprintf(ui_app_id, sizeof ui_app_id, "%s", id); }

/* Whether text is measured in cells of a terminal. */
static int32_t cells_on;
void ui_set_cells(int32_t on) { __atomic_store_n(&cells_on, on, __ATOMIC_RELAXED); }
int32_t ui_in_cells(void) { return __atomic_load_n(&cells_on, __ATOMIC_RELAXED); }

/* ---- what waits ----------------------------------------------------------- */

/* Events that other threads send. Before SDL has started, in a terminal and in
   a docked program they wait here, and else among SDL's. */
typedef struct {
    int32_t kind, code;
    char *text;
} ui_note;

static pthread_mutex_t notes_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t notes_came = PTHREAD_COND_INITIALIZER;
static ui_note *notes;
static size_t notes_n, notes_cap;

static char ev_text[256];
static char ev_key[64];
/* The text of a dialog event, which may be long. */
static char *ev_long;

static bool sdl_post(ui_note n) {
#if UI_WINDOWS
    SDL_Event e;
    memset(&e, 0, sizeof e);
    e.type = ui_own_type + (uint32_t)(n.kind - UI_EV_WAKE);
    e.user.code = n.code;
    e.user.data1 = n.text;
    return SDL_PushEvent(&e);
#else
    (void)n;
    return false;
#endif
}

/* `text` is given away. False when the event could not be kept. */
static bool post(int32_t kind, int32_t code, char *text) {
    ui_note n = {kind, code, text};
    pthread_mutex_lock(&notes_lock);
    if (sdl_on) {
        pthread_mutex_unlock(&notes_lock);
        if (sdl_post(n)) return true;
        free(text);
        return false;
    }
    if (notes_n == notes_cap) {
        size_t to = notes_cap ? notes_cap * 2 : 16;
        ui_note *more = realloc(notes, to * sizeof *more);
        if (!more) {
            pthread_mutex_unlock(&notes_lock);
            free(text);
            return false;
        }
        notes = more;
        notes_cap = to;
    }
    notes[notes_n++] = n;
    pthread_cond_signal(&notes_came);
    pthread_mutex_unlock(&notes_lock);
    return true;
}

/* When the wake event that waits for `next` was sent, in milliseconds since
   the start and one more, so never 0; 0 while none waits. A program that is
   woken for each picture of a camera, thirty times a second, had as many
   frames waiting as it was behind, and came to answer a click after 15
   seconds on a slow machine. Now all the calls until `next` gives the event
   are that one event. */
static uint64_t wake_sent;

/* `next` gives a wake event now: a call from here on is another one. */
static void wake_taken(void) { __atomic_store_n(&wake_sent, 0, __ATOMIC_SEQ_CST); }

static void wait_until(pthread_cond_t *c, pthread_mutex_t *m, uint64_t ms) {
    struct timespec t;
    clock_gettime(CLOCK_REALTIME, &t);
    uint64_t ns = (uint64_t)t.tv_nsec + ms % 1000 * 1000000;
    t.tv_sec += (time_t)(ms / 1000 + ns / 1000000000);
    t.tv_nsec = (long)(ns % 1000000000);
    pthread_cond_timedwait(c, m, &t);
}

uint64_t ui_ticks_ms(void) {
    static uint64_t first;
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    uint64_t now = (uint64_t)t.tv_sec * 1000 + (uint64_t)t.tv_nsec / 1000000;
    uint64_t none = 0;
    __atomic_compare_exchange_n(&first, &none, now, false, __ATOMIC_RELAXED, __ATOMIC_RELAXED);
    return now - __atomic_load_n(&first, __ATOMIC_RELAXED);
}

/* ---- SDL ------------------------------------------------------------------ */

#if UI_WINDOWS
#if defined(UI_SDL_INSIDE) && !defined(_WIN32)
/* SDL3 and X11 look for more libraries while they run. A program without shared
   libraries cannot open those: with another glibc than its own it would crash.
   tools/linux_sdl.sh has them call these, and they go on without. */
void *ui_no_dlopen(const char *file, int mode) {
    (void)file;
    (void)mode;
    return NULL;
}
void *ui_no_dlsym(void *restrict lib, const char *restrict name) {
    (void)lib;
    (void)name;
    return NULL;
}
int ui_no_dlclose(void *lib) {
    (void)lib;
    return -1;
}
char *ui_no_dlerror(void) { return "a static program opens no shared library"; }
#endif
#if defined(_WIN32) || defined(UI_SDL_INSIDE)
static bool ui_sdl_load(char *why, size_t why_n) {
    (void)why;
    (void)why_n;
    return true;
}
#else
static bool ui_sdl_load(char *why, size_t why_n) {
    static bool done;
    if (done) return true;
    static const char *const NAMES[] = {
#ifdef __APPLE__
        "libSDL3.0.dylib", "@executable_path/../Frameworks/libSDL3.0.dylib", "/opt/homebrew/lib/libSDL3.0.dylib", "/usr/local/lib/libSDL3.0.dylib",
#else
        "libSDL3.so.0", "/usr/local/lib/libSDL3.so.0", "libSDL3.so",
#endif
    };
    void *lib = NULL;
    for (size_t i = 0; !lib && i < sizeof NAMES / sizeof NAMES[0]; i++) lib = dlopen(NAMES[i], RTLD_NOW | RTLD_LOCAL);
#define UI_SYMBOL(n) dlsym(lib, n)
    if (!lib) {
        snprintf(why, why_n, "SDL3 is not installed, which windows need");
        return false;
    }
    bool all = true;
#define UI_SDL_FIND(gives, name, takes) { void *at = UI_SYMBOL(#name); memcpy(&ui_sdl.p_##name, &at, sizeof at); all = all && at; }
    UI_SDL_FUNCTIONS(UI_SDL_FIND)
    if (!all) {
        snprintf(why, why_n, "the SDL3 that is installed is too old");
        return false;
    }
    done = true;
    return true;
}
#endif

/* How many of SDL's units a CSS pixel has. On Windows SDL counts windows and
   the mouse in the screen's own pixels, and elsewhere as we do. */
static double units(SDL_Window *w) {
#ifdef _WIN32
    double s = w ? SDL_GetWindowDisplayScale(w) : 1;
    return s > 0 ? s : 1;
#else
    (void)w;
    return 1;
#endif
}
#endif

/* The program that this is, for the folder that it is in. */
const char *ui_base_path(void) {
    static char path[4096];
#if defined(_WIN32)
    ppl_w_program_path(path, sizeof path);
#elif defined(__APPLE__)
    uint32_t size = sizeof path;
    if (_NSGetExecutablePath(path, &size) != 0) path[0] = 0;
#else
    static const char *const LINKS[] = {"/proc/self/exe", "/proc/curproc/file", "/proc/curproc/exe"};
    ssize_t n = -1;
    for (int i = 0; n <= 0 && i < 3; i++) n = readlink(LINKS[i], path, sizeof path - 1);
    path[n > 0 ? n : 0] = 0;
#endif
#if UI_WINDOWS
    if (!path[0] && ui_sdl_load(path, 1)) {
        const char *p = SDL_GetBasePath();
        snprintf(path, sizeof path, "%s", p ? p : "");
    }
#endif
    char *end = strrchr(path, '/');
    if (end) end[1] = 0;
    return path;
}

/* Starts a program that nobody waits for. */
static bool run_alone(const char *const *args) {
#ifdef _WIN32
    int what;
    return ppl_w_spawn((char **)args, ppl_w_environ(), NULL, -1, -1, -1, PPL_W_ALONE, &what) > 0;
#else
    extern char **environ;
    /* The one between ends at once, so that this program has no child to
       wait for. */
    const char *all[8] = {"sh", "-c", "\"$@\" >/dev/null 2>&1 </dev/null & exit 0", "sh"};
    int n = 4;
    for (int i = 0; args[i] && n < 7; i++) all[n++] = args[i];
    all[n] = NULL;
    pid_t pid;
    if (posix_spawnp(&pid, "sh", NULL, NULL, (char *const *)all, environ) != 0) return false;
    int status = 0;
    while (waitpid(pid, &status, 0) < 0 && errno == EINTR) {
    }
    return WIFEXITED(status) && WEXITSTATUS(status) == 0;
#endif
}

int32_t ui_open_url(const char *url) {
#if UI_WINDOWS
    if (sdl_on) return SDL_OpenURL(url);
#endif
#ifdef _WIN32
    return run_alone((const char *const[]){"rundll32.exe", "url.dll,FileProtocolHandler", url, NULL});
#elif defined(__APPLE__)
    return run_alone((const char *const[]){"open", url, NULL});
#else
    const char *x = getenv("DISPLAY"), *w = getenv("WAYLAND_DISPLAY");
    if (!(x && *x) && !(w && *w)) return 0;
    return run_alone((const char *const[]){"xdg-open", url, NULL});
#endif
}

const char *ui_error(void) {
#if UI_WINDOWS
    const char *e = sdl_on ? SDL_GetError() : NULL;
    if (e && *e) snprintf(ui_err, sizeof ui_err, "%s", e);
#endif
    return ui_err;
}

static void peers_end(void);
static void watches_end(void);

void ui_quit(void) {
    ui_icon_clear();
    watches_end();
    peers_end();
#if UI_WINDOWS
    pthread_mutex_lock(&notes_lock);
    bool was = sdl_on;
    sdl_on = false;
    pthread_mutex_unlock(&notes_lock);
    if (was) SDL_Quit();
    /* One that waited there is gone with it. */
    wake_taken();
#endif
}

void *ui_no_window(void) { return NULL; }

#if UI_WINDOWS
#ifdef _WIN32
static ui_win *open_windows;

/* While the user drags the edge of a window, Windows keeps the program inside
   the wait for events until the button is up. SDL tells here meanwhile that
   the window needs its picture, which is the last one then, on its color. */
static bool SDLCALL while_dragged(void *none, SDL_Event *e) {
    (void)none;
    if (e->type != SDL_EVENT_WINDOW_EXPOSED) return true;
    ui_win *w = open_windows;
    while (w && SDL_GetWindowID(w->win) != e->window.windowID) w = w->next;
    if (!w || !w->surf) return true;
    SDL_Surface *to = SDL_GetWindowSurface(w->win);
    if (!to || (to->w == w->pw && to->h == w->ph)) return true;
    uint32_t c = w->background;
    SDL_ClearSurface(to, (float)((c >> 16 & 255) / 255.0), (float)((c >> 8 & 255) / 255.0), (float)((c & 255) / 255.0), 1);
    SDL_BlitSurface(w->surf, NULL, to, NULL);
    SDL_UpdateWindowSurface(w->win);
    return true;
}
#endif

#if !defined(_WIN32) && !defined(__APPLE__)
static bool is_set(const char *name) {
    const char *v = getenv(name);
    return v && *v;
}
#endif

int ui_init(void) {
    if (sdl_on) return 1;
    if (!ui_sdl_load(ui_err, sizeof ui_err)) return 0;
    SDL_SetHint(SDL_HINT_APP_NAME, "PPL");
    if (ui_app_id[0]) SDL_SetAppMetadataProperty(SDL_PROP_APP_METADATA_IDENTIFIER_STRING, ui_app_id);
#if !defined(_WIN32) && !defined(__APPLE__)
    /* SDL asks for Wayland first, whose library writes to standard error when
       there is no XDG_RUNTIME_DIR, where its socket would be. */
    if (!is_set("XDG_RUNTIME_DIR") && !is_set("WAYLAND_DISPLAY") && !is_set("SDL_VIDEODRIVER")) {
        SDL_SetHintWithPriority(SDL_HINT_VIDEO_DRIVER, "x11,kmsdrm", SDL_HINT_DEFAULT);
    }
#endif
    if (!SDL_Init(SDL_INIT_VIDEO)) {
        snprintf(ui_err, sizeof ui_err, "%s", SDL_GetError());
        return 0;
    }
    /* The pixels are made here, so X11 takes them as they are, and only the
       part that changed. Over OpenGL, SDL's own choice, each frame would
       copy the whole window. Wayland knows no other way. */
    const char *driver = SDL_GetCurrentVideoDriver();
    if (driver && strcmp(driver, "x11") == 0) {
        SDL_SetHintWithPriority(SDL_HINT_FRAMEBUFFER_ACCELERATION, "0", SDL_HINT_DEFAULT);
    }
#ifdef _WIN32
    ppl_w_drop_console();
    SDL_AddEventWatch(while_dragged, NULL);
#endif
    ui_own_type = SDL_RegisterEvents(3);
    pthread_mutex_lock(&notes_lock);
    sdl_on = true;
    for (size_t i = 0; i < notes_n; i++) {
        if (!sdl_post(notes[i])) free(notes[i].text);
    }
    notes_n = 0;
    pthread_mutex_unlock(&notes_lock);
    return 1;
}

static void set_title(SDL_Window *w, const char *t);

void *ui_window_open(const char *title, int32_t width, int32_t height, int32_t resizable) {
    SDL_WindowFlags flags = SDL_WINDOW_HIGH_PIXEL_DENSITY | SDL_WINDOW_HIDDEN;
    if (resizable) {
        flags |= SDL_WINDOW_RESIZABLE;
    }
    SDL_Window *sw = SDL_CreateWindow(title, width, height, flags);
    if (!sw) {
        return NULL;
    }
    double u = units(sw);
    if (u != 1) {
        SDL_SetWindowSize(sw, (int)lround(width * u), (int)lround(height * u));
        SDL_SetWindowPosition(sw, (int)SDL_WINDOWPOS_CENTERED, (int)SDL_WINDOWPOS_CENTERED);
    }
    ui_win *w = calloc(1, sizeof *w);
    w->win = sw;
    w->scale = 1;
#ifdef UI_SDL_INSIDE
    set_title(sw, title);
#endif
#ifdef _WIN32
    w->next = open_windows;
    open_windows = w;
#endif
    SDL_StartTextInput(sw);
    return w;
}

void ui_window_close(void *p) {
    ui_win *w = p;
    if (!w) {
        return;
    }
    /* Hidden first, while its last frame is still there: destroying a
       shown window frees its pixels while the compositor may still show
       them, which flickers. */
#ifdef _WIN32
    for (ui_win **at = &open_windows; *at; at = &(*at)->next) {
        if (*at == w) {
            *at = w->next;
            break;
        }
    }
#endif
    SDL_HideWindow(w->win);
    SDL_SyncWindow(w->win);
    SDL_DestroyWindow(w->win);
    if (w->surf) {
        SDL_DestroySurface(w->surf);
    }
    kept_drop(w, true);
    free(w->px);
    free(w);
}

int32_t ui_window_id(void *p) { return (int32_t)SDL_GetWindowID(((ui_win *)p)->win); }
#if defined(UI_SDL_INSIDE) && !defined(_WIN32)
/* SDL gives a window no title where X11 has no files for the language, as in an
   empty container. Those of X11 and SDL are in the program, so that needs no
   header. */
unsigned long XInternAtom(void *display, const char *name, int only);
int XChangeProperty(void *display, unsigned long w, unsigned long name, unsigned long type, int bits, int mode, const unsigned char *data, int n);
int XFlush(void *display);
uint32_t SDL_GetWindowProperties(SDL_Window *w);
void *SDL_GetPointerProperty(uint32_t all, const char *name, void *otherwise);
int64_t SDL_GetNumberProperty(uint32_t all, const char *name, int64_t otherwise);

static void set_title(SDL_Window *w, const char *t) {
    SDL_SetWindowTitle(w, t);
    uint32_t all = SDL_GetWindowProperties(w);
    void *display = SDL_GetPointerProperty(all, "SDL.window.x11.display", NULL);
    unsigned long id = (unsigned long)SDL_GetNumberProperty(all, "SDL.window.x11.window", 0);
    if (!display || !id) return;
    unsigned long text = XInternAtom(display, "UTF8_STRING", 0);
    XChangeProperty(display, id, XInternAtom(display, "_NET_WM_NAME", 0), text, 8, 0, (const unsigned char *)t, (int)strlen(t));
    XFlush(display);
}
#else
static void set_title(SDL_Window *w, const char *t) { SDL_SetWindowTitle(w, t); }
#endif
void ui_window_set_title(void *p, const char *t) { set_title(((ui_win *)p)->win, t); }
void ui_window_show(void *p) { SDL_ShowWindow(((ui_win *)p)->win); }

void ui_window_size(void *p, int32_t *width, int32_t *height) {
    int a = 0, b = 0;
    SDL_Window *w = ((ui_win *)p)->win;
    SDL_GetWindowSize(w, &a, &b);
    *width = (int32_t)lround(a / units(w));
    *height = (int32_t)lround(b / units(w));
}

void ui_window_set_size(void *p, int32_t width, int32_t height) {
    double u = units(((ui_win *)p)->win);
    SDL_SetWindowSize(((ui_win *)p)->win, (int)lround(width * u), (int)lround(height * u));
}

void ui_window_set_min_size(void *p, int32_t width, int32_t height) {
    double u = units(((ui_win *)p)->win);
    SDL_SetWindowMinimumSize(((ui_win *)p)->win, (int)lround(width * u), (int)lround(height * u));
}

int32_t ui_window_is_maximized(void *p) { return (SDL_GetWindowFlags(((ui_win *)p)->win) & SDL_WINDOW_MAXIMIZED) != 0; }
/* Whether nobody can see it: it is minimized, or the desktop says that it is
   behind others. */
int32_t ui_window_is_unseen(void *p) { return (SDL_GetWindowFlags(((ui_win *)p)->win) & (SDL_WINDOW_MINIMIZED | SDL_WINDOW_OCCLUDED)) != 0; }
void ui_window_maximize(void *p) { SDL_MaximizeWindow(((ui_win *)p)->win); }

void ui_window_room(void *p, int32_t *width, int32_t *height) {
    SDL_Window *w = ((ui_win *)p)->win;
    SDL_Rect r = { 0, 0, 0, 0 };
    if (!SDL_GetDisplayUsableBounds(SDL_GetDisplayForWindow(w), &r)) r.w = r.h = 0;
    *width = (int32_t)(r.w / units(w));
    *height = (int32_t)(r.h / units(w));
}

double ui_window_scale(void *p) {
    ui_win *w = p;
    int a = 0, b = 0, pa = 0, pb = 0;
    SDL_GetWindowSize(w->win, &a, &b);
    SDL_GetWindowSizeInPixels(w->win, &pa, &pb);
    return a > 0 ? (double)pa / a * units(w->win) : 1.0;
}

/* ---- events ------------------------------------------------------------- */

static const char *key_name(SDL_Keycode k) {
    switch (k) {
    case SDLK_RETURN: case SDLK_KP_ENTER: return "Enter";
    case SDLK_BACKSPACE: return "Backspace";
    case SDLK_DELETE: return "Delete";
    case SDLK_TAB: return "Tab";
    case SDLK_ESCAPE: return "Escape";
    case SDLK_SPACE: return " ";
    case SDLK_LEFT: return "ArrowLeft";
    case SDLK_RIGHT: return "ArrowRight";
    case SDLK_UP: return "ArrowUp";
    case SDLK_DOWN: return "ArrowDown";
    case SDLK_HOME: return "Home";
    case SDLK_END: return "End";
    case SDLK_PAGEUP: return "PageUp";
    case SDLK_PAGEDOWN: return "PageDown";
    case SDLK_INSERT: return "Insert";
    case SDLK_APPLICATION: case SDLK_MENU: return "ContextMenu";
    case SDLK_LSHIFT: case SDLK_RSHIFT: return "Shift";
    case SDLK_LCTRL: case SDLK_RCTRL: return "Control";
    case SDLK_LALT: case SDLK_RALT: return "Alt";
    case SDLK_LGUI: case SDLK_RGUI: return "Meta";
    default: break;
    }
    if (k >= SDLK_F1 && k <= SDLK_F12) {
        snprintf(ev_key, sizeof ev_key, "F%d", (int)(k - SDLK_F1) + 1);
        return ev_key;
    }
    if (k >= 0x20 && k < 0x7f) {
        ev_key[0] = (char)k;
        ev_key[1] = 0;
        return ev_key;
    }
    const char *n = SDL_GetKeyName(k);
    return n ? n : "";
}

static int32_t mods_of(SDL_Keymod m) {
    int32_t r = 0;
    if (m & SDL_KMOD_SHIFT) r |= UI_MOD_SHIFT;
    if (m & SDL_KMOD_CTRL) r |= UI_MOD_CTRL;
    if (m & SDL_KMOD_ALT) r |= UI_MOD_ALT;
    if (m & SDL_KMOD_GUI) r |= UI_MOD_META;
    return r;
}

static int32_t button_of(uint8_t b) {
    switch (b) {
    case SDL_BUTTON_LEFT: return 0;
    case SDL_BUTTON_MIDDLE: return 1;
    case SDL_BUTTON_RIGHT: return 2;
    default: return (int32_t)b - 1;
    }
}

/* Where the mouse is, in CSS pixels. */
static void place(ui_event *out, double x, double y) {
    double u = units(SDL_GetWindowFromID((SDL_WindowID)out->window));
    out->x = x / u;
    out->y = y / u;
}

/* Fills `out` from `e`; 0 for events std.ui does not use. */
static int convert(const SDL_Event *e, ui_event *out) {
    memset(out, 0, sizeof *out);
    ev_text[0] = 0;
    free(ev_long);
    ev_long = NULL;
    out->mods = mods_of(SDL_GetModState());
    switch (e->type) {
    case SDL_EVENT_QUIT:
        out->kind = UI_EV_QUIT;
        return 1;
    case SDL_EVENT_WINDOW_CLOSE_REQUESTED:
        out->kind = UI_EV_CLOSE;
        out->window = (int32_t)e->window.windowID;
        return 1;
    case SDL_EVENT_WINDOW_RESIZED:
    case SDL_EVENT_WINDOW_DISPLAY_SCALE_CHANGED:
    case SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED: {
        SDL_Window *w = SDL_GetWindowFromID(e->window.windowID);
        int a = 0, b = 0;
        if (w) SDL_GetWindowSize(w, &a, &b);
        out->kind = UI_EV_RESIZE;
        out->window = (int32_t)e->window.windowID;
        out->width = (int32_t)lround(a / units(w));
        out->height = (int32_t)lround(b / units(w));
        return 1;
    }
    case SDL_EVENT_WINDOW_EXPOSED:
    case SDL_EVENT_WINDOW_SHOWN:
        out->kind = UI_EV_EXPOSE;
        out->window = (int32_t)e->window.windowID;
        return 1;
    case SDL_EVENT_WINDOW_FOCUS_GAINED:
        out->kind = UI_EV_FOCUS_IN;
        out->window = (int32_t)e->window.windowID;
        return 1;
    case SDL_EVENT_WINDOW_FOCUS_LOST:
        out->kind = UI_EV_FOCUS_OUT;
        out->window = (int32_t)e->window.windowID;
        return 1;
    case SDL_EVENT_WINDOW_MOUSE_LEAVE:
        out->kind = UI_EV_MOUSE_LEAVE;
        out->window = (int32_t)e->window.windowID;
        return 1;
    case SDL_EVENT_MOUSE_MOTION:
        out->kind = UI_EV_MOUSE_MOVE;
        out->window = (int32_t)e->motion.windowID;
        place(out, e->motion.x, e->motion.y);
        return 1;
    case SDL_EVENT_MOUSE_BUTTON_DOWN:
    case SDL_EVENT_MOUSE_BUTTON_UP:
        out->kind = e->type == SDL_EVENT_MOUSE_BUTTON_DOWN ? UI_EV_MOUSE_DOWN : UI_EV_MOUSE_UP;
        out->window = (int32_t)e->button.windowID;
        out->button = button_of(e->button.button);
        out->clicks = e->button.clicks;
        place(out, e->button.x, e->button.y);
        return 1;
    case SDL_EVENT_MOUSE_WHEEL: {
        float f = e->wheel.direction == SDL_MOUSEWHEEL_FLIPPED ? -1.0f : 1.0f;
        out->kind = UI_EV_WHEEL;
        out->window = (int32_t)e->wheel.windowID;
        out->dx = e->wheel.x * f;
        out->dy = e->wheel.y * f;
        place(out, e->wheel.mouse_x, e->wheel.mouse_y);
        return 1;
    }
    case SDL_EVENT_KEY_DOWN:
    case SDL_EVENT_KEY_UP:
        out->kind = e->type == SDL_EVENT_KEY_DOWN ? UI_EV_KEY_DOWN : UI_EV_KEY_UP;
        out->window = (int32_t)e->key.windowID;
        out->mods = mods_of(e->key.mod);
        out->repeat = e->key.repeat ? 1 : 0;
        snprintf(ev_text, sizeof ev_text, "%s", key_name(e->key.key));
        return 1;
    case SDL_EVENT_TEXT_INPUT:
        out->kind = UI_EV_TEXT;
        out->window = (int32_t)e->text.windowID;
        snprintf(ev_text, sizeof ev_text, "%s", e->text.text);
        return 1;
    default:
        if (ui_own_type != 0 && e->type >= ui_own_type && e->type < ui_own_type + 3) {
            out->kind = UI_EV_WAKE + (int32_t)(e->type - ui_own_type);
            if (out->kind == UI_EV_WAKE) wake_taken();
            out->code = e->user.code;
            ev_long = e->user.data1;
            return 1;
        }
        return 0;
    }
}

/* A mouse can send a thousand moves a second, more than there can be frames.
   Those that wait one after the other become one, so that what follows the
   mouse is never behind it. The same goes for the wheel. */
static void join_waiting(SDL_Event *e) {
    SDL_Event n;
    if (e->type != SDL_EVENT_MOUSE_MOTION && e->type != SDL_EVENT_MOUSE_WHEEL) return;
    SDL_PumpEvents();
    while (SDL_PeepEvents(&n, 1, SDL_PEEKEVENT, SDL_EVENT_FIRST, SDL_EVENT_LAST) == 1 && n.type == e->type) {
        if (n.type == SDL_EVENT_MOUSE_MOTION) {
            if (n.motion.windowID != e->motion.windowID || n.motion.state != e->motion.state) return;
        } else {
            if (n.wheel.windowID != e->wheel.windowID || n.wheel.direction != e->wheel.direction) return;
            n.wheel.x += e->wheel.x;
            n.wheel.y += e->wheel.y;
        }
        SDL_PeepEvents(e, 1, SDL_GETEVENT, SDL_EVENT_FIRST, SDL_EVENT_LAST);
        *e = n;
    }
}

static int32_t sdl_next(int32_t timeout_ms, ui_event *out) {
    SDL_Event e;
    uint64_t until = timeout_ms >= 0 ? ui_ticks_ms() + (uint64_t)timeout_ms : 0;
    for (;;) {
        int got;
        if (timeout_ms < 0) {
            got = SDL_WaitEvent(&e);
        } else {
            uint64_t now = ui_ticks_ms();
            int left = now >= until ? 0 : (int)(until - now);
            got = left == 0 ? SDL_PollEvent(&e) : SDL_WaitEventTimeout(&e, left);
        }
        if (!got) return 0;
        join_waiting(&e);
        if (convert(&e, out)) {
            if (out->kind == UI_EV_KEY_DOWN || out->kind == UI_EV_KEY_UP) {
                snprintf(ev_key, sizeof ev_key, "%.63s", ev_text);
                ev_text[0] = 0;
            }
            return 1;
        }
    }
}
#endif

int32_t ui_next_event(int32_t timeout_ms, ui_event *out) {
    memset(out, 0, sizeof *out);
#if UI_WINDOWS
    if (sdl_on) {
        int32_t got = sdl_next(timeout_ms, out);
        if (!got) memset(out, 0, sizeof *out);
        return got;
    }
#endif
    uint64_t until = timeout_ms >= 0 ? ui_ticks_ms() + (uint64_t)timeout_ms : 0;
    pthread_mutex_lock(&notes_lock);
    while (notes_n == 0) {
        if (timeout_ms < 0) {
            pthread_cond_wait(&notes_came, &notes_lock);
            continue;
        }
        uint64_t now = ui_ticks_ms();
        if (now >= until) break;
        wait_until(&notes_came, &notes_lock, until - now);
    }
    ui_note n = {0, 0, NULL};
    if (notes_n > 0) {
        n = notes[0];
        memmove(notes, notes + 1, --notes_n * sizeof *notes);
    }
    pthread_mutex_unlock(&notes_lock);
    if (n.kind == 0) return 0;
    if (n.kind == UI_EV_WAKE) wake_taken();
    free(ev_long);
    ev_long = n.text;
    ev_text[0] = 0;
    out->kind = n.kind;
    out->code = n.code;
    return 1;
}

const char *ui_event_text(void) { return ev_long ? ev_long : ev_text; }
const char *ui_event_key(void) { return ev_key; }

/* After a second it is sent once more, should an event ever get lost. */
void ui_wake(void) {
    uint64_t now = ui_ticks_ms() + 1;
    uint64_t sent = __atomic_load_n(&wake_sent, __ATOMIC_SEQ_CST);
    if (sent != 0 && now - sent < 1000) return;
    if (!__atomic_compare_exchange_n(&wake_sent, &sent, now, false, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST)) return;
    if (!post(UI_EV_WAKE, 0, NULL)) wake_taken();
}

/* From any thread: something with this number is there to be taken. */
void ui_tell(int32_t code) { post(UI_EV_READY, code, NULL); }

/* Flags that one thread raises for another: a number for each, used again
 * when it is free. 0 taken, 1 up, 2 free. */
static pthread_mutex_t flags_lock = PTHREAD_MUTEX_INITIALIZER;
static uint8_t *flags;
static int32_t flags_n;

int32_t ui_flag_new(void) {
    pthread_mutex_lock(&flags_lock);
    int32_t i = 0;
    while (i < flags_n && flags[i] != 2) i++;
    if (i == flags_n) {
        int32_t more = flags_n == 0 ? 16 : flags_n * 2;
        uint8_t *now = realloc(flags, (size_t)more);
        if (now == NULL) abort();
        memset(now + flags_n, 2, (size_t)(more - flags_n));
        flags = now;
        flags_n = more;
    }
    flags[i] = 0;
    pthread_mutex_unlock(&flags_lock);
    return i;
}

void ui_flag_raise(int32_t flag) {
    pthread_mutex_lock(&flags_lock);
    flags[flag] = 1;
    pthread_mutex_unlock(&flags_lock);
}

int32_t ui_flag_is_up(int32_t flag) {
    pthread_mutex_lock(&flags_lock);
    int32_t up = flags[flag] == 1;
    pthread_mutex_unlock(&flags_lock);
    return up;
}

void ui_flag_free(int32_t flag) {
    pthread_mutex_lock(&flags_lock);
    flags[flag] = 2;
    pthread_mutex_unlock(&flags_lock);
}

int32_t ui_new_id(void) {
    static int32_t last;
    return __atomic_add_fetch(&last, 1, __ATOMIC_RELAXED);
}

/* ---- docked programs ------------------------------------------------------ */

/* No more than this waits for a program that does not read. */
#define UI_PEER_MOST (16 * 1024 * 1024)

typedef struct {
    bool child;   /* false in the docked program */
    int pid;
    int in, out;  /* what comes from it, and what goes to it */
    pthread_t reader, writer;
    pthread_mutex_t lock;
    pthread_cond_t changed;
    char *got, *send;
    size_t got_n, got_cap, send_n, send_cap;
    bool ended, stopping, told, waited;
    bool session; /* it is the first of a session, and ends with all in it */
    bool apart;   /* that was asked for */
    bool docked;  /* it shows itself here, and ends when its input does */
    int code;
} ui_peer;

static ui_peer *ui_peers[64];

static ui_peer *peer_of(int32_t i) { return i > 0 && i < 64 ? ui_peers[i] : NULL; }

static bool peer_add(char **buf, size_t *n, size_t *cap, const void *data, size_t len) {
    if (*n + len > *cap) {
        size_t to = (*n + len) * 2;
        char *b = realloc(*buf, to);
        if (!b) return false;
        *buf = b;
        *cap = to;
    }
    memcpy(*buf + *n, data, len);
    *n += len;
    return true;
}

static void peer_ready(ui_peer *p, int32_t id) {
    /* One event at a time is enough; the next comes after a read. */
    if (p->told) return;
    p->told = true;
    post(UI_EV_READY, id, NULL);
}

static int32_t peer_id(ui_peer *p) {
    for (int32_t i = 1; i < 64; i++) {
        if (ui_peers[i] == p) return i;
    }
    return 0;
}

/* Whether `fd` is ready for `events` now, or soon. */
static bool ready_soon(int fd, short events) {
    struct pollfd f = {fd, events, 0};
    return poll(&f, 1, 200) > 0;
}

#ifndef _WIN32
static bool peer_stops(ui_peer *p) {
    pthread_mutex_lock(&p->lock);
    bool stop = p->stopping;
    pthread_mutex_unlock(&p->lock);
    return stop;
}
#endif

static void *peer_read(void *data) {
    ui_peer *p = data;
    char buf[65536];
    for (;;) {
#ifndef _WIN32
        /* What it started may keep the pipe open after its own end. On
           Windows peer_kill ends that too. */
        if (p->child && !ready_soon(p->in, POLLIN)) {
            if (peer_stops(p)) break;
            continue;
        }
#endif
        long n = (long)read(p->in, buf, sizeof buf);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) break;
        pthread_mutex_lock(&p->lock);
        peer_add(&p->got, &p->got_n, &p->got_cap, buf, (size_t)n);
        peer_ready(p, peer_id(p));
        pthread_cond_broadcast(&p->changed);
        pthread_mutex_unlock(&p->lock);
    }
    int code = 0;
#ifdef _WIN32
    if (p->child) {
        int status = 0;
        for (bool over = false; !over;) {
            pthread_mutex_lock(&p->lock);
            over = waitpid(p->pid, &status, WNOHANG) != 0;
            p->waited = over;
            pthread_mutex_unlock(&p->lock);
            if (!over) (void)poll(NULL, 0, 10);
        }
        code = status;
    }
#else
    if (p->child) {
        int status = 0;
        /* It is left as it ended until nobody can send it a signal any more,
           so none goes to another program with its number. */
        siginfo_t info;
        while (waitid(P_PID, (id_t)p->pid, &info, WEXITED | WNOWAIT) < 0 && errno == EINTR) {
        }
        pthread_mutex_lock(&p->lock);
        while (waitpid(p->pid, &status, 0) < 0 && errno == EINTR) {
        }
        p->waited = true;
        pthread_mutex_unlock(&p->lock);
        code = WIFEXITED(status) ? WEXITSTATUS(status) : -WTERMSIG(status);
    }
#endif
    pthread_mutex_lock(&p->lock);
    p->ended = true;
    p->code = code;
    peer_ready(p, peer_id(p));
    pthread_cond_broadcast(&p->changed);
    pthread_mutex_unlock(&p->lock);
    return NULL;
}

static void *peer_write(void *data) {
    ui_peer *p = data;
    pthread_mutex_lock(&p->lock);
    for (;;) {
        while (p->send_n == 0 && !p->stopping && !p->ended) {
            pthread_cond_wait(&p->changed, &p->lock);
        }
        if (p->ended || (p->stopping && p->send_n == 0)) break;
        char *buf = p->send;
        size_t n = p->send_n, at = 0;
        p->send = NULL;
        p->send_n = p->send_cap = 0;
        pthread_mutex_unlock(&p->lock);
        bool gone = false;
        while (at < n && !gone) {
            if (!p->child || ready_soon(p->out, POLLOUT)) {
                long w = (long)write(p->out, buf + at, n - at);
                if (w > 0) {
                    at += (size_t)w;
                } else if (w < 0 && errno != EINTR && errno != EAGAIN) {
                    gone = true;
                }
            }
            pthread_mutex_lock(&p->lock);
            gone = gone || p->ended;
            pthread_mutex_unlock(&p->lock);
        }
        free(buf);
        pthread_mutex_lock(&p->lock);
        if (gone) break;
    }
    if (p->docked && p->out >= 0) {
        /* No signal asks a program of Windows to end: this does. */
        close(p->out);
        p->out = -1;
    }
    pthread_mutex_unlock(&p->lock);
    return NULL;
}

static int32_t peer_begin(ui_peer *p) {
    int32_t id = 1;
    while (id < 64 && ui_peers[id]) id++;
    if (id == 64) {
        snprintf(ui_err, sizeof ui_err, "too many docked programs");
        return 0;
    }
    pthread_mutex_init(&p->lock, NULL);
    pthread_cond_init(&p->changed, NULL);
    ui_peers[id] = p;
    pthread_create(&p->reader, NULL, peer_read, p);
    pthread_create(&p->writer, NULL, peer_write, p);
    return id;
}

static char peer_dir[4096];
void ui_peer_folder(const char *dir) { snprintf(peer_dir, sizeof peer_dir, "%s", dir); }

/* What the next one has in its environment beside what this program has, as
   `A=1` and a 0 byte, one after the other. */
static char *peer_more;
static size_t peer_more_n;
void ui_peer_env(const uint8_t *text, int64_t length) {
    free(peer_more);
    peer_more = length > 0 ? malloc((size_t)length) : NULL;
    peer_more_n = peer_more ? (size_t)length : 0;
    if (peer_more) memcpy(peer_more, text, peer_more_n);
}

/* `had` with that, and with the program's own PPL_UI_DOCK, which `asked` is,
   or with none. To free; what is in it is not. */
static char **peer_environ(char **had, char *asked, bool docked) {
    static const char name[] = "PPL_UI_DOCK=";
    size_t n = 0, more = 0, to = 0;
    while (had[n]) n++;
    for (size_t at = 0; at < peer_more_n; at += strlen(peer_more + at) + 1) more++;
    char **env = calloc(n + more + 2, sizeof *env);
    if (!env) return NULL;
    for (size_t i = 0; i < n; i++) {
        bool other = strncmp(had[i], name, sizeof name - 1) == 0;
        for (size_t at = 0; at < peer_more_n && !other; at += strlen(peer_more + at) + 1) {
            other = strncmp(had[i], peer_more + at, strcspn(peer_more + at, "=") + 1) == 0;
        }
        if (!other) env[to++] = had[i];
    }
    for (size_t at = 0; at < peer_more_n; at += strlen(peer_more + at) + 1) env[to++] = peer_more + at;
    if (docked) env[to++] = asked;
    return env;
}

#ifdef _WIN32
/* Starts a program with two pipes; 0, or the errno. */
static int peer_spawn(ui_peer *p, char *const *args, const char *dock, bool errors) {
    int in[2], out[2];
    if (pipe(in) != 0) return errno;
    if (pipe(out) != 0) {
        int e = errno;
        close(in[0]);
        close(in[1]);
        return e;
    }
    char asked[160];
    snprintf(asked, sizeof asked, "PPL_UI_DOCK=%s", dock);
    char **env = peer_environ(ppl_w_environ(), asked, *dock != 0);
    /* What it says would go right into what shows on the terminal. */
    int none = !errors && cells_on ? open("NUL", O_WRONLY) : -1;
    int what = 0;
    int pid = env ? ppl_w_spawn((char **)args, env, peer_dir[0] ? peer_dir : NULL, in[0], out[1], errors ? out[1] : cells_on ? none : 2, cells_on ? PPL_W_ALONE : PPL_W_USUAL, &what) : -1;
    int e = pid < 0 ? env ? errno : ENOMEM : 0;
    free(env);
    if (none >= 0) close(none);
    close(in[0]);
    close(out[1]);
    if (e != 0) {
        close(in[1]);
        close(out[0]);
        return e;
    }
    p->child = true;
    p->docked = *dock != 0;
    p->pid = pid;
    p->in = out[0];
    p->out = in[1];
    fcntl(p->out, F_SETFL, O_NONBLOCK);
    return 0;
}
#else
/* Of std.terminal, which std.ui always has in it. */
extern void (*volatile terminal_at_death)(void);

/* The programs in sessions of their own do not hear that the terminal is
   gone. For a signal handler. */
static void peers_die(void) {
    for (int i = 1; i < 64; i++) {
        ui_peer *p = ui_peers[i];
        if (p && p->session && !p->waited) kill(-p->pid, SIGHUP);
    }
}

/* A session of its own for a program that is started. The headers of Linux
   name it only for those who ask for all that GNU has. */
#if defined(POSIX_SPAWN_SETSID)
#define UI_SETSID POSIX_SPAWN_SETSID
#elif defined(__linux__)
#define UI_SETSID 0x80
#endif

/* Starts a program with two pipes; 0, or the errno. */
static int peer_spawn(ui_peer *p, char *const *args, const char *dock, bool errors) {
    extern char **environ;
    int in[2], out[2];
    if (pipe(in) != 0) return errno;
    if (pipe(out) != 0) {
        int e = errno;
        close(in[0]);
        close(in[1]);
        return e;
    }
    for (int i = 0; i < 2; i++) {
        fcntl(in[i], F_SETFD, FD_CLOEXEC);
        fcntl(out[i], F_SETFD, FD_CLOEXEC);
    }
    char asked[160];
    snprintf(asked, sizeof asked, "PPL_UI_DOCK=%s", dock);
    char **env = peer_environ(environ, asked, *dock != 0);
    posix_spawn_file_actions_t files;
    posix_spawn_file_actions_init(&files);
    posix_spawn_file_actions_adddup2(&files, in[0], 0);
    posix_spawn_file_actions_adddup2(&files, out[1], 1);
    if (errors) posix_spawn_file_actions_adddup2(&files, 1, 2);
    /* What it says would go right into what shows on the terminal. */
    else if (cells_on) posix_spawn_file_actions_addopen(&files, 2, "/dev/null", O_WRONLY, 0);
    /* SIGPIPE is ignored here, and would be there. */
    posix_spawnattr_t how;
    posix_spawnattr_init(&how);
    sigset_t none, usual;
    sigemptyset(&none);
    sigemptyset(&usual);
    sigaddset(&usual, SIGPIPE);
    posix_spawnattr_setsigmask(&how, &none);
    posix_spawnattr_setsigdefault(&how, &usual);
    short flags = POSIX_SPAWN_SETSIGMASK | POSIX_SPAWN_SETSIGDEF;
#ifdef UI_SETSID
    /* On a terminal it must not draw there too, nor change how keys come. */
    if (cells_on || p->apart) {
        flags |= UI_SETSID;
        p->session = true;
        if (cells_on) terminal_at_death = peers_die;
    }
#endif
    posix_spawnattr_setflags(&how, flags);
    pid_t pid = 0;
    int e = env ? posix_spawnp(&pid, args[0], &files, &how, args, env) : ENOMEM;
    posix_spawnattr_destroy(&how);
    posix_spawn_file_actions_destroy(&files);
    free(env);
    close(in[0]);
    close(out[1]);
    if (e != 0) {
        close(in[1]);
        close(out[0]);
        return e;
    }
    p->child = true;
    p->pid = (int)pid;
    p->in = out[0];
    p->out = in[1];
    /* A write must not wait where the program does not read. */
    fcntl(p->out, F_SETFL, fcntl(p->out, F_GETFL) | O_NONBLOCK);
    return 0;
}
#endif

static void peer_kill(ui_peer *p, bool force) {
    pthread_mutex_lock(&p->lock);
#ifdef _WIN32
    if (!force && p->docked) {
        /* Its input ends, and it has a second for its own end. */
        p->stopping = true;
        pthread_cond_broadcast(&p->changed);
        uint64_t until = ui_ticks_ms() + 1000;
        for (uint64_t now = ui_ticks_ms(); !p->ended && now < until; now = ui_ticks_ms()) {
            wait_until(&p->changed, &p->lock, until - now);
        }
    }
#endif
#ifdef _WIN32
    /* With what it started, as cmd.exe does for a batch file: that would keep
       the pipe open, and the reader waits for its end. */
    if (!p->waited) kill(-p->pid, force ? SIGKILL : SIGTERM);
#else
    if (!p->waited) kill(p->session ? -p->pid : p->pid, force ? SIGKILL : SIGTERM);
#endif
    pthread_mutex_unlock(&p->lock);
}

/* `args` holds each argument with a 0 after it. */
int32_t ui_peer_start(const uint8_t *args, int64_t length, const char *dock, int32_t errors) {
    int count = 0;
    for (int64_t i = 0; i < length; i++) {
        if (args[i] == 0) count++;
    }
    char **list = calloc((size_t)count + 1, sizeof *list);
    ui_peer *p = calloc(1, sizeof *p);
    if (!list || !p || count == 0) {
        free(list);
        free(p);
        return 0;
    }
    int64_t at = 0;
    for (int i = 0; i < count; i++) {
        list[i] = (char *)args + at;
        at += (int64_t)strlen(list[i]) + 1;
    }
    /* No signal when the program is gone: a write says so. */
    signal(SIGPIPE, SIG_IGN);
    p->apart = (errors & 2) != 0;
    int e = peer_spawn(p, list, dock, (errors & 1) != 0);
    if (e != 0) {
        snprintf(ui_err, sizeof ui_err, "cannot start `%s`: %s", list[0], strerror(e));
        free(list);
        free(p);
        return 0;
    }
    free(list);
    int32_t id = peer_begin(p);
    if (id == 0) {
        kill(p->pid, SIGKILL);
        int status;
        waitpid(p->pid, &status, 0);
        close(p->in);
        close(p->out);
        free(p);
    }
    return id;
}

static char dock_asked[128];
static int32_t dock_id;

const char *ui_dock_asked(void) {
    static bool looked = false;
    if (!looked) {
        looked = true;
        const char *v = getenv("PPL_UI_DOCK");
        snprintf(dock_asked, sizeof dock_asked, "%s", v ? v : "");
        /* Not for the programs that this one starts. */
#ifndef _WIN32
        unsetenv("PPL_UI_DOCK");
#endif
    }
    return dock_asked;
}

int32_t ui_dock(void) {
    signal(SIGPIPE, SIG_IGN);
    ui_peer *p = calloc(1, sizeof *p);
    if (!p) return 0;
    /* What the program itself reads and writes stays out of the way: its
       output goes where its errors go. */
    p->in = dup(0);
    p->out = dup(1);
#ifdef _WIN32
    int none = open("NUL", O_RDWR);
    /* A program with windows alone may have no errors to write to. */
    if (dup2(2, 1) != 0) dup2(none, 1);
#else
    int none = open("/dev/null", O_RDONLY);
    dup2(2, 1);
#endif
    dup2(none, 0);
    close(none);
    fcntl(p->in, F_SETFD, FD_CLOEXEC);
    fcntl(p->out, F_SETFD, FD_CLOEXEC);
    dock_id = peer_begin(p);
    return dock_id;
}

int32_t ui_docked(void) { return dock_id; }

static char *dock_pasted;

const char *ui_dock_paste(void) {
    static const char word[] = "clipboard\t";
    const size_t len = sizeof word - 1;
    ui_peer *p = peer_of(dock_id);
    free(dock_pasted);
    dock_pasted = NULL;
    if (!p || !ui_peer_send(dock_id, (const uint8_t *)"paste\n", 6)) return "";
    uint64_t until = ui_ticks_ms() + 1000;
    pthread_mutex_lock(&p->lock);
    while (!dock_pasted) {
        /* The line may stand between others, which stay for later. */
        size_t at = 0;
        while (at < p->got_n) {
            char *end = memchr(p->got + at, '\n', p->got_n - at);
            if (!end) break;
            size_t n = (size_t)(end - (p->got + at));
            if (n >= len && memcmp(p->got + at, word, len) == 0) {
                dock_pasted = calloc(n - len + 1, 1);
                if (!dock_pasted) break;
                memcpy(dock_pasted, p->got + at + len, n - len);
                memmove(p->got + at, end + 1, p->got_n - at - n - 1);
                p->got_n -= n + 1;
                break;
            }
            at += n + 1;
        }
        uint64_t now = ui_ticks_ms();
        if (dock_pasted || p->ended || now >= until) break;
        wait_until(&p->changed, &p->lock, until - now);
    }
    pthread_mutex_unlock(&p->lock);
    return dock_pasted ? dock_pasted : "";
}

void *ui_peer_take(int32_t i, int64_t *length) {
    ui_peer *p = peer_of(i);
    *length = 0;
    if (!p) return NULL;
    pthread_mutex_lock(&p->lock);
    void *out = p->got;
    *length = (int64_t)p->got_n;
    p->got = NULL;
    p->got_n = p->got_cap = 0;
    p->told = false;
    pthread_mutex_unlock(&p->lock);
    return out;
}

void ui_peer_taken(void *p) { free(p); }

int32_t ui_peer_send(int32_t i, const uint8_t *data, int64_t length) {
    ui_peer *p = peer_of(i);
    if (!p) return 0;
    pthread_mutex_lock(&p->lock);
    bool ok = !p->ended && !p->stopping && p->send_n + (size_t)length <= UI_PEER_MOST && peer_add(&p->send, &p->send_n, &p->send_cap, data, (size_t)length);
    if (ok) pthread_cond_broadcast(&p->changed);
    pthread_mutex_unlock(&p->lock);
    return ok;
}

int32_t ui_peer_ended(int32_t i, int32_t *code) {
    ui_peer *p = peer_of(i);
    *code = 0;
    if (!p) return 1;
    pthread_mutex_lock(&p->lock);
    bool ended = p->ended && p->got_n == 0;
    *code = p->code;
    pthread_mutex_unlock(&p->lock);
    return ended;
}

void ui_peer_stop(int32_t i, int32_t force) {
    ui_peer *p = peer_of(i);
    if (!p) return;
    pthread_mutex_lock(&p->lock);
    p->stopping = true;
    pthread_cond_broadcast(&p->changed);
    pthread_mutex_unlock(&p->lock);
    if (!p->child) {
        /* The docked program ends: what it sent last goes out first. */
        pthread_join(p->writer, NULL);
        ui_peers[i] = NULL;
        pthread_detach(p->reader);
        return;
    }
    if (force) {
        pthread_mutex_lock(&p->lock);
        p->ended = true;
        pthread_cond_broadcast(&p->changed);
        pthread_mutex_unlock(&p->lock);
    }
    peer_kill(p, force != 0);
    pthread_join(p->writer, NULL);
    pthread_join(p->reader, NULL);
    ui_peers[i] = NULL;
    close(p->in);
    if (p->out >= 0) close(p->out);
    pthread_mutex_destroy(&p->lock);
    pthread_cond_destroy(&p->changed);
    free(p->got);
    free(p->send);
    free(p);
}

/* The docked programs that still run when this one ends: they are asked to
   end, which std.ui does cleanly there, and stopped after a second. */
static void peers_end(void) {
    for (int32_t i = 1; i < 64; i++) {
        if (ui_peers[i] && ui_peers[i]->child) peer_kill(ui_peers[i], false);
    }
    uint64_t until = ui_ticks_ms() + 1000;
    for (int32_t i = 1; i < 64; i++) {
        ui_peer *p = ui_peers[i];
        if (!p || !p->child) continue;
        pthread_mutex_lock(&p->lock);
        for (uint64_t now = ui_ticks_ms(); !p->ended && now < until; now = ui_ticks_ms()) {
            wait_until(&p->changed, &p->lock, until - now);
        }
        pthread_mutex_unlock(&p->lock);
        ui_peer_stop(i, 1);
    }
}

/* ---- descriptors to wait for ---------------------------------------------- */

/* Their numbers come after those of the docked programs. */
#define UI_WATCH_FIRST 64
#define UI_WATCH_MOST 16

typedef struct {
    int fd;      /* a copy, so the program may close its own */
    int tell[2]; /* 'a': wait again; 's': end */
    int32_t id;
    pthread_t thread;
} ui_watch;

static ui_watch *ui_watches[UI_WATCH_MOST];

static void *watch_wait(void *data) {
    ui_watch *w = data;
    bool told = false;
    for (;;) {
        struct pollfd f[2] = {{w->tell[0], POLLIN, 0}, {w->fd, POLLIN, 0}};
        if (poll(f, told ? 1 : 2, -1) < 0) {
            if (errno == EINTR) continue;
            break;
        }
        if (f[0].revents) {
            char c = 's';
            long n = (long)read(w->tell[0], &c, 1);
            if (n < 0 && errno == EINTR) continue;
            if (n != 1 || c == 's') break;
            told = false;
        } else if (f[1].revents & POLLIN) {
            told = true;
            post(UI_EV_READY, w->id, NULL);
        } else if (f[1].revents) {
            break;
        }
    }
    return NULL;
}

static ui_watch *watch_of(int32_t i) {
    return i >= UI_WATCH_FIRST && i < UI_WATCH_FIRST + UI_WATCH_MOST ? ui_watches[i - UI_WATCH_FIRST] : NULL;
}

int32_t ui_watch_start(int32_t fd) {
    int32_t i = 0;
    while (i < UI_WATCH_MOST && ui_watches[i]) i++;
    if (fd < 0 || i == UI_WATCH_MOST) return 0;
    ui_watch *w = calloc(1, sizeof *w);
    if (!w) return 0;
    w->id = UI_WATCH_FIRST + i;
    w->fd = fcntl(fd, F_DUPFD_CLOEXEC, 0);
    if (w->fd < 0 || pipe(w->tell) != 0) {
        if (w->fd >= 0) close(w->fd);
        free(w);
        return 0;
    }
    fcntl(w->tell[0], F_SETFD, FD_CLOEXEC);
    fcntl(w->tell[1], F_SETFD, FD_CLOEXEC);
    if (pthread_create(&w->thread, NULL, watch_wait, w) != 0) {
        close(w->fd);
        close(w->tell[0]);
        close(w->tell[1]);
        free(w);
        return 0;
    }
    ui_watches[i] = w;
    return w->id;
}

int32_t ui_watch_folder(const char *dir) {
#ifdef __linux__
    int fd = inotify_init1(IN_CLOEXEC | IN_NONBLOCK);
    if (fd < 0) return 0;
    int32_t id = inotify_add_watch(fd, dir, IN_CLOSE_WRITE | IN_MOVED_TO | IN_DELETE) < 0 ? 0 : ui_watch_start(fd);
    close(fd);
    return id;
#else
    (void)dir;
    return 0;
#endif
}

static void watch_tell(ui_watch *w, char c) {
    while (write(w->tell[1], &c, 1) < 0 && errno == EINTR) {}
}

void ui_watch_again(int32_t i) {
    ui_watch *w = watch_of(i);
    if (w) watch_tell(w, 'a');
}

void ui_watch_stop(int32_t i) {
    ui_watch *w = watch_of(i);
    if (!w) return;
    /* The end of the pipe says it too, when the thread is gone already. */
    watch_tell(w, 's');
    pthread_join(w->thread, NULL);
    close(w->tell[0]);
    close(w->tell[1]);
    close(w->fd);
    ui_watches[i - UI_WATCH_FIRST] = NULL;
    free(w);
}

static void watches_end(void) {
    for (int32_t i = 0; i < UI_WATCH_MOST; i++) ui_watch_stop(UI_WATCH_FIRST + i);
}

#if UI_WINDOWS
#include "ui_jobs.h"

/* ---- pixels --------------------------------------------------------------- */

/* The whole number below or above, within what sums of a few of them still hold: a
   sheet can ask for places of any size, and for those that are no number. */
#define FARTHEST 500000000
static inline int near_int(double v) { return v > -FARTHEST ? (v < FARTHEST ? (int)v : FARTHEST) : (v != v ? 0 : -FARTHEST); }
static inline int floor_int(double v) { return near_int(floor(v)); }
static inline int ceil_int(double v) { return near_int(ceil(v)); }

/* How many values may be made soft for one picture of a window: what a screen with four
   times 1920x1080 pixels needs for eight layers as large as itself. Those that come after
   that stay as they are, so that no sheet can stop a program. */
#define MOST_SOFT (256.0 * 1024 * 1024)
static double soft_left = MOST_SOFT;

/* The same for pixels that are filled with a gradient. */
#define MOST_FILLED (128.0 * 1024 * 1024)
static double fills_left = MOST_FILLED;

static inline double clamp01(double v) { return v < 0 ? 0 : (v > 1 ? 1 : v); }

/* In ui_shapes.h. */
static void set_matrix(ui_win *w, const double m[6]);
static void turned_line(ui_win *w, double x1, double y1, double x2, double y2, double width, uint32_t color);
static void turned_box(ui_win *w, const ui_box_paint *b);

/* Blends a premultiplied color (r, g, b, a in 0..1) over a pixel of a layer. */
static inline void blend_over(uint32_t *d, double r, double g, double b, double a) {
    uint32_t p = *d;
    double k = (1 - a) / 255.0;
    int na = (int)((a + (p >> 24) * k) * 255 + 0.5);
    int nr = (int)((r + ((p >> 16) & 255) * k) * 255 + 0.5), ng = (int)((g + ((p >> 8) & 255) * k) * 255 + 0.5), nb = (int)((b + (p & 255) * k) * 255 + 0.5);
    if (na > 255) na = 255;
    if (nr > na) nr = na;
    if (ng > na) ng = na;
    if (nb > na) nb = na;
    *d = ((uint32_t)na << 24) | ((uint32_t)nr << 16) | ((uint32_t)ng << 8) | (uint32_t)nb;
}

/* The same over one of the frame. */
static inline void blend(uint32_t *d, bool layered, double r, double g, double b, double a) {
    if (a <= 0) {
        return;
    }
    if (layered) {
        blend_over(d, r, g, b, a);
        return;
    }
    uint32_t p = *d;
    double k = 1 - a;
    double dr = ((p >> 16) & 255) / 255.0, dg = ((p >> 8) & 255) / 255.0, db = (p & 255) / 255.0;
    int nr = (int)((r + dr * k) * 255 + 0.5), ng = (int)((g + dg * k) * 255 + 0.5), nb = (int)((b + db * k) * 255 + 0.5);
    if (nr > 255) nr = 255;
    if (ng > 255) ng = 255;
    if (nb > 255) nb = 255;
    *d = 0xff000000u | ((uint32_t)nr << 16) | ((uint32_t)ng << 8) | (uint32_t)nb;
}

typedef struct { double r, g, b, a; } pm; /* a premultiplied color */

static inline pm premul(uint32_t c, double alpha) {
    double a = ((c >> 24) & 255) / 255.0 * alpha;
    pm o = { ((c >> 16) & 255) / 255.0 * a, ((c >> 8) & 255) / 255.0 * a, (c & 255) / 255.0 * a, a };
    return o;
}

static inline pm mix(pm x, pm y, double t) {
    pm o = { x.r + (y.r - x.r) * t, x.g + (y.g - x.g) * t, x.b + (y.b - x.b) * t, x.a + (y.a - x.a) * t };
    return o;
}

/* Blends a premultiplied color over a pixel whose red, green and blue the
   shape covers by `cr`, `cg` and `cb`, 0 to 255 each. */
static inline void blend_lcd(uint32_t *d, pm c, int cr, int cg, int cb) {
    double kr = cr / 255.0, kg = cg / 255.0, kb = cb / 255.0;
    uint32_t p = *d;
    int nr = (int)(c.r * kr * 255 + ((p >> 16) & 255) * (1 - c.a * kr) + 0.5);
    int ng = (int)(c.g * kg * 255 + ((p >> 8) & 255) * (1 - c.a * kg) + 0.5);
    int nb = (int)(c.b * kb * 255 + (p & 255) * (1 - c.a * kb) + 0.5);
    if (nr > 255) nr = 255;
    if (ng > 255) ng = 255;
    if (nb > 255) nb = 255;
    *d = 0xff000000u | ((uint32_t)nr << 16) | ((uint32_t)ng << 8) | (uint32_t)nb;
}

void ui_window_set_smoothing(void *p, int32_t smoothing) { ((ui_win *)p)->smoothing = smoothing; }

/* Blends one color over `n` pixels in a row. Most lie on one color, so the
   last result is the next one too. */
static void fill_run(uint32_t *d, int n, uint32_t c) {
    int k = n < 16 ? n : 16;
    for (int i = 0; i < k; i++) d[i] = c;
    /* What is there goes on, twice as much each time. */
    while (k < n) {
        int more = k < n - k ? k : n - k;
        more = more > 2048 ? 2048 : more;
        memcpy(d + k, d, (size_t)more * 4);
        k += more;
    }
}

static void blend_run(uint32_t *d, bool layered, int n, pm c) {
    if (n <= 0 || c.a <= 0) return;
    uint32_t from = d[0], to = from;
    blend(&to, layered, c.r, c.g, c.b, c.a);
    if (c.a >= 1) {
        fill_run(d, n, to);
        return;
    }
    for (int i = 0; i < n; i++) {
        if (d[i] != from) {
            from = to = d[i];
            blend(&to, layered, c.r, c.g, c.b, c.a);
        }
        d[i] = to;
    }
}

typedef struct { ui_rect r; uint32_t c; } clear_args;

static void clear_rows(const paint_job *j, int y0, int y1) {
    const clear_args *a = (const clear_args *)(const void *)j->args;
    for (int y = y0; y < y1; y++) fill_run(j->px + (size_t)y * j->pw + a->r.x0, a->r.x1 - a->r.x0, a->c);
}

/* Starts a frame, of which only the rectangle (x, y, width, height) is
   painted; all of it for a width below 0. A frame can have several, each begun
   after the other. 0 when all of it is to be painted instead, as the window has
   another size than the last frame. */
int32_t ui_frame_begin(void *p, uint32_t background, double x, double y, double width, double height) {
    ui_win *w = p;
    int pw = w->pw, ph = w->ph;
    bool part = width >= 0;
    soft_left = MOST_SOFT;
    fills_left = MOST_FILLED;
    w->background = background;
    /* A canvas has its size and its scale from the start. */
    if (w->win) {
        SDL_GetWindowSizeInPixels(w->win, &pw, &ph);
        if (pw < 1) pw = 1;
        if (ph < 1) ph = 1;
        if (pw != w->pw || ph != w->ph || !w->px) {
            paint_flush();
            if (w->surf) SDL_DestroySurface(w->surf);
            free(w->px);
            w->px = malloc((size_t)pw * ph * 4);
            w->pw = pw;
            w->ph = ph;
            w->surf = SDL_CreateSurfaceFrom(pw, ph, SDL_PIXELFORMAT_XRGB8888, w->px, pw * 4);
            width = -1;
        }
        double s = ui_window_scale(w);
        if (s != w->scale) width = -1;
        w->scale = s;
    }
    w->nclip = 1;
    w->down = 0;
    w->clip[0] = (ui_rect){ 0, 0, pw, ph };
    double m[6] = { w->scale, 0, 0, w->scale, 0, 0 };
    set_matrix(w, m);
    w->zoomed = false;
    ui_layered = false;
    if (width >= 0) {
        ui_clip_push(w, x, y, width, height);
        w->clip[0] = w->clip[1];
        w->nclip = 1;
    }
    ui_rect r = w->clip[0];
    clear_args clear = { r, 0xff000000u | (background & 0xffffff) };
    LATER(w, r, clear_rows, clear, 0);
    if (width < 0) w->nparts = 0;
    if (w->nparts == UI_PARTS) {
        ui_rect *last = &w->parts[UI_PARTS - 1];
        if (r.x0 < last->x0) last->x0 = r.x0;
        if (r.y0 < last->y0) last->y0 = r.y0;
        if (r.x1 > last->x1) last->x1 = r.x1;
        if (r.y1 > last->y1) last->y1 = r.y1;
    } else {
        w->parts[w->nparts++] = r;
    }
    return !part || width >= 0;
}

/* Moves what a rectangle of the last frame shows by (dx, dy), which are whole pixels
   of the screen; what comes in at a side is to be painted. It belongs to the frame that
   begins after it. 0 when the window has another size than that frame. */
int32_t ui_frame_shift(void *p, double x, double y, double width, double height, double dx, double dy) {
    ui_win *w = p;
    paint_flush();
    if (!w->px) return 0;
    if (w->win) {
        int pw = 0, ph = 0;
        SDL_GetWindowSizeInPixels(w->win, &pw, &ph);
        if (pw != w->pw || ph != w->ph || ui_window_scale(w) != w->scale) return 0;
    }
    double s = w->scale;
    int x0 = floor_int(x * s + 0.5), y0 = floor_int(y * s + 0.5), x1 = floor_int((x + width) * s + 0.5), y1 = floor_int((y + height) * s + 0.5);
    int mx = floor_int(dx * s + 0.5), my = floor_int(dy * s + 0.5);
    if (x0 < 0) x0 = 0;
    if (y0 < 0) y0 = 0;
    if (x1 > w->pw) x1 = w->pw;
    if (y1 > w->ph) y1 = w->ph;
    int n = x1 - x0 - abs(mx), rows = y1 - y0 - abs(my);
    if (n <= 0 || rows <= 0) return 0;
    uint32_t *from = w->px + (size_t)(my > 0 ? y0 : y0 - my) * w->pw + (mx > 0 ? x0 : x0 - mx);
    ptrdiff_t to = (ptrdiff_t)my * w->pw + mx;
    if (my != 0 && mx == 0 && painters.threads > 0 && (double)n * rows >= WORTH_SHARING) {
        move_args a = { from, to, n, rows, w->pw, my < 0 };
        painters.with = &a;
        together(work_moves, 0, (double)n * rows);
        rows = 0;
    }
    for (int i = 0; i < rows; i++) {
        uint32_t *row = from + (size_t)(my > 0 ? rows - 1 - i : i) * w->pw;
        memmove(row + to, row, (size_t)n * 4);
    }
    w->nparts = 0;
    w->parts[w->nparts++] = (ui_rect){ x0, y0, x1, y1 };
    return 1;
}

/* ---- a canvas: a frame in memory, without a window or SDL ---- */

void *ui_canvas_open(int32_t pw, int32_t ph, double scale) {
    ui_win *w = calloc(1, sizeof *w);
    if (!w || pw < 1 || ph < 1 || !(w->px = malloc((size_t)pw * ph * 4))) {
        free(w);
        return NULL;
    }
    w->pw = pw;
    w->ph = ph;
    w->scale = scale;
    return w;
}

/* The pixels as red, green, blue and alpha, one byte each. Nothing can be
   painted after it. */
void *ui_canvas_read(void *p) {
    ui_win *w = p;
    paint_flush();
    size_t n = (size_t)w->pw * w->ph;
    unsigned char *to = (unsigned char *)w->px;
    for (size_t i = 0; i < n; i++) {
        uint32_t c = w->px[i];
        to[i * 4] = (unsigned char)(c >> 16);
        to[i * 4 + 1] = (unsigned char)(c >> 8);
        to[i * 4 + 2] = (unsigned char)c;
        to[i * 4 + 3] = 255;
    }
    return to;
}

/* A part of the pixels, in the same form. The canvas stays as it is, and what
   it gives until the next call. */
void *ui_canvas_part(void *p, int32_t x, int32_t y, int32_t width, int32_t height) {
    static unsigned char *out;
    ui_win *w = p;
    paint_flush();
    if (x < 0 || y < 0 || width < 1 || height < 1 || x + width > w->pw || y + height > w->ph) return NULL;
    free(out);
    out = malloc((size_t)width * height * 4);
    if (!out) return NULL;
    unsigned char *to = out;
    for (int py = y; py < y + height; py++) {
        const uint32_t *row = w->px + (size_t)py * w->pw;
        for (int px = x; px < x + width; px++, to += 4) {
            uint32_t c = row[px];
            to[0] = (unsigned char)(c >> 16);
            to[1] = (unsigned char)(c >> 8);
            to[2] = (unsigned char)c;
            to[3] = 255;
        }
    }
    return out;
}

void ui_canvas_close(void *p) {
    ui_win *w = p;
    paint_flush();
    kept_drop(w, true);
    free(w->px);
    free(w);
}

static void kept_drop(ui_win *w, bool all) {
    for (int i = 0; i < UI_KEPT; i++) {
        struct ui_kept *k = &w->kept[i];
        if (k->px && (all || !k->used)) {
            free(k->px);
            memset(k, 0, sizeof *k);
        }
        k->used = false;
    }
}

/* Copies the frame to the surface of the window, which has the same form. */
typedef struct { const uint32_t *from; ui_rect r; unsigned char *to; int pitch; } show_args;

static void show_rows(const paint_job *j, int y0, int y1) {
    const show_args *a = (const show_args *)(const void *)j->args;
    for (int y = y0; y < y1; y++) memcpy(a->to + (size_t)y * a->pitch + (size_t)a->r.x0 * 4, a->from + (size_t)y * j->pw + a->r.x0, (size_t)(a->r.x1 - a->r.x0) * 4);
}

static void show(ui_win *w, SDL_Surface *ws, ui_rect r) {
    if (r.x1 <= r.x0 || r.y1 <= r.y0) return;
    if (ws->format == SDL_PIXELFORMAT_XRGB8888 && ws->pixels && r.x1 <= ws->w && r.y1 <= ws->h) {
        show_args a = { w->px, r, ws->pixels, ws->pitch };
        NOW(w, r, show_rows, a);
        return;
    }
    SDL_Rect q = { r.x0, r.y0, r.x1 - r.x0, r.y1 - r.y0 };
    SDL_BlitSurface(w->surf, &q, ws, &q);
}

void ui_frame_end(void *p) {
    ui_win *w = p;
    paint_flush();
    painters_look();
    kept_drop(w, false);
    int n = w->nparts;
    w->nparts = 0;
    if (!w->win) return;
    /* A new surface of the window has nothing of the frames before. */
    bool kept = SDL_WindowHasSurface(w->win);
    SDL_Surface *ws = SDL_GetWindowSurface(w->win);
    if (!ws || !w->surf) return;
    if (kept && ws == w->shown_on && ws->w == w->pw && ws->h == w->ph) {
        SDL_Rect all[UI_PARTS];
        int count = 0;
        for (int i = 0; i < n; i++) {
            ui_rect c = w->parts[i];
            SDL_Rect r = { c.x0, c.y0, c.x1 - c.x0, c.y1 - c.y0 };
            if (r.w <= 0 || r.h <= 0) continue;
            show(w, ws, c);
            all[count++] = r;
        }
        if (count > 0) SDL_UpdateWindowSurfaceRects(w->win, all, count);
    } else {
        show(w, ws, (ui_rect){ 0, 0, w->pw, w->ph });
        SDL_UpdateWindowSurface(w->win);
    }
    w->shown_on = ws;
}

void ui_clip_push(void *p, double x, double y, double width, double height) {
    ui_win *w = p;
    ui_rect top = w->clip[w->nclip - 1];
    double s = w->scale, ox = w->m[4], oy = w->m[5];
    ui_rect r = { floor_int(x * s + ox), floor_int(y * s + oy), ceil_int((x + width) * s + ox), ceil_int((y + height) * s + oy) };
    if (w->turned) {
        /* All around where the corners go; std.ui.layers cuts exactly. */
        double x0 = 1e9, y0 = 1e9, x1 = -1e9, y1 = -1e9;
        for (int i = 0; i < 4; i++) {
            double cx = i % 2 ? x + width : x, cy = i / 2 ? y + height : y;
            double qx = w->m[0] * cx + w->m[2] * cy + w->m[4], qy = w->m[1] * cx + w->m[3] * cy + w->m[5];
            x0 = fmin(x0, qx); x1 = fmax(x1, qx);
            y0 = fmin(y0, qy); y1 = fmax(y1, qy);
        }
        r = (ui_rect){ floor_int(x0), floor_int(y0), ceil_int(x1), ceil_int(y1) };
    }
    if (r.x0 < top.x0) r.x0 = top.x0;
    if (r.y0 < top.y0) r.y0 = top.y0;
    if (r.x1 > top.x1) r.x1 = top.x1;
    if (r.y1 > top.y1) r.y1 = top.y1;
    if (r.x1 < r.x0 || width <= 0) r.x1 = r.x0;
    if (r.y1 < r.y0 || height <= 0) r.y1 = r.y0;
    if (w->nclip < UI_CLIPS) {
        w->clip[w->nclip++] = r;
    }
}

void ui_clip_pop(void *p) {
    ui_win *w = p;
    if (w->nclip > 1) {
        w->nclip--;
    }
}

/* The signed distance from (px, py), relative to the box's center, to a
   rounded box with half sizes (bx, by) and corner radii tl, tr, br, bl. */
static inline double sd_box(double px, double py, double bx, double by, const double r[4]) {
    double rad = px < 0 ? (py < 0 ? r[0] : r[3]) : (py < 0 ? r[1] : r[2]);
    double qx = fabs(px) - bx + rad, qy = fabs(py) - by + rad;
    double mx = qx > 0 ? qx : 0, my = qy > 0 ? qy : 0;
    double in = qx > qy ? qx : qy;
    return (in < 0 ? in : 0) + sqrt(mx * mx + my * my) - rad;
}

static void fit_radii(double r[4], double w, double h) {
    double lim = (w < h ? w : h) / 2;
    for (int i = 0; i < 4; i++) {
        if (r[i] < 0) r[i] = 0;
        if (r[i] > lim) r[i] = lim;
    }
}

typedef struct { pm col; double cx, cy, bw, bh, blur, half, r[4]; int x0, x1; } shadow_args;

static void shadow_rows(const paint_job *j, int y0, int y1) {
    const shadow_args a = *(const shadow_args *)(const void *)j->args;
    for (int py = y0; py < y1; py++) {
        uint32_t *row = j->px + (size_t)py * j->pw;
        for (int px = a.x0; px < a.x1; px++) {
            double d = sd_box(px + 0.5 - a.cx, py + 0.5 - a.cy, a.bw / 2, a.bh / 2, a.r);
            double cov;
            if (a.blur < 1) {
                cov = clamp01(0.5 - d);
            } else {
                double t = clamp01((d + a.half) / (2 * a.half));
                cov = 1 - t * t * (3 - 2 * t);
            }
            if (cov > 0) blend(row + px, j->layered, a.col.r * cov, a.col.g * cov, a.col.b * cov, a.col.a * cov);
        }
    }
}

static void shadow(ui_win *w, const ui_box_paint *b) {
    double s = w->scale;
    double blur = b->shadow_blur * s;
    double spread = b->shadow_spread * s;
    double x = (b->x + b->shadow_x) * s + w->m[4] - spread, y = (b->y + b->shadow_y) * s + w->m[5] - spread;
    double bw = b->w * s + 2 * spread, bh = b->h * s + 2 * spread;
    if (bw <= 0 || bh <= 0) return;
    double r[4];
    for (int i = 0; i < 4; i++) r[i] = b->radius[i] * s + spread;
    fit_radii(r, bw, bh);
    double half = blur / 2 + 0.5;
    ui_rect c = w->clip[w->nclip - 1];
    int x0 = floor_int(x - half), y0 = floor_int(y - half), x1 = ceil_int(x + bw + half), y1 = ceil_int(y + bh + half);
    if (x0 < c.x0) x0 = c.x0;
    if (y0 < c.y0) y0 = c.y0;
    if (x1 > c.x1) x1 = c.x1;
    if (y1 > c.y1) y1 = c.y1;
    shadow_args a = { premul(b->shadow_color, b->alpha), x + bw / 2, y + bh / 2, bw, bh, blur, half, { r[0], r[1], r[2], r[3] }, x0, x1 };
    LATER(w, ((ui_rect){ x0, y0, x1, y1 }), shadow_rows, a, 0);
}

typedef struct {
    double y, bw, bh, fy0, fy1, cx, cy, iw, ih, ix, iy, icx, icy, bt, br, bb, bl;
    double r[4], ir[4], alpha;
    uint32_t top, bottom, side[4];
    int x0, x1, run0, run1;
    bool bordered;
} box_args;

static void box_rows(const paint_job *j, int y0, int y1) {
    const box_args *a = (const box_args *)(const void *)j->args;
    double y = a->y, bw = a->bw, bh = a->bh, fy0 = a->fy0, fy1 = a->fy1, cx = a->cx, cy = a->cy, iw = a->iw, ih = a->ih, ix = a->ix, iy = a->iy;
    double icx = a->icx, icy = a->icy, bt = a->bt, br = a->br, bb = a->bb, bl = a->bl;
    const double *r = a->r, *ir = a->ir;
    int x0 = a->x0, x1 = a->x1, run0 = a->run0, run1 = a->run1;
    bool bordered = a->bordered, gradient = a->top != a->bottom;
    pm top = premul(a->top, a->alpha), bottom = premul(a->bottom, a->alpha), side[4];
    for (int i = 0; i < 4; i++) side[i] = premul(a->side[i], a->alpha);

    for (int py = y0; py < y1; py++) {
        uint32_t *row = j->px + (size_t)py * j->pw;
        double qy = py + 0.5;
        pm bg = gradient ? mix(top, bottom, clamp01((qy - y) / bh)) : top;
        int fast = qy > fy0 && qy < fy1;
        for (int px = x0; px < x1; px++) {
            double qx = px + 0.5;
            if (fast && px == run0 && run1 > run0) {
                blend_run(row + px, j->layered, run1 - run0, bg);
                px = run1 - 1;
                continue;
            }
            double cov = clamp01(0.5 - sd_box(qx - cx, qy - cy, bw / 2, bh / 2, r));
            if (cov <= 0) continue;
            pm col = bg;
            if (bordered) {
                double inner = iw > 0 && ih > 0 ? clamp01(0.5 - sd_box(qx - icx, qy - icy, iw / 2, ih / 2, ir)) : 0;
                if (inner < 1) {
                    /* The side whose band the pixel is deepest in. */
                    double t[4] = {
                        bt > 0 ? (iy - qy) / bt : -1e9, br > 0 ? (qx - (ix + iw)) / br : -1e9,
                        bb > 0 ? (qy - (iy + ih)) / bb : -1e9, bl > 0 ? (ix - qx) / bl : -1e9,
                    };
                    int k = 0;
                    for (int i = 1; i < 4; i++) if (t[i] > t[k]) k = i;
                    col = mix(side[k], bg, inner);
                }
            }
            blend(row + px, j->layered, col.r * cov, col.g * cov, col.b * cov, col.a * cov);
        }
    }
}

void ui_box(void *p, const ui_box_paint *b) {
    ui_win *w = p;
    if (b->alpha <= 0) return;
    if (w->turned) {
        turned_box(w, b);
        return;
    }
    if ((b->shadow_color >> 24) != 0) shadow(w, b);
    double s = w->scale;
    double x = b->x * s + w->m[4], y = b->y * s + w->m[5], bw = b->w * s, bh = b->h * s;
    if (bw <= 0 || bh <= 0) return;
    double r[4], bt = b->border[0] * s, br = b->border[1] * s, bb = b->border[2] * s, bl = b->border[3] * s;
    for (int i = 0; i < 4; i++) r[i] = b->radius[i] * s;
    fit_radii(r, bw, bh);
    /* The inner edge of the border. */
    double ix = x + bl, iy = y + bt, iw = bw - bl - br, ih = bh - bt - bb;
    double ir[4] = { r[0] - (bl + bt) / 2, r[1] - (br + bt) / 2, r[2] - (br + bb) / 2, r[3] - (bl + bb) / 2 };
    int bordered = bt > 0 || br > 0 || bb > 0 || bl > 0;
    if (iw < 0) iw = 0;
    if (ih < 0) ih = 0;
    fit_radii(ir, iw, ih);
    pm top = premul(b->top, b->alpha), bottom = premul(b->bottom, b->alpha);
    if (!bordered && top.a <= 0 && bottom.a <= 0) return;

    ui_rect c = w->clip[w->nclip - 1];
    int x0 = floor_int(x), y0 = floor_int(y), x1 = ceil_int(x + bw), y1 = ceil_int(y + bh);
    if (x0 < c.x0) x0 = c.x0;
    if (y0 < c.y0) y0 = c.y0;
    if (x1 > c.x1) x1 = c.x1;
    if (y1 > c.y1) y1 = c.y1;
    double cx = x + bw / 2, cy = y + bh / 2, icx = ix + iw / 2, icy = iy + ih / 2;
    /* Where a pixel is surely inside the background, away from corners. */
    double rl = r[0] > r[3] ? r[0] : r[3], rr = r[1] > r[2] ? r[1] : r[2];
    double rt = r[0] > r[1] ? r[0] : r[1], rb = r[3] > r[2] ? r[3] : r[2];
    /* Edges between two pixels leave none that is covered in part. */
    int even = rl + rr <= 0 && x == floor(x) && y == floor(y) && bw == floor(bw) && bh == floor(bh) &&
               bt == floor(bt) && br == floor(br) && bb == floor(bb) && bl == floor(bl);
    double soft = even ? 0 : 1;
    double fx0 = x + (rl > bl ? rl : bl) + soft, fx1 = x + bw - (rr > br ? rr : br) - soft;
    double fy0 = y + (rt > bt ? rt : bt) + soft, fy1 = y + bh - (rb > bb ? rb : bb) - soft;
    /* The pixels whose middle is between fx0 and fx1. */
    int run0 = floor_int(fx0 + 0.5), run1 = ceil_int(fx1 - 0.5);
    if (run0 + 0.5 <= fx0) run0++;
    if (run0 < x0) run0 = x0;
    if (run1 > x1) run1 = x1;

    box_args a = { y, bw, bh, fy0, fy1, cx, cy, iw, ih, ix, iy, icx, icy, bt, br, bb, bl, { r[0], r[1], r[2], r[3] }, { ir[0], ir[1], ir[2], ir[3] }, b->alpha,
                   b->top, b->bottom, { b->border_color[0], b->border_color[1], b->border_color[2], b->border_color[3] }, x0, x1, run0, run1, bordered };
    LATER(w, ((ui_rect){ x0, y0, x1, y1 }), box_rows, a, 0);
}

typedef struct { pm col; double x1, y1, dx, dy, hw; int x0, end; } line_args;

static void line_rows(const paint_job *j, int y0, int y1) {
    const line_args a = *(const line_args *)(const void *)j->args;
    double len2 = a.dx * a.dx + a.dy * a.dy;
    for (int py = y0; py < y1; py++) {
        for (int px = a.x0; px < a.end; px++) {
            double qx = px + 0.5 - a.x1, qy = py + 0.5 - a.y1;
            double t = len2 > 0 ? clamp01((qx * a.dx + qy * a.dy) / len2) : 0;
            double ex = qx - a.dx * t, ey = qy - a.dy * t;
            double cov = clamp01(a.hw + 0.5 - sqrt(ex * ex + ey * ey));
            if (cov > 0) blend(j->px + (size_t)py * j->pw + px, j->layered, a.col.r * cov, a.col.g * cov, a.col.b * cov, a.col.a * cov);
        }
    }
}

void ui_line(void *p, double x1, double y1, double x2, double y2, double width, uint32_t color) {
    ui_win *w = p;
    if (w->turned) {
        turned_line(w, x1, y1, x2, y2, width, color);
        return;
    }
    double s = w->scale, ox = w->m[4], oy = w->m[5];
    x1 = x1 * s + ox; y1 = y1 * s + oy; x2 = x2 * s + ox; y2 = y2 * s + oy;
    double hw = width * s / 2;
    ui_rect c = w->clip[w->nclip - 1];
    int bx0 = floor_int((x1 < x2 ? x1 : x2) - hw - 1), bx1 = ceil_int((x1 > x2 ? x1 : x2) + hw + 1);
    int by0 = floor_int((y1 < y2 ? y1 : y2) - hw - 1), by1 = ceil_int((y1 > y2 ? y1 : y2) + hw + 1);
    if (bx0 < c.x0) bx0 = c.x0;
    if (by0 < c.y0) by0 = c.y0;
    if (bx1 > c.x1) bx1 = c.x1;
    if (by1 > c.y1) by1 = c.y1;
    line_args a = { premul(color, 1), x1, y1, x2 - x1, y2 - y1, hw, bx0, bx1 };
    LATER(w, ((ui_rect){ bx0, by0, bx1, by1 }), line_rows, a, 0);
}

int32_t ui_save_bmp(void *p, const char *path) {
    ui_win *w = p;
    paint_flush();
    return w->surf && SDL_SaveBMP(w->surf, path) ? 1 : 0;
}

/* ---- text --------------------------------------------------------------- */

#define UI_FONTS 512
/* Latin, Greek and Cyrillic: the characters whose glyphs a font remembers. */
#define NEAR_CHARS 0x500

typedef struct {
    stbtt_fontinfo info;
    unsigned char *owned;
    int ascent, descent, gap;
    int xheight; /* of `x`, 0 when the font has none */
    char *path;  /* of the file, NULL for those built in */
    /* What `font-feature-settings` and the like change: the lookups of the
       font's GSUB table, in their order, each with its value. */
    struct { uint32_t at; int32_t value; } *swaps;
    int nswaps;
    char *features; /* what they were made of */
    /* The characters it is for, in pairs, when not for all; and the fonts that
       have those it lacks. */
    uint32_t *ranges;
    int nranges;
    int32_t then[8];
    int nthen;
    size_t size;   /* of the bytes of a font from a file */
    double grown;  /* `size-adjust`; 0 when it has none */
    int measured;  /* which of ascent, descent and gap are not the font's own: 1, 2, 4 */
    int kerned;    /* letters stand nearer where the font says so */
    uint32_t *colors; /* of a font whose letters have colors: ARGB, those of `font-palette` */
    int ncolors;
    int told;      /* the window that shows this one knows it */
    int32_t bits;  /* which set of pictures it has for its letters, from 1; see ui_bits.h */
    uint16_t near_glyphs[NEAR_CHARS]; /* one more than the glyph, 0 while it is not known */
} ui_font;

/* The faces that a program gave names, as `fira code/bold`. */
typedef struct {
    char *key;
    uint32_t sum;
    int32_t font;
} ui_named_font;

static ui_named_font *named_fonts;
static int nnamed, named_room;

static ui_font fonts[UI_FONTS];
static int nfonts;

static void font_measure(ui_font *f) {
    memset(f->near_glyphs, 0, sizeof f->near_glyphs);
    int x0 = 0, y0 = 0, x1 = 0, y1 = 0;
    stbtt_GetFontVMetrics(&f->info, &f->ascent, &f->descent, &f->gap);
    f->xheight = stbtt_GetCodepointBox(&f->info, 'x', &x0, &y0, &x1, &y1) && y1 > 0 ? y1 : 0;
}

/* Reads the colors that the letters of a font have, which are a number of plain
   shapes one over another (COLR and CPAL). `how` is the number of a set of them, or
   "light" or "dark", with some set to others: "1 0=ff0000ff ". */
static void font_colors(ui_font *f, const char *how) {
    const unsigned char *d = f->info.data;
    uint32_t colr = f->size ? stbtt__find_table((unsigned char *)d, f->info.fontstart, "COLR") : 0, cpal = f->size ? stbtt__find_table((unsigned char *)d, f->info.fontstart, "CPAL") : 0;
    f->colors = NULL;
    f->ncolors = 0;
    if (!colr || !cpal || colr + 14 > f->size || cpal + 12 > f->size) return;
    int each = d[cpal + 2] << 8 | d[cpal + 3], sets = d[cpal + 4] << 8 | d[cpal + 5];
    const unsigned char *first = d + cpal + 12;
    if (each < 1 || sets < 1 || cpal + 12 + (size_t)sets * 2 > f->size) return;
    int set = atoi(how), kind = strncmp(how, "light", 5) == 0 ? 1 : (strncmp(how, "dark", 4) == 0 ? 2 : 0);
    if (kind && (d[cpal] << 8 | d[cpal + 1]) >= 1 && cpal + 12 + (size_t)sets * 2 + 4 <= f->size) {
        const unsigned char *t = first + sets * 2;
        size_t at = (size_t)cpal + ((size_t)t[0] << 24 | t[1] << 16 | t[2] << 8 | t[3]);
        if (at > cpal && at + (size_t)sets * 4 <= f->size) {
            for (int i = sets - 1; i >= 0; i--) if (d[at + (size_t)i * 4 + 3] & kind) set = i;
        }
    }
    if (set < 0 || set >= sets) set = 0;
    size_t from = (size_t)cpal + ((size_t)d[cpal + 8] << 24 | d[cpal + 9] << 16 | d[cpal + 10] << 8 | d[cpal + 11]) + (size_t)(first[set * 2] << 8 | first[set * 2 + 1]) * 4;
    if (from + (size_t)each * 4 > f->size || !(f->colors = malloc((size_t)each * sizeof *f->colors))) return;
    f->ncolors = each;
    for (int i = 0; i < each; i++) {
        const unsigned char *c = d + from + i * 4;
        f->colors[i] = (uint32_t)c[3] << 24 | (uint32_t)c[2] << 16 | (uint32_t)c[1] << 8 | c[0];
    }
    for (const char *s = strchr(how, ' '); s && *s; s = strchr(s, ' ')) {
        while (*s == ' ') s++;
        char *e;
        long i = strtol(s, &e, 10);
        if (e == s || *e != '=') break;
        uint32_t c = (uint32_t)strtoul(e + 1, &e, 16);
        if (i >= 0 && i < each) f->colors[i] = c;
        s = e;
    }
}

static ui_font *font_at(int32_t f) {
    if (nfonts == 0) {
        static const char *data[3] = { ui_font_regular, ui_font_bold, ui_font_mono };
        for (int i = 0; i < 3; i++) {
            stbtt_InitFont(&fonts[i].info, (const unsigned char *)data[i], 0);
            font_measure(&fonts[i]);
        }
        nfonts = 3;
    }
    if (f < 0 || f >= nfonts) f = 0;
    return &fonts[f];
}

static unsigned char *whole_file(const char *path, size_t *size) {
    FILE *f = fopen(path, "rb");
    long n = f && fseek(f, 0, SEEK_END) == 0 ? ftell(f) : -1;
    unsigned char *d = n > 0 && fseek(f, 0, SEEK_SET) == 0 ? malloc((size_t)n) : NULL;
    if (d && fread(d, 1, (size_t)n, f) != (size_t)n) {
        free(d);
        d = NULL;
    }
    if (f) fclose(f);
    if (size) *size = d ? (size_t)n : 0;
    return d;
}

static uint32_t be32(const unsigned char *p);
static void font_bits(ui_font *f);

static void put32(unsigned char *p, uint32_t v) { p[0] = (unsigned char)(v >> 24); p[1] = (unsigned char)(v >> 16); p[2] = (unsigned char)(v >> 8); p[3] = (unsigned char)v; }

/* The font in a WOFF file, whose tables are packed one by one; NULL when it is
   none, or broken. */
static unsigned char *unwoff(const unsigned char *d, size_t n) {
    if (n < 44 || memcmp(d, "wOFF", 4) != 0) return NULL;
    unsigned tables = (unsigned)d[12] << 8 | d[13];
    if (tables == 0 || tables > 256 || n < 44 + (size_t)tables * 20) return NULL;
    size_t size = 12 + (size_t)tables * 16;
    for (unsigned i = 0; i < tables; i++) {
        size_t from = be32(d + 44 + i * 20 + 4), packed = be32(d + 44 + i * 20 + 8), whole = be32(d + 44 + i * 20 + 12);
        if (from > n || packed > n - from || packed > whole || whole > 64u << 20) return NULL;
        size += (whole + 3) & ~(size_t)3;
        if (size > (size_t)256 << 20) return NULL;
    }
    unsigned char *out = calloc(1, size);
    if (!out) return NULL;
    memcpy(out, d + 4, 4);
    out[4] = d[12];
    out[5] = d[13];
    size_t at = 12 + (size_t)tables * 16;
    for (unsigned i = 0; i < tables; i++) {
        const unsigned char *t = d + 44 + i * 20;
        unsigned char *o = out + 12 + i * 16;
        size_t from = be32(t + 4), packed = be32(t + 8), whole = be32(t + 12);
        memcpy(o, t, 4);
        memcpy(o + 4, t + 16, 4);
        put32(o + 8, (uint32_t)at);
        put32(o + 12, (uint32_t)whole);
        if (packed == whole) memcpy(out + at, d + from, whole);
        else if (stbi_zlib_decode_buffer((char *)out + at, (int)whole, (const char *)d + from, (int)packed) != (int)whole) {
            free(out);
            return NULL;
        }
        at += (whole + 3) & ~(size_t)3;
    }
    return out;
}

#include "ui_woff2.h"
#include "ui_variable.h"

static int hex_of(int c) { return c >= '0' && c <= '9' ? c - '0' : (c >= 'a' && c <= 'f' ? c - 'a' + 10 : (c >= 'A' && c <= 'F' ? c - 'A' + 10 : -1)); }

/* What a `data:` address holds, written in base64 or as it is. */
static unsigned char *data_of(const char *address, size_t *size) {
    const char *comma = strchr(address, ',');
    if (!comma) return NULL;
    int packed = 0;
    for (const char *s = address; s + 6 <= comma; s++) packed = packed || memcmp(s, "base64", 6) == 0;
    unsigned char *out = malloc(strlen(comma) + 1);
    size_t n = 0;
    uint32_t bits = 0;
    int have = 0;
    for (const char *s = comma + 1; out && *s; s++) {
        int c = (unsigned char)*s;
        if (c == '%' && hex_of(s[1]) >= 0 && hex_of(s[2]) >= 0) {
            c = hex_of(s[1]) * 16 + hex_of(s[2]);
            s += 2;
        }
        if (!packed) {
            out[n++] = (unsigned char)c;
            continue;
        }
        int v = c >= 'A' && c <= 'Z' ? c - 'A' : (c >= 'a' && c <= 'z' ? c - 'a' + 26 : (c >= '0' && c <= '9' ? c - '0' + 52 : (c == '+' || c == '-' ? 62 : (c == '/' || c == '_' ? 63 : -1))));
        if (v < 0) continue;
        bits = bits << 6 | (uint32_t)v;
        if ((have += 6) >= 8) out[n++] = (unsigned char)(bits >> (have -= 8));
    }
    *size = n;
    return out;
}

int32_t ui_font_load(const char *path) {
    font_at(0);
    for (int i = 0; i < nfonts; i++) {
        if (fonts[i].path && strcmp(fonts[i].path, path) == 0) return fonts[i].bits ? ui_font_with(i, "ccmp 1 ") : i;
    }
    if (nfonts >= UI_FONTS) return -1;
    size_t size = 0;
    unsigned char *d = strncmp(path, "data:", 5) == 0 ? data_of(path, &size) : whole_file(path, &size);
    if (!d) return -1;
    unsigned char *open = unwoff(d, size);
    if (!open) open = unwoff2(d, size, &size);
    if (open) {
        free(d);
        d = open;
    }
    ui_font *f = &fonts[nfonts];
    int at = size < 12 ? -1 : stbtt_GetFontOffsetForIndex(d, 0);
    if (at < 0 || !stbtt_InitFont(&f->info, d, at)) {
        free(d);
        return -1;
    }
    f->owned = d;
    f->size = size;
    f->path = strdup(path);
    font_measure(f);
    font_colors(f, "0");
    font_bits(f);
    nfonts++;
    /* What makes one picture of several characters, as of the two of a flag. */
    return f->bits ? ui_font_with((int32_t)(f - fonts), "ccmp 1 ") : (int32_t)(f - fonts);
}

static uint32_t name_sum(const char *s) {
    uint32_t h = 2166136261u;
    while (*s) h = (h ^ (unsigned char)*s++) * 16777619u;
    return h;
}

int32_t ui_font_name(const char *key, int32_t font) {
    uint32_t sum = name_sum(key);
    for (int i = 0; i < nnamed; i++) {
        if (named_fonts[i].sum == sum && strcmp(named_fonts[i].key, key) == 0) {
            named_fonts[i].font = font;
            return 1;
        }
    }
    if (nnamed == named_room) {
        int room = named_room * 2 + 32;
        ui_named_font *more = room > 65536 ? NULL : realloc(named_fonts, (size_t)room * sizeof *more);
        if (!more) return 0;
        named_fonts = more;
        named_room = room;
    }
    char *own = strdup(key);
    if (!own) return 0;
    named_fonts[nnamed].key = own;
    named_fonts[nnamed].sum = sum;
    named_fonts[nnamed++].font = font;
    return 1;
}

int32_t ui_font_named(const char *key) {
    uint32_t sum = name_sum(key);
    for (int i = 0; i < nnamed; i++) {
        if (named_fonts[i].sum == sum && strcmp(named_fonts[i].key, key) == 0) return named_fonts[i].font;
    }
    return -1;
}

/* The names that start with `start`, one on a line, without that start. */
const char *ui_font_names(const char *start) {
    static char *out;
    static size_t room;
    size_t n = strlen(start), at = 0;
    for (int i = 0; i < nnamed; i++) {
        const char *k = named_fonts[i].key;
        if (strncmp(k, start, n) != 0) continue;
        size_t more = strlen(k + n);
        if (at + more + 2 > room) {
            char *p = realloc(out, (at + more + 2) * 2);
            if (!p) break;
            out = p;
            room = (at + more + 2) * 2;
        }
        memcpy(out + at, k + n, more);
        at += more;
        out[at++] = '\n';
    }
    if (!out) return "";
    out[at] = 0;
    return out;
}

/* Takes the names that start with `start` away. */
void ui_font_forget(const char *start) {
    size_t n = strlen(start);
    int to = 0;
    for (int i = 0; i < nnamed; i++) {
        if (strncmp(named_fonts[i].key, start, n) == 0) free(named_fonts[i].key);
        else named_fonts[to++] = named_fonts[i];
    }
    nnamed = to;
}

/* 1 the first time that it is asked for a font that was made of another. */
int32_t ui_font_told(int32_t font) {
    ui_font *f = font_at(font);
    int had = f->told;
    f->told = 1;
    return !had && f->path && f->path[0] == '\n';
}

static uint32_t be16(const unsigned char *p) { return (uint32_t)p[0] << 8 | p[1]; }
static uint32_t be32(const unsigned char *p) { return be16(p) << 16 | be16(p + 2); }

static int read_at(FILE *f, uint32_t at, void *to, size_t n) {
    return fseek(f, (long)at, SEEK_SET) == 0 && fread(to, 1, n, f) == n;
}

static char font_family[256];
const char *ui_font_family(void) { return font_family; }

/* What a font file is, from its head alone: its weight, plus 0x10000 for a
   monospace one; 0 for no font that can be read, and for italic, narrow and
   wide ones. Its family is ui_font_family then. */
int32_t ui_font_about(const char *path) {
    font_family[0] = 0;
    FILE *f = fopen(path, "rb");
    if (!f) return 0;
    unsigned char h[16], t[16], names[6], *all = NULL;
    uint32_t start = 0, name = 0, name_n = 0, os2 = 0, post = 0, head = 0;
    int shapes = 0; /* not only pictures, as a font of emoji */
    int32_t out = 0;
    if (!read_at(f, 0, h, 12)) goto end;
    if (memcmp(h, "ttcf", 4) == 0) {
        if (!read_at(f, 12, t, 4)) goto end;
        start = be32(t);
        if (!read_at(f, start, h, 12)) goto end;
    }
    if (be32(h) != 0x00010000 && memcmp(h, "OTTO", 4) != 0 && memcmp(h, "true", 4) != 0) goto end;
    for (uint32_t i = 0, n = be16(h + 4); i < n && i < 100; i++) {
        if (!read_at(f, start + 12 + i * 16, t, 16)) goto end;
        if (memcmp(t, "name", 4) == 0) name = be32(t + 8), name_n = be32(t + 12);
        if (memcmp(t, "OS/2", 4) == 0) os2 = be32(t + 8);
        if (memcmp(t, "post", 4) == 0) post = be32(t + 8);
        if (memcmp(t, "head", 4) == 0) head = be32(t + 8);
        if (memcmp(t, "glyf", 4) == 0 || memcmp(t, "CFF ", 4) == 0) shapes = 1;
    }
    if (!name || !head || !shapes || name_n < 6 || name_n > 1000000 || !read_at(f, head + 44, names, 2)) goto end;
    if (names[1] & 2) goto end; /* italic */
    int weight = names[1] & 1 ? 700 : 400;
    if (os2 && read_at(f, os2 + 4, names, 4)) {
        if (be16(names) >= 100) weight = (int)be16(names);
        uint32_t wide = be16(names + 2);
        if (wide != 0 && wide != 5) goto end;
    }
    int mono = post && read_at(f, post + 12, names, 4) && be32(names) != 0;
    all = malloc(name_n);
    if (!all || !read_at(f, name, all, name_n)) goto end;
    uint32_t count = be16(all + 2), text = be16(all + 4);
    int best = 0;
    for (uint32_t i = 0; i < count && 6 + (i + 1) * 12 <= name_n; i++) {
        const unsigned char *r = all + 6 + i * 12;
        uint32_t system = be16(r), language = be16(r + 4), id = be16(r + 6), n = be16(r + 8), at = text + be16(r + 10);
        if ((id != 1 && id != 16) || at + n > name_n) continue;
        /* The family of all weights before that of one, English first. */
        int rank = system == 3 || system == 0 ? 2 + (language == 0x409) + (id == 16 ? 4 : 0) : (system == 1 ? 1 : 0);
        if (rank <= best) continue;
        best = rank;
        size_t to = 0;
        if (system == 1) {
            for (uint32_t k = 0; k < n && to < sizeof font_family - 1; k++) {
                if (all[at + k] < 128) font_family[to++] = (char)all[at + k];
            }
        } else {
            for (uint32_t k = 0; k + 1 < n && to < sizeof font_family - 4; k += 2) {
                uint32_t c = be16(all + at + k);
                if (c < 0x80) {
                    font_family[to++] = (char)c;
                } else if (c < 0x800) {
                    font_family[to++] = (char)(0xC0 | c >> 6);
                    font_family[to++] = (char)(0x80 | (c & 63));
                } else if (c < 0xD800 || c > 0xDFFF) {
                    font_family[to++] = (char)(0xE0 | c >> 12);
                    font_family[to++] = (char)(0x80 | (c >> 6 & 63));
                    font_family[to++] = (char)(0x80 | (c & 63));
                }
            }
        }
        font_family[to] = 0;
    }
    if (font_family[0]) out = weight | (mono ? 0x10000 : 0);
end:
    free(all);
    fclose(f);
    return out;
}

/* The scale that makes the font `size` pixels tall, as CSS's font-size:
   the em square, not ascent to descent. */
static double em_scale(ui_font *f, double size) { return stbtt_ScaleForMappingEmToPixels(&f->info, (float)(f->grown > 0 ? size * f->grown : size)); }

/* The font whose measures a line has: the first one that is for spaces too. */
static ui_font *measuring(ui_font *f) {
    for (int i = 0; f->nranges && i <= f->nthen; i++) {
        ui_font *o = i == 0 ? f : &fonts[f->then[i - 1]];
        int in = !o->nranges;
        for (int k = 0; k < o->nranges && !in; k++) in = o->ranges[k * 2] <= 32 && o->ranges[k * 2 + 1] >= 32;
        if (in) return o;
    }
    return f;
}

void ui_font_metrics(int32_t font, double size, double *ascent, double *descent, double *gap) {
    ui_font *f = measuring(font_at(font));
    double k = em_scale(f, size);
    *ascent = f->ascent * k;
    *descent = -f->descent * k;
    *gap = f->gap * k;
}

/* A length of the font, in pixels: 0 how high an x is, 1 a capital, 2 how far
   the middle of an underline is below the baseline, 3 how thick it is, 4 how
   far that of a line through the text is above it, 5 how thick that is; and 6
   how heavy the font says it is, from 100 to 900, 0 when it does not. */
double ui_font_length(int32_t font, double size, int32_t which) {
    ui_font *f = measuring(font_at(font));
    double k = em_scale(f, size);
    const unsigned char *d = f->info.data;
    int x0, y0, x1, y1;
    if (which == 0) return f->xheight > 0 ? f->xheight * k : size * 0.5;
    if (which == 1) return stbtt_GetCodepointBox(&f->info, 'H', &x0, &y0, &x1, &y1) && y1 > 0 ? y1 * k : size * 0.7;
    if (which == 2 || which == 3) {
        uint32_t post = stbtt__find_table((unsigned char *)d, f->info.fontstart, "post");
        int at = post ? (int16_t)be16(d + post + 8) : 0, thick = post ? (int16_t)be16(d + post + 10) : 0;
        if (thick <= 0) return which == 2 ? size * 0.1 : size * 0.05;
        return which == 2 ? (-at + thick / 2.0) * k : thick * k;
    }
    uint32_t os2 = stbtt__find_table((unsigned char *)d, f->info.fontstart, "OS/2");
    int thick = os2 ? (int16_t)be16(d + os2 + 26) : 0, at = os2 ? (int16_t)be16(d + os2 + 28) : 0;
    if (which == 6) return os2 ? be16(d + os2 + 4) : 0;
    if (thick <= 0) return which == 4 ? size * 0.25 : size * 0.05;
    return which == 4 ? (at - thick / 2.0) * k : thick * k;
}

/* The next code point of UTF-8 text; bad bytes become U+FFFD. */
static uint32_t next_cp(const unsigned char **s) {
    const unsigned char *p = *s;
    uint32_t c = *p++;
    int more = 0;
    if (c >= 0xf0 && c < 0xf8) { c &= 7; more = 3; }
    else if (c >= 0xe0) { c &= 15; more = 2; }
    else if (c >= 0xc0) { c &= 31; more = 1; }
    else if (c >= 0x80) { *s = p; return 0xfffd; }
    while (more-- > 0) {
        if ((*p & 0xc0) != 0x80) { *s = p; return 0xfffd; }
        c = (c << 6) | (*p++ & 63);
    }
    *s = p;
    return c;
}

/* Which of a coverage table's glyphs `g` is, or -1. */
static int covered(const unsigned char *t, uint32_t g) {
    uint32_t n = be16(t + 2);
    if (be16(t) == 1) {
        for (uint32_t i = 0; i < n; i++) {
            if (be16(t + 4 + i * 2) == g) return (int)i;
        }
    } else {
        for (uint32_t i = 0; i < n; i++) {
            const unsigned char *r = t + 4 + i * 6;
            if (g >= be16(r) && g <= be16(r + 2)) return (int)(be16(r + 4) + g - be16(r));
        }
    }
    return -1;
}

/* A glyph of the font, in the low 16 bits, and not a code point. Between them is the
   number of another font from 1 when it is of that. */
#define UNIT_GLYPH 0x80000000u

static int has_letter(ui_font *f, uint32_t cp) {
    if (f->nranges) {
        int in = 0;
        for (int i = 0; i < f->nranges && !in; i++) in = cp >= f->ranges[i * 2] && cp <= f->ranges[i * 2 + 1];
        if (!in) return 0;
    }
    return stbtt_FindGlyphIndex(&f->info, (int)cp) != 0;
}

static void ui_widths_forget(void);

/* The fonts for characters that no other one has. */
static int32_t last_fonts[8], after_all = -1; /* `after_all` is the last index of them */
static int32_t emoji_font = -1; /* the first of them whose letters are pictures */

void ui_font_last(int32_t font) {
    for (int i = 0; i <= after_all; i++) {
        if (last_fonts[i] == font) return;
    }
    if (after_all < 7) last_fonts[++after_all] = font;
    if (emoji_font < 0 && font_at(font)->bits) emoji_font = font;
    ui_widths_forget();
}

/* The font that a character is painted with: `f`, or one of those after it. */
static ui_font *holder(ui_font *f, uint32_t cp) {
    if (cp & UNIT_GLYPH) return cp >> 16 & 0x7fff ? &fonts[(cp >> 16 & 0x7fff) - 1] : f;
    if (has_letter(f, cp)) return f;
    for (int i = 0; i < f->nthen; i++) {
        ui_font *o = &fonts[f->then[i]];
        if (has_letter(o, cp)) return o;
    }
    for (int i = 0; i <= after_all; i++) {
        if (has_letter(&fonts[last_fonts[i]], cp)) return &fonts[last_fonts[i]];
    }
    return f;
}

/* The scale of font `o` for letters as large as those that `k` makes of `f`. */
static double scale_as(ui_font *f, ui_font *o, double k) { return f == o ? k : k * em_scale(o, 1000) / em_scale(f, 1000); }

/* Whether a font, or one that fills in for it, has a character. */
int32_t ui_font_covers(int32_t font, uint32_t cp) { return has_letter(holder(font_at(font), cp), cp); }

/* Characters that only say how text goes: marks for a direction, joiners. */
static int is_unseen(uint32_t cp) {
    return cp >= 0x200b && ((cp <= 0x200f) || (cp >= 0x202a && cp <= 0x202e) || (cp >= 0x2060 && cp <= 0x2069) || cp == 0xfeff || (cp >= 0xfe00 && cp <= 0xfe0f));
}

static int glyph_of(ui_font *f, uint32_t cp) {
    if (cp & UNIT_GLYPH) return (int)(cp & 0xffff);
    if (cp >= NEAR_CHARS) return stbtt_FindGlyphIndex(&f->info, (int)cp);
    if (f->near_glyphs[cp]) return f->near_glyphs[cp] - 1;
    int g = stbtt_FindGlyphIndex(&f->info, (int)cp);
    if (g >= 0 && g < 0xffff) f->near_glyphs[cp] = (uint16_t)(g + 1);
    return g;
}

#include "ui_bits.h"

/* What one lookup makes of glyph `g` with the text after it; it moves `*s` past
   what a ligature takes in. */
static uint32_t swapped(ui_font *f, uint32_t at, int32_t value, uint32_t g, const unsigned char **s) {
    const unsigned char *d = f->info.data, *l = d + at;
    uint32_t kind = be16(l), n = be16(l + 4);
    for (uint32_t i = 0; i < n; i++) {
        const unsigned char *t = l + be16(l + 6 + i * 2);
        uint32_t is = kind;
        if (is == 7) {
            is = be16(t + 2);
            t += be32(t + 4);
        }
        if (is != 1 && is != 3 && is != 4) continue;
        int c = covered(t + be16(t + 2), g);
        if (c < 0) continue;
        if (is == 1) return be16(t) == 1 ? (g + be16(t + 4)) & 0xffff : ((uint32_t)c < be16(t + 4) ? be16(t + 6 + c * 2) : g);
        if ((uint32_t)c >= be16(t + 4)) continue;
        const unsigned char *set = t + be16(t + 6 + c * 2);
        uint32_t count = be16(set);
        if (is == 3) return value >= 1 && (uint32_t)value <= count ? be16(set + value * 2) : g;
        for (uint32_t j = 0; j < count; j++) {
            const unsigned char *lig = set + be16(set + 2 + j * 2), *u = *s;
            uint32_t parts = be16(lig + 2), k = 1;
            while (k < parts && *u) {
                uint32_t cp = next_cp(&u);
                if ((uint32_t)stbtt_FindGlyphIndex(&f->info, (int)cp) == be16(lig + 2 + k * 2)) k++;
                /* Only says that a picture is meant; fonts leave it out. */
                else if (!f->bits || cp != 0xfe0f) break;
            }
            if (k == parts) {
                *s = u;
                return be16(lig);
            }
        }
    }
    return g;
}

/* The next character to draw: a code point, or a glyph of the font with
   UNIT_GLYPH where the features of the font put another one. */
static uint32_t next_unit(ui_font *f, const unsigned char **s) {
    uint32_t cp = next_cp(s);
    if (emoji_font >= 0 && !f->bits && (cp >= 0x2000 || (*s)[0] == 0xef)) {
        /* The sign after it says which is meant, the picture or the letter. */
        const unsigned char *p = *s;
        int says = p[0] == 0xef && p[1] == 0xb8 ? p[2] : 0;
        ui_font *o = &fonts[emoji_font];
        if (says != 0x8e && has_letter(o, cp) && (says == 0x8f || is_emoji(cp) || holder(f, cp) == o)) {
            uint32_t g = (uint32_t)stbtt_FindGlyphIndex(&o->info, (int)cp);
            for (int i = 0; i < o->nswaps; i++) g = swapped(o, o->swaps[i].at, o->swaps[i].value, g, s);
            return UNIT_GLYPH | (uint32_t)(emoji_font + 1) << 16 | (g & 0xffff);
        }
    }
    if (f->nswaps == 0) return cp;
    uint32_t had = (uint32_t)stbtt_FindGlyphIndex(&f->info, (int)cp), g = had;
    for (int i = 0; i < f->nswaps; i++) g = swapped(f, f->swaps[i].at, f->swaps[i].value, g, s);
    return g == had ? cp : g | UNIT_GLYPH;
}

/* The features of the font: calls `swaps` when `out` is there, and says whether
   it has `tag` at all. */
static int font_feature(ui_font *f, const char *tag, int32_t value, unsigned char *on, int32_t *values, uint32_t most) {
    const unsigned char *d = f->info.data;
    uint32_t sub = stbtt__find_table((unsigned char *)d, f->info.fontstart, "GSUB");
    if (!sub) return 0;
    const unsigned char *list = d + sub + be16(d + sub + 6);
    int found = 0;
    for (uint32_t i = 0, n = be16(list); i < n; i++) {
        const unsigned char *r = list + 2 + i * 6;
        if (memcmp(r, tag, 4) != 0) continue;
        found = 1;
        const unsigned char *t = list + be16(r + 4);
        for (uint32_t j = 0, m = be16(t + 2); on && j < m; j++) {
            uint32_t at = be16(t + 4 + j * 2);
            if (at < most) {
                on[at] = value != 0;
                values[at] = value;
            }
        }
    }
    return found;
}

int32_t ui_font_has(int32_t font, const char *tag) { return strlen(tag) == 4 && font_feature(font_at(font), tag, 1, NULL, NULL, 0); }

/* A copy of a font under a name of its own; the one that is there already with
   `*made` 0, NULL when there is no room. */
static ui_font *font_copy(int32_t font, const char *name, const char *more, int *made) {
    font_at(font);
    char key[64];
    int n = snprintf(key, sizeof key, "\n%s%d ", name, (int)font);
    *made = 0;
    for (int i = 0; i < nfonts; i++) {
        if (fonts[i].path && strncmp(fonts[i].path, key, (size_t)n) == 0 && strcmp(fonts[i].path + n, more) == 0) return &fonts[i];
    }
    char *path = malloc((size_t)n + strlen(more) + 1);
    if (nfonts >= UI_FONTS || !path) {
        free(path);
        return NULL;
    }
    sprintf(path, "%s%s", key, more);
    ui_font *to = &fonts[nfonts++];
    *to = fonts[font];
    to->owned = NULL;
    to->told = 0;
    to->path = path;
    *made = 1;
    return to;
}

/* The face for some characters only: `ranges` is like "41-5a 61-7a ". */
int32_t ui_font_ranged(int32_t font, const char *ranges) {
    int made;
    ui_font *to = font_copy(font, "u", ranges, &made);
    if (!to) return font;
    if (made) {
        size_t most = strlen(ranges) / 3 + 1;
        to->ranges = calloc(most * 2, sizeof *to->ranges);
        to->nranges = 0;
        const char *s = ranges;
        while (*s && to->ranges) {
            char *e;
            uint32_t a = (uint32_t)strtoul(s, &e, 16), b = a;
            if (e == s) break;
            if (*e == '-') b = (uint32_t)strtoul(e + 1, &e, 16);
            to->ranges[to->nranges * 2] = a;
            to->ranges[to->nranges++ * 2 + 1] = b;
            s = e;
            while (*s == ' ') s++;
        }
    }
    return (int32_t)(to - fonts);
}

/* The face with others for the characters that it lacks: `then` is like "5 7 ". */
int32_t ui_font_chain(int32_t font, const char *then) {
    int made;
    ui_font *to = font_copy(font, "c", then, &made);
    if (!to) return font;
    if (made) {
        const char *s = then;
        while (*s && to->nthen < 8) {
            char *e;
            long f = strtol(s, &e, 10);
            if (e == s) break;
            if (f >= 0 && f < nfonts && &fonts[f] != to) {
                /* With those that it has after it itself. */
                to->then[to->nthen++] = (int32_t)f;
                for (int i = 0; i < fonts[f].nthen && to->nthen < 8; i++) to->then[to->nthen++] = fonts[f].then[i];
            }
            s = e;
            while (*s == ' ') s++;
        }
    }
    return (int32_t)(to - fonts);
}

/* What can be changed of a font, as "wght 100 400 900 " for the least, the
   usual and the most weight; "" for one that has nothing of the kind. */
const char *ui_font_axes(int32_t font) {
    static char out[1024];
    ui_font *f = font_at(font);
    fv_axis axes[16];
    int at = 0, n = f->size ? fv_axes(f->info.data, f->size, (uint32_t)f->info.fontstart, axes) : 0;
    out[0] = 0;
    for (int i = 0; i < n; i++) at += snprintf(out + at, sizeof out - (size_t)at, "%s %.10g %.10g %.10g ", axes[i].tag, axes[i].least, axes[i].usual, axes[i].most);
    return out;
}

/* The face at one place of its axes, as "wght 450 wdth 80 ". */
int32_t ui_font_vary(int32_t font, const char *where) {
    ui_font *f = font_at(font);
    fv_axis axes[16];
    if (!f->size || fv_axes(f->info.data, f->size, (uint32_t)f->info.fontstart, axes) == 0) return font;
    int made;
    ui_font *to = font_copy(font, "v", where, &made);
    if (!to || !made) return to ? (int32_t)(to - fonts) : font;
    size_t size = 0;
    unsigned char *d = fv_instance(f->info.data, f->size, (uint32_t)f->info.fontstart, where, &size);
    if (d) {
        if (stbtt_InitFont(&to->info, d, 0)) {
            to->owned = d;
            to->size = size;
            font_measure(to);
            if (f->measured & 1) to->ascent = f->ascent;
            if (f->measured & 2) to->descent = f->descent;
            if (f->measured & 4) to->gap = f->gap;
            /* Its table of features is at another place now. */
            uint32_t had = stbtt__find_table(f->info.data, f->info.fontstart, "GSUB"), now = stbtt__find_table(d, 0, "GSUB");
            if (f->nswaps && had && now && (to->swaps = calloc((size_t)f->nswaps, sizeof *to->swaps))) {
                for (int i = 0; i < f->nswaps; i++) {
                    to->swaps[i].at = f->swaps[i].at - had + now;
                    to->swaps[i].value = f->swaps[i].value;
                }
            } else {
                to->nswaps = 0;
            }
        } else {
            to->info = f->info;
            free(d);
        }
    }
    int32_t out = (int32_t)(to - fonts);
    for (int i = 0; i < f->nthen; i++) fonts[out].then[i] = ui_font_vary(f->then[i], where);
    return out;
}

/* The face with other colors, as `font_colors` takes them. */
int32_t ui_font_painted(int32_t font, const char *how) {
    ui_font *f = font_at(font);
    int any = f->ncolors;
    for (int i = 0; i < f->nthen; i++) any |= fonts[f->then[i]].ncolors;
    int made;
    ui_font *to = any ? font_copy(font, "p", how, &made) : NULL;
    if (!to || !made) return to ? (int32_t)(to - fonts) : font;
    if (to->ncolors) font_colors(to, how);
    int32_t out = (int32_t)(to - fonts);
    for (int i = 0; i < f->nthen; i++) fonts[out].then[i] = ui_font_painted(f->then[i], how);
    return out;
}

/* The shapes that a letter in colors is made of: 4 bytes each, the glyph and its color;
   NULL for a plain letter. */
static const unsigned char *layers_of(ui_font *f, uint32_t cp, int *n) {
    if (!f->ncolors) return NULL;
    const unsigned char *d = f->info.data;
    uint32_t t = stbtt__find_table((unsigned char *)d, f->info.fontstart, "COLR");
    int lo = 0, hi = (int)be16(d + t + 2) - 1, g = glyph_of(f, cp);
    size_t base = (size_t)t + be32(d + t + 4), shapes = (size_t)t + be32(d + t + 8);
    if (base + (size_t)(hi + 1) * 6 > f->size) return NULL;
    while (lo <= hi) {
        int mid = (lo + hi) / 2, at = (int)be16(d + base + (size_t)mid * 6);
        if (at == g) {
            const unsigned char *r = d + base + (size_t)mid * 6;
            shapes += (size_t)be16(r + 2) * 4;
            *n = (int)be16(r + 4);
            return *n > 0 && shapes + (size_t)*n * 4 <= f->size ? d + shapes : NULL;
        }
        if (at < g) lo = mid + 1;
        else hi = mid - 1;
    }
    return NULL;
}

/* The face with other measures, in parts of its size: "size 0.9 up 0.8 down 0.2
   gap 0 ", any of them. */
int32_t ui_font_measured(int32_t font, const char *how) {
    int made;
    ui_font *to = font_copy(font, "m", how, &made);
    if (!to || !made) return to ? (int32_t)(to - fonts) : font;
    double em = 1 / stbtt_ScaleForMappingEmToPixels(&to->info, 1);
    for (const char *s = how; *s;) {
        const char *v = strchr(s, ' ');
        char *e;
        double x = v ? strtod(v + 1, &e) : 0;
        if (!v || e == v + 1) break;
        if (strncmp(s, "size ", 5) == 0) to->grown = x;
        if (strncmp(s, "up ", 3) == 0) { to->ascent = (int)(x * em + 0.5); to->measured |= 1; }
        if (strncmp(s, "down ", 5) == 0) { to->descent = -(int)(x * em + 0.5); to->measured |= 2; }
        if (strncmp(s, "gap ", 4) == 0) { to->gap = (int)(x * em + 0.5); to->measured |= 4; }
        s = e;
        while (*s == ' ') s++;
    }
    return (int32_t)(to - fonts);
}

/* The face with some features on or off: `features` are like "smcp 1 liga 0 ". With
   a `?` before them they are for those that the face says nothing of. */
int32_t ui_font_with(int32_t font, const char *features) {
    ui_font *f = font_at(font);
    uint32_t sub = stbtt__find_table(f->info.data, f->info.fontstart, "GSUB");
    if (!sub && !f->info.gpos && !f->info.kern) return font;
    int made;
    ui_font *to = font_copy(font, "f", features, &made);
    if (!to || !made) return to ? (int32_t)(to - fonts) : font;
    const char *had = f->features ? f->features : "", *more = features + (*features == '?');
    char *all = malloc(strlen(had) + strlen(more) + 1);
    if (!all) return (int32_t)(to - fonts);
    sprintf(all, "%s%s", *features == '?' ? more : had, *features == '?' ? had : more);
    to->features = all;
    features = all;
    to->kerned = 0;
    for (const char *t = strstr(features, "kern "); t; t = strstr(t + 5, "kern ")) to->kerned = atoi(t + 5) != 0 && (f->info.gpos || f->info.kern);
    if (!sub) return (int32_t)(to - fonts);
    const unsigned char *list = f->info.data + sub + be16(f->info.data + sub + 8);
    uint32_t most = be16(list);
    unsigned char *on = calloc(most + 1, 1);
    int32_t *values = calloc(most + 1, sizeof *values);
    if (!on || !values) {
        free(on);
        free(values);
        return font;
    }
    for (const char *t = features; strlen(t) >= 6;) {
        font_feature(f, t, atoi(t + 5), on, values, most);
        t += 5;
        while (*t && *t != ' ') t++;
        while (*t == ' ') t++;
    }
    to->swaps = calloc(most + 1, sizeof *to->swaps);
    to->nswaps = 0;
    for (uint32_t i = 0; to->swaps && i < most; i++) {
        if (!on[i]) continue;
        to->swaps[to->nswaps].at = (uint32_t)(list - f->info.data) + be16(list + 2 + i * 2);
        to->swaps[to->nswaps++].value = values[i];
    }
    free(on);
    free(values);
    return (int32_t)(to - fonts);
}

/* The pixels of the screen for each CSS pixel that text is measured for. */
static double text_scale = 1;

void ui_set_text_scale(double scale) { text_scale = scale > 0 ? scale : 1; }

/* How far the next character is, in whole pixels of the screen, so that a
   letter looks the same wherever it stands. `k` is the scale for them. */
static double advance(ui_font *f, double k, uint32_t cp) {
    int adv = 0, lsb = 0;
    if (is_unseen(cp)) return 0;
    if (f->nthen || after_all >= 0) {
        ui_font *o = holder(f, cp);
        k = scale_as(f, o, k);
        f = o;
    }
    stbtt_GetGlyphHMetrics(&f->info, glyph_of(f, cp), &adv, &lsb);
    double a = floor(adv * k + 0.5);
    return adv > 0 && a < 1 && k > 0 ? 1 : a;
}

/* How much nearer `cp` stands to the letter before it, in whole pixels too. */
static double kern(ui_font *f, double k, uint32_t before, uint32_t cp) {
    /* Letters from right to left come in the order in which they stand, not in that of
       their pairs. */
    if (!f->kerned || !before || (cp >= 0x590 && cp <= 0x8ff) || (cp >= 0xfb1d && cp <= 0xfdff) || (cp >= 0xfe70 && cp <= 0xfefc)) return 0;
    if (f->nthen || after_all >= 0) {
        ui_font *o = holder(f, cp);
        if (o != holder(f, before)) return 0;
        k = scale_as(f, o, k);
        f = o;
    }
    int by = stbtt_GetGlyphKernAdvance(&f->info, glyph_of(f, before), glyph_of(f, cp));
    return by ? floor(by * k + 0.5) : 0;
}

static double text_measured(ui_font *f, double size, const char *text, int32_t chars) {
    double k = em_scale(f, size * text_scale), x = 0;
    const unsigned char *s = (const unsigned char *)text;
    for (uint32_t before = 0; *s && chars-- != 0;) {
        uint32_t cp = next_unit(f, &s);
        x += kern(f, k, before, cp) + advance(f, k, cp);
        before = cp;
    }
    return x / text_scale;
}

/* The widths of short texts that were measured. A page measures the same words
   again and again, and each letter costs a search in the font's tables. A width
   holds as long as there are the same fonts, the same ones for characters that no
   other has, and the same scale: with another of these, all are forgotten. */
#define UI_WIDTHS (1 << 15)
#define UI_WIDTH_TEXT 28
typedef struct {
    uint64_t hash;
    double size, width;
    int32_t font;
    unsigned char len, used;
    char text[UI_WIDTH_TEXT];
} width_slot;
static width_slot *widths;
static int widths_fonts = -1, widths_last;
static double widths_scale;

double ui_text_prefix(int32_t font, double size, const char *text, int32_t chars) {
    ui_font *f = font_at(font);
    size_t n = chars < 0 ? strnlen(text, UI_WIDTH_TEXT + 1) : UI_WIDTH_TEXT + 1;
    if (n > UI_WIDTH_TEXT) return text_measured(f, size, text, chars);
    if (!widths && !(widths = calloc(UI_WIDTHS, sizeof *widths))) return text_measured(f, size, text, chars);
    if (widths_fonts != nfonts || widths_last != after_all || widths_scale != text_scale) {
        if (widths_fonts >= 0) memset(widths, 0, UI_WIDTHS * sizeof *widths);
        widths_fonts = nfonts;
        widths_last = after_all;
        widths_scale = text_scale;
    }
    uint64_t h = UINT64_C(1469598103934665603) ^ (uint64_t)(f - fonts);
    uint64_t bits;
    memcpy(&bits, &size, sizeof bits);
    h = (h * UINT64_C(1099511628211)) ^ bits;
    for (size_t i = 0; i < n; i++) h = (h * UINT64_C(1099511628211)) ^ (unsigned char)text[i];
    h *= UINT64_C(1099511628211);
    width_slot *w = &widths[(h ^ h >> 32) & (UI_WIDTHS - 1)];
    if (w->used && w->hash == h && w->font == (int32_t)(f - fonts) && w->size == size && w->len == n && memcmp(w->text, text, n) == 0) return w->width;
    double x = text_measured(f, size, text, -1);
    w->hash = h;
    w->size = size;
    w->width = x;
    w->font = (int32_t)(f - fonts);
    w->len = (unsigned char)n;
    w->used = 1;
    memcpy(w->text, text, n);
    return x;
}

/* The measured widths hold no longer. */
static void ui_widths_forget(void) {
    if (widths && widths_fonts >= 0) memset(widths, 0, UI_WIDTHS * sizeof *widths);
}

double ui_text_width(int32_t font, double size, const char *text) { return ui_text_prefix(font, size, text, -1); }

int32_t ui_text_hit(int32_t font, double size, const char *text, double x) {
    ui_font *f = font_at(font);
    double k = em_scale(f, size * text_scale), pen = 0;
    x *= text_scale;
    const unsigned char *s = (const unsigned char *)text;
    int32_t i = 0;
    for (uint32_t before = 0; *s;) {
        uint32_t cp = next_unit(f, &s);
        double a = kern(f, k, before, cp) + advance(f, k, cp);
        before = cp;
        if (x < pen + a / 2) return i;
        pen += a;
        i++;
    }
    return i;
}

/* Rendered glyphs, by font, size, code point and kind: grey with one
   byte for each pixel, or lcd with three, for its red, green and blue
   stripes from left to right. */
typedef struct {
    int32_t font, size64;
    uint32_t cp;
    int lcd, used;
    int w, h, xoff, yoff;
    unsigned char *bmp;
} glyph;

#define UI_GLYPHS 4096
static glyph glyphs[UI_GLYPHS];
static int nglyphs;
/* How many bytes they have, and may have. */
static size_t glyph_bytes;
#define UI_GLYPH_BYTES ((size_t)64 << 20)
/* Letters that are larger, in pixels, are painted from their outlines, and only where
   they are seen. */
#define UI_GLYPH_SIZE 1000
static unsigned char gamma_lut[256];

/* A glyph for a screen whose pixels are three stripes side by side: drawn
   three times as wide, then each stripe is the mean of itself and its two
   neighbours, which takes most of the color from the edges. The height is
   stretched or shrunk a little so that small letters end on a whole pixel,
   as hinting does, which keeps their tops and feet sharp. The coverage is
   used as it is: the wider edges already make the text dark enough. */
static int draw_block(ui_font *f, glyph *g, float k, uint32_t cp, int wide);

static void draw_lcd(ui_font *f, glyph *g, double size, uint32_t cp) {
    float k = stbtt_ScaleForMappingEmToPixels(&f->info, (float)size);
    if (draw_block(f, g, k, cp, 3)) return;
    double xh = f->xheight * (double)k, ky = k;
    if (xh >= 3) ky = k * (floor(xh + 0.625) / xh);
    int w = 0, h = 0, xoff = 0, yoff = 0;
    unsigned char *b = stbtt_GetGlyphBitmap(&f->info, k * 3, (float)ky, glyph_of(f, cp), &w, &h, &xoff, &yoff);
    g->bmp = NULL;
    g->w = g->h = 0;
    if (!b) return;
    int x0 = floor_int((xoff - 1) / 3.0), x1 = floor_int((xoff + w) / 3.0);
    g->xoff = x0;
    g->yoff = yoff;
    g->bmp = calloc((size_t)(x1 - x0 + 1) * 3 * (size_t)h, 1);
    if (g->bmp) {
        g->w = x1 - x0 + 1;
        g->h = h;
        for (int y = 0; y < h; y++) {
            const unsigned char *from = b + (size_t)y * w;
            unsigned char *to = g->bmp + (size_t)y * g->w * 3;
            for (int i = 0; i < g->w * 3; i++) {
                int at = x0 * 3 + i - xoff, sum = 1;
                for (int j = at - 1; j <= at + 1; j++) {
                    if (j >= 0 && j < w) sum += from[j];
                }
                to[i] = (unsigned char)(sum / 3);
            }
        }
    }
    stbtt_FreeBitmap(b, NULL);
}

/* A letter that is a box as high as the line, like a block to draw with, of a
   font that was loaded: on whole pixels, so that nothing is seen between two of
   them. */
static int draw_block(ui_font *f, glyph *g, float k, uint32_t cp, int wide) {
    if (f - fonts < 3) return 0;
    stbtt_vertex *v = NULL;
    int n = stbtt_GetGlyphShape(&f->info, glyph_of(f, cp), &v), x0 = 0, y0 = 0, x1 = 0, y1 = 0, box = n >= 4 && n <= 5;
    for (int i = 0; i < n && box; i++) {
        if (i == 0) x0 = x1 = v[0].x, y0 = y1 = v[0].y;
        box = (v[i].type == STBTT_vmove) == (i == 0) && v[i].type != STBTT_vcurve && v[i].type != STBTT_vcubic;
        x0 = v[i].x < x0 ? v[i].x : x0; x1 = v[i].x > x1 ? v[i].x : x1;
        y0 = v[i].y < y0 ? v[i].y : y0; y1 = v[i].y > y1 ? v[i].y : y1;
    }
    for (int i = 0; i < n && box; i++) box = (v[i].x == x0 || v[i].x == x1) && (v[i].y == y0 || v[i].y == y1);
    stbtt_FreeShape(&f->info, v);
    double em = 1 / stbtt_ScaleForMappingEmToPixels(&f->info, 1);
    if (!box || y1 - y0 < em * 0.5 || x1 - x0 < em * 0.4) return 0;
    int l = floor_int(x0 * k + 0.5), r = floor_int(x1 * k + 0.5), t = -floor_int(y1 * k + 0.5), b = -floor_int(y0 * k + 0.5);
    if (r <= l || b <= t) return 0;
    g->xoff = l;
    g->yoff = t;
    g->w = r - l;
    g->h = b - t;
    g->bmp = malloc((size_t)g->w * (size_t)g->h * (size_t)wide);
    if (g->bmp) memset(g->bmp, 255, (size_t)g->w * (size_t)g->h * (size_t)wide);
    return g->bmp != NULL;
}

static void draw_grey(ui_font *f, glyph *g, double size, uint32_t cp) {
    if (gamma_lut[255] == 0) {
        for (int v = 0; v < 256; v++) gamma_lut[v] = (unsigned char)(pow(v / 255.0, 1 / 1.25) * 255 + 0.5);
    }
    float k = stbtt_ScaleForMappingEmToPixels(&f->info, (float)size);
    if (draw_block(f, g, k, cp, 1)) return;
    g->bmp = stbtt_GetGlyphBitmap(&f->info, k, k, glyph_of(f, cp), &g->w, &g->h, &g->xoff, &g->yoff);
    for (int j = 0; j < g->w * g->h; j++) g->bmp[j] = gamma_lut[g->bmp[j]];
}

/* The letters of the line that is painted now are in the store too. */
static void gathered_done(void);

static glyph *glyph_for(int32_t font, ui_font *f, double size, uint32_t cp, int lcd) {
    if (f->nthen || after_all >= 0) {
        f = holder(f, cp);
        font = (int32_t)(f - fonts);
    }
    int32_t size64 = (int32_t)(size * 64 + 0.5);
    uint32_t h = (uint32_t)font * 2654435761u ^ (uint32_t)size64 * 40503u ^ cp * 2246822519u ^ (uint32_t)lcd * 97u;
    for (int i = 0; i < UI_GLYPHS; i++) {
        glyph *g = &glyphs[(h + (uint32_t)i) % UI_GLYPHS];
        if (!g->used) {
            if (nglyphs > UI_GLYPHS * 3 / 4 || glyph_bytes > UI_GLYPH_BYTES) {
                /* Full: start again rather than search long chains. */
                gathered_done();
                paint_flush();
                for (int j = 0; j < UI_GLYPHS; j++) {
                    if (glyphs[j].used) stbtt_FreeBitmap(glyphs[j].bmp, NULL);
                    glyphs[j].used = 0;
                }
                nglyphs = 0;
                glyph_bytes = 0;
                return glyph_for(font, f, size, cp, lcd);
            }
            if (lcd) draw_lcd(f, g, f->grown > 0 ? size * f->grown : size, cp);
            else draw_grey(f, g, f->grown > 0 ? size * f->grown : size, cp);
            g->font = font;
            g->size64 = size64;
            g->cp = cp;
            g->lcd = lcd;
            g->used = 1;
            nglyphs++;
            glyph_bytes += g->bmp ? (size_t)g->w * (size_t)g->h * (lcd ? 3 : 1) : 0;
            return g;
        }
        if (g->font == font && g->size64 == size64 && g->cp == cp && g->lcd == lcd) return g;
    }
    return NULL;
}

/* Some letters of a line, one after the other. */
#define PUT_MOST 10
typedef struct { const unsigned char *bmp; int x, y, w, h; } put_one;
typedef struct { put_one all[PUT_MOST]; pm col; ui_rect c; int n; uint8_t lcd, bgr; } put_args;

static void put_rows(const paint_job *j, int y0, int y1) {
    const put_args *a = (const put_args *)(const void *)j->args;
    pm col = a->col;
    ui_rect c = a->c;
    for (int i = 0; i < a->n; i++) {
        const put_one *g = &a->all[i];
        int from_y = g->y > y0 ? g->y : y0, to_y = g->y + g->h < y1 ? g->y + g->h : y1;
        int gx0 = c.x0 > g->x ? c.x0 - g->x : 0, gx1 = c.x1 < g->x + g->w ? c.x1 - g->x : g->w;
        for (int py = from_y; py < to_y; py++) {
            uint32_t *row = j->px + (size_t)py * j->pw + g->x;
            const unsigned char *from = g->bmp + (size_t)(py - g->y) * g->w * (a->lcd ? 3 : 1);
            for (int gx = gx0; gx < gx1; gx++) {
                if (a->lcd) {
                    const unsigned char *q = from + gx * 3;
                    if (q[0] | q[1] | q[2]) blend_lcd(row + gx, col, q[a->bgr ? 2 : 0], q[1], q[a->bgr ? 0 : 2]);
                } else {
                    double k = from[gx] / 255.0;
                    if (k > 0) blend(row + gx, j->layered, col.r * k, col.g * k, col.b * k, col.a * k);
                }
            }
        }
    }
}

/* Paints the letters that were gathered. */
static void put_done(ui_win *w, put_args *a) {
    if (a->n == 0) return;
    ui_rect r = { INT_MAX, INT_MAX, INT_MIN, INT_MIN };
    for (int i = 0; i < a->n; i++) {
        const put_one *g = &a->all[i];
        if (g->x < r.x0) r.x0 = g->x;
        if (g->y < r.y0) r.y0 = g->y;
        if (g->x + g->w > r.x1) r.x1 = g->x + g->w;
        if (g->y + g->h > r.y1) r.y1 = g->y + g->h;
    }
    if (r.x0 < a->c.x0) r.x0 = a->c.x0;
    if (r.y0 < a->c.y0) r.y0 = a->c.y0;
    if (r.x1 > a->c.x1) r.x1 = a->c.x1;
    if (r.y1 > a->c.y1) r.y1 = a->c.y1;
    LATER(w, r, put_rows, *a, 0);
    a->n = 0;
}

static ui_win *gather_win;
static put_args *gather;

static void gathered_done(void) {
    if (gather) put_done(gather_win, gather);
}

/* Gathers a glyph with its start at `pen`, and `by` on its baseline. */
static void glyph_put(ui_win *w, put_args *a, const glyph *g, int pen, int by, pm col, int lcd) {
    if (g->w <= 0 || g->h <= 0) return;
    if (a->n == PUT_MOST || (a->n && (a->lcd != lcd || memcmp(&a->col, &col, sizeof col)))) put_done(w, a);
    a->col = col;
    a->lcd = (uint8_t)lcd;
    a->all[a->n++] = (put_one){ g->bmp, pen + g->xoff, by + g->yoff, g->w, g->h };
}

void ui_text(void *p, int32_t font, double size, double x, double baseline, const char *text, uint32_t color) {
    ui_win *w = p;
    if (w->turned || size * w->scale > UI_GLYPH_SIZE) {
        char how[32];
        snprintf(how, sizeof how, "s %u", (unsigned)color);
        ui_letters(p, font, size, x, baseline, text, how, 1);
        return;
    }
    ui_font *f = font_at(font);
    double s = w->scale, dsize = size * s;
    double k = em_scale(f, dsize);
    /* In a group of another size the letters stand as they were measured. */
    double apart = w->zoomed ? em_scale(f, size * text_scale) : 0, at = x * s + w->m[4];
    /* A little more, for a half that was not summed up exactly. */
    int pen = floor_int(at + 0.502);
    int by = floor_int(baseline * s + w->m[5] + 0.502);
    ui_rect c = w->clip[w->nclip - 1];
    /* No glyph reaches further than this from its line. */
    if (by + 2 * dsize < c.y0 || by - 3 * dsize > c.y1 || c.x0 >= c.x1) return;
    pm col = premul(color, 1);
    /* The stripes of a HiDPI screen are too fine to be worth the color. */
    int lcd = !ui_layered && (w->smoothing == UI_SMOOTH_RGB || w->smoothing == UI_SMOOTH_BGR || (w->smoothing == UI_SMOOTH_AUTO && s < 1.5));
    put_args put = { .c = c, .bgr = w->smoothing == UI_SMOOTH_BGR };
    gather_win = w;
    gather = &put;
    const unsigned char *t = (const unsigned char *)text;
    uint32_t before = 0;
    while (*t) {
        uint32_t cp = next_unit(f, &t);
        if (f->kerned) {
            if (w->zoomed) {
                at += kern(f, apart, before, cp) / text_scale * s;
                pen = floor_int(at + 0.5);
            } else {
                pen += (int)kern(f, k, before, cp);
            }
            before = cp;
        }
        /* On stripes that go blue, green, red the glyph is the same; only
           which color a stripe has differs. */
        glyph *g = cp == ' ' || is_unseen(cp) ? NULL : glyph_for(font, f, dsize, cp, lcd);
        int many = 0;
        ui_font *of = holder(f, cp);
        const unsigned char *layer = layers_of(of, cp, &many);
        const bits *pic = of->bits && cp != ' ' && !is_unseen(cp) ? bits_for(of, (uint32_t)glyph_of(of, cp), bits_em(f, of, k)) : NULL;
        if (pic) {
            put_done(w, &put);
            ui_picture(w, pic->px, pic->w, pic->h, pen + pic->left, by - pic->top, (color >> 24) / 255.0);
        } else if (layer) {
            /* One shape over another, each in its color. */
            int32_t nth = (int32_t)(of - fonts);
            for (int i = 0; i < many; i++, layer += 4) {
                uint32_t which = be16(layer + 2);
                double a = (color >> 24) / 255.0;
                glyph *part = glyph_for(nth, of, dsize, UNIT_GLYPH | be16(layer), 0);
                if (part && part->bmp) glyph_put(w, &put, part, pen, by, which == 0xffff || which >= (uint32_t)of->ncolors ? col : premul(of->colors[which], a), 0);
            }
        } else if (g && g->bmp) {
            glyph_put(w, &put, g, pen, by, col, lcd);
        }
        if (w->zoomed) {
            at += advance(f, apart, cp) / text_scale * s;
            pen = floor_int(at + 0.5);
        } else {
            pen += (int)advance(f, k, cp);
        }
    }
    put_done(w, &put);
    gather = NULL;
}

#include "ui_shapes.h"

#endif

/* ---- pictures ------------------------------------------------------------ */

/* The pictures of the file that ui_picture_decode read last: one, or each
   size that an .ico file has. Pixels are red, green, blue and alpha bytes
   with the colors multiplied by the alpha. */
#define UI_FRAMES 32

typedef struct {
    int w, h;
    unsigned char *px;
} ui_frame;

static ui_frame frames[UI_FRAMES];
static int nframes;
static unsigned char *scaled;
static const char *picture_err = "";

const char *ui_picture_error(void) { return picture_err; }

void ui_picture_done(void) {
    for (int i = 0; i < nframes; i++) free(frames[i].px);
    nframes = 0;
    free(scaled);
    scaled = NULL;
}

static uint32_t le32(const unsigned char *p) { return p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24; }
static uint32_t le16(const unsigned char *p) { return p[0] | (uint32_t)p[1] << 8; }

static void add_frame(int w, int h, unsigned char *px) {
    for (size_t i = 0, n = (size_t)w * h; i < n; i++) {
        unsigned char *q = px + i * 4;
        for (int k = 0; k < 3; k++) q[k] = (unsigned char)((q[k] * q[3] + 127) / 255);
    }
    frames[nframes++] = (ui_frame){ w, h, px };
}

/* A PNG or JPEG file. */
static int decode_file(const unsigned char *d, size_t n) {
    int w = 0, h = 0, parts = 0;
    if (n > 0x7fffffff || !stbi_info_from_memory(d, (int)n, &w, &h, &parts)) {
        picture_err = "it is not a PNG, JPEG or ICO picture";
        return 0;
    }
    if (w < 1 || h < 1 || w > UI_PICTURE_SIDE || h > UI_PICTURE_SIDE || (double)w * h > UI_PICTURE_MOST) {
        picture_err = "the picture is too large";
        return 0;
    }
    unsigned char *px = stbi_load_from_memory(d, (int)n, &w, &h, &parts, 4);
    if (!px) {
        picture_err = stbi_failure_reason();
        return 0;
    }
    add_frame(w, h, px);
    return 1;
}

/* The bitmap of an .ico file: a BITMAPINFOHEADER, the palette, the colors
   from the bottom row up, and one bit for each pixel that is clear. */
static int decode_dib(const unsigned char *d, size_t n) {
    if (n < 40 || le32(d) < 40 || le32(d) > n || le32(d + 16) != 0) return 0;
    size_t head = le32(d);
    uint32_t w = le32(d + 4), h = le32(d + 8) / 2, bits = le16(d + 14), used = le32(d + 32);
    if (w < 1 || h < 1 || w > 1024 || h > 1024) return 0;
    if (bits != 1 && bits != 4 && bits != 8 && bits != 24 && bits != 32) return 0;
    size_t colors = bits <= 8 ? (used > 0 && used <= 1u << bits ? used : 1u << bits) : 0;
    size_t row = (w * bits + 31) / 32 * 4, mask = (w + 31) / 32 * 4, at = head + colors * 4;
    if (at > n || row * h > n - at) return 0;
    const unsigned char *pal = d + head, *px = d + at, *clear = px + row * h;
    int masked = mask * h <= n - at - row * h, solid = 0;
    unsigned char *out = calloc((size_t)w * h, 4);
    if (!out) return 0;
    for (uint32_t y = 0; y < h; y++) {
        const unsigned char *from = px + row * (h - 1 - y);
        for (uint32_t x = 0; x < w; x++) {
            unsigned char *q = out + ((size_t)y * w + x) * 4;
            const unsigned char *c;
            if (bits <= 8) {
                size_t i = (from[x * bits / 8] >> (8 - bits - x * bits % 8)) & ((1u << bits) - 1);
                if (i >= colors) continue;
                c = pal + i * 4;
            } else {
                c = from + x * (bits / 8);
            }
            q[0] = c[2];
            q[1] = c[1];
            q[2] = c[0];
            q[3] = bits == 32 ? c[3] : 255;
            solid |= q[3];
        }
    }
    /* Old files with 32 bits leave the alpha 0 and use the mask. */
    for (uint32_t y = 0; masked && (bits < 32 || !solid) && y < h; y++) {
        for (uint32_t x = 0; x < w; x++) {
            int off = clear[mask * (h - 1 - y) + x / 8] >> (7 - x % 8) & 1;
            out[((size_t)y * w + x) * 4 + 3] = off ? 0 : 255;
        }
    }
    add_frame((int)w, (int)h, out);
    return 1;
}

int32_t ui_picture_decode(const void *data, int64_t length) {
    const unsigned char *d = data;
    size_t n = length < 0 ? 0 : (size_t)length;
    ui_picture_done();
    picture_err = "";
    if (n < 6 || le16(d) != 0 || le16(d + 2) != 1) {
        decode_file(d, n);
        return nframes;
    }
    size_t count = le16(d + 4);
    for (size_t i = 0; i < count && nframes < UI_FRAMES && 6 + (i + 1) * 16 <= n; i++) {
        const unsigned char *e = d + 6 + i * 16;
        size_t size = le32(e + 8), at = le32(e + 12);
        if (at > n || size > n - at) continue;
        if (size > 8 && memcmp(d + at, "\x89PNG", 4) == 0) decode_file(d + at, size);
        else decode_dib(d + at, size);
    }
    if (nframes == 0) picture_err = "the ICO file has no picture that can be read";
    return nframes;
}

void *ui_picture_frame(int32_t i, int32_t *width, int32_t *height) {
    *width = i >= 0 && i < nframes ? frames[i].w : 0;
    *height = i >= 0 && i < nframes ? frames[i].h : 0;
    return i >= 0 && i < nframes ? frames[i].px : NULL;
}

/* Scales `n` pixels that are `step` floats apart to `m`: each new pixel is
   the mean of what it covers or, when growing, lies between its two
   neighbours. */
static void scale_line(const float *from, int n, size_t step, float *to, int m, size_t to_step) {
    double r = (double)n / m;
    for (int i = 0; i < m; i++) {
        float *q = to + (size_t)i * to_step;
        if (r > 1) {
            double a = i * r, b = a + r, sum[4] = { 0, 0, 0, 0 };
            for (int j = (int)a; j < n && j < b; j++) {
                double part = (j + 1 < b ? j + 1 : b) - (j > a ? j : a);
                for (int k = 0; k < 4; k++) sum[k] += part * from[(size_t)j * step + k];
            }
            for (int k = 0; k < 4; k++) q[k] = (float)(sum[k] / r);
        } else {
            double at = (i + 0.5) * r - 0.5;
            if (at < 0) at = 0;
            int j = (int)at, l = j + 1 < n ? j + 1 : j;
            float t = (float)(at - j);
            for (int k = 0; k < 4; k++) q[k] = from[(size_t)j * step + k] * (1 - t) + from[(size_t)l * step + k] * t;
        }
    }
}

/* How the camera was held, 1 to 8 as Exif has it: read from a JPEG or a PNG file. */
int32_t ui_picture_held(const void *data, int64_t length) {
    const unsigned char *d = data, *t = NULL;
    size_t n = length < 0 ? 0 : (size_t)length, have = 0;
    if (n > 12 && d[0] == 0xff && d[1] == 0xd8) {
        for (size_t at = 2; at + 4 <= n && d[at] == 0xff && d[at + 1] != 0xda && d[at + 1] != 0xd9;) {
            size_t size = (size_t)d[at + 2] << 8 | d[at + 3];
            if (size < 2 || at + 2 + size > n) break;
            if (d[at + 1] == 0xe1 && size > 16 && memcmp(d + at + 4, "Exif\0\0", 6) == 0) { t = d + at + 10; have = size - 8; break; }
            at += 2 + size;
        }
    } else if (n > 20 && memcmp(d, "\x89PNG", 4) == 0) {
        for (size_t at = 8; at + 12 <= n;) {
            size_t size = (size_t)d[at] << 24 | (size_t)d[at + 1] << 16 | (size_t)d[at + 2] << 8 | d[at + 3];
            if (size > n - at - 12 || memcmp(d + at + 4, "IDAT", 4) == 0) break;
            if (memcmp(d + at + 4, "eXIf", 4) == 0) { t = d + at + 8; have = size; break; }
            at += 12 + size;
        }
    }
    if (!t || have < 14) return 1;
    int big = t[0] == 'M';
#define GET2(a) (big ? (size_t)t[a] << 8 | t[(a) + 1] : (size_t)t[(a) + 1] << 8 | t[a])
    size_t at = big ? (size_t)t[4] << 24 | (size_t)t[5] << 16 | (size_t)t[6] << 8 | t[7] : le32(t + 4);
    if (at > have - 2) return 1;
    size_t many = GET2(at);
    for (size_t i = 0; i < many && at + 2 + (i + 1) * 12 <= have; i++) {
        size_t e = at + 2 + i * 12;
        if (GET2(e) == 0x112) {
            size_t v = GET2(e + 8);
            return v >= 1 && v <= 8 ? (int32_t)v : 1;
        }
    }
#undef GET2
    return 1;
}

/* The pixels turned as `held` asks for: `h` by `w` from 5 on. */
void *ui_picture_turn(const void *data, int32_t w, int32_t h, int32_t held) {
    const unsigned char *px = data;
    free(scaled);
    scaled = malloc((size_t)w * (size_t)h * 4);
    if (!scaled) return NULL;
    int32_t wide = held > 4 ? h : w, high = held > 4 ? w : h;
    for (int32_t y = 0; y < high; y++) {
        for (int32_t x = 0; x < wide; x++) {
            int32_t a = held > 4 ? y : x, b = held > 4 ? x : y;
            if (held == 2 || held == 3 || held == 7 || held == 8) a = w - 1 - a;
            if (held == 3 || held == 4 || held == 6 || held == 7) b = h - 1 - b;
            memcpy(scaled + ((size_t)y * wide + x) * 4, px + ((size_t)b * w + a) * 4, 4);
        }
    }
    return scaled;
}

void *ui_picture_scale(const void *data, int32_t w, int32_t h, int32_t to_w, int32_t to_h) {
    const unsigned char *px = data;
    free(scaled);
    scaled = NULL;
    size_t tw = to_w, th = to_h;
    float *line = malloc((size_t)w * 4 * sizeof(float));
    float *wide = malloc(tw * h * 4 * sizeof(float));
    float *down = malloc(th * 4 * sizeof(float));
    unsigned char *out = malloc(tw * th * 4);
    if (line && wide && down && out) {
        for (int y = 0; y < h; y++) {
            for (size_t i = 0; i < (size_t)w * 4; i++) line[i] = px[(size_t)y * w * 4 + i];
            scale_line(line, w, 4, wide + (size_t)y * tw * 4, to_w, 4);
        }
        for (size_t x = 0; x < tw; x++) {
            scale_line(wide + x * 4, h, tw * 4, down, to_h, 4);
            for (size_t y = 0; y < th; y++) {
                for (int k = 0; k < 4; k++) out[(y * tw + x) * 4 + k] = (unsigned char)(down[y * 4 + k] + 0.5f);
            }
        }
        scaled = out;
        out = NULL;
    }
    free(line);
    free(wide);
    free(down);
    free(out);
    return scaled;
}

#if UI_WINDOWS
typedef struct { const unsigned char *data; int w, x, y, x0, x1; uint32_t most; } picture_args;

static void picture_rows(const paint_job *j, int y0, int y1) {
    const picture_args a = *(const picture_args *)(const void *)j->args;
    uint32_t most = a.most;
    for (int py = y0; py < y1; py++) {
        const unsigned char *q = a.data + ((size_t)(py - a.y) * a.w + (a.x0 - a.x)) * 4;
        uint32_t *to = j->px + (size_t)py * j->pw + a.x0;
        for (int px = a.x0; px < a.x1; px++, q += 4, to++) {
            uint32_t k0 = q[3] * most >> 8;
            if (k0 == 0) continue;
            if (k0 == 255 && !j->layered) {
                /* Nothing shows through, as in most pictures. */
                *to = 0xff000000u | (uint32_t)q[0] << 16 | (uint32_t)q[1] << 8 | q[2];
                continue;
            }
            if (j->layered) {
                double k = most / 256.0 / 255.0;
                blend_over(to, q[0] * k, q[1] * k, q[2] * k, q[3] * k);
                continue;
            }
            uint32_t k = 255 - k0, d = *to;
            uint32_t r = (q[0] * most >> 8) + (((d >> 16) & 255) * k + 127) / 255;
            uint32_t g = (q[1] * most >> 8) + (((d >> 8) & 255) * k + 127) / 255;
            uint32_t b = (q[2] * most >> 8) + ((d & 255) * k + 127) / 255;
            *to = 0xff000000u | (r > 255 ? 255 : r) << 16 | (g > 255 ? 255 : g) << 8 | (b > 255 ? 255 : b);
        }
    }
}

/* Small pictures are copied, so that they can wait with the rest. */
#define SMALL_PICTURE (64 * 1024)

void ui_picture(void *p, const void *data, int32_t w, int32_t h, int32_t x, int32_t y, double alpha) {
    ui_win *win = p;
    ui_rect c = win->clip[win->nclip - 1];
    int x0 = x < c.x0 ? c.x0 : x, x1 = x + w > c.x1 ? c.x1 : x + w;
    int y0 = y < c.y0 ? c.y0 : y, y1 = y + h > c.y1 ? c.y1 : y + h;
    if (x1 <= x0 || y1 <= y0) return;
    picture_args a = { data, w, x, y, x0, x1, (uint32_t)(clamp01(alpha) * 256 + 0.5) };
    size_t size = (size_t)w * (size_t)h * 4;
    void *own = size <= SMALL_PICTURE ? malloc(size) : NULL;
    if (own) {
        a.data = memcpy(own, data, size);
        LATER(win, ((ui_rect){ x0, y0, x1, y1 }), picture_rows, a, .own = { own });
    } else {
        NOW(win, ((ui_rect){ x0, y0, x1, y1 }), picture_rows, a);
    }
}

/* The icon that ui_icon_add makes: a surface with the others as its
   alternates. */
static SDL_Surface *icon;

/* A picture in the middle of a surface that others of SDL's functions take. */
static SDL_Surface *surface_of(const void *data, int w, int h, int all_w, int all_h) {
    const unsigned char *q = data;
    SDL_Surface *s = SDL_CreateSurface(all_w, all_h, SDL_PIXELFORMAT_ARGB8888);
    if (!s) return NULL;
    SDL_ClearSurface(s, 0, 0, 0, 0);
    for (int y = 0; y < h; y++) {
        uint32_t *to = (uint32_t *)((unsigned char *)s->pixels + (size_t)(y + (all_h - h) / 2) * s->pitch) + (all_w - w) / 2;
        for (int x = 0; x < w; x++, q += 4) {
            uint32_t a = q[3], c[3] = { 0, 0, 0 };
            for (int k = 0; k < 3 && a > 0; k++) {
                c[k] = (q[k] * 255u + a / 2) / a;
                if (c[k] > 255) c[k] = 255;
            }
            to[x] = a << 24 | c[0] << 16 | c[1] << 8 | c[2];
        }
    }
    return s;
}

void ui_icon_add(const void *data, int32_t w, int32_t h) {
    if (!sdl_on) return;
    /* Square, as some systems take no other. */
    int side = w > h ? w : h;
    SDL_Surface *s = surface_of(data, w, h, side, side);
    if (!s) return;
    if (!icon) {
        icon = s;
    } else {
        SDL_AddSurfaceAlternateImage(icon, s);
        SDL_DestroySurface(s);
    }
}

void ui_icon_clear(void) {
    if (icon) SDL_DestroySurface(icon);
    icon = NULL;
}

int32_t ui_window_set_icon(void *p) { return icon && SDL_SetWindowIcon(((ui_win *)p)->win, icon); }

/* ---- file dialogs --------------------------------------------------------- */

/* What one dialog needs until SDL calls back. */
typedef struct {
    int32_t code;
    int nfilters;
    SDL_DialogFileFilter *filters;
    char *strings;
} ui_dialog;

static void SDLCALL dialog_done(void *userdata, const char *const *files, int filter) {
    (void)filter;
    ui_dialog *d = userdata;
    size_t n = 2;
    for (int i = 0; files && files[i]; i++) n += strlen(files[i]) + 1;
    char *out = malloc(n);
    char *at = out;
    for (int i = 0; out && files && files[i]; i++) at += sprintf(at, "%s%s", i > 0 ? "\n" : "", files[i]);
    if (at) *at = 0;
#ifdef _WIN32
    for (char *c = out; c && *c; c++)
        if (*c == '\\') *c = '/';
#endif
    /* No list at all is no answer: the system has no such dialog. */
    if (!files && out) {
        out[0] = '\t';
        out[1] = 0;
    }
    /* SDL may call from another thread; the event takes it to the app's. */
    post(UI_EV_DIALOG, d->code, out);
    free(d->filters);
    free(d->strings);
    free(d);
}

void ui_file_dialog(void *p, int32_t mode, int32_t code, const char *filters, const char *start, int32_t many) {
    ui_win *w = p;
    ui_dialog *d = calloc(1, sizeof *d);
    d->code = code;
    d->strings = strdup(filters ? filters : "");
    /* Windows that nobody sees, as those of tests, ask nobody: the desktop would show
     * its dialog all the same. */
    const char *driver = SDL_GetCurrentVideoDriver();
    if (!driver || !strcmp(driver, "offscreen") || !strcmp(driver, "dummy")) {
        dialog_done(d, NULL, 0);
        return;
    }
    /* "name|pattern" lines, cut in place. */
    int lines = 0;
    for (char *c = d->strings; *c; c++) if (*c == '\n') lines++;
    d->filters = calloc((size_t)lines + 1, sizeof *d->filters);
    char *line = d->strings;
    while (line && *line) {
        char *next = strchr(line, '\n');
        if (next) *next++ = 0;
        char *bar = strchr(line, '|');
        if (bar) {
            *bar = 0;
            d->filters[d->nfilters].name = line;
            d->filters[d->nfilters].pattern = bar + 1;
            d->nfilters++;
        }
        line = next;
    }
    const char *where = start && *start ? start : NULL;
#ifdef _WIN32
    /* The dialog takes a folder only with `\` and when it is there. */
    char turned[4096];
    struct stat st;
    if (where && mode == 2 && stat(where, &st) != 0) where = NULL;
    if (where) {
        snprintf(turned, sizeof turned, "%s", where);
        for (char *c = turned; *c; c++)
            if (*c == '/') *c = '\\';
        where = turned;
    }
#endif
    SDL_DialogFileFilter *f = d->nfilters ? d->filters : NULL;
    if (mode == 1) {
        SDL_ShowSaveFileDialog(dialog_done, d, w ? w->win : NULL, f, d->nfilters, where);
    } else if (mode == 2) {
        SDL_ShowOpenFolderDialog(dialog_done, d, w ? w->win : NULL, where, many != 0);
    } else {
        SDL_ShowOpenFileDialog(dialog_done, d, w ? w->win : NULL, f, d->nfilters, where, many != 0);
    }
}

/* ---- the rest ------------------------------------------------------------- */

static void sdl_cursor(int32_t kind);
#endif

/* Without windows the program has a clipboard of its own. */
static char *clip_text;

const char *ui_clipboard_get(void) {
#if UI_WINDOWS
    if (sdl_on) {
        free(clip_text);
        char *got = SDL_GetClipboardText();
        clip_text = strdup(got ? got : "");
        SDL_free(got);
#ifdef _WIN32
        /* Lines end in two characters there. */
        char *to = clip_text;
        for (const char *c = clip_text; c && *c; c++)
            if (*c != '\r' || c[1] != '\n') *to++ = *c;
        if (to) *to = 0;
#endif
    }
#endif
    return clip_text ? clip_text : "";
}

void ui_clipboard_set(const char *text) {
#if UI_WINDOWS
    if (sdl_on) {
        SDL_SetClipboardText(text);
        return;
    }
#endif
    char *now = strdup(text);
    free(clip_text);
    clip_text = now;
}

void ui_set_cursor(int32_t kind) {
#if UI_WINDOWS
    if (sdl_on) sdl_cursor(kind);
#else
    (void)kind;
#endif
}

#if UI_WINDOWS
static int cursor_now = -2;

static void cursor_show(SDL_Cursor *c, int id) {
    if (cursor_now == -1) SDL_ShowCursor();
    if (c) SDL_SetCursor(c);
    cursor_now = id;
}

void ui_set_cursor_picture(int32_t id, const void *px, int32_t w, int32_t h, int32_t x, int32_t y) {
    static SDL_Cursor *last;
    if (!sdl_on || id == cursor_now || w < 1 || h < 1) return;
    SDL_Surface *s = surface_of(px, w, h, w, h);
    SDL_Cursor *made = s ? SDL_CreateColorCursor(s, x < 0 ? 0 : (x < w ? x : w - 1), y < 0 ? 0 : (y < h ? y : h - 1)) : NULL;
    if (s) SDL_DestroySurface(s);
    if (!made) return;
    cursor_show(made, id);
    if (last) SDL_DestroyCursor(last);
    last = made;
}

static void sdl_cursor(int32_t kind) {
    static SDL_Cursor *made[12];
    static const SDL_SystemCursor ids[12] = {
        SDL_SYSTEM_CURSOR_DEFAULT, SDL_SYSTEM_CURSOR_TEXT, SDL_SYSTEM_CURSOR_POINTER, SDL_SYSTEM_CURSOR_NOT_ALLOWED,
        SDL_SYSTEM_CURSOR_WAIT, SDL_SYSTEM_CURSOR_MOVE, SDL_SYSTEM_CURSOR_EW_RESIZE, SDL_SYSTEM_CURSOR_NS_RESIZE,
        SDL_SYSTEM_CURSOR_CROSSHAIR, SDL_SYSTEM_CURSOR_PROGRESS, SDL_SYSTEM_CURSOR_NWSE_RESIZE, SDL_SYSTEM_CURSOR_NESW_RESIZE,
    };
    if (kind == -1 && cursor_now != -1) {
        SDL_HideCursor();
        cursor_now = -1;
    }
    if (kind < 0 || kind > 11 || kind == cursor_now) return;
    if (!made[kind]) made[kind] = SDL_CreateSystemCursor(ids[kind]);
    cursor_show(made[kind], kind);
}

#else

/* A program for a terminal alone has no windows, no fonts and no pixels. What
   asks for them here never runs, but for the fonts, of which there are none
   to load. */
#include "ui_none.h"

#endif
