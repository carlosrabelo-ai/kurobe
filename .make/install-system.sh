#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../kurobe" && pwd)"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET_DIR="${TARGET_DIR:-$REPO_ROOT/target}"
BINARY_NAME="${BINARY_NAME:-kurobe}"
CARGO="${CARGO:-cargo}"

SRC="$TARGET_DIR/release/$BINARY_NAME"
DEST_DIR="/usr/local/bin"
DEST="$DEST_DIR/$BINARY_NAME"

if [ ! -x "$SRC" ]; then
    echo "error: missing binary: $SRC" >&2
    echo "hint:  run make build-linux first" >&2
    exit 1
fi

if [ -d "$DEST_DIR" ] && [ -w "$DEST_DIR" ]; then
    install -D -m 755 "$SRC" "$DEST"
elif [ "$(id -u)" -eq 0 ]; then
    install -D -m 755 "$SRC" "$DEST"
else
    sudo install -D -m 755 "$SRC" "$DEST"
fi
echo "Installed $DEST"
