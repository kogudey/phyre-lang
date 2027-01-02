# Runs screen.ppl on a pseudo-terminal, once for each way that it can end, and
# prints what the terminal got. The first argument is the program.
import fcntl, os, pty, re, select, signal, struct, sys, termios, time

program = sys.argv[1]


def run(how, steps, term="xterm-256color"):
    leader, tty_fd = pty.openpty()
    fcntl.ioctl(tty_fd, termios.TIOCSWINSZ, struct.pack("HHHH", 5, 20, 0, 0))
    before = termios.tcgetattr(tty_fd)
    env = {"PATH": os.environ["PATH"], "TERM": term, "LANG": "C.UTF-8", "PPL_LEAKCHECK": "1"}
    pid = os.fork()
    if pid == 0:
        os.setsid()
        fcntl.ioctl(tty_fd, termios.TIOCSCTTY, 0)
        for fd in range(3):
            os.dup2(tty_fd, fd)
        os.closerange(3, 64)
        # Under nohup it is ignored, and would be in the program too.
        signal.signal(signal.SIGHUP, signal.SIG_DFL)
        os.execvpe(program, [program, how], env)
    got = b""
    status = None

    def read(wait):
        nonlocal got
        end = time.time() + wait
        while time.time() < end:
            if select.select([leader], [], [], 0.02)[0]:
                try:
                    got += os.read(leader, 65536)
                except OSError:
                    # The terminal closes a moment before the process is gone.
                    time.sleep(0.02)
                    return

    def until(what):
        for _ in range(500):
            if what in got:
                return
            read(0.02)
        got_ = got.replace(b"\x1b", b"^")
        sys.exit("%s: no %r in %r" % (how, what, got_))

    raw = None
    for step in steps:
        if step[0] == "until":
            until(step[1])
            raw = raw or termios.tcgetattr(tty_fd)
        elif step[0] == "keys":
            got = b""
            os.write(leader, step[1])
        elif step[0] == "size":
            fcntl.ioctl(tty_fd, termios.TIOCSWINSZ, struct.pack("HHHH", step[2], step[1], 0, 0))
        elif step[0] == "signal":
            os.kill(pid, step[1])
        elif step[0] == "stopped":
            _, s = os.waitpid(pid, os.WUNTRACED)
            print("  stopped:", os.WIFSTOPPED(s), "terminal as before:", termios.tcgetattr(tty_fd) == before)
            read(0.1)
            got = b""
    for _ in range(1000):
        read(0.02)
        done, status = os.waitpid(pid, os.WNOHANG)
        if done:
            break
    else:
        os.kill(pid, signal.SIGKILL)
        sys.exit(how + ": it does not end")
    read(0.1)
    text = got.decode("utf-8", "replace")
    left = text.rfind("\x1b[?1049l")
    after = text[left + 8 :] if left >= 0 else text
    code = "signal %d" % os.WTERMSIG(status) if os.WIFSIGNALED(status) else "exit %d" % os.WEXITSTATUS(status)
    print("%s: %s, terminal as before %s" % (how or "plain", code, termios.tcgetattr(tty_fd) == before))
    if how in ("wait", ""):
        print("  raw meanwhile:", not raw[3] & termios.ICANON)
    print("  after it:", repr(re.sub(r" at \S*/", " at ", after)))
    os.close(leader)
    os.close(tty_fd)
    return text


ready = ("until", b"ready")
text = run("timeout", [ready])
print("  at first:", repr(text[: text.index("ready") + 5]))
print("  at the end:", repr(text[text.index("ready") + 5 : text.rindex("\x1b[?1049l") + 8]))
run("twice", [ready])
run("panic", [ready])
run("wake", [ready])
text = run("codes", [ready])
print("  codes:", repr(text[text.index("\x1b]2;") : text.index("\x07") + 1]))
for sig in (signal.SIGTERM, signal.SIGHUP, signal.SIGSEGV):
    run("wait", [ready, ("signal", sig)])
run("", [ready, ("keys", b"\x1b[A"), ("until", b"ArrowUp"), ("size", 30, 7), ("until", b"30x7"), ("keys", b"\x1b"), ("until", b"Escape"), ("keys", b"q")])
run("", [ready, ("keys", b"z"), ("stopped",), ("signal", signal.SIGCONT), ("until", b"\x1b[?1049h"), ("until", b"20x5"), ("keys", b"q")])
text = run("keys", [ready, ("keys", b"q")], term="linux")
run("missing", [], term="dumb")
