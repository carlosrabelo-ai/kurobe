#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../kurobe" && pwd)"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET_DIR="${TARGET_DIR:-$REPO_ROOT/target}"
BINARY_NAME="${BINARY_NAME:-kurobe}"
CARGO="${CARGO:-cargo}"

if [ -n "${PREFIX:-}" ]; then
    PREFIX_DIR="$PREFIX"
    USE_SUDO_USER=0
else
    if [ -n "${SUDO_USER:-}" ] && [ "$(id -u)" -eq 0 ]; then
        PREFIX_DIR="$(getent passwd "$SUDO_USER" | cut -d: -f6)"
    else
        PREFIX_DIR="$HOME"
    fi
    USE_SUDO_USER=1
fi
DEST_DIR="$PREFIX_DIR/bin"
DEST="$DEST_DIR/$BINARY_NAME"

if [ ! -e "$DEST" ]; then
    echo "Not installed: $DEST"
    exit 0
fi

if [ "$USE_SUDO_USER" -eq 1 ] && [ -n "${SUDO_USER:-}" ] && [ "$(id -u)" -eq 0 ]; then
    sudo -u "$SUDO_USER" rm -f "$DEST"
elif [ -w "$(dirname "$DEST")" ]; then
    rm -f "$DEST"
elif [ "$(id -u)" -eq 0 ]; then
    rm -f "$DEST"
else
    sudo rm -f "$DEST"
fi
echo "Removed $DEST"
