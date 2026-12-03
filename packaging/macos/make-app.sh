#!/bin/sh
# Builds target/release/Patter.app: the release binaries (stripped: patter,
# and pitter next to it, which patter's shells find on their PATH, D-92),
# its Info.plist, icon and man pages, signed ad hoc (enough to run on this
# machine).
#   packaging/macos/make-app.sh
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
cargo build --release -p patter -p pitter
# Where cargo put it (CARGO_TARGET_DIR or build.target-dir may move it).
target=$(cargo metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
# patter's own version (D-82), not the workspace's.
version=$(sed -n 's/^version = "\(.*\)"/\1/p' crates/patter/Cargo.toml | head -1)
app=$target/release/Patter.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/man/man1"
for bin in patter pitter; do
    cp "$target/release/$bin" "$app/Contents/MacOS/$bin"
    strip -x "$app/Contents/MacOS/$bin"
done
cp docs/patter.1 docs/pitter.1 "$app/Contents/Resources/man/man1/"
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
# The icon: drawn by make-icon.py at every size an .icns wants.
set_dir=$(mktemp -d)/patter.iconset
mkdir -p "$set_dir"
for n in 16 32 128 256 512; do
    python3 packaging/macos/make-icon.py "$n" "$set_dir/icon_${n}x${n}.png"
    python3 packaging/macos/make-icon.py "$((n * 2))" "$set_dir/icon_${n}x${n}@2x.png"
done
iconutil -c icns "$set_dir" -o "$app/Contents/Resources/patter.icns"
rm -rf "$(dirname "$set_dir")"
# pitter first: the bundle's signature covers the main program only.
codesign --force --sign - "$app/Contents/MacOS/pitter" >/dev/null 2>&1
codesign --force --sign - "$app" >/dev/null 2>&1
echo "$app ($(du -sh "$app" | cut -f1)); install with: cp -R $app /Applications/"
