#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../kurobe" && pwd)"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET_DIR="${TARGET_DIR:-$REPO_ROOT/target}"
BINARY_NAME="${BINARY_NAME:-kurobe}"
CARGO="${CARGO:-cargo}"

SRC="$TARGET_DIR/release/$BINARY_NAME"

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

if [ ! -x "$SRC" ]; then
    echo "error: missing binary: $SRC" >&2
    echo "hint:  run make build-linux first" >&2
    exit 1
fi

if [ "$USE_SUDO_USER" -eq 1 ] && [ -n "${SUDO_USER:-}" ] && [ "$(id -u)" -eq 0 ]; then
    sudo -u "$SUDO_USER" install -D -m 755 "$SRC" "$DEST"
elif [ -d "$DEST_DIR" ] && [ -w "$DEST_DIR" ]; then
    install -D -m 755 "$SRC" "$DEST"
elif [ ! -e "$DEST_DIR" ] && [ -w "$(dirname "$DEST_DIR")" ]; then
    install -D -m 755 "$SRC" "$DEST"
elif [ "$(id -u)" -eq 0 ]; then
    install -D -m 755 "$SRC" "$DEST"
else
    sudo install -D -m 755 "$SRC" "$DEST"
fi
echo "Installed $DEST"
