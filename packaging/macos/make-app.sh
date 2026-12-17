#!/bin/sh
# Wrap the built programs in Scour.app. Run on the Mac, after
#
#   cargo build --release -p scour -p scourd -p scour-gui -p scour-tui \
#       -p scour-web -p scour-watch -p scour-mcp -p scour-extractor
#
#   packaging/macos/make-app.sh [--from DIR] [DESTINATION]
#
# DIR is where the programs are (default: $CARGO_TARGET_DIR/release, else
# target/release); DESTINATION is where the app goes (default: ~/Applications).
#
# **One bundle, every program in it.** The window is the bundle's own program;
# the service, the command line and the other faces sit beside it in
# Contents/MacOS, where each face looks for `scourd` before PATH. So the
# service a face starts is the bundle's, and macOS asks in Scour's name.
# Nothing outside the bundle is touched: the index stays in
# ~/Library/Application Support/scour. A running service is told to stop, so
# the next face starts the new one.
#
# **macOS asks for each protected folder** — Desktop, Documents, Downloads,
# the photo library — the first time the service walks into it; the walk
# goes on around it and walks it when answered. Signed ad hoc, the answer
# belongs to this build: a rebuild asks again.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
from=
while [ $# -gt 0 ]; do
    case "$1" in
        --from) from=$2; shift 2 ;;
        -h|--help) sed -n '2,/^set -eu$/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
        -*) echo "make-app.sh: unknown option $1" >&2; exit 2 ;;
        *) break ;;
    esac
done
[ -n "$from" ] || from=${CARGO_TARGET_DIR:-$root/target}/release
dest=${1:-"$HOME/Applications"}
app="$dest/Scour.app"
bins="scour-gui scourd scour scour-tui scour-web scour-watch scour-mcp scour-extractor"
version=$(sed -n 's/^version *= *"\(.*\)".*/\1/p' "$root/Cargo.toml" | head -1)

for b in $bins; do
    [ -x "$from/$b" ] || { echo "make-app.sh: no $from/$b: build it first" >&2; exit 1; }
done

work=$(mktemp -d "${TMPDIR:-/tmp}/scour-app.XXXXXX")
trap 'rm -rf "$work"' EXIT

# The icon. macOS draws an app's icon on a 1024 grid with the body at 824, so
# the square mark gets a margin of its own; sips rasterises the SVG itself.
sed 's/viewBox="0 0 512 512" width="128" height="128"/viewBox="-62 -62 636 636" width="1024" height="1024"/' \
    "$root/assets/scour.svg" > "$work/icon.svg"
mkdir -p "$work/scour.iconset"
for n in 16 32 128 256 512; do
    sips -s format png -Z "$n" "$work/icon.svg" --out "$work/scour.iconset/icon_${n}x${n}.png" >/dev/null
    sips -s format png -Z $((n * 2)) "$work/icon.svg" --out "$work/scour.iconset/icon_${n}x${n}@2x.png" >/dev/null
done
iconutil -c icns "$work/scour.iconset" -o "$work/scour.icns"

mkdir -p "$dest"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
for b in $bins; do
    cp "$from/$b" "$app/Contents/MacOS/$b"
done
cp "$work/scour.icns" "$app/Contents/Resources/scour.icns"
sed "s/@VERSION@/$version/g" "$here/Info.plist" > "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"

# Every program first, then the bundle: a bundle's seal covers what is in it.
for b in $bins; do
    codesign --force --sign - "$app/Contents/MacOS/$b"
done
codesign --force --sign - "$app"
# A service already running is an older one, from this bundle or another:
# stop it, so the first face to open starts this one. Asked of the new
# bundle's own command, since there may be no old one. Nothing listening is
# not an error.
"$app/Contents/MacOS/scour" stop >/dev/null 2>&1 || true
# Finder and the Dock learn the new icon and version without a logout.
touch "$app"
lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
[ -x "$lsregister" ] && "$lsregister" -f "$app" >/dev/null 2>&1 || true

echo "$app ($version)"
echo "open it:   open \"$app\""
echo "terminal:  \"$app/Contents/MacOS/scour\" --help"
