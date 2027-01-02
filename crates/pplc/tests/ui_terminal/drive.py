# Runs main.ppl on a pseudo-terminal, does what a user does, and prints what
# shows. The first argument is the program. The terminal here knows the codes
# that std.terminal sends and no others.
import fcntl, os, pty, re, select, shutil, signal, struct, sys, termios, time, unicodedata

COLS, ROWS = 60, 18


CONSOLE = "000000 aa0000 00aa00 aa5500 0000aa aa00aa 00aaaa aaaaaa 555555 ff5555 55ff55 ffff55 5555ff ff55ff 55ffff ffffff".split()


class Screen:
    def __init__(self):
        self.x = self.y = 0
        self.look = ()
        self.cursor = False
        self.rest = b""
        self.raw = b""
        # The 16 colors of the console of Linux, where it is one.
        self.colors = None
        self.clear()

    def clear(self):
        self.cells = [[(" ", ()) for _ in range(COLS)] for _ in range(ROWS)]

    def feed(self, data):
        self.raw += data
        text = (self.rest + data).decode("utf-8", "surrogateescape")
        self.rest = b""
        i = 0
        while i < len(text):
            c = text[i]
            if c == "\x1b" and self.colors and text[i + 1 : i + 2] == "]":
                # It has only these two, and they end by themselves.
                if text[i + 2 : i + 3] == "R":
                    self.colors = list(CONSOLE)
                    i += 3
                elif len(text) < i + 10:
                    self.rest = text[i:].encode("utf-8", "surrogateescape")
                    return
                else:
                    assert text[i + 2] == "P", text[i : i + 10]
                    self.colors[int(text[i + 3], 16)] = text[i + 4 : i + 10].lower()
                    i += 10
                continue
            if c == "\x1b":
                m = re.compile(r"\x1b(\[([<>=?]?)([\d;]*)( ?)([a-zA-Z~])|\].*?(\x07|\x1b\\))", re.S).match(text, i)
                if not m:
                    self.rest = text[i:].encode("utf-8", "surrogateescape")
                    return
                i = m.end()
                if m.group(5):
                    self.code(m.group(2), m.group(3), m.group(5))
                continue
            i += 1
            if c in "\r\n":
                self.x, self.y = (0, self.y) if c == "\r" else (self.x, min(self.y + 1, ROWS - 1))
                continue
            if "\udc80" <= c <= "\udcff":
                self.rest = text[i - 1 :].encode("utf-8", "surrogateescape")
                return
            wide = 2 if unicodedata.east_asian_width(c) in "WF" else 1
            if self.x < COLS:
                self.cells[self.y][self.x] = (c, self.look)
                if wide == 2 and self.x + 1 < COLS:
                    self.cells[self.y][self.x + 1] = ("", self.look)
            self.x += wide

    def code(self, mark, numbers, end):
        n = [int(x or 0) for x in numbers.split(";")]
        if end == "H":
            self.y, self.x = n[0] - 1, (n[1] if len(n) > 1 else 1) - 1
        elif end == "J":
            self.clear()
        elif end == "m" and mark == "":
            self.look = tuple(n)
            if self.colors:
                # Bold is a light text there, and only 8 are behind one.
                assert set(n) <= {0, 1, *range(30, 38), *range(40, 48)}, n
                back = self.colors[max([x - 40 for x in n if x >= 40] or [0])]
                self.look = (48, 2) + tuple(bytes.fromhex(back))
        elif mark == "?" and end in "hl" and n == [25]:
            self.cursor = end == "h"
        elif mark == "?" and end == "l" and 1049 in n:
            # What was there before; here that is nothing.
            self.clear()
            self.x = self.y = 0

    def rows(self):
        return ["".join(c for c, _ in r).rstrip() for r in self.cells]

    def background(self, x, y):
        look = self.cells[y][x][1]
        return "%02x%02x%02x" % look[look.index(48) + 2 : look.index(48) + 5] if 48 in look else ""


class Run:
    def __init__(self, args, **more):
        self.leader, tty = pty.openpty()
        fcntl.ioctl(tty, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
        env = {"PATH": os.environ["PATH"], "HOME": "/", "TERM": "xterm-256color", "COLORTERM": "truecolor", "LANG": "C.UTF-8", **more}
        self.pid = os.fork()
        if self.pid == 0:
            os.setsid()
            fcntl.ioctl(tty, termios.TIOCSCTTY, 0)
            for fd in range(3):
                os.dup2(tty, fd)
            os.closerange(3, 64)
            os.execve(args[0], args, env)
        os.close(tty)
        self.screen = Screen()
        if env["TERM"] == "linux":
            self.screen.colors = list(CONSOLE)

    def read(self, wait):
        end = time.time() + wait
        while time.time() < end:
            if select.select([self.leader], [], [], 0.02)[0]:
                try:
                    self.screen.feed(os.read(self.leader, 65536))
                except OSError:
                    return False
        return True

    def until(self, what):
        for _ in range(400):
            if any(what in r for r in self.screen.rows()):
                self.read(0.05)
                return
            self.read(0.03)
        sys.exit("no %r in\n%s" % (what, "\n".join(self.screen.rows())))

    def keys(self, s):
        os.write(self.leader, s.encode())

    def click(self, x, y, times=1):
        for _ in range(times):
            self.keys("\x1b[<0;%d;%dM\x1b[<0;%d;%dm" % (x + 1, y + 1, x + 1, y + 1))

    def show(self, what):
        s = self.screen
        print("== " + what + (", cursor at %d,%d" % (s.x, s.y) if s.cursor else ""))
        print("\n".join("|" + r for r in s.rows()))

    def end(self):
        for _ in range(400):
            if not self.read(0.02):
                # The terminal closes a moment before the process is gone.
                time.sleep(0.02)
            done, status = os.waitpid(self.pid, os.WNOHANG)
            if done:
                self.read(0.05)
                return os.waitstatus_to_exitcode(status)
        sys.exit("it does not end:\n" + "\n".join(self.screen.rows()))


def read_file(path):
    try:
        with open(path, "rb") as f:
            return f.read()
    except OSError:
        return b""


signal.signal(signal.SIGHUP, signal.SIG_DFL)
both, alone = sys.argv[1], sys.argv[2]
home = "/tmp/ppl-files"
shutil.rmtree(home, ignore_errors=True)
os.makedirs(home + "/docs")
os.makedirs(home + "/.secret")
for name in ("docs/note.txt", "b.txt", "A.txt", "picture.png", ".hidden"):
    open(home + "/" + name, "w").close()
r = Run([both, "-terminal"])
r.until("terminal: yes")
r.show("the controls")
s = r.screen
print("backgrounds:", s.background(0, 0), s.background(8, 3), s.background(20, 5))

r.keys(" Lovelaceğ\x1b[D\x1b[D\x7f")
r.until("Lovelaeğ")
r.show("typed")
r.read(0.1)
rows = s.rows()
# Keys that come faster than the picture is drawn: all of them count, and it is
# not drawn for each.
before = s.raw.count(b"\x1b[?2026h")
r.keys("z" * 300)
r.until("z" * 10)
r.read(0.4)
print("fast keys:", "few pictures" if s.raw.count(b"\x1b[?2026h") - before < 60 else "too many")
r.keys("\x7f" * 300)
r.until("Lovelaeğ")
r.read(0.2)
print("and back:", s.rows() == rows)
r.click(1, 2)
r.until("off")
print("ticked:", s.rows()[2])
r.keys("\t \t")
r.keys("\x1b[Z")
r.until("[x] Not")
print("by keys:", s.rows()[2])

r.click(28, 3)
r.until("✓")
r.show("a list")
r.keys("\x1b[B\r")
r.until("Blue")
r.read(0.1)
print("chosen:", s.rows()[3])

r.click(37, 3)
r.until("Sure?")
r.show("a dialog")
r.keys("\x1b")
r.until("no")
r.read(0.1)
print("escaped:", s.rows()[-1])

r.keys("\x1b[21~")
r.until("Marked")
r.keys("\x1b[B" * 6 + "\x1b[C")
r.until("Deep")
r.show("menus")
r.keys("\r")
r.until("deep")

r.keys("\x0f")
r.until("Hidden files")
r.show("a file")
r.keys("\x1b[B\r")
r.until(home + "/docs")
r.show("in a folder")
r.keys("\x7f")
r.until("A.txt")
r.read(0.1)
print("back on:", [s.rows()[y][6:20].strip() for y in (4, 5, 6) if s.background(8, y) != s.background(8, 8)])
r.keys("\t nothing\r")
r.until("There is nothing")
r.keys("\x7f" * 20 + home + "/docs/note.txt\r")
r.until("chose")
r.read(0.1)
print(s.rows()[-1])
r.keys("\x13")
r.until("Save as")
r.keys("\x1b[F" + "\x7f" * 20 + "note.txt\r")
r.until("Save again")
r.show("saving")
r.keys("\r")
r.until("save " + home + "/docs/note.txt")
r.keys("\x04")
r.until("Open a folder")
r.keys("\x1b[B")
r.read(0.1)
r.show("a folder")
r.click(50, [i for i, x in enumerate(s.rows()) if "Cancel" in x][0])
r.until("folder " + home + "/docs")

r.click(12, 1)
r.until("Row 0")
r.show("rows")
r.keys("\x1b[<65;10;8M\x1b[<65;10;8M")
r.read(0.2)
print("scrolled:", s.rows()[3])
r.click(5, 5)
r.read(0.1)
print("picked:", s.background(5, 5), "beside:", s.background(5, 6))

r.click(18, 1)
r.until("src")
r.click(1, 2)
r.until("main.ppl")
print("tree:", s.rows()[2], "/", s.rows()[3])

r.click(23, 1)
r.until("docked in cells")
r.show("docked")
r.click(6, 3)
r.keys("side")
r.until("inside")
r.show("typed in it")
r.click(9, 4)
r.until("Two")
r.show("its list")
r.keys("\x1b[B\r")
r.until("list 1")
r.read(0.1)
print(s.rows()[2], "/", s.rows()[4])
r.click(29, 1)
r.until("Red:")
r.show("a color")
r.click(1, 3)
r.until("color")
print(s.rows()[-1], s.background(1, 3), s.background(16, 3), s.background(32, 3))
r.click(12, 1)
r.until("Row 5")

# The terminal goes to another program, and Ctrl+C is for that one.
r.keys("\x14")
r.until("in " + home)
r.keys("words\n")
r.until("got words")
r.keys("\x03")
r.until("ended 4")
print("cursor:", s.raw[s.raw.rindex(b" q") - 1 :][:3], s.raw.rindex(b" q") > s.raw.rindex(b"got words"))
r.show("again after another program")
r.keys("\x12")
r.until("cannot start")
print(s.rows()[-1])
# One beside it gets no way to the terminal.
r.keys("\x0b")
r.until("done")
print(s.rows()[-1], [x for x in s.rows() if "spoiled" in x])

# Another size.
COLS, ROWS = 40, 12
s.clear()
fcntl.ioctl(r.leader, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
r.read(0.3)
r.show("smaller")
r.keys("\x11")
print("exit code:", r.end())
print("after it:", repr(s.raw[s.raw.rindex(b"\x1b[?1049l") + 8 :].decode()))
COLS, ROWS = 60, 18

# The programs beside it end with it when the terminal goes away. It ends
# also with SIGHUP ignored, as nohup does.
beside = lambda: [p for p in os.listdir("/proc") if p.isdigit() and b"sleep\x00100\x00" == read_file("/proc/" + p + "/cmdline")]
# So do those that they started, when it ends as usual. Each is in a session
# of its own, so none has the terminal.
r = Run([both, "-terminal"])
r.until("terminal: yes")
r.keys("\x0b")
r.until("done")
print("beside it:", len(beside()), "in its session:", len([p for p in beside() if os.getsid(int(p)) == os.getsid(r.pid)]))
r.keys("\x11")
print("exit code:", r.end(), "beside it:", len(beside()))
for ignored in (False, True):
    signal.signal(signal.SIGHUP, signal.SIG_IGN if ignored else signal.SIG_DFL)
    r = Run([both, "-terminal"])
    r.until("terminal: yes")
    r.keys("\x0b")
    r.until("done")
    print("beside it:", len(beside()))
    os.close(r.leader)
    done = 0
    for _ in range(500):
        done = done or os.waitpid(r.pid, os.WNOHANG)[0]
        if done and (ignored or not beside()):
            break
        time.sleep(0.02)
    print("when it is gone:", "ended" if done else "still runs", "" if ignored else len(beside()))
    for p in beside():
        os.kill(int(p), signal.SIGKILL)
signal.signal(signal.SIGHUP, signal.SIG_DFL)

# The console of Linux has the same colors, and its own again after it. In the
# dark look nothing is light.
with open(home + "/dark.ini", "w") as f:
    f.write("[look]\ndark = yes\n")
for more in ({}, {"TERM": "linux", "COLORTERM": ""}, {"PPL_UI_INI": home + "/dark.ini"}, {"PPL_UI_INI": home + "/dark.ini", "TERM": "linux", "COLORTERM": ""}):
    r = Run([both, "-terminal"], **more)
    r.until("terminal: yes")
    s = r.screen
    print("colors:", sorted({s.background(x, y) for y in range(ROWS) for x in range(COLS)}))
    r.keys("\x11")
    print("exit code:", r.end(), "" if not s.colors else "its own again: %s, left there: %s" % (s.colors == CONSOLE, [x for x in s.rows() if x]))

for args in (["args", "-terminal", "a", "--", "-desktop"], ["args", "--desktop", "-x"]):
    r = Run([both] + args)
    r.end()
    print("arguments:", r.screen.rows()[0])
r = Run([alone, "args", "-terminal"])
r.end()
print("built for one:", r.screen.rows()[0])
r = Run([alone])
r.until("terminal: yes")
r.keys("\x11")
print("a terminal alone:", r.end())
r = Run([both, "-desktop"], SDL_VIDEODRIVER="no such driver")
print("no windows:", r.end(), r.screen.rows()[0][:30])
r = Run([both], TERM="dumb")
print("nothing at all:", r.end(), r.screen.rows()[0][:37])
