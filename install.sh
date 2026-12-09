#!/bin/sh
# Build microleaf from this checkout and install it for the current user:
# ~/.local/bin/microleaf plus a desktop entry and icon.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
bin="${HOME}/.local/bin"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p "$bin" "$data/applications" "$data/icons/hicolor/256x256/apps"

cargo build --manifest-path "$here/Cargo.toml" --release --locked
install -m755 "$here/target/release/microleaf" "$bin/microleaf"
install -m644 "$here/packaging/microleaf.png" "$data/icons/hicolor/256x256/apps/microleaf.png"

# Remove the v0.1 (Python) GUI launcher if it's ours.
if [ -f "$bin/microleaf-gtk" ] && grep -q "python3 -m microleaf" "$bin/microleaf-gtk"; then
  rm -f "$bin/microleaf-gtk"
fi

cat > "$data/applications/dev.microleaf.Microleaf.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=microleaf
Comment=Control Nanoleaf panels on your local network
Exec=$bin/microleaf
Icon=microleaf
Terminal=false
Categories=Utility;
Keywords=nanoleaf;lights;panels;
StartupWMClass=dev.microleaf.Microleaf
EOF
command -v update-desktop-database >/dev/null && update-desktop-database "$data/applications" 2>/dev/null || true
echo "Installed $bin/microleaf and $data/applications/dev.microleaf.Microleaf.desktop"
