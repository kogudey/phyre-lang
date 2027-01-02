/* The C side of std.terminal on Windows, for terminal_sys.c: the console of
   Windows 10 and later, which takes and gives the codes that terminals of
   other systems do. A thread reads the keys and puts them into a pipe, as a
   console says no more than that something came. */
#define WIN32_LEAN_AND_MEAN
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#include <windows.h>
#include <pthread.h>
#include <stdbool.h>
#include "ppl_win.h"

#ifndef DISABLE_NEWLINE_AUTO_RETURN
#define DISABLE_NEWLINE_AUTO_RETURN 0x0008
#endif

/* The most of the held text that is shown. */
#define MOST_HELD 65536

static HANDLE con_in = INVALID_HANDLE_VALUE, con_out = INVALID_HANDLE_VALUE, enough;
static DWORD in_before, out_before;
static int keys[2] = {-1, -1}, news[2] = {-1, -1};
static int held = -1, real_out = -1, real_err = -1;
static uint8_t *enter_codes, *leave_codes;
static size_t enter_len, leave_len;
static pthread_t reader;
static pthread_mutex_t mu = PTHREAD_MUTEX_INITIALIZER;
static bool is_open, at_exit, mouse;
/* Whether the console is this program's now, and whether another one has it. */
static volatile bool taken, lent;
static int news_bits;
static LPTOP_LEVEL_EXCEPTION_FILTER old_filter;
void (*volatile terminal_at_death)(void);

/* The start of a character, whose rest comes with the next write. */
static char part[4];
static int part_n;

static void out_utf8(const char *p, size_t n) {
    while (n > 0) {
        size_t k = n > 8192 ? 8192 : n;
        /* Not in the middle of a character. */
        while (k < n && k > 0 && ((unsigned char)p[k] & 0xC0) == 0x80) k--;
        if (k == 0) k = n;
        wchar_t w[8192];
        int m = MultiByteToWideChar(CP_UTF8, 0, p, (int)k, w, 8192);
        for (int at = 0; at < m;) {
            DWORD done = 0;
            if (!WriteConsoleW(con_out, w + at, (DWORD)(m - at), &done, NULL) || done == 0) return;
            at += (int)done;
        }
        p += k;
        n -= k;
    }
}

static void tell_news(int bits) {
    __atomic_fetch_or(&news_bits, bits, __ATOMIC_ACQ_REL);
    (void)!write(news[1], "x", 1);
}

/* ---- keys ------------------------------------------------------------------ */

/* The keys come as Windows tells them, with all that is held, and become the
   codes that terminals send (kitty's where xterm has none), so lib/std/terminal/
   keys.ppl reads one language. The console could send codes itself, but fewer
   ones, and others in each version. */

typedef struct {
    char p[4096];
    size_t n;
} codes;

static void codes_out(codes *c) {
    for (size_t at = 0; at < c->n;) {
        ssize_t w = write(keys[1], c->p + at, c->n - at);
        if (w <= 0) break;
        at += (size_t)w;
    }
    c->n = 0;
}

static void code(codes *c, const char *form, ...) {
    if (sizeof c->p - c->n < 64) codes_out(c);
    va_list more;
    va_start(more, form);
    int n = vsnprintf(c->p + c->n, 64, form, more);
    va_end(more);
    if (n > 0 && n < 64) c->n += (size_t)n;
}

static void text_code(codes *c, const wchar_t *w, int n) {
    if (sizeof c->p - c->n < 64) codes_out(c);
    int m = WideCharToMultiByte(CP_UTF8, 0, w, n, c->p + c->n, 32, NULL, NULL);
    if (m > 0) c->n += (size_t)m;
}

static void key_code(codes *c, const KEY_EVENT_RECORD *k) {
    static wchar_t half;
    WORD vk = k->wVirtualKeyCode;
    wchar_t ch = k->uChar.UnicodeChar;
    DWORD held = k->dwControlKeyState;
    if (!k->bKeyDown) {
        /* A character typed by its number comes when Alt goes up. */
        if (vk == VK_MENU && ch) text_code(c, &ch, 1);
        return;
    }
    if (vk == VK_SHIFT || vk == VK_CONTROL || vk == VK_MENU || vk == VK_CAPITAL || vk == VK_NUMLOCK || vk == VK_SCROLL || vk == VK_LWIN || vk == VK_RWIN) return;
    if (ch >= 0xD800 && ch < 0xDC00) {
        half = ch;
        return;
    }
    if (ch >= 0xDC00 && ch < 0xE000) {
        wchar_t two[2] = {half, ch};
        if (half) text_code(c, two, 2);
        half = 0;
        return;
    }
    half = 0;
    bool shift = held & SHIFT_PRESSED, ctrl = held & (LEFT_CTRL_PRESSED | RIGHT_CTRL_PRESSED), alt = held & (LEFT_ALT_PRESSED | RIGHT_ALT_PRESSED);
    /* AltGr is both, and makes a character of its own. */
    if (ctrl && alt && ch >= 32) ctrl = alt = false;
    int m = 1 + shift + alt * 2 + ctrl * 4;
    static const struct { WORD vk; char end; int number; } SPECIAL[] = {
        {VK_UP, 'A', 0}, {VK_DOWN, 'B', 0}, {VK_RIGHT, 'C', 0}, {VK_LEFT, 'D', 0}, {VK_HOME, 'H', 0}, {VK_END, 'F', 0},
        {VK_F1, 'P', 0}, {VK_F2, 'Q', 0}, {VK_F3, 'R', 0}, {VK_F4, 'S', 0},
        {VK_INSERT, 0, 2}, {VK_DELETE, 0, 3}, {VK_PRIOR, 0, 5}, {VK_NEXT, 0, 6},
        {VK_F5, 0, 15}, {VK_F6, 0, 17}, {VK_F7, 0, 18}, {VK_F8, 0, 19}, {VK_F9, 0, 20}, {VK_F10, 0, 21}, {VK_F11, 0, 23}, {VK_F12, 0, 24},
    };
    for (size_t i = 0; i < sizeof SPECIAL / sizeof SPECIAL[0]; i++) {
        if (SPECIAL[i].vk != vk || ch) continue;
        if (SPECIAL[i].end) code(c, "\x1b[1;%d%c", m, SPECIAL[i].end);
        else code(c, "\x1b[%d;%d~", SPECIAL[i].number, m);
        return;
    }
    if (vk == VK_ESCAPE) return code(c, "\x1b[27;%du", m);
    if (vk == VK_APPS) return code(c, "\x1b[57363;%du", m);
    if (vk == VK_RETURN) return m == 1 ? code(c, "\r") : code(c, "\x1b[13;%du", m);
    if (vk == VK_BACK) return m == 1 ? code(c, "\x7f") : code(c, "\x1b[127;%du", m);
    if (vk == VK_TAB) return m == 1 ? code(c, "\t") : m == 2 ? code(c, "\x1b[Z") : code(c, "\x1b[9;%du", m);
    if ((ctrl || alt) && vk) {
        /* The key as it is without what is held. */
        UINT key = MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR) & 0x7FFFFFFF;
        if (vk == VK_SPACE) key = ' ';
        if (key >= 'A' && key <= 'Z') key += 'a' - 'A';
        if (key >= 32) code(c, "\x1b[%u;%du", key, m);
        return;
    }
    if (ch) text_code(c, &ch, 1);
}

static void mouse_code(codes *c, const MOUSE_EVENT_RECORD *e) {
    static DWORD down;
    CONSOLE_SCREEN_BUFFER_INFO i;
    if (!GetConsoleScreenBufferInfo(con_out, &i)) return;
    int x = e->dwMousePosition.X - i.srWindow.Left + 1, y = e->dwMousePosition.Y - i.srWindow.Top + 1;
    DWORD held = e->dwControlKeyState;
    int m = (held & SHIFT_PRESSED ? 4 : 0) + (held & (LEFT_ALT_PRESSED | RIGHT_ALT_PRESSED) ? 8 : 0) + (held & (LEFT_CTRL_PRESSED | RIGHT_CTRL_PRESSED) ? 16 : 0);
    short turned = (short)HIWORD(e->dwButtonState);
    if (e->dwEventFlags & MOUSE_WHEELED) return code(c, "\x1b[<%d;%d;%dM", (turned > 0 ? 64 : 65) + m, x, y);
    if (e->dwEventFlags & MOUSE_HWHEELED) return code(c, "\x1b[<%d;%d;%dM", (turned > 0 ? 67 : 66) + m, x, y);
    static const struct { DWORD bit; int number; } BUTTONS[] = {{FROM_LEFT_1ST_BUTTON_PRESSED, 0}, {FROM_LEFT_2ND_BUTTON_PRESSED, 1}, {RIGHTMOST_BUTTON_PRESSED, 2}};
    DWORD now = e->dwButtonState & 0xFFFF;
    int one = 3;
    for (int b = 2; b >= 0; b--) {
        DWORD bit = BUTTONS[b].bit;
        if ((now & bit) != (down & bit)) code(c, "\x1b[<%d;%d;%d%c", BUTTONS[b].number + m, x, y, now & bit ? 'M' : 'm');
        if (now & bit) one = BUTTONS[b].number;
    }
    down = now;
    if (e->dwEventFlags & MOUSE_MOVED) code(c, "\x1b[<%d;%d;%dM", 32 + one + m, x, y);
}

static void *read_keys(void *none) {
    (void)none;
    static codes c;
    HANDLE h[2] = {enough, con_in};
    int32_t w = 0, t = 0;
    terminal_size(&w, &t);
    for (;;) {
        if (WaitForMultipleObjects(2, h, FALSE, INFINITE) != WAIT_OBJECT_0 + 1) break;
        INPUT_RECORD r[128];
        DWORD n = 0;
        if (!ReadConsoleInputW(con_in, r, 128, &n)) break;
        for (DWORD i = 0; i < n; i++) {
            if (r[i].EventType == KEY_EVENT) {
                WORD times = r[i].Event.KeyEvent.wRepeatCount;
                do key_code(&c, &r[i].Event.KeyEvent);
                while (times-- > 1);
            }
            if (r[i].EventType == MOUSE_EVENT) mouse_code(&c, &r[i].Event.MouseEvent);
            if (r[i].EventType == FOCUS_EVENT) code(&c, r[i].Event.FocusEvent.bSetFocus ? "\x1b[I" : "\x1b[O");
        }
        codes_out(&c);
        /* Not every change of the window's size is told. */
        int32_t w2 = w, t2 = t;
        if (terminal_size(&w2, &t2) && (w2 != w || t2 != t)) {
            w = w2;
            t = t2;
            tell_news(1);
        }
    }
    return NULL;
}

static bool keys_start(void) {
    ResetEvent(enough);
    return pthread_create(&reader, NULL, read_keys, NULL) == 0;
}

static void keys_stop(void) {
    SetEvent(enough);
    pthread_join(reader, NULL);
}

/* ---- taking the console and giving it back ----------------------------------- */

static void hold(void) {
    if (held < 0) return;
    if (real_out >= 0) (void)_dup2(held, 1);
    if (real_err >= 0) (void)_dup2(held, 2);
}

/* Shows what was held, and has what comes go where it went before. */
static void let_go(void) {
    if (held < 0) return;
    if (real_out >= 0) (void)_dup2(real_out, 1);
    if (real_err >= 0) (void)_dup2(real_err, 2);
    int64_t end = _lseeki64(held, 0, SEEK_END);
    if (end <= 0) return;
    int64_t at = end > MOST_HELD ? end - MOST_HELD : 0;
    char *all = malloc(MOST_HELD);
    ssize_t n = all ? pread(held, all, (size_t)(end - at), at) : 0;
    if (n > 0) out_utf8(all, (size_t)n);
    free(all);
    (void)_chsize_s(held, 0);
    (void)_lseeki64(held, 0, SEEK_SET);
}

static bool modes(void) {
    /* Without ENABLE_QUICK_EDIT_MODE the window selects nothing by the mouse,
       which the program gets when it asked for it. */
    return SetConsoleMode(con_out, ENABLE_PROCESSED_OUTPUT | ENABLE_WRAP_AT_EOL_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING | DISABLE_NEWLINE_AUTO_RETURN) && SetConsoleMode(con_in, ENABLE_WINDOW_INPUT | ENABLE_EXTENDED_FLAGS | (mouse ? ENABLE_MOUSE_INPUT : 0));
}

static bool take(void) {
    if (taken) return true;
    if (!modes()) {
        SetConsoleMode(con_out, out_before);
        SetConsoleMode(con_in, in_before);
        return false;
    }
    taken = true;
    hold();
    out_utf8((const char *)enter_codes, enter_len);
    return true;
}

static void give_back(void) {
    pthread_mutex_lock(&mu);
    if (taken) {
        taken = false;
        out_utf8((const char *)leave_codes, leave_len);
        FlushConsoleInputBuffer(con_in);
        SetConsoleMode(con_out, out_before);
        SetConsoleMode(con_in, in_before);
        let_go();
    }
    pthread_mutex_unlock(&mu);
}

static BOOL WINAPI on_control(DWORD what) {
    /* Ctrl+C is for the program that has the console. */
    if (lent && (what == CTRL_C_EVENT || what == CTRL_BREAK_EVENT)) return TRUE;
    give_back();
    if (terminal_at_death) terminal_at_death();
    return FALSE;
}

static LONG WINAPI on_fault(EXCEPTION_POINTERS *p) {
    give_back();
    return old_filter ? old_filter(p) : EXCEPTION_CONTINUE_SEARCH;
}

static void on_exit_too(void) {
    fflush(stdout);
    fflush(stderr);
    give_back();
}

static uint8_t *copy_of(const uint8_t *p, int64_t n) {
    uint8_t *out = malloc((size_t)n + 1);
    if (out && n > 0) memcpy(out, p, (size_t)n);
    return out;
}

/* A file that goes when it is closed. */
static int nameless_file(void) {
    wchar_t dir[MAX_PATH + 1], name[MAX_PATH + 1];
    if (!GetTempPathW(MAX_PATH + 1, dir) || !GetTempFileNameW(dir, L"ppl", 0, name)) return -1;
    HANDLE h = CreateFileW(name, GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE, NULL);
    if (h == INVALID_HANDLE_VALUE) return -1;
    return _open_osfhandle((intptr_t)h, _O_RDWR | _O_APPEND | _O_BINARY | _O_NOINHERIT);
}

static void close_all(void) {
    int *all[] = {&keys[0], &keys[1], &news[0], &news[1], &held, &real_out, &real_err};
    for (size_t i = 0; i < sizeof all / sizeof all[0]; i++) {
        if (*all[i] >= 0) close(*all[i]);
        *all[i] = -1;
    }
    if (con_in != INVALID_HANDLE_VALUE) CloseHandle(con_in);
    if (con_out != INVALID_HANDLE_VALUE) CloseHandle(con_out);
    if (enough) CloseHandle(enough);
    con_in = con_out = INVALID_HANDLE_VALUE;
    enough = NULL;
    free(enter_codes);
    free(leave_codes);
    enter_codes = leave_codes = NULL;
}

int32_t terminal_open(const uint8_t *enter, int64_t enter_n, const uint8_t *leave, int64_t leave_n) {
    if (is_open) return -2;
    mouse = false;
    con_in = CreateFileW(L"CONIN$", GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    con_out = CreateFileW(L"CONOUT$", GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    if (con_in == INVALID_HANDLE_VALUE || con_out == INVALID_HANDLE_VALUE || !GetConsoleMode(con_in, &in_before) || !GetConsoleMode(con_out, &out_before)) {
        close_all();
        return -1;
    }
    enter_codes = copy_of(enter, enter_n);
    leave_codes = copy_of(leave, leave_n);
    enter_len = (size_t)enter_n;
    /* The code that asks for every move of the mouse. */
    for (int64_t i = 0; i + 8 <= enter_n; i++) mouse = mouse || memcmp(enter + i, "\x1b[?1003h", 8) == 0;
    leave_len = (size_t)leave_n;
    enough = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!enter_codes || !leave_codes || !enough || pipe(keys) != 0 || pipe(news) != 0) {
        close_all();
        return ENOMEM;
    }
    fcntl(keys[0], F_SETFL, O_NONBLOCK);
    fcntl(news[0], F_SETFL, O_NONBLOCK);
    fcntl(news[1], F_SETFL, O_NONBLOCK);
    fflush(stdout);
    fflush(stderr);
    /* Only what goes to the console would spoil the screen. */
    DWORD mode;
    if (GetConsoleMode((HANDLE)_get_osfhandle(1), &mode)) real_out = fcntl(1, F_DUPFD_CLOEXEC, 3);
    if (GetConsoleMode((HANDLE)_get_osfhandle(2), &mode)) real_err = fcntl(2, F_DUPFD_CLOEXEC, 3);
    if (real_out >= 0 || real_err >= 0) held = nameless_file();
    news_bits = 0;
    part_n = 0;
    if (!take()) {
        /* A console from before Windows 10, which knows no codes. */
        close_all();
        return -1;
    }
    if (!keys_start()) {
        give_back();
        close_all();
        return EAGAIN;
    }
    if (!at_exit) {
        at_exit = atexit(on_exit_too) == 0;
        old_filter = SetUnhandledExceptionFilter(on_fault);
    }
    SetConsoleCtrlHandler(on_control, TRUE);
    is_open = true;
    return 0;
}

void terminal_close(void) {
    if (!is_open) return;
    is_open = false;
    keys_stop();
    fflush(stdout);
    fflush(stderr);
    give_back();
    SetConsoleCtrlHandler(on_control, FALSE);
    close_all();
}

/* ---- using it ---------------------------------------------------------------- */

int32_t terminal_fd(void) { return keys[0]; }
int32_t terminal_news_fd(void) { return news[0]; }

int32_t terminal_news(void) {
    uint8_t some[64];
    while (read(news[0], some, sizeof some) > 0) {
    }
    return __atomic_exchange_n(&news_bits, 0, __ATOMIC_ACQ_REL);
}

void terminal_wake(void) {
    if (news[1] >= 0) tell_news(4);
}

int32_t terminal_size(int32_t *width, int32_t *height) {
    CONSOLE_SCREEN_BUFFER_INFO i;
    if (!GetConsoleScreenBufferInfo(con_out, &i)) return 0;
    *width = i.srWindow.Right - i.srWindow.Left + 1;
    *height = i.srWindow.Bottom - i.srWindow.Top + 1;
    return *width > 0 && *height > 0;
}

static uint8_t came[65536];

int64_t terminal_read(void) {
    ssize_t n = read(keys[0], came, sizeof came);
    if (n > 0) return n;
    return n < 0 && errno == EAGAIN ? 0 : -1;
}

void *terminal_data(void) { return came; }

int64_t terminal_write(const uint8_t *from, int64_t n) {
    if (!is_open) return -1;
    if (n <= 0) return 0;
    const char *p = (const char *)from;
    size_t left = (size_t)n;
    /* The rest of the character that the last write began. */
    while (part_n > 0 && left > 0 && ((unsigned char)*p & 0xC0) == 0x80 && part_n < 4) {
        part[part_n++] = *p++;
        left--;
    }
    if (part_n > 0 && (left > 0 || part_n == 4)) {
        out_utf8(part, (size_t)part_n);
        part_n = 0;
    }
    /* A character that is not whole yet waits. */
    size_t tail = 0;
    while (tail < 3 && tail < left && ((unsigned char)p[left - 1 - tail] & 0xC0) == 0x80) tail++;
    if (tail < left && part_n == 0) {
        unsigned char c = (unsigned char)p[left - 1 - tail];
        size_t whole = c >= 0xF0 ? 4 : c >= 0xE0 ? 3 : c >= 0xC0 ? 2 : 1;
        if (whole > tail + 1) {
            part_n = (int)tail + 1;
            memcpy(part, p + left - part_n, (size_t)part_n);
            left -= (size_t)part_n;
        }
    }
    out_utf8(p, left);
    return n;
}

/* A program of Windows cannot be stopped and go on. */
void terminal_stop(void) {}

int64_t terminal_signs(void) { return 0; }

int32_t terminal_copy(const char *text) {
    int n = MultiByteToWideChar(CP_UTF8, 0, text, -1, NULL, 0);
    HGLOBAL g = GlobalAlloc(GMEM_MOVEABLE, sizeof(wchar_t) * (size_t)n * 2);
    wchar_t *raw = malloc(sizeof(wchar_t) * (size_t)n);
    wchar_t *to = g ? GlobalLock(g) : NULL;
    bool ok = false;
    if (to && raw) {
        MultiByteToWideChar(CP_UTF8, 0, text, -1, raw, n);
        for (int i = 0; i < n; i++) {
            if (raw[i] == L'\n' && (i == 0 || raw[i - 1] != L'\r')) *to++ = L'\r';
            *to++ = raw[i];
        }
        GlobalUnlock(g);
        if (OpenClipboard(NULL)) {
            EmptyClipboard();
            ok = SetClipboardData(CF_UNICODETEXT, g) != NULL;
            CloseClipboard();
        }
    }
    free(raw);
    if (!ok && g) GlobalFree(g);
    return 1;
}

int32_t terminal_run(const uint8_t *args, int64_t length, const char *dir) {
    size_t count = 0;
    for (int64_t i = 0; i < length; i++) count += args[i] == 0;
    char **list = calloc(count + 1, sizeof *list);
    if (!is_open || !list || count == 0) {
        free(list);
        return -EINVAL;
    }
    const uint8_t *at = args;
    for (size_t i = 0; i < count; i++) {
        list[i] = (char *)at;
        at += strlen(list[i]) + 1;
    }
    keys_stop();
    lent = true;
    fflush(stdout);
    fflush(stderr);
    give_back();
    HANDLE i2 = CreateFileW(L"CONIN$", GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    HANDLE o2 = CreateFileW(L"CONOUT$", GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    int in = _open_osfhandle((intptr_t)i2, _O_RDONLY | _O_BINARY | _O_NOINHERIT), out = _open_osfhandle((intptr_t)o2, _O_WRONLY | _O_BINARY | _O_NOINHERIT);
    int what = 0, status = 0;
    int pid = ppl_w_spawn(list, ppl_w_environ(), *dir ? dir : NULL, in, out, out, PPL_W_FRONT, &what);
    int e = pid < 0 ? errno : 0;
    if (pid >= 0) waitpid(pid, &status, 0);
    close(in);
    close(out);
    free(list);
    pthread_mutex_lock(&mu);
    /* What it may have left as it was. */
    GetConsoleMode(con_in, &in_before);
    take();
    pthread_mutex_unlock(&mu);
    lent = false;
    keys_start();
    tell_news(2 | 1);
    return e != 0 ? -e : status;
}
