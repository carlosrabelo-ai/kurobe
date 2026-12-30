#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../kurobe" && pwd)"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET_DIR="${TARGET_DIR:-$REPO_ROOT/target}"
BINARY_NAME="${BINARY_NAME:-kurobe}"
CARGO="${CARGO:-cargo}"

$CARGO clippy --manifest-path "$ROOT_DIR/Cargo.toml" --all-targets -- -D warnings
