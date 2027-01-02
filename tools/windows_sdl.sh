#!/bin/sh
# Makes SDL3 for programs for Windows with windows (spec 15.4), which `pplc
# --target=windows` finds beside itself and puts into them:
#
#   sh tools/windows_sdl.sh [--prefix=/usr/local] [path/to/SDL]
#
#   <prefix>/libexec/pplc/windows/{libSDL3.a,SDL3-LICENSE.txt}
#
# The path is SDL3's sources, 3.4 or later. Without it, git gets the release
# named below from https://github.com/libsdl-org/SDL. It needs cmake, ninja and
# mingw-w64 with its C++ compiler. Only what std.ui uses goes in: no sound, no 3D, no
# gamepads. DESTDIR goes before the prefix.
set -eu

release=release-3.4.22
prefix=/usr/local
from=
for a in "$@"; do
    case $a in
        --prefix=/*) prefix=${a#--prefix=} ;;
        -h | --help) sed -n '2,/^set/{/^set/d;s/^# \{0,1\}//;p;}' "$0"; exit 0 ;;
        -*) echo "windows_sdl.sh: I do not know \`$a\`; a prefix is a full path, as in --prefix=/usr/local" >&2; exit 2 ;;
        *) from=$a ;;
    esac
done
to=${DESTDIR:-}$prefix/libexec/pplc/windows
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
if [ -z "$from" ]; then
    git clone -q --depth 1 --branch "$release" https://github.com/libsdl-org/SDL "$work/sdl"
    from=$work/sdl
fi
if [ ! -f "$from/include/SDL3/SDL.h" ]; then
    echo "windows_sdl.sh: $from has no sources of SDL3; they are at https://github.com/libsdl-org/SDL" >&2
    exit 1
fi
from=$(cd "$from" && pwd)
cat > "$work/mingw.cmake" <<'C'
set(CMAKE_SYSTEM_NAME Windows)
set(CMAKE_SYSTEM_PROCESSOR x86_64)
set(CMAKE_C_COMPILER x86_64-w64-mingw32-gcc)
set(CMAKE_CXX_COMPILER x86_64-w64-mingw32-g++)
set(CMAKE_RC_COMPILER x86_64-w64-mingw32-windres)
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
C
cmake -G Ninja -S "$from" -B "$work/b" -DCMAKE_TOOLCHAIN_FILE="$work/mingw.cmake" \
    -DCMAKE_BUILD_TYPE=MinSizeRel -DSDL_SHARED=OFF -DSDL_STATIC=ON -DSDL_INSTALL=OFF \
    -DSDL_TEST_LIBRARY=OFF -DSDL_TESTS=OFF -DSDL_EXAMPLES=OFF \
    -DSDL_AUDIO=OFF -DSDL_RENDER=OFF -DSDL_GPU=OFF -DSDL_VULKAN=OFF -DSDL_OPENGL=OFF \
    -DSDL_OPENGLES=OFF -DSDL_CAMERA=OFF -DSDL_JOYSTICK=OFF -DSDL_HAPTIC=OFF \
    -DSDL_HIDAPI=OFF -DSDL_SENSOR=OFF -DSDL_POWER=OFF
ninja -C "$work/b"
mkdir -p "$to"
cp "$work/b/libSDL3.a" "$to/libSDL3.a"
cp "$from/LICENSE.txt" "$to/SDL3-LICENSE.txt"
echo "installed $to/libSDL3.a"
