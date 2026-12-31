#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../kurobe" && pwd)"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET_DIR="${TARGET_DIR:-$REPO_ROOT/target}"
PANEL_BINARY_NAME="${PANEL_BINARY_NAME:-kurobe-panel}"
CARGO="${CARGO:-cargo}"
TRIPLE="${WINDOWS_TRIPLE:-x86_64-pc-windows-gnu}"

"$CARGO" build --release --target "$TRIPLE" --manifest-path "$ROOT_DIR/Cargo.toml" --features panel --bin "$PANEL_BINARY_NAME"
mkdir -p "$TARGET_DIR/release"
cp "$TARGET_DIR/$TRIPLE/release/$PANEL_BINARY_NAME.exe" "$TARGET_DIR/release/$PANEL_BINARY_NAME.exe"
echo "Done: $TARGET_DIR/release/$PANEL_BINARY_NAME.exe"
