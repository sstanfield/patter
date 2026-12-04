#!/bin/sh
# Installs patter's desktop entry and its icons, for you alone by default:
#   packaging/linux/install.sh            into ${XDG_DATA_HOME:-~/.local/share}
#   sudo packaging/linux/install.sh /usr/local/share    for everyone
# The launcher then lists patter with its icon, and the desktop shows the
# icon for its windows: on Wayland through the entry (the window's app id
# is its name, `patter`), on X11 also from the window itself. patter must
# be on your PATH.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
data=${1:-${XDG_DATA_HOME:-$HOME/.local/share}}
mkdir -p "$data/applications"
cp "$here/patter.desktop" "$data/applications/patter.desktop"
for dir in "$here"/icons/hicolor/*/apps; do
    size=$(basename "$(dirname "$dir")")
    mkdir -p "$data/icons/hicolor/$size/apps"
    cp "$dir/patter.png" "$data/icons/hicolor/$size/apps/patter.png"
done
# A system directory has an icon cache that must know of the new files;
# a user's directory has none unless someone made one.
if [ -f "$data/icons/hicolor/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null; then
    gtk-update-icon-cache -q "$data/icons/hicolor" || true
fi
echo "installed patter's desktop entry and icons in $data"
