#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET_DIR="${TARGET_DIR:-$REPO_ROOT/target}"
PANEL_BINARY_NAME="${PANEL_BINARY_NAME:-kurobe-panel}"

BIN="$TARGET_DIR/debug/$PANEL_BINARY_NAME"

if [ ! -x "$BIN" ]; then
    echo "Binary not found: $BIN" >&2
    echo "Run 'make build-panel' first." >&2
    exit 1
fi

exec "$BIN" "$@"
