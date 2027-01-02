#!/usr/bin/env python3
"""Runs the pieces of PHP, Python, Go and Rust in docs/source and compares what they write
with the block `out`, `out-runtime`, `out-silent` or `out-caught` after each: python3 tool/check_others.py. PHP and Go run in the
containers docker.io/library/php:fpm and docker.io/library/golang, with podman; Rust is built with the rustc of this computer, as a release.

The query builders in docs/others run with their libraries, which `--fetch` gets from the
internet into docs/others/libs, or into the folder that PPL_DOC_LIBS names. Without them
these programs are left out, and it says so."""
import concurrent.futures, glob, os, re, subprocess, sys, tempfile
here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
bad = 0
for f in sorted(glob.glob(here + '/source/**/*.md', recursive=True)):
    parts = re.findall(r'```([\w-]+)\n(.*?)```', open(f).read(), re.S)
    for i, (lang, code) in enumerate(parts):
        if lang not in ('php', 'python', 'go', 'rust'):
            continue
        if code.startswith('//! file '):
            continue  # one of BUILDERS, below
        want = parts[i + 1][1].strip() if i + 1 < len(parts) and parts[i + 1][0].startswith('out') else None
        with tempfile.TemporaryDirectory() as d:
            name = {'php': 'a.php', 'python': 'a.py', 'go': 'a.go', 'rust': 'a.rs'}[lang]
            open(d + '/' + name, 'w').write(('<?php\n' if lang == 'php' else '') + code)
            box = ['podman', 'run', '--rm', '-i', '--network=none', '--security-opt', 'label=disable', '-v', d + ':/w', '-w', '/w']
            run = {'php': box + ['docker.io/library/php:fpm', 'php', name], 'python': ['python3', '-I', d + '/' + name],
                   'go': box + ['docker.io/library/golang', 'go', 'run', name],
                   'rust': ['sh', '-c', 'cd "$0" && rustc --edition 2021 -O -o a a.rs && ./a', d]}[lang]
            r = subprocess.run(run, capture_output=True, text=True)
            said = (r.stdout + r.stderr).strip()
        # `such as …`: another one on each run.
        good = want is None or want.startswith('such as ') or want in said or want.split(': ', 1)[-1] in said
        bad += not good
        print(('ok   ' if good else 'WRONG'), os.path.basename(f), lang, '|', said.splitlines()[-1][:90] if said else '')
        if not good:
            print('  wanted:', want, '\n  said:', said[:400])

# ---- the query builders: each as it is, and with `emial` in its last condition
libs = os.path.abspath(os.environ.get('PPL_DOC_LIBS') or here + '/others/libs')
podman = ['podman', 'run', '--rm', '--security-opt', 'label=disable']
CARGO = """[package]
name = "a"
version = "0.1.0"
edition = "2021"

[dependencies]
diesel = { version = "=2.4.1", features = ["sqlite", "chrono"] }
libsqlite3-sys = { version = "*", features = ["bundled"] }
chrono = "0.4"
"""
FETCH = {
    'laravel': ('docker.io/library/composer:2', 'composer require --no-interaction --quiet illuminate/database:13.50.0 illuminate/events:13.50.0'),
    'sqlalchemy': ('docker.io/library/python:3-slim', 'pip install -q --root-user-action=ignore --target . sqlalchemy==2.1.10'),
    'gorm': ('docker.io/library/golang', 'export GOMODCACHE=/libs/.mod GOFLAGS=-modcacherw; go mod init a; go get gorm.io/gorm@v1.31.2 gorm.io/driver/sqlite@v1.6.0'),
    'diesel': ('docker.io/library/rust', 'export CARGO_HOME=/libs/.cargo; mkdir -p src; echo "fn main() {}" > src/main.rs; cargo build -q'),
}
# The library, the program, its container, how it is run, and what it says to `emial`.
BUILDERS = [
    ('laravel', 'query.php', 'docker.io/library/php:fpm', 'php /w/query.php', 'no such column: u.emial'),
    ('sqlalchemy', 'query.py', 'docker.io/library/python:3-slim', 'PYTHONDONTWRITEBYTECODE=1 PYTHONPATH=/libs python /w/query.py', 'AttributeError: emial'),
    ('gorm', 'query.go', 'docker.io/library/golang', 'export GOMODCACHE=/libs/.mod GOFLAGS=-mod=mod; mkdir /tmp/x; cp /w/query.go /libs/go.mod /libs/go.sum /tmp/x; cd /tmp/x; go run .', 'no such column: u.emial'),
    ('diesel', 'query.rs', 'docker.io/library/rust', 'export CARGO_HOME=/libs/.cargo; mkdir -p /tmp/x/src; cp /w/query.rs /tmp/x/src/main.rs; cp /libs/Cargo.* /tmp/x; cp -r /libs/target /tmp/x; cd /tmp/x; cargo run -q --offline', 'cannot find value `emial` in module `users`'),
]
if '--fetch' in sys.argv:
    for name, (image, command) in FETCH.items():
        os.makedirs(libs + '/' + name, exist_ok=True)
        if name == 'diesel':
            open(libs + '/diesel/Cargo.toml', 'w').write(CARGO)
        subprocess.run(podman + ['-v', libs + '/' + name + ':/libs', '-w', '/libs', image, 'sh', '-c', command], check=True)


def built(job):
    (name, file, image, command, error), typo = job
    code = open(here + '/others/' + file).read()
    if typo:
        k = code.rindex('//---' if '//---' in code else '#---')
        k = code.rindex('email', 0, k)
        code = code[:k] + 'emial' + code[k + 5:]
    with tempfile.TemporaryDirectory() as d:
        open(d + '/' + file, 'w').write(code)
        r = subprocess.run(podman + ['--network=none', '-v', d + ':/w:ro', '-v', libs + '/' + name + ':/libs', image, 'sh', '-c', command], capture_output=True, text=True)
    return name, typo, r.stdout.replace('.00', ''), r.stderr, error


page = open(here + '/source/index.md').read()
jobs = []
for b in BUILDERS:
    if os.path.isdir(libs + '/' + b[0]):
        jobs += [(b, False), (b, True)]
    else:
        print('LEFT OUT', b[1], '| there is no', libs + '/' + b[0] + '; --fetch gets it')
RIGHT = 'Ada 900\nDerya 700\nBora 40\n'
with concurrent.futures.ThreadPoolExecutor(4) as pool:
    for name, typo, out, err, error in pool.map(built, jobs):
        if not typo:
            good = out == RIGHT + '--\nDerya 700\n'
        else:
            # Without a search it works, but for Diesel, which is not built.
            good = error in out + err and error in page and (out == '' if name == 'diesel' else out.startswith(RIGHT))
        bad += not good
        print('ok   ' if good else 'WRONG', name, 'with emial' if typo else 'as it is', '|', error if typo else out.replace('\n', ' '))
        if not good:
            print(out[-600:], err[-1200:])
sys.exit(bad > 0)
