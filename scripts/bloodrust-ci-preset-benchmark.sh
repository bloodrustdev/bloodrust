#!/usr/bin/env sh
# Reproducible wall-clock receipt: vanilla release vs ci-fast-release cold/warm.
# Usage: ./scripts/bloodrust-ci-preset-benchmark.sh [WORKSPACE_DIR] [PACKAGE_FLAG]
set -eu
ROOT="${1:-.}"
PKG="${2:-}"
cd "$ROOT"
cargo bloodrust ci-preset --apply --path "$ROOT"
if [ -n "$PKG" ]; then
  cargo bloodrust ci-preset --benchmark --path "$ROOT" --package "$PKG"
else
  cargo bloodrust ci-preset --benchmark --path "$ROOT"
fi