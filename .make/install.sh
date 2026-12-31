#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../kurobe" && pwd)"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET_DIR="${TARGET_DIR:-$REPO_ROOT/target}"
BINARY_NAME="${BINARY_NAME:-kurobe}"
CARGO="${CARGO:-cargo}"

SRC="$TARGET_DIR/release/$BINARY_NAME"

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

if [ ! -x "$SRC" ]; then
    echo "error: missing binary: $SRC" >&2
    echo "hint:  run make build-linux first" >&2
    exit 1
fi

check_dir="$DEST_DIR"
while [ ! -e "$check_dir" ] && [ "$check_dir" != "/" ] && [ "$check_dir" != "." ]; do
    check_dir="$(dirname "$check_dir")"
done

install_binary() {
    local src="$1"
    local dest="$2"
    if [ "$(id -u)" -eq 0 ] && [ -n "${SUDO_USER:-}" ] && [ "$SUDO_USER" != "root" ]; then
        case "$DEST_DIR" in
            "$UH" | "$UH"/*)
                sudo -u "$SUDO_USER" install -D -m 755 "$src" "$dest"
                ;;
            *)
                install -D -m 755 "$src" "$dest"
                ;;
        esac
    elif [ -d "$check_dir" ] && [ -w "$check_dir" ]; then
        install -D -m 755 "$src" "$dest"
    elif [ "$(id -u)" -eq 0 ]; then
        install -D -m 755 "$src" "$dest"
    else
        sudo install -D -m 755 "$src" "$dest"
    fi
    echo "Installed $dest"
}

install_binary "$SRC" "$DEST"

PANEL_BINARY_NAME="${PANEL_BINARY_NAME:-kurobe-panel}"
PANEL_SRC="$TARGET_DIR/release/$PANEL_BINARY_NAME"
if [ -x "$PANEL_SRC" ]; then
    install_binary "$PANEL_SRC" "$DEST_DIR/$PANEL_BINARY_NAME"
fi
