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

if [ ! -e "$DEST" ]; then
    echo "Not installed: $DEST"
    exit 0
fi

if [ "$(id -u)" -eq 0 ] && [ -n "${SUDO_USER:-}" ] && [ "$SUDO_USER" != "root" ]; then
    case "$DEST_DIR" in
        "$UH" | "$UH"/*)
            sudo -u "$SUDO_USER" rm -f "$DEST"
            ;;
        *)
            rm -f "$DEST"
            ;;
    esac
elif [ -w "$(dirname "$DEST")" ]; then
    rm -f "$DEST"
elif [ "$(id -u)" -eq 0 ]; then
    rm -f "$DEST"
else
    sudo rm -f "$DEST"
fi
echo "Removed $DEST"
