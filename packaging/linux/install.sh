#!/usr/bin/env bash
# Builds G435 Hub and installs it for this user on Arch / CachyOS.
# The udev rule needs sudo once; everything else goes to ~/.local.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$PWD

if [[ ${1:-} == --deps ]]; then
  sudo pacman -S --needed alsa-utils rust webkit2gtk-4.1 libayatana-appindicator gtk3 pkgconf base-devel
fi

(cd hub && cargo build --release)

install -Dm755 hub/target/release/g435-hub "$HOME/.local/bin/g435-hub"
install -Dm644 hub/icons/icon.png "$HOME/.local/share/icons/hicolor/256x256/apps/g435-hub.png"
install -Dm644 packaging/linux/g435-hub.desktop "$HOME/.local/share/applications/g435-hub.desktop"

if ! cmp -s packaging/linux/70-g435-hub.rules /etc/udev/rules.d/70-g435-hub.rules; then
  echo "Installing the udev rule (needs sudo)..."
  sudo install -Dm644 packaging/linux/70-g435-hub.rules /etc/udev/rules.d/70-g435-hub.rules
  sudo udevadm control --reload-rules
  sudo udevadm trigger --subsystem-match=hidraw
fi

echo "Installed: ~/.local/bin/g435-hub (also in the app menu as \"G435 Hub\")."
echo "If the battery still says 'no permission', unplug and replug the dongle."
