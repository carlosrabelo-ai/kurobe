#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../kurobe" && pwd)"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET_DIR="${TARGET_DIR:-$REPO_ROOT/target}"
BINARY_NAME="${BINARY_NAME:-kurobe}"
CARGO="${CARGO:-cargo}"

DEST="/usr/local/bin/$BINARY_NAME"

if [ ! -e "$DEST" ]; then
    echo "Not installed: $DEST"
    exit 0
fi

if [ -w "$(dirname "$DEST")" ]; then
    rm -f "$DEST"
elif [ "$(id -u)" -eq 0 ]; then
    rm -f "$DEST"
else
    sudo rm -f "$DEST"
fi
echo "Removed $DEST"
