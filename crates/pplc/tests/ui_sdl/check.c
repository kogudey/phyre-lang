/* What lib/std/ui/ui_sdl.h declares of SDL3. Built twice, with that header's own
   declarations and with SDL3's (UI_SDL_HEADERS), it has to print the same; with
   the second the types of the functions are compared while it compiles. */
#include <stddef.h>
#include <stdio.h>
#define UI_SDL_CHECK 1
#include "ui_sdl.h"

#define S(t) printf(#t " %d\n", (int)sizeof(t));
#define O(t, f) printf(#t "." #f " %d\n", (int)offsetof(t, f));
#define N(x) printf(#x " %llu\n", (unsigned long long)(x));
#define T(x) printf(#x " %s\n", x);
#ifdef UI_SDL_HEADERS
#define F(gives, name, takes) { gives (SDLCALL *same) takes = name; printf(#name " %d\n", same != NULL); }
#else
#define F(gives, name, takes) printf(#name " 1\n");
#endif

int main(void) {
    S(SDL_Event) S(SDL_Surface) S(SDL_Rect) S(SDL_DialogFileFilter) S(SDL_Keymod) S(SDL_WindowFlags) S(SDL_InitFlags)
    O(SDL_Surface, format) O(SDL_Surface, w) O(SDL_Surface, h) O(SDL_Surface, pitch) O(SDL_Surface, pixels)
    O(SDL_Event, window.windowID) O(SDL_Event, key.key) O(SDL_Event, key.mod) O(SDL_Event, key.repeat) O(SDL_Event, text.text)
    O(SDL_Event, motion.state) O(SDL_Event, motion.x) O(SDL_Event, motion.y)
    O(SDL_Event, button.button) O(SDL_Event, button.clicks) O(SDL_Event, button.x) O(SDL_Event, button.y)
    O(SDL_Event, wheel.x) O(SDL_Event, wheel.y) O(SDL_Event, wheel.direction) O(SDL_Event, wheel.mouse_x) O(SDL_Event, wheel.mouse_y)
    O(SDL_Event, user.code) O(SDL_Event, user.data1)
    N(SDL_INIT_VIDEO) N(SDL_WINDOW_RESIZABLE) N(SDL_WINDOW_HIDDEN) N(SDL_WINDOW_MAXIMIZED) N(SDL_WINDOW_HIGH_PIXEL_DENSITY)
    N(SDL_EVENT_FIRST) N(SDL_EVENT_QUIT) N(SDL_EVENT_WINDOW_SHOWN) N(SDL_EVENT_WINDOW_EXPOSED)
    N(SDL_EVENT_WINDOW_RESIZED) N(SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED) N(SDL_EVENT_WINDOW_MOUSE_LEAVE) N(SDL_EVENT_WINDOW_FOCUS_GAINED)
    N(SDL_EVENT_WINDOW_FOCUS_LOST) N(SDL_EVENT_WINDOW_CLOSE_REQUESTED) N(SDL_EVENT_KEY_DOWN) N(SDL_EVENT_KEY_UP)
    N(SDL_EVENT_TEXT_INPUT) N(SDL_EVENT_MOUSE_MOTION) N(SDL_EVENT_MOUSE_BUTTON_DOWN) N(SDL_EVENT_MOUSE_BUTTON_UP)
    N(SDL_EVENT_MOUSE_WHEEL) N(SDL_EVENT_LAST) N(SDL_PEEKEVENT) N(SDL_GETEVENT)
    N(SDL_MOUSEWHEEL_FLIPPED) N(SDL_BUTTON_LEFT) N(SDL_BUTTON_MIDDLE) N(SDL_BUTTON_RIGHT)
    N(SDL_KMOD_SHIFT) N(SDL_KMOD_CTRL) N(SDL_KMOD_ALT) N(SDL_KMOD_GUI)
    N(SDL_HINT_DEFAULT) N(SDL_PIXELFORMAT_XRGB8888) N(SDL_PIXELFORMAT_ARGB8888) N(SDL_SYSTEM_CURSOR_DEFAULT)
    N(SDL_SYSTEM_CURSOR_TEXT) N(SDL_SYSTEM_CURSOR_WAIT) N(SDL_SYSTEM_CURSOR_POINTER) N(SDL_SYSTEM_CURSOR_NOT_ALLOWED)
    N(SDL_SYSTEM_CURSOR_MOVE) N(SDL_SYSTEM_CURSOR_EW_RESIZE) N(SDL_SYSTEM_CURSOR_NS_RESIZE) N(SDLK_RETURN)
    N(SDLK_KP_ENTER) N(SDLK_BACKSPACE) N(SDLK_DELETE) N(SDLK_TAB)
    N(SDLK_ESCAPE) N(SDLK_SPACE) N(SDLK_LEFT) N(SDLK_RIGHT)
    N(SDLK_UP) N(SDLK_DOWN) N(SDLK_HOME) N(SDLK_END)
    N(SDLK_PAGEUP) N(SDLK_PAGEDOWN) N(SDLK_INSERT) N(SDLK_APPLICATION)
    N(SDLK_MENU) N(SDLK_LSHIFT) N(SDLK_RSHIFT) N(SDLK_LCTRL)
    N(SDLK_RCTRL) N(SDLK_LALT) N(SDLK_RALT) N(SDLK_LGUI)
    N(SDLK_RGUI) N(SDLK_F1) N(SDLK_F12)
    T(SDL_HINT_VIDEO_DRIVER) T(SDL_HINT_APP_NAME) T(SDL_HINT_FRAMEBUFFER_ACCELERATION) T(SDL_PROP_APP_METADATA_IDENTIFIER_STRING)
    UI_SDL_FUNCTIONS(F)
    return 0;
}
