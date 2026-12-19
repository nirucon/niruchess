#!/bin/sh
# Install NIRUCHESS for the current user from the unpacked Linux tarball
# (on NIRUX use `nirux extras install niruchess` instead).
#
#   ./install.sh               install to ~/.local
#   ./install.sh --uninstall   remove the program, menu entry and icon
#                              (settings and saved games stay)
set -eu
here=$(cd "$(dirname "$0")" && pwd)
bin="${HOME}/.local/bin"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
icons="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps"
if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$bin/niruchess" "$apps/niruchess.desktop" "$icons/niruchess.svg"
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$apps" 2>/dev/null || true
  echo "NIRUCHESS removed. Settings and saved games are kept in ~/.config/niruchess and ~/.local/share/niruchess."
  exit 0
fi
mkdir -p "$bin" "$apps" "$icons"
install -m 755 "$here/niruchess" "$bin/niruchess"
install -m 644 "$here/niruchess.svg" "$icons/niruchess.svg"
sed "s|^Exec=niruchess|Exec=$bin/niruchess|; s|^TryExec=niruchess|TryExec=$bin/niruchess|" \
  "$here/niruchess.desktop" > "$apps/niruchess.desktop"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$apps" 2>/dev/null || true
"$bin/niruchess" --version
echo "Installed. Start NIRUCHESS from the menu or run: $bin/niruchess"
case ":$PATH:" in *":$bin:"*) ;; *) echo "Note: $bin is not on your PATH." ;; esac
