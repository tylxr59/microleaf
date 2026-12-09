#!/bin/sh
# Ubuntu 24.04 packages needed by build-appimage.sh (run as root).
set -eu
apt-get update -q
DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends \
  python3 python3-gi python3-gi-cairo python3-cairo \
  gir1.2-gtk-4.0 gir1.2-adw-1 libgtk-4-dev libadwaita-1-dev \
  librsvg2-common libharfbuzz-gobject0 \
  file wget rsync desktop-file-utils
