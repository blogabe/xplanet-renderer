#!/bin/zsh
# Usage: zsh build-cpp-1.6.2.zsh archive.tar.gz brew-prefix work-directory
# Creates a NEW directory with the contraction-off and default builds; no install.
# Override XP_OPT_LEVEL (O2 or Os) and XP_MACOS_MIN (13.0 or 27.0) for controls.
set -euo pipefail
if (( $# != 3 )); then
  print -u2 -- "usage: zsh $0 archive.tar.gz brew-prefix new-work-directory"
  exit 2
fi
archive=${1:A}
brew=${2:A}
work=${3:A}
expected=104316b5415cfbf5322cb323acf83f393efc2614a8627a2479312859b5a19f21
actual=$(shasum -a 256 < "$archive")
[[ "${actual%% *}" == "$expected" ]] || { print -u2 -- "Wrong 1.6.2 archive SHA-256"; exit 1; }
[[ $(uname -m) == arm64 && $(uname -s) == Darwin ]] || { print -u2 -- "Run on Apple silicon macOS"; exit 1; }
mkdir "$work"
export PATH="$brew/bin:/usr/bin:/bin:/usr/sbin:/sbin"
export PKG_CONFIG_PATH="$brew/opt/freetype/lib/pkgconfig:$brew/opt/libpng/lib/pkgconfig:$brew/opt/jpeg-turbo/lib/pkgconfig:$brew/opt/libtiff/lib/pkgconfig"
export CPPFLAGS="-I$brew/opt/libpng/include -I$brew/opt/jpeg-turbo/include -I$brew/opt/libtiff/include -I$brew/opt/cspice/include"
export LDFLAGS="-L$brew/opt/libpng/lib -L$brew/opt/jpeg-turbo/lib -L$brew/opt/libtiff/lib -L$brew/opt/cspice/lib"
opt=${XP_OPT_LEVEL:-O2}
[[ "$opt" == O2 || "$opt" == Os ]] || { print -u2 -- "XP_OPT_LEVEL must be O2 or Os"; exit 2; }
export CC=/usr/bin/clang CXX=/usr/bin/clang++ MACOSX_DEPLOYMENT_TARGET=${XP_MACOS_MIN:-13.0}
{ sw_vers; uname -m; "$CXX" --version; xcrun --show-sdk-version; } > "$work/toolchain.txt"
for mode in off default; do
  mkdir "$work/$mode"
  tar -xzf "$archive" -C "$work/$mode"
  (
    cd "$work/$mode/xplanet-1.6.2"
    ./prepare-build.sh
    export CFLAGS="-$opt -g" CXXFLAGS="-$opt -g"
    if [[ "$mode" == off ]]; then
      CFLAGS+=" -ffp-contract=off"
      CXXFLAGS+=" -ffp-contract=off"
    fi
    ./configure --disable-dependency-tracking --prefix="$work/staging" \
      --without-cygwin --with-aqua --enable-desktop-layer --with-png --without-x \
      --without-xscreensaver --without-gif --with-jpeg --with-tiff --with-cspice \
      --without-pango --without-pnm > "$work/$mode/configure.log" 2>&1
    make -j4 V=1 > "$work/$mode/build.log" 2>&1
    ./src/xplanet -version > "$work/$mode/version.txt"
    shasum -a 256 ./src/xplanet
  )
done
