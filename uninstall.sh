#!/bin/bash
# Removes Jot. Your tasks and settings stay unless you pass --purge.
set -e
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG="${XDG_CONFIG_HOME:-$HOME/.config}"

"$HOME/.local/bin/jot" --quit 2>/dev/null || true
rm -f "$HOME/.local/bin/jot" "$DATA/applications/jot.desktop" "$DATA/icons/hicolor/512x512/apps/jot.png" "$CONFIG/autostart/jot.desktop"

if [[ "$1" == "--purge" ]]; then
  rm -rf "$DATA/jot" "$CONFIG/jot"
  echo "Jot, its tasks, settings and speech models are removed."
else
  echo "Jot is removed. Your tasks are still in $DATA/jot (run with --purge to delete them)."
fi
