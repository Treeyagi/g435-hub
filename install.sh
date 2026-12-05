#!/usr/bin/env bash
# One-step Linux install (Grove runs this). Installs the build packages with pacman when
# WebKitGTK is missing, then builds and installs G435 Hub for this user.
set -euo pipefail
cd "$(dirname "$0")"

args=("$@")
if command -v pacman >/dev/null && ! pacman -Qi webkit2gtk-4.1 >/dev/null 2>&1; then
  args=(--deps "${args[@]}")
fi
exec packaging/linux/install.sh "${args[@]}"
