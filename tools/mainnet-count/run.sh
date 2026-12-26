#!/usr/bin/env bash
# Counts the SEP-57 tokens on Stellar mainnet. Reads every ledger entry in the newest
# official snapshot (about 5 GB, streamed, not stored) and looks at every contract's code.
#   tools/mainnet-count/run.sh [WORK_DIR]      # needs Rust, curl and Python
set -euo pipefail
cd "$(dirname "$0")"
HERE=$PWD
WORK=${1:-$(mktemp -d)}
export ARCHIVE=https://history.stellar.org/prd/core-live/core_live_001
export BIN=$HERE/target/release/mainnet-count
mkdir -p "$WORK/out" "$WORK/wasm"
cargo build --release --locked --quiet
cd "$WORK"
[ -f snapshot.json ] || curl -sf "$ARCHIVE/.well-known/stellar-history.json" -o snapshot.json
python3 "$HERE/count.py" list > buckets.txt

scan() { # name hash; finished buckets are kept, so an interrupted run can go on
  local out=out/$1.txt h=$2 try
  for try in 1 2 3; do
    if [ -f "$out" ] && tail -n 1 "$out" | grep -q '^END'; then return 0; fi
    curl -sf --retry 5 "$ARCHIVE/bucket/${h:0:2}/${h:2:2}/${h:4:2}/bucket-$h.xdr.gz" | "$BIN" "$out" wasm || true
  done
  echo "could not read bucket $1" >&2
  return 1
}
export -f scan
xargs -P 6 -L 1 bash -c 'scan "$0" "$1"' < buckets.txt
python3 "$HERE/count.py" count
