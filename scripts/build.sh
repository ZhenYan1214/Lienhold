#!/usr/bin/env bash
# Builds the contracts the one way everybody must: this computer, the deploy script and
# GitHub get the same bytes (Rust 1.101.0, Stellar CLI 30.1.0). `source_repo` tells
# explorers where the code is, so they can look up GitHub's signed proof (SEP-55).
# Usage: scripts/build.sh OUT_DIR
set -euo pipefail
OUT=$(mkdir -p "${1:?output folder}" && cd "$1" && pwd)
cd "$(dirname "$0")/.."
stellar contract build --locked --meta source_repo=github:ZhenYan1214/Lienhold --out-dir "$OUT"
