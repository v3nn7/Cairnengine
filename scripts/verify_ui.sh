#!/usr/bin/env bash
set -euo pipefail

OUT_DIR="$(mktemp -d)"
trap 'rm -rf "$OUT_DIR"' EXIT

echo "[1/6] Checking formatting..."
cargo fmt --all -- --check

echo "[2/6] Running Clippy lints..."
cargo clippy --workspace --all-targets -- -D warnings

echo "[3/6] Running workspace unit tests..."
cargo test --workspace

echo "[4/6] Building workspace..."
cargo build --workspace

echo "[5/7] Capturing Cairn Editor headless screenshot..."
cargo run -p cairn-editor -- --screenshot "$OUT_DIR/editor.png"
test -s "$OUT_DIR/editor.png"

echo "[6/7] Capturing Cairn Hub headless screenshot..."
cargo run -p cairn-hub -- --screenshot "$OUT_DIR/hub.png"
test -s "$OUT_DIR/hub.png"

echo "[7/7] Capturing Cairn Runtime (cairn-app) headless screenshot..."
cargo run -p cairn-app -- --screenshot "$OUT_DIR/app.png"
test -s "$OUT_DIR/app.png"

echo "OK: Format, Clippy, tests, builds, and all 3 headless screenshots passed."
