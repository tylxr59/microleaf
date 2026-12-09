#!/bin/sh
# Ubuntu 24.04 packages needed to build microleaf and its AppImage (run as root).
# Rust itself comes from rustup (preinstalled on GitHub runners).
set -eu
apt-get update -q
DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends \
  build-essential pkg-config libgtk-4-dev libadwaita-1-dev \
  librsvg2-common file wget desktop-file-utils python3
