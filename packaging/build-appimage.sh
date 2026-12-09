#!/usr/bin/env bash
# Build dist/microleaf-x86_64.AppImage (GUI + CLI) and
# dist/microleaf-cli-x86_64-linux (CLI only, no GTK needed).
#
# File names carry no version so every release has the same download URL
# (releases/latest/download/<name>) and app managers can track the file.
#
# Meant for Ubuntu 24.04 (what CI uses): the AppImage bundles that release's
# GTK 4 and libadwaita, so it runs on distros with glibc >= 2.39.
# Needs packaging/install-build-deps.sh and a stable Rust toolchain.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
work=${WORK:-$root/build}
out=${OUT:-$root/dist}
appdir=$work/AppDir
arch=x86_64

version=$(cargo metadata --manifest-path "$root/Cargo.toml" --no-deps --format-version 1 \
  | python3 -c 'import json,sys; print(json.load(sys.stdin)["packages"][0]["version"])')
echo "Building microleaf $version"

cargo build --manifest-path "$root/Cargo.toml" --release --locked
cargo build --manifest-path "$root/Cargo.toml" --release --locked --no-default-features --target-dir "$work/cli-target"

rm -rf "$appdir"
mkdir -p "$work/tools" "$out"
install -Dm755 "$root/target/release/microleaf" "$appdir/usr/bin/microleaf"
install -Dm644 "$root/packaging/microleaf.desktop" "$appdir/usr/share/applications/microleaf.desktop"
install -Dm644 "$root/packaging/microleaf.png" "$appdir/usr/share/icons/hicolor/256x256/apps/microleaf.png"
install -Dm755 "$work/cli-target/release/microleaf" "$out/microleaf-cli-$arch-linux"

cd "$work/tools"
fetch() { [ -x "$2" ] || { wget -q -O "$2" "$1"; chmod +x "$2"; }; }
fetch "https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-$arch.AppImage" \
  linuxdeploy-$arch.AppImage
fetch "https://raw.githubusercontent.com/linuxdeploy/linuxdeploy-plugin-gtk/master/linuxdeploy-plugin-gtk.sh" \
  linuxdeploy-plugin-gtk.sh
fetch "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$arch.AppImage" \
  appimagetool-$arch.AppImage
export PATH="$work/tools:$PATH"
export APPIMAGE_EXTRACT_AND_RUN=1 # no FUSE needed on CI runners

cd "$work"
# Deploy only: linuxdeploy would wrap our AppRun with the GTK plugin's hook,
# which forces GDK_BACKEND=x11 and sets GTK_THEME (breaking libadwaita).
DEPLOY_GTK_VERSION=4 linuxdeploy-$arch.AppImage \
  --appdir "$appdir" \
  --executable "$appdir/usr/bin/microleaf" \
  --desktop-file "$appdir/usr/share/applications/microleaf.desktop" \
  --icon-file "$appdir/usr/share/icons/hicolor/256x256/apps/microleaf.png" \
  --custom-apprun "$root/packaging/AppRun" \
  --plugin gtk
rm -rf "$appdir/AppRun" "$appdir/AppRun.wrapped" "$appdir/apprun-hooks"
install -m755 "$root/packaging/AppRun" "$appdir/AppRun"

output="$out/microleaf-$arch.AppImage"
ARCH=$arch appimagetool-$arch.AppImage --no-appstream \
  -u "gh-releases-zsync|tylxr59|microleaf|latest|microleaf-$arch.AppImage.zsync" \
  "$appdir" "$output"
for z in "$work/$(basename "$output").zsync" "$PWD/$(basename "$output").zsync"; do
  [ -f "$z" ] && [ "$z" != "$output.zsync" ] && mv "$z" "$out/"
done
ls -lh "$out"
