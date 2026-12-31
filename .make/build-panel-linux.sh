#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../kurobe" && pwd)"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET_DIR="${TARGET_DIR:-$REPO_ROOT/target}"
PANEL_BINARY_NAME="${PANEL_BINARY_NAME:-kurobe-panel}"
CARGO="${CARGO:-cargo}"

"$CARGO" build --release --manifest-path "$ROOT_DIR/Cargo.toml" --features panel --bin "$PANEL_BINARY_NAME"
echo "Done: $TARGET_DIR/release/$PANEL_BINARY_NAME"
