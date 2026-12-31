#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../kurobe" && pwd)"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET_DIR="${TARGET_DIR:-$REPO_ROOT/target}"
BINARY_NAME="${BINARY_NAME:-kurobe}"
CARGO="${CARGO:-cargo}"

BIN="$TARGET_DIR/debug/$BINARY_NAME"

if [ ! -x "$BIN" ]; then
    echo "Binary not found: $BIN" >&2
    echo "Run 'make build' first." >&2
    exit 1
fi

if [ "$#" -eq 0 ]; then
    exec "$BIN" run
fi

exec "$BIN" "$@"
