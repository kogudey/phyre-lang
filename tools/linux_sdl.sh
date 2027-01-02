#!/bin/sh
# Makes SDL3 for programs with windows that need no shared library (`-static`,
# spec 15.4), which pplc finds beside itself and puts into them:
#
#   sh tools/linux_sdl.sh [--prefix=/usr/local] [path/to/SDL]
#
#   <prefix>/libexec/pplc/linux/{libSDL3.a,SDL3-LICENSE.txt}
#
# The path is SDL3's sources, 3.2 or later. Without it, git gets the release
# named below from https://github.com/libsdl-org/SDL. It needs cmake, a C
# compiler and the static X11 libraries, on Debian and Ubuntu:
#
#   apt install cmake gcc libx11-dev libxext-dev libxcursor-dev libxi-dev \
#       libxrandr-dev libxfixes-dev libxrender-dev libxcb1-dev
#
# The windows are X11's, which desktops with Wayland show too. What they need of
# X11 is in the library, so building a program needs none of the above. Only
# what std.ui uses goes in: no sound, no 3D, no gamepads. DESTDIR goes before the
# prefix.
set -eu

release=release-3.4.22
prefix=/usr/local
from=
for a in "$@"; do
    case $a in
        --prefix=/*) prefix=${a#--prefix=} ;;
        -h | --help) sed -n '2,/^set/{/^set/d;s/^# \{0,1\}//;p;}' "$0"; exit 0 ;;
        -*) echo "linux_sdl.sh: I do not know \`$a\`; a prefix is a full path, as in --prefix=/usr/local" >&2; exit 2 ;;
        *) from=$a ;;
    esac
done
to=${DESTDIR:-}$prefix/libexec/pplc/linux
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Each before those that it uses.
libs=
for l in Xcursor Xi Xrandr Xfixes Xrender Xext X11 xcb Xau Xdmcp; do
    f=$(${CC:-cc} -print-file-name=lib$l.a)
    if [ ! -f "$f" ]; then
        echo "linux_sdl.sh: lib$l.a is not here; on Debian and Ubuntu:" >&2
        echo "  apt install cmake gcc libx11-dev libxext-dev libxcursor-dev libxi-dev libxrandr-dev libxfixes-dev libxrender-dev libxcb1-dev" >&2
        exit 1
    fi
    libs="$libs $f"
done
if [ -z "$from" ]; then
    git clone -q --depth 1 --branch "$release" https://github.com/libsdl-org/SDL "$work/sdl"
    from=$work/sdl
fi
if [ ! -f "$from/include/SDL3/SDL.h" ]; then
    echo "linux_sdl.sh: $from has no sources of SDL3; they are at https://github.com/libsdl-org/SDL" >&2
    exit 1
fi
from=$(cd "$from" && pwd)
cmake -S "$from" -B "$work/b" -DCMAKE_BUILD_TYPE=MinSizeRel -DSDL_SHARED=OFF -DSDL_STATIC=ON \
    -DSDL_INSTALL=OFF -DSDL_TEST_LIBRARY=OFF -DSDL_TESTS=OFF -DSDL_EXAMPLES=OFF -DSDL_DEPS_SHARED=OFF \
    -DSDL_X11=ON -DSDL_X11_SHARED=OFF -DSDL_X11_XSCRNSAVER=OFF -DSDL_X11_XTEST=OFF -DSDL_WAYLAND=OFF -DSDL_KMSDRM=OFF \
    -DSDL_DBUS=OFF -DSDL_IBUS=OFF -DSDL_FCITX=OFF -DSDL_LIBUDEV=OFF -DSDL_LIBURING=OFF -DSDL_ROCKCHIP=OFF \
    -DSDL_AUDIO=OFF -DSDL_RENDER=OFF -DSDL_GPU=OFF -DSDL_VULKAN=OFF -DSDL_OPENGL=OFF \
    -DSDL_OPENGLES=OFF -DSDL_CAMERA=OFF -DSDL_JOYSTICK=OFF -DSDL_HAPTIC=OFF \
    -DSDL_HIDAPI=OFF -DSDL_SENSOR=OFF -DSDL_POWER=OFF
cmake --build "$work/b" -j "$(nproc 2>/dev/null || echo 2)"
# All of them as one library.
{
    echo "CREATE $work/libSDL3.a"
    echo "ADDLIB $work/b/libSDL3.a"
    for f in $libs; do echo "ADDLIB $f"; done
    echo SAVE
    echo END
} | ${AR:-ar} -M
# They would open shared libraries, which a static program cannot; std.ui has
# functions for them that say no (ui_sys.c).
${OBJCOPY:-objcopy} --redefine-sym dlopen=ui_no_dlopen --redefine-sym dlsym=ui_no_dlsym \
    --redefine-sym dlclose=ui_no_dlclose --redefine-sym dlerror=ui_no_dlerror "$work/libSDL3.a"
mkdir -p "$to"
cp "$work/libSDL3.a" "$to/libSDL3.a"
cp "$from/LICENSE.txt" "$to/SDL3-LICENSE.txt"
echo "installed $to/libSDL3.a"
