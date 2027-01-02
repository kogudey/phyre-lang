/* The POSIX that the runtime uses, over the Windows API: see ppl_win.h. It is
 * compiled on its own, so no other file sees the names of windows.h. */

#define WIN32_LEAN_AND_MEAN
#define UNICODE
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#include <windows.h>
#include <winioctl.h>
#include <wchar.h>
#include <pthread.h>
#include "ppl_win.h"

/* This file calls the C library itself. */
#undef open
#undef close
#undef read
#undef write
#undef fopen
#undef fread
#undef fwrite
#undef fflush
#undef getc
#undef getenv
#undef signal
#undef raise
#undef strerror

struct ppl_w_net ppl_w_net;

BOOLEAN NTAPI SystemFunction036(PVOID to, ULONG n); /* RtlGenRandom */

/* ---- texts and errors */

static void oom(void) {
    static const char what[] = "panic: out of memory\n";
    DWORD n;
    WriteFile(GetStdHandle(STD_ERROR_HANDLE), what, sizeof what - 1, &n, NULL);
    _exit(101);
}

static void *room(size_t n) {
    void *p = malloc(n ? n : 1);
    if (!p) oom();
    return p;
}

static int why(DWORD e) {
    switch (e) {
    case ERROR_FILE_NOT_FOUND:
    case ERROR_PATH_NOT_FOUND:
    case ERROR_INVALID_NAME:
    case ERROR_INVALID_DRIVE:
    case ERROR_BAD_PATHNAME:
    case ERROR_BAD_NETPATH:
    case ERROR_BAD_NET_NAME:
    case ERROR_NOT_READY:
        return ENOENT;
    case ERROR_ACCESS_DENIED:
    case ERROR_SHARING_VIOLATION:
    case ERROR_LOCK_VIOLATION:
    case ERROR_WRITE_PROTECT:
    case ERROR_DELETE_PENDING:
    case ERROR_PRIVILEGE_NOT_HELD:
    case ERROR_CURRENT_DIRECTORY:
    case ERROR_ELEVATION_REQUIRED:
        return EACCES;
    case ERROR_FILE_EXISTS:
    case ERROR_ALREADY_EXISTS:
        return EEXIST;
    case ERROR_DIR_NOT_EMPTY:
        return ENOTEMPTY;
    case ERROR_DIRECTORY:
        return ENOTDIR;
    case ERROR_NOT_ENOUGH_MEMORY:
    case ERROR_OUTOFMEMORY:
        return ENOMEM;
    case ERROR_DISK_FULL:
    case ERROR_HANDLE_DISK_FULL:
        return ENOSPC;
    case ERROR_TOO_MANY_OPEN_FILES:
        return EMFILE;
    case ERROR_INVALID_HANDLE:
        return EBADF;
    case ERROR_BROKEN_PIPE:
    case ERROR_NO_DATA:
    case ERROR_PIPE_NOT_CONNECTED:
        return EPIPE;
    case ERROR_NOT_SAME_DEVICE:
        return EXDEV;
    case ERROR_FILENAME_EXCED_RANGE:
        return ENAMETOOLONG;
    case ERROR_BAD_EXE_FORMAT:
    case ERROR_EXE_MACHINE_TYPE_MISMATCH:
        return ENOEXEC;
    case ERROR_CANT_RESOLVE_FILENAME:
        return ELOOP;
    case ERROR_INVALID_PARAMETER:
        return EINVAL;
    }
    return EIO;
}

static int fails(void) {
    errno = why(GetLastError());
    return -1;
}

const char *ppl_w_strerror(int e) {
    switch (e) {
    case EADDRINUSE: return "Address already in use";
    case EADDRNOTAVAIL: return "Cannot assign requested address";
    case EAFNOSUPPORT: return "Address family not supported by protocol";
    case EALREADY: return "Operation already in progress";
    case ECANCELED: return "Operation canceled";
    case ECONNABORTED: return "Software caused connection abort";
    case ECONNREFUSED: return "Connection refused";
    case ECONNRESET: return "Connection reset by peer";
    case EDESTADDRREQ: return "Destination address required";
    case EHOSTUNREACH: return "No route to host";
    case EINPROGRESS: return "Operation now in progress";
    case EISCONN: return "Transport endpoint is already connected";
    case ELOOP: return "Too many levels of symbolic links";
    case EMSGSIZE: return "Message too long";
    case ENETDOWN: return "Network is down";
    case ENETRESET: return "Network dropped connection on reset";
    case ENETUNREACH: return "Network is unreachable";
    case ENOBUFS: return "No buffer space available";
    case ENOPROTOOPT: return "Protocol not available";
    case ENOTCONN: return "Transport endpoint is not connected";
    case ENOTSOCK: return "Socket operation on non-socket";
    case EOPNOTSUPP: return "Operation not supported";
    case EPROTONOSUPPORT: return "Protocol not supported";
    case EPROTOTYPE: return "Protocol wrong type for socket";
    case ETIMEDOUT: return "Connection timed out";
    case EWOULDBLOCK: return "Resource temporarily unavailable";
    }
    return strerror(e);
}

/* UTF-16 from malloc; bytes that are no UTF-8 become U+FFFD. */
static wchar_t *wide(const char *s) {
    int n = MultiByteToWideChar(CP_UTF8, 0, s, -1, NULL, 0);
    wchar_t *w = room(sizeof *w * (size_t)(n + 1));
    if (n <= 0 || !MultiByteToWideChar(CP_UTF8, 0, s, -1, w, n)) w[0] = 0;
    return w;
}

/* UTF-8 from malloc. */
static char *narrow(const wchar_t *w) {
    int n = WideCharToMultiByte(CP_UTF8, 0, w, -1, NULL, 0, NULL, NULL);
    char *s = room((size_t)n + 1);
    if (n <= 0 || !WideCharToMultiByte(CP_UTF8, 0, w, -1, s, n, NULL, NULL)) s[0] = 0;
    return s;
}

static void slashes(char *s) {
    for (; *s; s++)
        if (*s == '\\') *s = '/';
}

/* The path as the system takes it, from malloc. One that is too long for
 * the old limit of 260 characters gets the form that has none. */
static wchar_t *wide_path(const char *s) {
    if (strcmp(s, "/dev/null") == 0) return wide("NUL");
    wchar_t *w = wide(s);
    size_t n = 0;
    for (; w[n]; n++)
        if (w[n] == L'/') w[n] = L'\\';
    if (n < 240 || wcsncmp(w, L"\\\\?\\", 4) == 0) {
        /* The prefix takes the path as it is, and a relative one is made
         * long by the folder that it is in. */
        DWORD all = n < 240 ? GetFullPathNameW(w, 0, NULL, NULL) : 0;
        if (all < 248) return w;
    }
    DWORD all = GetFullPathNameW(w, 0, NULL, NULL);
    wchar_t *full = room(sizeof *full * (all + 16));
    wchar_t *at = full + 8;
    if (!all || !GetFullPathNameW(w, all, at, NULL)) {
        free(full);
        return w;
    }
    free(w);
    if (at[0] == L'\\' && at[1] == L'\\') {
        /* \\server\share becomes \\?\UNC\server\share. */
        wmemmove(full + 7, at + 1, wcslen(at));
        wmemcpy(full, L"\\\\?\\UNC", 7);
    } else {
        wmemmove(full + 4, at, wcslen(at) + 1);
        wmemcpy(full, L"\\\\?\\", 4);
    }
    return full;
}

/* ---- descriptors */

#define MAX_FD 8192
static unsigned char calm[MAX_FD];  /* told not to wait */
static ULONGLONG full_at[MAX_FD];   /* when a pipe had no room */

static HANDLE handle_of(int fd) {
    if (fd >= PPL_W_SOCKET) return (HANDLE)(intptr_t)(fd - PPL_W_SOCKET);
    if (fd < 0 || fd >= MAX_FD) return INVALID_HANDLE_VALUE;
    HANDLE h = (HANDLE)_get_osfhandle(fd);
    return h == (HANDLE)-2 ? INVALID_HANDLE_VALUE : h;
}

static bool is_console(HANDLE h) {
    DWORD mode;
    return h && h != INVALID_HANDLE_VALUE && GetConsoleMode(h, &mode);
}

int ppl_w_open(const char *path, int flags, ...) {
    DWORD access = (flags & O_RDWR) ? GENERIC_READ | GENERIC_WRITE : (flags & O_WRONLY) ? GENERIC_WRITE : GENERIC_READ;
    /* Without the right to write elsewhere, each write goes to the end. */
    if (flags & O_APPEND) access = (access & ~(DWORD)GENERIC_WRITE) | FILE_APPEND_DATA | FILE_WRITE_ATTRIBUTES | SYNCHRONIZE;
    DWORD how = (flags & O_CREAT) ? ((flags & O_EXCL) ? CREATE_NEW : (flags & O_TRUNC) ? CREATE_ALWAYS : OPEN_ALWAYS) : (flags & O_TRUNC) ? TRUNCATE_EXISTING : OPEN_EXISTING;
    DWORD more = FILE_ATTRIBUTE_NORMAL;
    if (flags & O_DIRECTORY) more |= FILE_FLAG_BACKUP_SEMANTICS;
    if (flags & O_NOFOLLOW) more |= FILE_FLAG_OPEN_REPARSE_POINT;
    wchar_t *w = wide_path(path);
    HANDLE h = CreateFileW(w, access, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, how, more, NULL);
    if (h == INVALID_HANDLE_VALUE) {
        fails();
        DWORD a = GetFileAttributesW(w);
        /* The system calls a folder a file without permission. */
        if (a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_DIRECTORY)) errno = (flags & O_EXCL) ? EEXIST : EISDIR;
        free(w);
        return -1;
    }
    free(w);
    int fd = _open_osfhandle((intptr_t)h, (flags & (O_APPEND | O_RDWR | O_WRONLY)) | _O_BINARY | _O_NOINHERIT);
    if (fd < 0) {
        CloseHandle(h);
        errno = EMFILE;
        return -1;
    }
    if (fd < MAX_FD) calm[fd] = 0;
    return fd;
}

int ppl_w_close(int fd) {
    if (fd >= PPL_W_SOCKET && ppl_w_net.shut) return ppl_w_net.shut(fd);
    if (fd >= 0 && fd < MAX_FD) calm[fd] = 0;
    return _close(fd);
}

FILE *ppl_w_fopen(const char *path, const char *mode) {
    bool plus = strchr(mode, '+') != NULL;
    int flags = mode[0] == 'r' ? (plus ? O_RDWR : O_RDONLY) : (plus ? O_RDWR : O_WRONLY) | O_CREAT | (mode[0] == 'a' ? O_APPEND : O_TRUNC);
    int fd = ppl_w_open(path, flags);
    if (fd < 0) return NULL;
    char m[4] = {mode[0], 'b', plus ? '+' : 0, 0};
    FILE *f = _fdopen(fd, m);
    if (!f) _close(fd);
    return f;
}

/* What was typed: the console gives UTF-16, and only whole lines. */
static char typed[16384];
static size_t typed_at, typed_n;
static wchar_t half; /* the first part of a character of two */

/* Waits for a line; false at the end (Ctrl+Z) or for an error. */
static bool type_line(HANDLE h) {
    wchar_t w[4096];
    DWORD got = 0;
    size_t from = 0;
    if (half) {
        w[from++] = half;
        half = 0;
    }
    if (!ReadConsoleW(h, w + from, (DWORD)(4096 - from), &got, NULL)) return false;
    size_t n = from + got;
    if (got == 0) {
        /* Ctrl+C: the handler ends the program, or it goes on. */
        typed_at = typed_n = 0;
        return GetLastError() == ERROR_OPERATION_ABORTED;
    }
    if (w[0] == 0x1A) return false;
    if (n && w[n - 1] >= 0xD800 && w[n - 1] <= 0xDBFF) half = w[--n];
    int k = n ? WideCharToMultiByte(CP_UTF8, 0, w, (int)n, typed, sizeof typed, NULL, NULL) : 0;
    typed_at = 0;
    typed_n = 0;
    for (int i = 0; i < k; i++)
        if (typed[i] != '\r' || i + 1 == k || typed[i + 1] != '\n') typed[typed_n++] = typed[i];
    return true;
}

static ssize_t read_typed(HANDLE h, void *to, size_t n) {
    while (typed_at == typed_n)
        if (!type_line(h)) return 0;
    size_t left = typed_n - typed_at;
    if (n > left) n = left;
    memcpy(to, typed + typed_at, n);
    typed_at += n;
    return (ssize_t)n;
}

ssize_t ppl_w_read(int fd, void *to, size_t n) {
    if (fd >= PPL_W_SOCKET && ppl_w_net.get) return ppl_w_net.get(fd, to, n, 0);
    HANDLE h = handle_of(fd);
    if (h == INVALID_HANDLE_VALUE) {
        errno = EBADF;
        return -1;
    }
    if (n > (1u << 30)) n = 1u << 30;
    if (is_console(h)) return read_typed(h, to, n);
    if (calm[fd] && GetFileType(h) == FILE_TYPE_PIPE) {
        DWORD there = 0;
        if (!PeekNamedPipe(h, NULL, 0, NULL, &there, NULL)) {
            if (GetLastError() == ERROR_BROKEN_PIPE) return 0;
            return fails();
        }
        if (!there) {
            errno = EAGAIN;
            return -1;
        }
    }
    DWORD got = 0;
    if (!ReadFile(h, to, (DWORD)n, &got, NULL)) {
        DWORD e = GetLastError();
        if (e == ERROR_BROKEN_PIPE || e == ERROR_HANDLE_EOF) return 0;
        return fails();
    }
    return got;
}

/* The place of the file does not move. */
ssize_t ppl_w_pread(int fd, void *to, size_t n, int64_t at) {
    HANDLE h = handle_of(fd);
    if (h == INVALID_HANDLE_VALUE) {
        errno = EBADF;
        return -1;
    }
    LARGE_INTEGER zero = {.QuadPart = 0}, was;
    if (!SetFilePointerEx(h, zero, &was, FILE_CURRENT)) return fails();
    OVERLAPPED o = {.Offset = (DWORD)at, .OffsetHigh = (DWORD)(at >> 32)};
    DWORD got = 0;
    BOOL ok = ReadFile(h, to, (DWORD)(n > (1u << 30) ? 1u << 30 : n), &got, &o);
    DWORD e = ok ? 0 : GetLastError();
    SetFilePointerEx(h, was, NULL, FILE_BEGIN);
    if (ok || e == ERROR_HANDLE_EOF) return got;
    errno = why(e);
    return -1;
}

ssize_t ppl_w_write(int fd, const void *from, size_t n) {
    if (fd >= PPL_W_SOCKET && ppl_w_net.put) return ppl_w_net.put(fd, from, n, 0);
    HANDLE h = handle_of(fd);
    if (h == INVALID_HANDLE_VALUE) {
        errno = EBADF;
        return -1;
    }
    if (n > (1u << 30)) n = 1u << 30;
    bool pipe_ = calm[fd] && GetFileType(h) == FILE_TYPE_PIPE;
    for (size_t part = n;; part /= 2) {
        DWORD done = 0;
        if (!WriteFile(h, from, (DWORD)part, &done, NULL)) return fails();
        if (done || !n || !pipe_) return done;
        /* A pipe that may not wait takes nothing when it has no room for
         * all of it. */
        if (part <= 1) {
            full_at[fd] = GetTickCount64();
            errno = EAGAIN;
            return -1;
        }
    }
}

int ppl_w_pipe(int ends[2]) { return _pipe(ends, 65536, _O_BINARY | _O_NOINHERIT); }

int ppl_w_fcntl(int fd, int what, ...) {
    va_list more;
    va_start(more, what);
    int v = what == F_GETFD || what == F_GETFL ? 0 : va_arg(more, int);
    va_end(more);
    if (fd >= PPL_W_SOCKET) {
        /* No socket waits by itself, and none is passed on. */
        if (what != F_DUPFD_CLOEXEC) return 0;
        errno = EOPNOTSUPP;
        return -1;
    }
    HANDLE h = handle_of(fd);
    if (h == INVALID_HANDLE_VALUE) {
        errno = EBADF;
        return -1;
    }
    if (what == F_GETFL) return calm[fd] ? O_NONBLOCK : 0;
    if (what == F_SETFL) {
        calm[fd] = (v & O_NONBLOCK) != 0;
        if (GetFileType(h) == FILE_TYPE_PIPE) {
            DWORD mode = PIPE_READMODE_BYTE | (calm[fd] ? PIPE_NOWAIT : PIPE_WAIT);
            SetNamedPipeHandleState(h, &mode, NULL, NULL);
        }
        return 0;
    }
    if (what == F_DUPFD_CLOEXEC) {
        int low[8], n = 0, to = -1;
        while (n < 8) {
            to = _dup(fd);
            if (to < 0 || to >= v) break;
            low[n++] = to;
            to = -1;
        }
        int e = errno;
        while (n > 0) _close(low[--n]);
        if (to >= 0) SetHandleInformation((HANDLE)_get_osfhandle(to), HANDLE_FLAG_INHERIT, 0);
        errno = e;
        return to;
    }
    return 0;
}

/* What fd is ready for of `want`. */
static short ready(int fd, short want) {
    HANDLE h = handle_of(fd);
    if (h == INVALID_HANDLE_VALUE) return POLLNVAL;
    short out = 0;
    DWORD type = GetFileType(h);
    if (type == FILE_TYPE_PIPE) {
        if (want & POLLIN) {
            DWORD there = 0;
            if (!PeekNamedPipe(h, NULL, 0, NULL, &there, NULL)) out |= POLLHUP;
            else if (there) out |= POLLIN;
        }
        /* The system does not say whether there is room. */
        if ((want & POLLOUT) && GetTickCount64() - full_at[fd] > 1) out |= POLLOUT;
        return out;
    }
    if (is_console(h) && (want & POLLIN)) {
        if (typed_at < typed_n) return POLLIN | (want & POLLOUT);
        INPUT_RECORD r[64];
        DWORD n = 0;
        if (PeekConsoleInputW(h, r, 64, &n))
            for (DWORD i = 0; i < n; i++)
                if (r[i].EventType == KEY_EVENT && r[i].Event.KeyEvent.bKeyDown) return POLLIN | (want & POLLOUT);
        return want & POLLOUT;
    }
    return want & (POLLIN | POLLOUT);
}

int ppl_w_poll(struct pollfd *all, nfds_t n, int ms) {
    ULONGLONG start = GetTickCount64();
    nfds_t sockets = 0, others = 0;
    for (nfds_t i = 0; i < n; i++) {
        if (all[i].fd >= PPL_W_SOCKET) sockets++;
        else if (all[i].fd >= 0) others++;
    }
    if (!ppl_w_net.wait) sockets = 0;
    /* Sockets alone are waited for without looking again and again. */
    if (sockets && !others) {
        for (nfds_t i = 0; i < n; i++) all[i].revents = 0;
        return ppl_w_net.wait(all, n, ms);
    }
    for (DWORD nap = 0;; nap = nap < 10 ? nap + 1 : 10) {
        int some = 0;
        if (sockets && (some = ppl_w_net.wait(all, n, 0)) < 0) return -1;
        for (nfds_t i = 0; i < n; i++) {
            if (sockets && all[i].fd >= PPL_W_SOCKET) continue;
            all[i].revents = all[i].fd < 0 ? 0 : ready(all[i].fd, all[i].events);
            if (all[i].revents) some++;
        }
        if (some || ms == 0) return some;
        ULONGLONG gone = GetTickCount64() - start;
        if (ms > 0 && gone >= (ULONGLONG)ms) return 0;
        if (ms > 0 && nap > (ULONGLONG)ms - gone) nap = (DWORD)((ULONGLONG)ms - gone);
        Sleep(nap);
    }
}

/* ---- the file system */

static struct timespec time_of(FILETIME t) {
    int64_t v = ((int64_t)t.dwHighDateTime << 32 | t.dwLowDateTime) - INT64_C(116444736000000000);
    int64_t s = v / 10000000 - (v % 10000000 < 0);
    return (struct timespec){.tv_sec = (time_t)s, .tv_nsec = (long)((v - s * 10000000) * 100)};
}

static bool ends_as_program(const wchar_t *w) {
    static const wchar_t *const ends[] = {L".exe", L".com", L".bat", L".cmd"};
    size_t n = wcslen(w);
    for (int i = 0; i < 4; i++)
        if (n > 4 && _wcsicmp(w + n - 4, ends[i]) == 0) return true;
    return false;
}

/* The tag of a file that is a Unix socket. */
#define TAG_SOCKET 0x80000023u

static uint32_t mode_of(DWORD a, bool link, bool program) {
    if (link) return S_IFLNK | 0777;
    if (a & FILE_ATTRIBUTE_DIRECTORY) return S_IFDIR | 0777;
    return S_IFREG | ((a & FILE_ATTRIBUTE_READONLY) ? 0444 : 0666) | (program ? 0111 : 0);
}

/* The tag of a link: a symbolic one or a junction. */
static bool is_link_tag(DWORD tag) { return tag == IO_REPARSE_TAG_SYMLINK || tag == IO_REPARSE_TAG_MOUNT_POINT; }

static int stat_handle(HANDLE h, struct ppl_w_stat *st, bool look, bool program) {
    memset(st, 0, sizeof *st);
    DWORD type = GetFileType(h);
    if (type == FILE_TYPE_PIPE || type == FILE_TYPE_CHAR) {
        st->st_mode = (type == FILE_TYPE_PIPE ? S_IFIFO : S_IFCHR) | 0666;
        return 0;
    }
    BY_HANDLE_FILE_INFORMATION i;
    if (!GetFileInformationByHandle(h, &i)) return fails();
    bool link = false, sock = false;
    if (look && (i.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT)) {
        FILE_ATTRIBUTE_TAG_INFO t;
        if (GetFileInformationByHandleEx(h, FileAttributeTagInfo, &t, sizeof t)) {
            link = is_link_tag(t.ReparseTag);
            sock = t.ReparseTag == TAG_SOCKET;
        }
    }
    st->st_dev = i.dwVolumeSerialNumber;
    st->st_ino = (uint64_t)i.nFileIndexHigh << 32 | i.nFileIndexLow;
    st->st_nlink = i.nNumberOfLinks;
    st->st_mode = sock ? S_IFSOCK | 0666 : mode_of(i.dwFileAttributes, link, program);
    st->st_size = (i.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) ? 0 : (int64_t)i.nFileSizeHigh << 32 | i.nFileSizeLow;
    st->st_mtim = time_of(i.ftLastWriteTime);
    return 0;
}

static int stat_path(const char *path, struct ppl_w_stat *st, bool follow) {
    wchar_t *w = wide_path(path);
again:;
    HANDLE h = CreateFileW(w, FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | (follow ? 0 : FILE_FLAG_OPEN_REPARSE_POINT), NULL);
    int r = -1;
    if (h != INVALID_HANDLE_VALUE) {
        r = stat_handle(h, st, !follow, ends_as_program(w));
        CloseHandle(h);
    } else {
        if (follow && GetLastError() == ERROR_CANT_ACCESS_FILE) {
            /* Not a link that can be followed, but a Unix socket. */
            follow = false;
            goto again;
        }
        fails();
        /* A file that the system keeps for itself still has its details in
         * the folder. */
        WIN32_FILE_ATTRIBUTE_DATA d;
        if (errno == EACCES && GetFileAttributesExW(w, GetFileExInfoStandard, &d)) {
            memset(st, 0, sizeof *st);
            st->st_mode = mode_of(d.dwFileAttributes, false, ends_as_program(w));
            st->st_size = (int64_t)d.nFileSizeHigh << 32 | d.nFileSizeLow;
            st->st_mtim = time_of(d.ftLastWriteTime);
            r = 0;
        }
    }
    free(w);
    return r;
}

int ppl_w_stat(const char *path, struct ppl_w_stat *st) { return stat_path(path, st, true); }
int ppl_w_lstat(const char *path, struct ppl_w_stat *st) { return stat_path(path, st, false); }

int ppl_w_fstat(int fd, struct ppl_w_stat *st) {
    HANDLE h = handle_of(fd);
    if (h == INVALID_HANDLE_VALUE) {
        errno = EBADF;
        return -1;
    }
    return stat_handle(h, st, false, false);
}

/* Removes the file, the empty folder or the link at w. */
/* DeleteFile follows what is no link and yet a reparse point, as the file of
 * a Unix socket is, and some Windows then cannot open it. This does not. */
static bool delete_itself(const wchar_t *w) {
    HANDLE h = CreateFileW(w, DELETE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS, NULL);
    if (h == INVALID_HANDLE_VALUE) return false;
    FILE_DISPOSITION_INFO d = {TRUE};
    BOOL ok = SetFileInformationByHandle(h, FileDispositionInfo, &d, sizeof d);
    DWORD e = GetLastError();
    CloseHandle(h);
    SetLastError(e);
    return ok;
}

static int remove_at(const wchar_t *w, DWORD a) {
    if (a & FILE_ATTRIBUTE_READONLY) SetFileAttributesW(w, a & ~(DWORD)FILE_ATTRIBUTE_READONLY);
    /* Another program, often one that looks for viruses, may have it open
     * for a moment. */
    for (int tries = 0;; tries++) {
        if ((a & FILE_ATTRIBUTE_DIRECTORY) ? RemoveDirectoryW(w) : DeleteFileW(w)) return 0;
        if ((a & FILE_ATTRIBUTE_REPARSE_POINT) && !(a & FILE_ATTRIBUTE_DIRECTORY) && delete_itself(w)) return 0;
        DWORD e = GetLastError();
        if (tries == 20 || (e != ERROR_ACCESS_DENIED && e != ERROR_SHARING_VIOLATION && !(e == ERROR_DIR_NOT_EMPTY && tries < 3))) {
            if (a & FILE_ATTRIBUTE_READONLY) SetFileAttributesW(w, a);
            SetLastError(e);
            return fails();
        }
        Sleep(10);
    }
}

int ppl_w_unlink(const char *path) {
    wchar_t *w = wide_path(path);
    DWORD a = GetFileAttributesW(w);
    int r = -1;
    if (a == INVALID_FILE_ATTRIBUTES) fails();
    else if ((a & FILE_ATTRIBUTE_DIRECTORY) && !(a & FILE_ATTRIBUTE_REPARSE_POINT)) errno = EISDIR;
    else r = remove_at(w, a);
    free(w);
    return r;
}

int ppl_w_rmdir(const char *path) {
    wchar_t *w = wide_path(path);
    DWORD a = GetFileAttributesW(w);
    int r = -1;
    if (a == INVALID_FILE_ATTRIBUTES) fails();
    else if (!(a & FILE_ATTRIBUTE_DIRECTORY)) errno = ENOTDIR;
    else r = remove_at(w, a);
    free(w);
    return r;
}

static int remove_tree(const wchar_t *w) {
    size_t n = wcslen(w);
    wchar_t *at = room(sizeof *at * (n + 300));
    wmemcpy(at, w, n);
    wmemcpy(at + n, L"\\*", 3);
    WIN32_FIND_DATAW d;
    HANDLE f = FindFirstFileW(at, &d);
    int err = 0;
    if (f == INVALID_HANDLE_VALUE) {
        if (GetLastError() != ERROR_FILE_NOT_FOUND) err = why(GetLastError());
    } else {
        do {
            if (wcscmp(d.cFileName, L".") == 0 || wcscmp(d.cFileName, L"..") == 0) continue;
            wcscpy(at + n + 1, d.cFileName);
            /* A link is removed, and what it leads to stays. */
            bool link = (d.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) && is_link_tag(d.dwReserved0);
            if ((d.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) && !link) err = remove_tree(at);
            else if (remove_at(at, d.dwFileAttributes) != 0) err = errno;
        } while (!err && FindNextFileW(f, &d));
        FindClose(f);
    }
    free(at);
    if (err) return err;
    return remove_at(w, GetFileAttributesW(w)) == 0 ? 0 : errno;
}

int ppl_w_rm_tree(const char *path) {
    struct ppl_w_stat st;
    if (ppl_w_lstat(path, &st) != 0) return errno;
    if (!S_ISDIR(st.st_mode)) return ppl_w_unlink(path) == 0 ? 0 : errno;
    /* With the form that has no limit, since the names below are longer. */
    wchar_t *w = wide(path);
    DWORD all = GetFullPathNameW(w, 0, NULL, NULL);
    wchar_t *full = room(sizeof *full * (all + 1));
    int err = !all || !GetFullPathNameW(w, all, full, NULL) ? why(GetLastError()) : 0;
    free(w);
    if (!err) {
        size_t n = wcslen(full);
        while (n > 3 && full[n - 1] == L'\\') full[--n] = 0;
        wchar_t *form = room(sizeof *form * (n + 8));
        bool share = full[0] == L'\\' && full[1] == L'\\';
        if (wcsncmp(full, L"\\\\?\\", 4) == 0) wcscpy(form, full);
        else {
            wcscpy(form, share ? L"\\\\?\\UNC" : L"\\\\?\\");
            wcscat(form, share ? full + 1 : full);
        }
        err = remove_tree(form);
        free(form);
    }
    free(full);
    return err;
}

/* Whether a path is only a drive, a share or the root: folders that are
 * there and that nobody makes. */
static bool is_root(const char *p) {
    size_t n = strlen(p);
    while (n > 0 && (p[n - 1] == '/' || p[n - 1] == '\\')) n--;
    if (n == 0) return true;
    if (n == 2 && p[1] == ':') return true;
    if ((p[0] != '/' && p[0] != '\\') || (p[1] != '/' && p[1] != '\\')) return false;
    int parts = 1;
    for (size_t i = 2; i < n; i++) parts += p[i] == '/' || p[i] == '\\';
    return parts <= 2;
}

int ppl_w_mkdir(const char *path, int mode) {
    (void)mode;
    if (is_root(path)) {
        errno = EEXIST;
        return -1;
    }
    wchar_t *w = wide_path(path);
    int r = CreateDirectoryW(w, NULL) ? 0 : fails();
    free(w);
    return r;
}

/* Rename as other systems have it: a file that is there gives way also while
 * it is open, and who has it open keeps the old one. From Windows 10, 1607,
 * and on NTFS. */
static bool rename_over(const wchar_t *a, const wchar_t *b) {
    HANDLE h = CreateFileW(a, DELETE | SYNCHRONIZE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, NULL);
    if (h == INVALID_HANDLE_VALUE) return false;
    DWORD all = GetFullPathNameW(b, 0, NULL, NULL);
    struct { DWORD flags; HANDLE root; DWORD n; wchar_t name[1]; } *i = room(sizeof *i + sizeof(wchar_t) * all);
    i->flags = 1 | 2 | 0x40; /* replace, as POSIX has it, also one that is read-only */
    i->root = NULL;
    i->n = GetFullPathNameW(b, all, i->name, NULL) * (DWORD)sizeof(wchar_t);
    BOOL ok = SetFileInformationByHandle(h, (FILE_INFO_BY_HANDLE_CLASS)22 /* FileRenameInfoEx */, i, (DWORD)(sizeof *i + sizeof(wchar_t) * all));
    free(i);
    CloseHandle(h);
    return ok;
}

/* The same in steps, where the file system does not have that: the old file
 * gets another name first. */
static bool move_aside(const wchar_t *a, const wchar_t *b) {
    size_t n = wcslen(b);
    wchar_t *old = room(sizeof *old * (n + 32));
    unsigned r = 0;
    ppl_w_random(&r, sizeof r);
    swprintf(old, n + 32, L"%ls.ppl-old-%08x", b, r);
    bool ok = MoveFileExW(b, old, 0);
    if (ok && !MoveFileExW(a, b, 0)) {
        MoveFileExW(old, b, 0);
        ok = false;
    }
    if (ok) DeleteFileW(old);
    free(old);
    return ok;
}

int ppl_w_rename(const char *from, const char *to) {
    wchar_t *a = wide_path(from), *b = wide_path(to);
    if (rename_over(a, b)) {
        free(a);
        free(b);
        return 0;
    }
    int r = -1;
    for (int tries = 0; tries < 20; tries++) {
        if (MoveFileExW(a, b, MOVEFILE_REPLACE_EXISTING)) {
            r = 0;
            break;
        }
        DWORD e = GetLastError();
        fails();
        if (e != ERROR_ACCESS_DENIED && e != ERROR_SHARING_VIOLATION) break;
        DWORD there = GetFileAttributesW(b);
        if (there != INVALID_FILE_ATTRIBUTES && (there & FILE_ATTRIBUTE_DIRECTORY)) {
            /* An empty folder may be replaced by a folder. */
            DWORD what = GetFileAttributesW(a);
            if (what == INVALID_FILE_ATTRIBUTES || !(what & FILE_ATTRIBUTE_DIRECTORY)) {
                errno = EISDIR;
                break;
            }
            if (!RemoveDirectoryW(b)) {
                fails();
                break;
            }
            continue;
        }
        if (there != INVALID_FILE_ATTRIBUTES && (there & FILE_ATTRIBUTE_READONLY)) SetFileAttributesW(b, there & ~(DWORD)FILE_ATTRIBUTE_READONLY);
        if (tries == 2 && there != INVALID_FILE_ATTRIBUTES && move_aside(a, b)) {
            r = 0;
            break;
        }
        Sleep(10);
    }
    free(a);
    free(b);
    return r;
}

/* What a link holds: the parts of REPARSE_DATA_BUFFER that are used. */
typedef struct {
    ULONG tag;
    USHORT size, none;
    USHORT name_at, name_n, shown_at, shown_n;
    union {
        struct { ULONG flags; wchar_t path[1]; } link;
        struct { wchar_t path[1]; } junction;
    } u;
} link_data;

ssize_t ppl_w_readlink(const char *path, char *to, size_t n) {
    wchar_t *w = wide_path(path);
    HANDLE h = CreateFileW(w, FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, NULL);
    free(w);
    if (h == INVALID_HANDLE_VALUE) return fails();
    link_data *d = room(16384 + sizeof *d);
    DWORD got = 0;
    BOOL ok = DeviceIoControl(h, FSCTL_GET_REPARSE_POINT, NULL, 0, d, 16384, &got, NULL);
    CloseHandle(h);
    if (!ok || !is_link_tag(d->tag)) {
        free(d);
        errno = EINVAL;
        return -1;
    }
    const wchar_t *names = d->tag == IO_REPARSE_TAG_SYMLINK ? d->u.link.path : d->u.junction.path;
    bool shown = d->shown_n > 0;
    const wchar_t *at = names + (shown ? d->shown_at : d->name_at) / 2;
    size_t len = (shown ? d->shown_n : d->name_n) / 2;
    if (!shown && len > 4 && wcsncmp(at, L"\\??\\", 4) == 0) {
        at += 4;
        len -= 4;
    }
    wchar_t *copy = room(sizeof *copy * (len + 1));
    wmemcpy(copy, at, len);
    copy[len] = 0;
    char *s = narrow(copy);
    slashes(s);
    size_t k = strlen(s);
    if (k > n) k = n;
    memcpy(to, s, k);
    free(s);
    free(copy);
    free(d);
    return (ssize_t)k;
}

char *ppl_w_realpath(const char *path, char *to) {
    (void)to;
    wchar_t *w = wide_path(path);
    HANDLE h = CreateFileW(w, FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    free(w);
    if (h == INVALID_HANDLE_VALUE) {
        fails();
        return NULL;
    }
    wchar_t full[32768], *at = full;
    DWORD n = GetFinalPathNameByHandleW(h, full, 32768, FILE_NAME_NORMALIZED | VOLUME_NAME_DOS);
    if (n == 0 || n >= 32768) {
        fails();
        CloseHandle(h);
        return NULL;
    }
    CloseHandle(h);
    if (wcsncmp(full, L"\\\\?\\UNC\\", 8) == 0) {
        at = full + 6;
        *at = L'\\';
    } else if (wcsncmp(full, L"\\\\?\\", 4) == 0) {
        at = full + 4;
    }
    char *s = narrow(at);
    slashes(s);
    return s;
}

char *ppl_w_getcwd(char *to, size_t n) {
    DWORD all = GetCurrentDirectoryW(0, NULL);
    wchar_t *w = room(sizeof *w * (all + 1));
    char *r = NULL;
    if (!all || !GetCurrentDirectoryW(all, w)) {
        fails();
    } else {
        char *s = narrow(w);
        slashes(s);
        if (strlen(s) < n) r = strcpy(to, s);
        else errno = ERANGE;
        free(s);
    }
    free(w);
    return r;
}

int ppl_w_chdir(const char *path) {
    wchar_t *w = wide_path(path);
    int r = SetCurrentDirectoryW(w) ? 0 : fails();
    free(w);
    return r;
}

bool ppl_w_random(void *to, size_t n) { return SystemFunction036(to, (ULONG)n); }

char *ppl_w_mkdtemp(char *path) {
    static const char letters[] = "abcdefghijklmnopqrstuvwxyz0123456789";
    size_t n = strlen(path);
    if (n < 6 || strcmp(path + n - 6, "XXXXXX") != 0) {
        errno = EINVAL;
        return NULL;
    }
    for (int tries = 0; tries < 100; tries++) {
        unsigned char r[6];
        if (!ppl_w_random(r, sizeof r)) break;
        for (int i = 0; i < 6; i++) path[n - 6 + (size_t)i] = letters[r[i] % 36];
        if (ppl_w_mkdir(path, 0700) == 0) return path;
        if (errno != EEXIST) break;
    }
    return NULL;
}

struct ppl_w_dir {
    HANDLE find;
    bool first;
    WIN32_FIND_DATAW next;
    struct ppl_w_dirent now;
};

ppl_w_dir *ppl_w_opendir(const char *path) {
    struct ppl_w_stat st;
    if (ppl_w_stat(path, &st) != 0) return NULL;
    if (!S_ISDIR(st.st_mode)) {
        errno = ENOTDIR;
        return NULL;
    }
    size_t n = strlen(path);
    char *all = room(n + 3);
    memcpy(all, path, n);
    bool cut = n > 0 && (path[n - 1] == '/' || path[n - 1] == '\\' || (n == 2 && path[1] == ':'));
    strcpy(all + n, cut ? "*" : "/*");
    wchar_t *w = wide_path(all);
    free(all);
    ppl_w_dir *d = room(sizeof *d);
    d->first = true;
    d->find = FindFirstFileExW(w, FindExInfoBasic, &d->next, FindExSearchNameMatch, NULL, FIND_FIRST_EX_LARGE_FETCH);
    free(w);
    if (d->find == INVALID_HANDLE_VALUE && GetLastError() != ERROR_FILE_NOT_FOUND) {
        fails();
        free(d);
        return NULL;
    }
    return d;
}

struct ppl_w_dirent *ppl_w_readdir(ppl_w_dir *d) {
    if (d->find == INVALID_HANDLE_VALUE) return NULL;
    if (!d->first && !FindNextFileW(d->find, &d->next)) {
        if (GetLastError() != ERROR_NO_MORE_FILES) fails();
        return NULL;
    }
    d->first = false;
    char *s = narrow(d->next.cFileName);
    snprintf(d->now.d_name, sizeof d->now.d_name, "%s", s);
    free(s);
    return &d->now;
}

int ppl_w_closedir(ppl_w_dir *d) {
    if (d->find != INVALID_HANDLE_VALUE) FindClose(d->find);
    free(d);
    return 0;
}

/* ---- streams */

/* The start of what FILE points to, which is not said by name any more in
 * the newer C library. */
#ifdef _UCRT
typedef struct { char *at, *base; int left, flags; } stream_head;
#else
typedef struct { char *at; int left; char *base; int flags; } stream_head;
#endif

int64_t ppl_w_ahead(FILE *f) {
    if (f == stdin && is_console(handle_of(0))) return (int64_t)(typed_n - typed_at);
    int n = ((stream_head *)f)->left;
#ifdef _UCRT
    n = ((stream_head *)*(void **)f)->left;
#endif
    return n > 0 ? n : 0;
}

static signed char out_console = -1, in_console = -1;

static bool console_out(void) {
    if (out_console < 0) out_console = is_console(handle_of(1));
    return out_console > 0;
}

static bool console_in(FILE *f) {
    if (f != stdin) return false;
    if (in_console < 0) in_console = is_console(handle_of(0));
    if (in_console > 0 && typed_at == typed_n) fflush(stdout);
    return in_console > 0;
}

/* The C library does not know this error as that of a pipe. */
static void pipe_error(void) {
    DWORD e = GetLastError();
    if (e == ERROR_NO_DATA || e == ERROR_BROKEN_PIPE) errno = EPIPE;
}

size_t ppl_w_fread(void *to, size_t size, size_t n, FILE *f) {
    if (!console_in(f)) return fread(to, size, n, f);
    size_t all = size * n, done = 0;
    while (done < all) {
        ssize_t r = read_typed(handle_of(0), (char *)to + done, all - done);
        if (r <= 0) break;
        done += (size_t)r;
    }
    return size ? done / size : 0;
}

int ppl_w_getc(FILE *f) {
    if (!console_in(f)) return getc(f);
    unsigned char c;
    return read_typed(handle_of(0), &c, 1) == 1 ? c : EOF;
}

size_t ppl_w_fwrite(const void *from, size_t size, size_t n, FILE *f) {
    SetLastError(0);
    size_t r = fwrite(from, size, n, f);
    if (r != n) pipe_error();
    /* What is written to a console shows at once, as on other systems at
     * the end of a line: C keeps no lines here. Errors go out at once
     * everywhere: the C library here would hold them back for a pipe, and a
     * program that is ended would lose them. */
    else if ((f == stderr || (f == stdout && console_out())) && fflush(f) != 0) return 0;
    return r;
}

int ppl_w_fflush(FILE *f) {
    SetLastError(0);
    int r = fflush(f);
    if (r != 0) pipe_error();
    return r;
}

/* ---- this program */

static void (*on_full)(void);
static UINT code_in, code_out;
static DWORD mode_out;

static DWORD WINAPI tell_full(void *none) {
    (void)none;
    on_full();
    return 0;
}

/* Little is left of the stack, so the message comes from another thread. It
 * ends the program, or this does when it cannot, as when this thread was
 * writing to a stream. */
static LONG WINAPI fell(EXCEPTION_POINTERS *p) {
    if (p->ExceptionRecord->ExceptionCode != EXCEPTION_STACK_OVERFLOW || !on_full) return EXCEPTION_CONTINUE_SEARCH;
    HANDLE t = CreateThread(NULL, 0, tell_full, NULL, 0, NULL);
    if (t) WaitForSingleObject(t, 3000);
    TerminateProcess(GetCurrentProcess(), 101);
    return EXCEPTION_CONTINUE_SEARCH;
}

static void code_pages_back(void) {
    if (code_out) SetConsoleOutputCP(code_out);
    HANDLE con = GetStdHandle(is_console(GetStdHandle(STD_OUTPUT_HANDLE)) ? STD_OUTPUT_HANDLE : STD_ERROR_HANDLE);
    if (mode_out) SetConsoleMode(con, mode_out);
    if (code_in) SetConsoleCP(code_in);
}

void ppl_w_thread_start(void) {
    ULONG keep = 65536;
    SetThreadStackGuarantee(&keep);
}

static bool is_missing(DWORD which) {
    HANDLE h = GetStdHandle(which);
    return !h || h == INVALID_HANDLE_VALUE;
}

/* A program that is built for windows gets no console, and where it was
 * started without one, no streams either: what it writes goes to the console
 * that it was started from, or nowhere, and that is no error. */
static void no_console(void) {
    bool in = is_missing(STD_INPUT_HANDLE), out = is_missing(STD_OUTPUT_HANDLE), err = is_missing(STD_ERROR_HANDLE);
    if (!in && !out && !err) return;
    bool there = (out || err) && AttachConsole(ATTACH_PARENT_PROCESS);
    if (in) (void)freopen("NUL", "rb", stdin);
    if (out) (void)freopen(there ? "CONOUT$" : "NUL", "wb", stdout);
    if (err) (void)freopen(there ? "CONOUT$" : "NUL", "wb", stderr);
}

void ppl_w_drop_console(void) {
    DWORD all[2];
    if (GetConsoleProcessList(all, 2) == 1) FreeConsole();
}

void ppl_w_start(void (*full)(void)) {
    static bool done;
    if (full) on_full = full;
    if (done) return;
    done = true;
    no_console();
    for (int fd = 0; fd < 3; fd++) _setmode(fd, _O_BINARY);
    /* No window that asks what to do when the program falls. */
    SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    if (is_console(GetStdHandle(STD_OUTPUT_HANDLE)) || is_console(GetStdHandle(STD_ERROR_HANDLE))) {
        /* Other programs in this console get back what was there. */
        code_out = GetConsoleOutputCP();
        SetConsoleOutputCP(CP_UTF8);
        /* Codes for colors and the like count, as on other systems. */
        HANDLE con = GetStdHandle(is_console(GetStdHandle(STD_OUTPUT_HANDLE)) ? STD_OUTPUT_HANDLE : STD_ERROR_HANDLE);
        if (GetConsoleMode(con, &mode_out)) SetConsoleMode(con, mode_out | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
        atexit(code_pages_back);
    }
    ppl_w_thread_start();
    /* Asked before the frames of the full stack are looked at. */
    AddVectoredExceptionHandler(1, fell);
}

void ppl_w_program_path(char *to, size_t n) {
    wchar_t w[32768];
    DWORD k = GetModuleFileNameW(NULL, w, 32768);
    char *s = narrow(k && k < 32768 ? w : L"");
    slashes(s);
    snprintf(to, n, "%s", s);
    free(s);
}

/* The arguments as the C library splits them: blanks part them, quotes keep
 * blanks, and backslashes count only before a quote. */
char **ppl_w_args(int *argc) {
    const wchar_t *p = GetCommandLineW();
    wchar_t *one = room(sizeof *one * (wcslen(p) + 1));
    int n = 0, cap = 16;
    char **out = room(sizeof *out * (size_t)cap);
    /* The program's own name knows no backslashes before quotes. */
    size_t k = 0;
    bool quoted = false;
    for (; *p && (quoted || (*p != L' ' && *p != L'\t')); p++) {
        if (*p == L'"') quoted = !quoted;
        else one[k++] = *p;
    }
    one[k] = 0;
    /* A console also finds programs in its own folder, by their name alone;
     * a program looks there for none (find_program), so it could not start
     * itself by that name. It gets its full path. */
    wchar_t full[32768];
    DWORD fn = wcspbrk(one, L"\\/:") ? 0 : GetModuleFileNameW(NULL, full, 32768);
    out[n] = narrow(fn && fn < 32768 ? full : one);
    slashes(out[n++]);
    for (;;) {
        while (*p == L' ' || *p == L'\t') p++;
        if (!*p) break;
        k = 0;
        quoted = false;
        while (*p && (quoted || (*p != L' ' && *p != L'\t'))) {
            size_t b = 0;
            while (*p == L'\\') {
                b++;
                p++;
            }
            if (*p == L'"') {
                for (size_t i = 0; i < b / 2; i++) one[k++] = L'\\';
                if (b % 2) {
                    one[k++] = L'"';
                } else if (quoted && p[1] == L'"') {
                    one[k++] = L'"';
                    p++;
                } else {
                    quoted = !quoted;
                }
                p++;
                continue;
            }
            for (size_t i = 0; i < b; i++) one[k++] = L'\\';
            if (*p && (quoted || (*p != L' ' && *p != L'\t'))) one[k++] = *p++;
        }
        one[k] = 0;
        if (n + 2 > cap) {
            cap *= 2;
            if (!(out = realloc(out, sizeof *out * (size_t)cap))) oom();
        }
        out[n++] = narrow(one);
    }
    out[n] = NULL;
    free(one);
    *argc = n;
    return out;
}

static pthread_mutex_t env_mu = PTHREAD_MUTEX_INITIALIZER;
static char **env_all;

char **ppl_w_environ(void) {
    pthread_mutex_lock(&env_mu);
    if (!env_all) {
        wchar_t *all = GetEnvironmentStringsW();
        size_t n = 0;
        for (wchar_t *p = all; p && *p; p += wcslen(p) + 1) n++;
        char **v = room(sizeof *v * (n + 1));
        n = 0;
        for (wchar_t *p = all; p && *p; p += wcslen(p) + 1) v[n++] = narrow(p);
        v[n] = NULL;
        if (all) FreeEnvironmentStringsW(all);
        env_all = v;
    }
    pthread_mutex_unlock(&env_mu);
    return env_all;
}

bool ppl_w_same_name(const char *a, const char *b, size_t n) { return _strnicmp(a, b, n) == 0; }

const char *ppl_w_getenv(const char *name) {
    size_t n = strlen(name);
    for (char **e = ppl_w_environ(); *e; e++)
        if (ppl_w_same_name(*e, name, n) && (*e)[n] == '=') return *e + n + 1;
    return NULL;
}

char *ppl_w_folder(bool home) {
    const char *s = NULL;
    if (home) {
        s = ppl_w_getenv("USERPROFILE");
    } else {
        s = ppl_w_getenv("TMP");
        if (!s || !*s) s = ppl_w_getenv("TEMP");
    }
    char *out;
    if (s && *s) {
        out = _strdup(s);
        if (!out) oom();
    } else if (home) {
        out = _strdup("C:/");
    } else {
        wchar_t w[MAX_PATH + 1];
        DWORD n = GetTempPathW(MAX_PATH + 1, w);
        out = n && n <= MAX_PATH ? narrow(w) : _strdup("C:/Windows/Temp");
    }
    if (!out) oom();
    slashes(out);
    size_t n = strlen(out);
    while (n > 3 && out[n - 1] == '/') out[--n] = 0;
    return out;
}

/* Ctrl+C and the like. */
static void (*asked[2])(int);

static BOOL WINAPI control(DWORD what) {
    bool soft = what == CTRL_C_EVENT || what == CTRL_BREAK_EVENT;
    void (*f)(int) = asked[soft ? 0 : 1];
    if (!f) return FALSE;
    f(soft ? SIGINT : SIGTERM);
    /* The system ends the program when this returns for the end of the
     * console, of the session or of the computer. */
    if (!soft) Sleep(INFINITE);
    return TRUE;
}

int ppl_w_sigaction(int sig, const struct sigaction *act, struct sigaction *old) {
    int i = sig == SIGINT ? 0 : sig == SIGTERM ? 1 : -1;
    if (old) *old = (struct sigaction){.sa_handler = i < 0 ? NULL : asked[i]};
    if (act && i >= 0) {
        static bool on;
        asked[i] = act->sa_handler;
        if (!on) SetConsoleCtrlHandler(control, TRUE);
        on = true;
    }
    return 0;
}

/* ---- other programs */

typedef struct started {
    struct started *next;
    int pid;
    HANDLE process, job;
    bool console; /* it shares this program's console */
} started;
static started *all_started;
static pthread_mutex_t started_mu = PTHREAD_MUTEX_INITIALIZER;

static started *find_started(int pid) {
    for (started *s = all_started; s; s = s->next)
        if (s->pid == pid) return s;
    return NULL;
}

typedef struct { wchar_t *p; size_t n, cap; } wbuf;

static void put(wbuf *b, wchar_t c, size_t times) {
    if (b->n + times + 1 > b->cap) {
        while (b->n + times + 1 > b->cap) b->cap = b->cap ? b->cap * 2 : 256;
        if (!(b->p = realloc(b->p, sizeof *b->p * b->cap))) oom();
    }
    while (times--) b->p[b->n++] = c;
    b->p[b->n] = 0;
}

/* An argument so that the other program splits it off as it was. */
static void put_arg(wbuf *b, const wchar_t *a) {
    if (b->n) put(b, L' ', 1);
    if (*a && !wcspbrk(a, L" \t\n\v\"")) {
        for (; *a; a++) put(b, *a, 1);
        return;
    }
    put(b, L'"', 1);
    for (;; a++) {
        size_t back = 0;
        for (; *a == L'\\'; a++) back++;
        if (!*a) {
            put(b, L'\\', back * 2);
            break;
        }
        put(b, L'\\', *a == L'"' ? back * 2 + 1 : back);
        put(b, *a, 1);
    }
    put(b, L'"', 1);
}

static bool is_file(const wchar_t *w) {
    DWORD a = GetFileAttributesW(w);
    return a != INVALID_FILE_ATTRIBUTES && !(a & FILE_ATTRIBUTE_DIRECTORY);
}

/* dir\name with the ending that it needs, from malloc, or NULL. */
static wchar_t *program_in(const wchar_t *dir, size_t dn, const wchar_t *name) {
    static const wchar_t *const ends[] = {L"", L".exe", L".com", L".cmd", L".bat"};
    size_t n = wcslen(name);
    wchar_t *w = room(sizeof *w * (dn + n + 8));
    wmemcpy(w, dir, dn);
    if (dn && w[dn - 1] != L'\\' && w[dn - 1] != L'/') w[dn++] = L'\\';
    wmemcpy(w + dn, name, n);
    for (int i = ends_as_program(name) ? 0 : 1; i < 5; i++) {
        wcscpy(w + dn + n, ends[i]);
        if (is_file(w)) return w;
        if (i == 0) break;
    }
    /* A program may have any ending when its path says it. */
    w[dn + n] = 0;
    if (wcschr(name, L'.') && is_file(w)) return w;
    free(w);
    return NULL;
}

static wchar_t *find_program(const wchar_t *name, const wchar_t *dir, const wchar_t *path) {
    bool there = wcschr(name, L'\\') || wcschr(name, L'/') || wcschr(name, L':');
    if (there) {
        bool full = name[0] == L'\\' || name[0] == L'/' || name[1] == L':';
        return program_in(full || !dir ? L"" : dir, full || !dir ? 0 : wcslen(dir), name);
    }
    while (path && *path) {
        const wchar_t *end = wcschr(path, L';');
        size_t n = end ? (size_t)(end - path) : wcslen(path);
        size_t cut = n >= 2 && path[0] == L'"' && path[n - 1] == L'"' ? 1 : 0;
        if (n > cut * 2) {
            wchar_t *w = program_in(path + cut, n - cut * 2, name);
            if (w) return w;
        }
        path = end ? end + 1 : NULL;
    }
    return NULL;
}

static int by_name(const void *a, const void *b) { return _wcsicmp(*(wchar_t *const *)a, *(wchar_t *const *)b); }

/* The environment in the form that the system takes: sorted, one text after
 * another. Many programs do not start without SystemRoot. */
static wchar_t *env_block(char **envp) {
    size_t n = 0;
    while (envp[n]) n++;
    wchar_t **v = room(sizeof *v * (n + 1));
    bool root = false;
    for (size_t i = 0; i < n; i++) {
        v[i] = wide(envp[i]);
        root = root || _wcsnicmp(v[i], L"SystemRoot=", 11) == 0;
    }
    const char *sys = root ? NULL : ppl_w_getenv("SystemRoot");
    if (sys) {
        char *s = room(strlen(sys) + 12);
        strcpy(s, "SystemRoot=");
        strcat(s, sys);
        v[n++] = wide(s);
        free(s);
    }
    qsort(v, n, sizeof *v, by_name);
    size_t all = 2;
    for (size_t i = 0; i < n; i++) all += wcslen(v[i]) + 1;
    wchar_t *block = room(sizeof *block * all), *at = block;
    for (size_t i = 0; i < n; i++) {
        wcscpy(at, v[i]);
        at += wcslen(at) + 1;
        free(v[i]);
    }
    if (n == 0) *at++ = 0;
    *at = 0;
    free(v);
    return block;
}

static HANDLE for_child(int fd) {
    HANDLE h = INVALID_HANDLE_VALUE, from = handle_of(fd);
    /* The value for none is also the one that stands for this program. */
    if (from == INVALID_HANDLE_VALUE || !from) return INVALID_HANDLE_VALUE;
    DuplicateHandle(GetCurrentProcess(), from, GetCurrentProcess(), &h, 0, TRUE, DUPLICATE_SAME_ACCESS);
    return h;
}

int ppl_w_spawn(char **argv, char **envp, const char *dir, int in, int out, int err, int with, int *what) {
    *what = PPL_W_BAD_PROGRAM;
    int pid = -1;
    if (dir) {
        struct ppl_w_stat st;
        if (ppl_w_stat(dir, &st) != 0 || !S_ISDIR(st.st_mode)) {
            if (errno != EACCES) errno = ENOENT;
            *what = PPL_W_BAD_DIR;
            return -1;
        }
    }
    wchar_t *where = dir ? wide(dir) : NULL;
    for (wchar_t *p = where; p && *p; p++)
        if (*p == L'/') *p = L'\\';
    const char *list = NULL;
    for (char **e = envp; *e; e++)
        if (_strnicmp(*e, "PATH=", 5) == 0) list = *e + 5;
    if (!list) list = ppl_w_getenv("PATH");
    wchar_t *path = list ? wide(list) : NULL;
    wchar_t *name = wide(argv[0]);
    wchar_t *program = find_program(name, where, path);
    free(name);
    free(path);
    if (!program) {
        free(where);
        errno = ENOENT;
        return -1;
    }
    size_t pn = wcslen(program);
    bool batch = pn > 4 && (_wcsicmp(program + pn - 4, L".bat") == 0 || _wcsicmp(program + pn - 4, L".cmd") == 0);
    wbuf line = {0};
    for (int i = 0; argv[i]; i++) {
        /* cmd.exe reads the line of a batch file once more, by rules of its
         * own, and would run what stands in an argument. */
        if (batch && i > 0 && strpbrk(argv[i], "\"%!^&|<>()\r\n")) {
            *what = PPL_W_BAD_BATCH;
            errno = EINVAL;
            free(line.p);
            free(program);
            free(where);
            return -1;
        }
        wchar_t *a = wide(argv[i]);
        for (wchar_t *p = i == 0 ? a : NULL; p && *p; p++)
            if (*p == L'/') *p = L'\\';
        put_arg(&line, a);
        free(a);
    }
    wchar_t *env = env_block(envp);
    HANDLE h[3] = {for_child(in), for_child(out), for_child(err)};
    STARTUPINFOEXW si = {.StartupInfo = {.cb = sizeof si, .dwFlags = STARTF_USESTDHANDLES, .hStdInput = h[0], .hStdOutput = h[1], .hStdError = h[2]}};
    /* Of the handles of this program it gets these three and no other. */
    HANDLE give[3];
    size_t gives = 0, size = 0;
    for (int i = 0; i < 3; i++)
        if (h[i] != INVALID_HANDLE_VALUE) give[gives++] = h[i];
    InitializeProcThreadAttributeList(NULL, 1, 0, &size);
    si.lpAttributeList = room(size);
    bool listed = InitializeProcThreadAttributeList(si.lpAttributeList, 1, 0, &size);
    if (listed && gives) UpdateProcThreadAttribute(si.lpAttributeList, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, give, gives * sizeof *give, NULL, NULL);
    bool console = GetConsoleWindow() != NULL && with != PPL_W_ALONE;
    DWORD how = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | (with == PPL_W_FRONT ? 0 : CREATE_NEW_PROCESS_GROUP) | CREATE_SUSPENDED | (console ? 0 : CREATE_NO_WINDOW);
    PROCESS_INFORMATION pi;
    if (CreateProcessW(program, line.p, NULL, NULL, gives > 0, how, env, where, &si.StartupInfo, &pi)) {
        started *s = room(sizeof *s);
        s->pid = pid = (int)pi.dwProcessId;
        s->process = pi.hProcess;
        s->console = console;
        s->job = CreateJobObjectW(NULL, NULL);
        if (s->job && !AssignProcessToJobObject(s->job, pi.hProcess)) {
            CloseHandle(s->job);
            s->job = NULL;
        }
        pthread_mutex_lock(&started_mu);
        s->next = all_started;
        all_started = s;
        pthread_mutex_unlock(&started_mu);
        ResumeThread(pi.hThread);
        CloseHandle(pi.hThread);
    } else {
        fails();
    }
    int e = errno;
    if (listed) DeleteProcThreadAttributeList(si.lpAttributeList);
    free(si.lpAttributeList);
    for (int i = 0; i < 3; i++)
        if (h[i] != INVALID_HANDLE_VALUE) CloseHandle(h[i]);
    free(env);
    free(line.p);
    free(program);
    free(where);
    errno = e;
    return pid;
}

int ppl_w_waitpid(int pid, int *status, int how) {
    pthread_mutex_lock(&started_mu);
    started *s = find_started(pid);
    HANDLE h = s ? s->process : NULL;
    pthread_mutex_unlock(&started_mu);
    if (!h) {
        errno = ECHILD;
        return -1;
    }
    DWORD r = WaitForSingleObject(h, (how & WNOHANG) ? 0 : INFINITE);
    if (r == WAIT_TIMEOUT) return 0;
    if (r != WAIT_OBJECT_0) return fails();
    DWORD code = 0;
    GetExitCodeProcess(h, &code);
    /* Ended by Ctrl+C or Ctrl+Break, which no handler took. */
    *status = code == STATUS_CONTROL_C_EXIT ? 128 + SIGINT : (int)code;
    pthread_mutex_lock(&started_mu);
    for (started **at = &all_started; *at; at = &(*at)->next)
        if (*at == s) {
            *at = s->next;
            CloseHandle(s->process);
            if (s->job) CloseHandle(s->job);
            free(s);
            break;
        }
    pthread_mutex_unlock(&started_mu);
    return pid;
}

int ppl_w_kill(int pid, int sig) {
    bool group = pid < 0;
    if (group) pid = -pid;
    /* Nothing stops for a while here. */
    if (sig == SIGSTOP || sig == SIGCONT) return 0;
    pthread_mutex_lock(&started_mu);
    started *s = find_started(pid);
    int r = -1;
    if (!s) {
        errno = ESRCH;
    } else if (sig == 0) {
        r = 0;
    } else if ((sig == SIGINT || sig == SIGTERM) && s->console && GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, (DWORD)pid)) {
        r = 0;
    } else {
        UINT code = 128 + (UINT)sig;
        BOOL ok = group && s->job ? TerminateJobObject(s->job, code) : TerminateProcess(s->process, code);
        /* One that has ended already is no error. */
        r = ok || WaitForSingleObject(s->process, 0) == WAIT_OBJECT_0 ? 0 : fails();
    }
    pthread_mutex_unlock(&started_mu);
    return r;
}

/* ---- the time zone */

/* Pairs of names: Windows' own and that of the zone database. */
extern const char *const ppl_win_zones[][2];

const char *ppl_w_zone(int32_t *off) {
    DYNAMIC_TIME_ZONE_INFORMATION z;
    DWORD now = GetDynamicTimeZoneInformation(&z);
    *off = -(int32_t)(z.Bias + (now == TIME_ZONE_ID_DAYLIGHT ? z.DaylightBias : now == TIME_ZONE_ID_STANDARD ? z.StandardBias : 0)) * 60;
    char *name = narrow(z.TimeZoneKeyName);
    const char *out = NULL;
    for (int i = 0; ppl_win_zones[i][0] && !out; i++)
        if (strcmp(ppl_win_zones[i][0], name) == 0) out = ppl_win_zones[i][1];
    free(name);
    return out;
}

/* ---- shared memory (std.shm)
 *
 * A mapping of the page file. In front of the data is a head with its size, since
 * the system tells only whole pages, and with whether the block that made it is
 * closed: the name lives on while someone has it open, and must not be found then. */

typedef struct {
    volatile LONG gone;
    int64_t size;
    char pad[48];
} shm_head;

typedef struct {
    HANDLE h;
    shm_head *head;
    bool mine;
} shm_win;

int ppl_w_shm(const char *name, int64_t size, void **win, char **p, int64_t *n) {
    wchar_t full[128] = L"Local\\ppl-";
    if (name) {
        wchar_t *w = wide(name);
        wcsncat(full, w, 100);
        free(w);
    }
    HANDLE h;
    if (size > 0) {
        uint64_t all = (uint64_t)size + sizeof(shm_head);
        h = CreateFileMappingW(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, (DWORD)(all >> 32), (DWORD)all, name ? full : NULL);
        if (h && name && GetLastError() == ERROR_ALREADY_EXISTS) {
            CloseHandle(h);
            return EEXIST;
        }
    } else {
        h = OpenFileMappingW(FILE_MAP_READ | FILE_MAP_WRITE, FALSE, full);
    }
    if (!h) return why(GetLastError());
    shm_head *head = MapViewOfFile(h, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, 0);
    if (!head) {
        int e = why(GetLastError());
        CloseHandle(h);
        return e;
    }
    if (size > 0) {
        InterlockedExchange64(&head->size, size);
    } else if (head->gone || InterlockedCompareExchange64(&head->size, 0, 0) == 0) {
        UnmapViewOfFile(head);
        CloseHandle(h);
        return ENOENT;
    }
    shm_win *s = room(sizeof *s);
    s->h = h, s->head = head, s->mine = size > 0;
    *win = s;
    *p = (char *)(head + 1);
    *n = head->size;
    return 0;
}

void ppl_w_shm_end(void *win) {
    shm_win *s = win;
    if (!s) return;
    if (s->mine) InterlockedExchange(&s->head->gone, 1);
    UnmapViewOfFile(s->head);
    CloseHandle(s->h);
    free(s);
}

/* ---- changed files (std.fs.notify)
 *
 * ReadDirectoryChangesW with what inotify would say of the same, so that the module
 * reads one form. A folder is watched with all below it by one handle: a handle on
 * each folder in it would keep a program from renaming the folders above. */

#define W_MODIFY 0x2u
#define W_FROM 0x40u
#define W_TO 0x80u
#define W_CREATE 0x100u
#define W_DELETE 0x200u
#define W_OVERFLOW 0x4000u
#define W_IGNORED 0x8000u

typedef struct {
    HANDLE h;
    OVERLAPPED o;
    int32_t wd;
    bool tree, waits, told;
    __attribute__((aligned(8))) char buf[32768];
} w_dir;

typedef struct {
    HANDLE event;
    w_dir **dirs;
    int n;
    int32_t next;
} w_watch;

void *ppl_w_watch(void) {
    w_watch *w = calloc(1, sizeof *w);
    if (!w) oom();
    w->event = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!w->event) {
        free(w);
        return NULL;
    }
    w->next = 1;
    return w;
}

static bool w_ask(w_watch *w, w_dir *d) {
    memset(&d->o, 0, sizeof d->o);
    d->o.hEvent = w->event;
    DWORD what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_ATTRIBUTES | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_CREATION;
    d->waits = ReadDirectoryChangesW(d->h, d->buf, sizeof d->buf, d->tree, what, NULL, &d->o, NULL);
    return d->waits;
}

static void w_end(w_dir *d) {
    if (d->waits) {
        /* The system writes into `buf` until the request has ended. */
        DWORD n;
        CancelIoEx(d->h, &d->o);
        GetOverlappedResult(d->h, &d->o, &n, TRUE);
    }
    CloseHandle(d->h);
    free(d);
}

/* The number of the watch, or -1. */
int ppl_w_watch_add(void *at, const char *path, bool tree) {
    w_watch *w = at;
    wchar_t *p = wide_path(path);
    HANDLE h = CreateFileW(p, FILE_LIST_DIRECTORY, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, NULL);
    free(p);
    if (h == INVALID_HANDLE_VALUE) return -1;
    w_dir *d = calloc(1, sizeof *d);
    if (!d) oom();
    d->h = h, d->tree = tree, d->wd = w->next++;
    if (!w_ask(w, d)) {
        /* Also a file, which has nothing in it to watch. */
        w_end(d);
        return -1;
    }
    w_dir **more = realloc(w->dirs, sizeof *more * (size_t)(w->n + 1));
    if (!more) oom();
    w->dirs = more;
    w->dirs[w->n++] = d;
    return d->wd;
}

void ppl_w_watch_remove(void *at, int wd) {
    w_watch *w = at;
    for (int i = 0; i < w->n; i++)
        if (w->dirs[i]->wd == wd) {
            w_end(w->dirs[i]);
            w->dirs[i] = w->dirs[--w->n];
            return;
        }
}

typedef struct {
    char *p;
    size_t n, room;
} w_text;

static void w_tell(w_text *t, int32_t wd, uint32_t bits, const char *name) {
    size_t k = name ? strlen(name) + 1 : 0, all = 16 + k;
    if (t->n + all > t->room) {
        t->room = (t->n + all) * 2;
        t->p = realloc(t->p, t->room);
        if (!t->p) oom();
    }
    uint32_t head[4] = {(uint32_t)wd, bits, 0, (uint32_t)k};
    memcpy(t->p + t->n, head, 16);
    if (k) memcpy(t->p + t->n + 16, name, k);
    t->n += all;
}

/* What came, from malloc, as inotify writes it; NULL for nothing. */
char *ppl_w_watch_read(void *at, size_t *n) {
    w_watch *w = at;
    w_text t = {0};
    bool more = true;
    /* A new request takes the event's sign away, so all are looked at until none has
     * anything. */
    for (int turn = 0; more && turn < 64; turn++) {
        more = false;
        for (int i = 0; i < w->n; i++) {
            w_dir *d = w->dirs[i];
            DWORD got = 0;
            if (!d->waits) {
                if (!d->told) w_tell(&t, d->wd, W_IGNORED, NULL), d->told = true;
                continue;
            }
            if (!HasOverlappedIoCompleted(&d->o)) continue;
            more = true;
            d->waits = false;
            if (!GetOverlappedResult(d->h, &d->o, &got, FALSE)) {
                DWORD e = GetLastError();
                if (e != ERROR_NOTIFY_ENUM_DIR) continue; /* the folder is gone */
                got = 0;
            }
            if (got == 0) {
                w_tell(&t, d->wd, W_OVERFLOW, NULL);
            } else {
                char *p = d->buf;
                while (true) {
                    FILE_NOTIFY_INFORMATION *x = (FILE_NOTIFY_INFORMATION *)p;
                    size_t len = x->FileNameLength / sizeof(wchar_t);
                    wchar_t *copy = room(sizeof *copy * (len + 1));
                    memcpy(copy, x->FileName, len * sizeof *copy);
                    copy[len] = 0;
                    char *name = narrow(copy);
                    slashes(name);
                    uint32_t bits = x->Action == FILE_ACTION_ADDED ? W_CREATE : x->Action == FILE_ACTION_REMOVED ? W_DELETE : x->Action == FILE_ACTION_RENAMED_OLD_NAME ? W_FROM : x->Action == FILE_ACTION_RENAMED_NEW_NAME ? W_TO : W_MODIFY;
                    w_tell(&t, d->wd, bits, name);
                    free(name);
                    free(copy);
                    if (!x->NextEntryOffset) break;
                    p += x->NextEntryOffset;
                }
            }
            w_ask(w, d);
        }
    }
    if (!t.n) ResetEvent(w->event);
    /* One that ended between the look and the reset is seen now. */
    for (int i = 0; !t.n && i < w->n; i++)
        if (w->dirs[i]->waits && HasOverlappedIoCompleted(&w->dirs[i]->o)) SetEvent(w->event);
    *n = t.n;
    return t.p;
}

/* Waits until something came, `ms` at most. */
void ppl_w_watch_wait(void *at, uint32_t ms) { WaitForSingleObject(((w_watch *)at)->event, ms); }

void ppl_w_watch_end(void *at) {
    w_watch *w = at;
    for (int i = 0; i < w->n; i++) w_end(w->dirs[i]);
    CloseHandle(w->event);
    free(w->dirs);
    free(w);
}
