#!/usr/bin/env bash
# Measures the heaviest calls the contracts allow: a wallet with all 20 pledges, five of
# them for one loan. Prints what the network charged and its limits. Testnet only.
set -euo pipefail
cd "$(dirname "$0")/.."; . deployments/testnet.env
export STELLAR_NETWORK=testnet
K=limits-$$ L=limits-lender-$$ LOG=$(mktemp)
trap 'stellar keys rm $K --force >/dev/null 2>&1 || true; stellar keys rm $L --force >/dev/null 2>&1 || true; rm -f "$LOG"' EXIT
for k in $K $L; do stellar keys generate $k --fund >/dev/null 2>&1; done
W=$(stellar keys address $K) BANK=$(stellar keys address $L)
inv() { stellar contract invoke --source "$1" --id "$2" --send yes -- "${@:3}" 2>"$LOG" || { echo "FAIL ${*:3:1}" >&2; grep -m1 "error:" "$LOG" >&2; return 1; }; }
cost() { # label source contract args...
  local l=$1 s=$2 c=$3 x; shift 3
  x=$(stellar contract invoke --source "$s" --id "$c" --build-only -- "$@" 2>/dev/null)
  stellar tx simulate --source "$s" "$x" 2>/dev/null | stellar tx decode 2>/dev/null | python3 -c "
import json,sys
r=json.load(sys.stdin)['tx']['tx']['ext']['v1']['resources']; f=r['footprint']
print(f\"$l: {r['instructions']/1e6:.0f}M of 400M instructions, {len(f['read_write'])} of 200 entries written, {len(f['read_only'])+len(f['read_write'])} of 400 touched\")"
}
inv $K "$PLAY" join --account "$W" --borrower true >/dev/null
inv $L "$PLAY" join --account "$BANK" --borrower false >/dev/null
DUE=$(($(date +%s) + 86400))
ID=$(inv $L "$LOAN" offer --terms "{\"lender\":\"$BANK\",\"borrower\":\"$W\",\"cash\":\"$CASH\",\"principal\":\"5000000000000\",\"repay_amount\":\"5002500000000\",\"collateral\":\"$TOKEN\",\"collateral_amount\":\"6000000000000\",\"due\":$DUE}" | tr -d '"')
inv $K "$LOAN" accept --id "$ID" >/dev/null
for _ in $(seq 15); do inv $K "$REG" pledge --owner "$W" --token "$TOKEN" --secured_party "$OTHER" --agent "$OTHER" --amount 10000000 --enforceable_after $DUE --notice 0 >/dev/null; done
for _ in 1 2 3; do inv $K "$LOAN" add_collateral --id "$ID" --amount 10000000 >/dev/null; done
cost "Adding the 20th pledge" $K "$LOAN" add_collateral --id "$ID" --amount 10000000
inv $K "$LOAN" add_collateral --id "$ID" --amount 10000000 >/dev/null
inv pledge-issuer "$NAV" publish --asset "{\"Stellar\":\"$TOKEN\"}" --price 80000000000000 >/dev/null
cost "Margin call" $L "$LOAN" margin_call --id "$ID"
U=$(inv $L "$LOAN" margin_call --id "$ID" | tr -d '"')
while [ "$(date +%s)" -le $((U + 8)) ]; do sleep 2; done
cost "Collecting from five pledges" $L "$LOAN" claim_default --id "$ID"
echo "Collected: $(inv $L "$LOAN" claim_default --id "$ID")"
inv pledge-issuer "$NAV" publish --asset "{\"Stellar\":\"$TOKEN\"}" --price 100000000000000 >/dev/null
