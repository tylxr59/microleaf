#!/usr/bin/env bash
# Build microleaf-<version>-x86_64.AppImage.
#
# Meant for Ubuntu 24.04 (what CI uses). It bundles the distro's Python,
# PyGObject, pycairo, GTK 4 and libadwaita, so the AppImage runs on distros
# with glibc >= 2.39. Required packages:
#   python3 python3-gi python3-gi-cairo python3-cairo gir1.2-gtk-4.0 gir1.2-adw-1
#   libgtk-4-dev libadwaita-1-dev librsvg2-common file wget desktop-file-utils
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
work=${WORK:-$root/build}
out=${OUT:-$root/dist}
appdir=$work/AppDir
arch=x86_64
triplet=x86_64-linux-gnu

version=$(python3 -c 'import tomllib,sys; print(tomllib.load(open(sys.argv[1],"rb"))["project"]["version"])' \
  "$root/pyproject.toml")
py=$(python3 -c 'import sys; print(f"python{sys.version_info[0]}.{sys.version_info[1]}")')
dist_packages=/usr/lib/python3/dist-packages

echo "Building microleaf $version with $py"
rm -rf "$appdir"
mkdir -p "$appdir/usr/bin" "$appdir/usr/lib" "$work/tools" "$out"

# --- Python interpreter and standard library -------------------------------
cp "$(readlink -f "/usr/bin/$py")" "$appdir/usr/bin/$py"
rsync -a --delete \
  --exclude '__pycache__' --exclude 'test/' --exclude 'tests/' --exclude 'idlelib/' \
  --exclude 'tkinter/' --exclude 'turtledemo/' --exclude 'ensurepip/' --exclude 'lib2to3/' \
  --exclude 'pydoc_data/' --exclude 'site-packages/' --exclude 'dist-packages/' --exclude 'config-3*/' \
  "/usr/lib/$py/" "$appdir/usr/lib/$py/"

# --- PyGObject, pycairo and the app (Debian's python looks in lib/python3/dist-packages)
site=$appdir/usr/lib/python3/dist-packages
mkdir -p "$site"
cp -a "$dist_packages/gi" "$dist_packages/cairo" "$site/"
cp -a "$root/microleaf" "$site/"
find "$site" -name '__pycache__' -prune -exec rm -rf {} +

# --- GObject introspection typelibs ----------------------------------------
mkdir -p "$appdir/usr/lib/girepository-1.0"
cp /usr/lib/$triplet/girepository-1.0/*.typelib "$appdir/usr/lib/girepository-1.0/"

# --- Desktop integration ----------------------------------------------------
install -Dm644 "$root/packaging/microleaf.desktop" "$appdir/usr/share/applications/microleaf.desktop"
install -Dm644 "$root/packaging/microleaf.png" "$appdir/usr/share/icons/hicolor/256x256/apps/microleaf.png"

# --- Tools -------------------------------------------------------------------
cd "$work/tools"
[ -x linuxdeploy-$arch.AppImage ] || {
  wget -q "https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-$arch.AppImage"
  chmod +x linuxdeploy-$arch.AppImage
}
[ -x appimagetool-$arch.AppImage ] || {
  wget -q "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$arch.AppImage"
  chmod +x appimagetool-$arch.AppImage
}
[ -x linuxdeploy-plugin-gtk.sh ] || {
  wget -q "https://raw.githubusercontent.com/linuxdeploy/linuxdeploy-plugin-gtk/master/linuxdeploy-plugin-gtk.sh"
  chmod +x linuxdeploy-plugin-gtk.sh
}
export PATH="$work/tools:$PATH"
export APPIMAGE_EXTRACT_AND_RUN=1 # no FUSE needed on CI runners

# Libraries that GObject introspection dlopen()s at runtime, so linuxdeploy
# can't see them as ELF dependencies.
libs=()
for so in libgtk-4.so.1 libadwaita-1.so.0 libgirepository-1.0.so.1 libgraphene-1.0.so.0 \
          libpango-1.0.so.0 libpangocairo-1.0.so.0 libgdk_pixbuf-2.0.so.0 libcairo-gobject.so.2 \
          libharfbuzz-gobject.so.0; do
  [ -e "/usr/lib/$triplet/$so" ] && libs+=(--library "/usr/lib/$triplet/$so")
done

# Python extension modules whose dependencies must be bundled.
deps=()
while IFS= read -r -d '' f; do deps+=(--deploy-deps-only "$f"); done < <(
  find "$appdir/usr/lib/$py/lib-dynload" "$site/gi" "$site/cairo" -name '*.so' -print0)

cd "$work"
export DEPLOY_GTK_VERSION=4
# Deploy only: linuxdeploy would otherwise wrap our AppRun with the GTK
# plugin's hook, which forces X11 and sets GTK_THEME (bad for libadwaita).
linuxdeploy-$arch.AppImage \
  --appdir "$appdir" \
  --executable "$appdir/usr/bin/$py" \
  "${libs[@]}" "${deps[@]}" \
  --desktop-file "$appdir/usr/share/applications/microleaf.desktop" \
  --icon-file "$appdir/usr/share/icons/hicolor/256x256/apps/microleaf.png" \
  --custom-apprun "$root/packaging/AppRun" \
  --plugin gtk

rm -rf "$appdir/AppRun" "$appdir/AppRun.wrapped" "$appdir/apprun-hooks"
install -m755 "$root/packaging/AppRun" "$appdir/AppRun"

output="$out/microleaf-$version-$arch.AppImage"
ARCH=$arch appimagetool-$arch.AppImage --no-appstream \
  -u "gh-releases-zsync|tylxr59|microleaf|latest|microleaf-*-$arch.AppImage.zsync" \
  "$appdir" "$output"

# appimagetool writes the .zsync next to the working directory or the output.
for z in "$work/$(basename "$output").zsync" "$PWD/$(basename "$output").zsync"; do
  [ -f "$z" ] && [ "$z" != "$output.zsync" ] && mv "$z" "$out/"
done
ls -lh "$out"
