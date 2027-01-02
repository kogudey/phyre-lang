#!/usr/bin/python3
# A CGI script in Python: what it can see of the host.
import os
print("Content-Type: text/plain")
print()
print("python", os.environ.get("SERVER_NAME"), os.environ.get("TZ", "-"))
for path in ["/etc/passwd", "/proc/self/status", "/tmp"]:
    print(path, os.path.exists(path))
print("uid", os.getuid())
print("itself", os.path.samefile(os.environ["SCRIPT_FILENAME"], "env.py"))
