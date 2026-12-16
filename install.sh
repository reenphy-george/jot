#!/bin/bash
# Installs Jot (building it first, unless a ready-made ./jot is here) for your user (no sudo): ~/.local/bin/jot, an app-grid entry and an icon.
set -eo pipefail
cd "$(dirname "$0")"

if [ -x ./jot ]; then
  # A ready-made copy (the shared jot-linux bundle): nothing to build.
  SRC=./jot
  if ! command -v pw-record >/dev/null && ! command -v arecord >/dev/null; then
    echo "Jot records with pw-record or arecord. Install one first:"
    echo "  sudo apt install -y pipewire-bin"
    exit 1
  fi
else
  export PATH="$HOME/.cargo/bin:$PATH"
  missing=()
  command -v cargo >/dev/null || { echo "Rust isn't installed. Install it with:"; echo "  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"; exit 1; }
  pkg-config --exists gtk+-3.0 2>/dev/null || missing+=(libgtk-3-dev)
  command -v cmake >/dev/null || missing+=(cmake)
  command -v g++ >/dev/null || missing+=(g++)
  if ((${#missing[@]})); then
    echo "Jot needs a few build packages first. Run:"
    echo "  sudo apt install -y ${missing[*]}"
    exit 1
  fi
  echo "Building (the first build takes a few minutes)..."
  cargo build --release
  SRC=target/release/jot
fi

BIN="$HOME/.local/bin"
APPS="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
ICONS="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/512x512/apps"
mkdir -p "$BIN" "$APPS" "$ICONS"

"$BIN/jot" --quit 2>/dev/null || true
sleep 0.5
install -m 755 "$SRC" "$BIN/jot"
install -m 644 resources/jot.png "$ICONS/jot.png"
cat > "$APPS/jot.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Jot
Comment=Voice task inbox
Exec="$BIN/jot"
Icon=jot
Terminal=false
Categories=Utility;
Keywords=tasks;todo;voice;dictation;
StartupNotify=false
EOF
gtk-update-icon-cache -q "${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor" 2>/dev/null || true
update-desktop-database -q "$APPS" 2>/dev/null || true

# The top-bar icon needs the AppIndicator extension on GNOME.
if command -v gnome-extensions >/dev/null; then
  if ! gnome-extensions list --enabled 2>/dev/null | grep -qi appindicator; then
    echo
    echo "Note: turn on the AppIndicator extension to see Jot's icon in the top bar:"
    echo "  gnome-extensions enable ubuntu-appindicators@ubuntu.com"
  fi
fi

setsid -f "$BIN/jot" >/dev/null 2>&1 < /dev/null

echo
echo "Done. Jot $("$BIN/jot" --version | cut -d' ' -f2) is running: look for the j in the top bar."
echo "The first time, it downloads the speech model (about 190 MB)."
case ":$PATH:" in *":$BIN:"*) ;; *) echo "Add $BIN to your PATH to run 'jot' from a terminal." ;; esac
