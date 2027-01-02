/* What std.ui uses of SDL3, for the program to load while it runs: SDL3 does
   not have to be there when a program is built, nor on a computer where the
   program opens in a terminal. SDL3 keeps its binary interface, so what is
   declared here stays right; `cargo test --test ui` compares it with SDL3's own
   headers (UI_SDL_HEADERS) where they are installed.

   A function is called by its SDL name, through `ui_sdl`, which
   `ui_sdl_load` fills. A program for Windows has SDL3 in it, and calls it as
   it is; so does one for Linux that needs no shared library (UI_SDL_INSIDE). */
#ifndef UI_SDL_H
#define UI_SDL_H

#include <stdbool.h>
#include <stdint.h>

#ifdef UI_SDL_HEADERS
#include <SDL3/SDL.h>
#else

#if defined(_WIN32)
#define SDLCALL __cdecl
#else
#define SDLCALL
#endif

typedef struct SDL_Window SDL_Window;
typedef struct SDL_Cursor SDL_Cursor;
typedef uint32_t SDL_WindowID;
typedef uint64_t SDL_WindowFlags;
typedef uint32_t SDL_InitFlags;
typedef uint32_t SDL_Keycode;
typedef uint16_t SDL_Keymod;
typedef int SDL_EventAction;
typedef int SDL_HintPriority;
typedef int SDL_PixelFormat;
typedef int SDL_SystemCursor;

typedef struct { int x, y, w, h; } SDL_Rect;
typedef uint32_t SDL_DisplayID;

typedef struct SDL_Surface {
    uint32_t flags;
    SDL_PixelFormat format;
    int w, h, pitch;
    void *pixels;
    int refcount;
    void *reserved;
} SDL_Surface;

/* The head of every event. */
#define UI_SDL_EVENT uint32_t type; uint32_t reserved; uint64_t timestamp; SDL_WindowID windowID

typedef struct { UI_SDL_EVENT; int32_t data1, data2; } SDL_WindowEvent;
typedef struct { UI_SDL_EVENT; uint32_t which; int scancode; SDL_Keycode key; SDL_Keymod mod; uint16_t raw; bool down, repeat; } SDL_KeyboardEvent;
typedef struct { UI_SDL_EVENT; const char *text; } SDL_TextInputEvent;
typedef struct { UI_SDL_EVENT; uint32_t which, state; float x, y, xrel, yrel; } SDL_MouseMotionEvent;
typedef struct { UI_SDL_EVENT; uint32_t which; uint8_t button; bool down; uint8_t clicks, padding; float x, y; } SDL_MouseButtonEvent;
typedef struct { UI_SDL_EVENT; uint32_t which; float x, y; int direction; float mouse_x, mouse_y; int32_t integer_x, integer_y; } SDL_MouseWheelEvent;
typedef struct { UI_SDL_EVENT; int32_t code; void *data1, *data2; } SDL_UserEvent;

typedef union SDL_Event {
    uint32_t type;
    SDL_WindowEvent window;
    SDL_KeyboardEvent key;
    SDL_TextInputEvent text;
    SDL_MouseMotionEvent motion;
    SDL_MouseButtonEvent button;
    SDL_MouseWheelEvent wheel;
    SDL_UserEvent user;
    uint8_t padding[128];
} SDL_Event;

typedef struct { const char *name, *pattern; } SDL_DialogFileFilter;
typedef void (SDLCALL *SDL_DialogFileCallback)(void *userdata, const char *const *files, int filter);

typedef bool (SDLCALL *SDL_EventFilter)(void *userdata, SDL_Event *event);

#define SDL_INIT_VIDEO 0x20u
#define SDL_WINDOWPOS_CENTERED 0x2fff0000u
#define SDL_WINDOW_RESIZABLE 0x20u
#define SDL_WINDOW_OCCLUDED 0x4u
#define SDL_WINDOW_HIDDEN 0x8u
#define SDL_WINDOW_MINIMIZED 0x40u
#define SDL_WINDOW_MAXIMIZED 0x80u
#define SDL_WINDOW_HIGH_PIXEL_DENSITY 0x2000u
#define SDL_EVENT_FIRST 0x0u
#define SDL_EVENT_QUIT 0x100u
#define SDL_EVENT_WINDOW_SHOWN 0x202u
#define SDL_EVENT_WINDOW_EXPOSED 0x204u
#define SDL_EVENT_WINDOW_RESIZED 0x206u
#define SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED 0x207u
#define SDL_EVENT_WINDOW_MOUSE_LEAVE 0x20du
#define SDL_EVENT_WINDOW_FOCUS_GAINED 0x20eu
#define SDL_EVENT_WINDOW_FOCUS_LOST 0x20fu
#define SDL_EVENT_WINDOW_CLOSE_REQUESTED 0x210u
#define SDL_EVENT_WINDOW_DISPLAY_SCALE_CHANGED 0x214u
#define SDL_EVENT_KEY_DOWN 0x300u
#define SDL_EVENT_KEY_UP 0x301u
#define SDL_EVENT_TEXT_INPUT 0x303u
#define SDL_EVENT_MOUSE_MOTION 0x400u
#define SDL_EVENT_MOUSE_BUTTON_DOWN 0x401u
#define SDL_EVENT_MOUSE_BUTTON_UP 0x402u
#define SDL_EVENT_MOUSE_WHEEL 0x403u
#define SDL_EVENT_LAST 0xffffu
#define SDL_PEEKEVENT 0x1u
#define SDL_GETEVENT 0x2u
#define SDL_MOUSEWHEEL_FLIPPED 0x1u
#define SDL_BUTTON_LEFT 0x1u
#define SDL_BUTTON_MIDDLE 0x2u
#define SDL_BUTTON_RIGHT 0x3u
#define SDL_KMOD_SHIFT 0x3u
#define SDL_KMOD_CTRL 0xc0u
#define SDL_KMOD_ALT 0x300u
#define SDL_KMOD_GUI 0xc00u
#define SDL_HINT_DEFAULT 0x0u
#define SDL_PIXELFORMAT_XRGB8888 0x16161804u
#define SDL_PIXELFORMAT_ARGB8888 0x16362004u
#define SDL_SYSTEM_CURSOR_DEFAULT 0x0u
#define SDL_SYSTEM_CURSOR_TEXT 0x1u
#define SDL_SYSTEM_CURSOR_WAIT 0x2u
#define SDL_SYSTEM_CURSOR_CROSSHAIR 0x3u
#define SDL_SYSTEM_CURSOR_PROGRESS 0x4u
#define SDL_SYSTEM_CURSOR_NWSE_RESIZE 0x5u
#define SDL_SYSTEM_CURSOR_NESW_RESIZE 0x6u
#define SDL_SYSTEM_CURSOR_POINTER 0xbu
#define SDL_SYSTEM_CURSOR_NOT_ALLOWED 0xau
#define SDL_SYSTEM_CURSOR_MOVE 0x9u
#define SDL_SYSTEM_CURSOR_EW_RESIZE 0x7u
#define SDL_SYSTEM_CURSOR_NS_RESIZE 0x8u
#define SDLK_RETURN 0xdu
#define SDLK_KP_ENTER 0x40000058u
#define SDLK_BACKSPACE 0x8u
#define SDLK_DELETE 0x7fu
#define SDLK_TAB 0x9u
#define SDLK_ESCAPE 0x1bu
#define SDLK_SPACE 0x20u
#define SDLK_LEFT 0x40000050u
#define SDLK_RIGHT 0x4000004fu
#define SDLK_UP 0x40000052u
#define SDLK_DOWN 0x40000051u
#define SDLK_HOME 0x4000004au
#define SDLK_END 0x4000004du
#define SDLK_PAGEUP 0x4000004bu
#define SDLK_PAGEDOWN 0x4000004eu
#define SDLK_INSERT 0x40000049u
#define SDLK_APPLICATION 0x40000065u
#define SDLK_MENU 0x40000076u
#define SDLK_LSHIFT 0x400000e1u
#define SDLK_RSHIFT 0x400000e5u
#define SDLK_LCTRL 0x400000e0u
#define SDLK_RCTRL 0x400000e4u
#define SDLK_LALT 0x400000e2u
#define SDLK_RALT 0x400000e6u
#define SDLK_LGUI 0x400000e3u
#define SDLK_RGUI 0x400000e7u
#define SDLK_F1 0x4000003au
#define SDLK_F12 0x40000045u
#define SDL_HINT_APP_NAME "SDL_APP_NAME"
#define SDL_HINT_VIDEO_DRIVER "SDL_VIDEO_DRIVER"
#define SDL_HINT_FRAMEBUFFER_ACCELERATION "SDL_FRAMEBUFFER_ACCELERATION"
#define SDL_PROP_APP_METADATA_IDENTIFIER_STRING "SDL.app.metadata.identifier"

#endif

/* Each function: what it gives, its name, and what it takes. */
#define UI_SDL_FUNCTIONS(X) \
    X(bool, SDL_SetAppMetadataProperty, (const char *name, const char *value)) \
    X(bool, SDL_OpenURL, (const char *url)) \
    X(const char *, SDL_GetBasePath, (void)) \
    X(uint32_t, SDL_RegisterEvents, (int numevents)) \
    X(bool, SDL_SetHint, (const char *name, const char *value)) \
    X(bool, SDL_SetHintWithPriority, (const char *name, const char *value, SDL_HintPriority priority)) \
    X(bool, SDL_Init, (SDL_InitFlags flags)) \
    X(void, SDL_Quit, (void)) \
    X(const char *, SDL_GetError, (void)) \
    X(const char *, SDL_GetCurrentVideoDriver, (void)) \
    X(SDL_Window *, SDL_CreateWindow, (const char *title, int w, int h, SDL_WindowFlags flags)) \
    X(void, SDL_DestroyWindow, (SDL_Window *window)) \
    X(bool, SDL_StartTextInput, (SDL_Window *window)) \
    X(bool, SDL_HideWindow, (SDL_Window *window)) \
    X(bool, SDL_ShowWindow, (SDL_Window *window)) \
    X(bool, SDL_SyncWindow, (SDL_Window *window)) \
    X(SDL_WindowID, SDL_GetWindowID, (SDL_Window *window)) \
    X(SDL_Window *, SDL_GetWindowFromID, (SDL_WindowID id)) \
    X(bool, SDL_SetWindowTitle, (SDL_Window *window, const char *title)) \
    X(bool, SDL_GetWindowSize, (SDL_Window *window, int *w, int *h)) \
    X(bool, SDL_SetWindowPosition, (SDL_Window *window, int x, int y)) \
    X(bool, SDL_SetWindowSize, (SDL_Window *window, int w, int h)) \
    X(bool, SDL_SetWindowMinimumSize, (SDL_Window *window, int min_w, int min_h)) \
    X(bool, SDL_MaximizeWindow, (SDL_Window *window)) \
    X(SDL_WindowFlags, SDL_GetWindowFlags, (SDL_Window *window)) \
    X(SDL_DisplayID, SDL_GetDisplayForWindow, (SDL_Window *window)) \
    X(bool, SDL_GetDisplayUsableBounds, (SDL_DisplayID displayID, SDL_Rect *rect)) \
    X(bool, SDL_GetWindowSizeInPixels, (SDL_Window *window, int *w, int *h)) \
    X(float, SDL_GetWindowDisplayScale, (SDL_Window *window)) \
    X(const char *, SDL_GetKeyName, (SDL_Keycode key)) \
    X(SDL_Keymod, SDL_GetModState, (void)) \
    X(void, SDL_PumpEvents, (void)) \
    X(int, SDL_PeepEvents, (SDL_Event *events, int numevents, SDL_EventAction action, uint32_t minType, uint32_t maxType)) \
    X(bool, SDL_WaitEvent, (SDL_Event *event)) \
    X(bool, SDL_WaitEventTimeout, (SDL_Event *event, int32_t timeoutMS)) \
    X(bool, SDL_PollEvent, (SDL_Event *event)) \
    X(bool, SDL_AddEventWatch, (SDL_EventFilter filter, void *userdata)) \
    X(bool, SDL_PushEvent, (SDL_Event *event)) \
    X(SDL_Surface *, SDL_CreateSurface, (int width, int height, SDL_PixelFormat format)) \
    X(SDL_Surface *, SDL_CreateSurfaceFrom, (int width, int height, SDL_PixelFormat format, void *pixels, int pitch)) \
    X(void, SDL_DestroySurface, (SDL_Surface *surface)) \
    X(bool, SDL_ClearSurface, (SDL_Surface *surface, float r, float g, float b, float a)) \
    X(bool, SDL_AddSurfaceAlternateImage, (SDL_Surface *surface, SDL_Surface *image)) \
    X(bool, SDL_SetWindowIcon, (SDL_Window *window, SDL_Surface *icon)) \
    X(bool, SDL_WindowHasSurface, (SDL_Window *window)) \
    X(SDL_Surface *, SDL_GetWindowSurface, (SDL_Window *window)) \
    X(bool, SDL_BlitSurface, (SDL_Surface *src, const SDL_Rect *srcrect, SDL_Surface *dst, const SDL_Rect *dstrect)) \
    X(bool, SDL_UpdateWindowSurface, (SDL_Window *window)) \
    X(bool, SDL_UpdateWindowSurfaceRects, (SDL_Window *window, const SDL_Rect *rects, int numrects)) \
    X(void, SDL_ShowSaveFileDialog, (SDL_DialogFileCallback callback, void *userdata, SDL_Window *window, const SDL_DialogFileFilter *filters, int nfilters, const char *default_location)) \
    X(void, SDL_ShowOpenFolderDialog, (SDL_DialogFileCallback callback, void *userdata, SDL_Window *window, const char *default_location, bool allow_many)) \
    X(void, SDL_ShowOpenFileDialog, (SDL_DialogFileCallback callback, void *userdata, SDL_Window *window, const SDL_DialogFileFilter *filters, int nfilters, const char *default_location, bool allow_many)) \
    X(char *, SDL_GetClipboardText, (void)) \
    X(bool, SDL_SetClipboardText, (const char *text)) \
    X(void, SDL_free, (void *mem)) \
    X(SDL_Cursor *, SDL_CreateSystemCursor, (SDL_SystemCursor id)) \
    X(SDL_Cursor *, SDL_CreateColorCursor, (SDL_Surface *surface, int hot_x, int hot_y)) \
    X(void, SDL_DestroyCursor, (SDL_Cursor *cursor)) \
    X(bool, SDL_ShowCursor, (void)) \
    X(bool, SDL_HideCursor, (void)) \
    X(bool, SDL_SetCursor, (SDL_Cursor *cursor)) \
    X(bool, SDL_SaveBMP, (SDL_Surface *surface, const char *file))

/* Makes SDL3 ready to call, once; false, and `why` filled, when it is not
   here. */
static bool ui_sdl_load(char *why, size_t why_n);

#if (defined(_WIN32) || defined(UI_SDL_INSIDE)) && !defined(UI_SDL_CHECK)
#ifndef UI_SDL_HEADERS
#define UI_SDL_DECLARE(gives, name, takes) extern gives SDLCALL name takes;
UI_SDL_FUNCTIONS(UI_SDL_DECLARE)
#endif
#else
#define UI_SDL_POINTER(gives, name, takes) gives (SDLCALL *p_##name) takes;
typedef struct { UI_SDL_FUNCTIONS(UI_SDL_POINTER) } ui_sdl_table;

static ui_sdl_table ui_sdl;

#ifndef UI_SDL_CHECK
#define SDL_SetAppMetadataProperty ui_sdl.p_SDL_SetAppMetadataProperty
#define SDL_OpenURL ui_sdl.p_SDL_OpenURL
#define SDL_GetBasePath ui_sdl.p_SDL_GetBasePath
#define SDL_RegisterEvents ui_sdl.p_SDL_RegisterEvents
#define SDL_SetHint ui_sdl.p_SDL_SetHint
#define SDL_SetHintWithPriority ui_sdl.p_SDL_SetHintWithPriority
#define SDL_Init ui_sdl.p_SDL_Init
#define SDL_Quit ui_sdl.p_SDL_Quit
#define SDL_GetError ui_sdl.p_SDL_GetError
#define SDL_GetCurrentVideoDriver ui_sdl.p_SDL_GetCurrentVideoDriver
#define SDL_CreateWindow ui_sdl.p_SDL_CreateWindow
#define SDL_DestroyWindow ui_sdl.p_SDL_DestroyWindow
#define SDL_StartTextInput ui_sdl.p_SDL_StartTextInput
#define SDL_HideWindow ui_sdl.p_SDL_HideWindow
#define SDL_ShowWindow ui_sdl.p_SDL_ShowWindow
#define SDL_SyncWindow ui_sdl.p_SDL_SyncWindow
#define SDL_GetWindowID ui_sdl.p_SDL_GetWindowID
#define SDL_GetWindowFromID ui_sdl.p_SDL_GetWindowFromID
#define SDL_SetWindowTitle ui_sdl.p_SDL_SetWindowTitle
#define SDL_GetWindowSize ui_sdl.p_SDL_GetWindowSize
#define SDL_SetWindowPosition ui_sdl.p_SDL_SetWindowPosition
#define SDL_SetWindowSize ui_sdl.p_SDL_SetWindowSize
#define SDL_SetWindowMinimumSize ui_sdl.p_SDL_SetWindowMinimumSize
#define SDL_MaximizeWindow ui_sdl.p_SDL_MaximizeWindow
#define SDL_GetWindowFlags ui_sdl.p_SDL_GetWindowFlags
#define SDL_GetDisplayForWindow ui_sdl.p_SDL_GetDisplayForWindow
#define SDL_GetDisplayUsableBounds ui_sdl.p_SDL_GetDisplayUsableBounds
#define SDL_GetWindowSizeInPixels ui_sdl.p_SDL_GetWindowSizeInPixels
#define SDL_GetWindowDisplayScale ui_sdl.p_SDL_GetWindowDisplayScale
#define SDL_GetKeyName ui_sdl.p_SDL_GetKeyName
#define SDL_GetModState ui_sdl.p_SDL_GetModState
#define SDL_PumpEvents ui_sdl.p_SDL_PumpEvents
#define SDL_PeepEvents ui_sdl.p_SDL_PeepEvents
#define SDL_WaitEvent ui_sdl.p_SDL_WaitEvent
#define SDL_WaitEventTimeout ui_sdl.p_SDL_WaitEventTimeout
#define SDL_PollEvent ui_sdl.p_SDL_PollEvent
#define SDL_AddEventWatch ui_sdl.p_SDL_AddEventWatch
#define SDL_PushEvent ui_sdl.p_SDL_PushEvent
#define SDL_CreateSurface ui_sdl.p_SDL_CreateSurface
#define SDL_CreateSurfaceFrom ui_sdl.p_SDL_CreateSurfaceFrom
#define SDL_DestroySurface ui_sdl.p_SDL_DestroySurface
#define SDL_ClearSurface ui_sdl.p_SDL_ClearSurface
#define SDL_AddSurfaceAlternateImage ui_sdl.p_SDL_AddSurfaceAlternateImage
#define SDL_SetWindowIcon ui_sdl.p_SDL_SetWindowIcon
#define SDL_WindowHasSurface ui_sdl.p_SDL_WindowHasSurface
#define SDL_GetWindowSurface ui_sdl.p_SDL_GetWindowSurface
#define SDL_BlitSurface ui_sdl.p_SDL_BlitSurface
#define SDL_UpdateWindowSurface ui_sdl.p_SDL_UpdateWindowSurface
#define SDL_UpdateWindowSurfaceRects ui_sdl.p_SDL_UpdateWindowSurfaceRects
#define SDL_ShowSaveFileDialog ui_sdl.p_SDL_ShowSaveFileDialog
#define SDL_ShowOpenFolderDialog ui_sdl.p_SDL_ShowOpenFolderDialog
#define SDL_ShowOpenFileDialog ui_sdl.p_SDL_ShowOpenFileDialog
#define SDL_GetClipboardText ui_sdl.p_SDL_GetClipboardText
#define SDL_SetClipboardText ui_sdl.p_SDL_SetClipboardText
#define SDL_free ui_sdl.p_SDL_free
#define SDL_CreateSystemCursor ui_sdl.p_SDL_CreateSystemCursor
#define SDL_CreateColorCursor ui_sdl.p_SDL_CreateColorCursor
#define SDL_DestroyCursor ui_sdl.p_SDL_DestroyCursor
#define SDL_ShowCursor ui_sdl.p_SDL_ShowCursor
#define SDL_HideCursor ui_sdl.p_SDL_HideCursor
#define SDL_SetCursor ui_sdl.p_SDL_SetCursor
#define SDL_SaveBMP ui_sdl.p_SDL_SaveBMP
#endif
#endif

#endif
