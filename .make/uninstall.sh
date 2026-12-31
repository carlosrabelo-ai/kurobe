#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../kurobe" && pwd)"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET_DIR="${TARGET_DIR:-$REPO_ROOT/target}"
BINARY_NAME="${BINARY_NAME:-kurobe}"
CARGO="${CARGO:-cargo}"

user_home() {
    if [ "$(id -u)" -eq 0 ] && [ -n "${SUDO_USER:-}" ] && [ "$SUDO_USER" != "root" ]; then
        getent passwd "$SUDO_USER" | cut -d: -f6
        return
    fi
    echo "$HOME"
}

UH="$(user_home)"
if [ -n "${PREFIX:-}" ]; then
    DEST_DIR="${PREFIX%/}/bin"
else
    DEST_DIR="$UH/.local/bin"
fi
DEST="$DEST_DIR/$BINARY_NAME"

remove_binary() {
    local dest="$1"
    if [ ! -e "$dest" ]; then
        echo "Not installed: $dest"
        return
    fi

    if [ "$(id -u)" -eq 0 ] && [ -n "${SUDO_USER:-}" ] && [ "$SUDO_USER" != "root" ]; then
        case "$DEST_DIR" in
            "$UH" | "$UH"/*)
                sudo -u "$SUDO_USER" rm -f "$dest"
                ;;
            *)
                rm -f "$dest"
                ;;
        esac
    elif [ -w "$(dirname "$dest")" ]; then
        rm -f "$dest"
    elif [ "$(id -u)" -eq 0 ]; then
        rm -f "$dest"
    else
        sudo rm -f "$dest"
    fi
    echo "Removed $dest"
}

remove_binary "$DEST"

PANEL_BINARY_NAME="${PANEL_BINARY_NAME:-kurobe-panel}"
PANEL_DEST="$DEST_DIR/$PANEL_BINARY_NAME"
if [ -e "$PANEL_DEST" ]; then
    remove_binary "$PANEL_DEST"
fi
