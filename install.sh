#!/bin/sh
# Install user-level launchers that run microleaf from this checkout.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
bin="${HOME}/.local/bin"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
mkdir -p "$bin" "$apps"

cat > "$bin/microleaf" <<EOF
#!/bin/sh
PYTHONPATH="$here\${PYTHONPATH:+:\$PYTHONPATH}" exec python3 -m microleaf "\$@"
EOF
cat > "$bin/microleaf-gtk" <<EOF
#!/bin/sh
PYTHONPATH="$here\${PYTHONPATH:+:\$PYTHONPATH}" exec python3 -m microleaf gui "\$@"
EOF
chmod +x "$bin/microleaf" "$bin/microleaf-gtk"

cat > "$apps/dev.microleaf.Microleaf.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=microleaf
Comment=Control Nanoleaf panels locally
Exec=$bin/microleaf-gtk
Icon=preferences-color
Terminal=false
Categories=Utility;
StartupWMClass=dev.microleaf.Microleaf
EOF
command -v update-desktop-database >/dev/null && update-desktop-database "$apps" 2>/dev/null || true
echo "Installed $bin/microleaf, $bin/microleaf-gtk and $apps/dev.microleaf.Microleaf.desktop"
