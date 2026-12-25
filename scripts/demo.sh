#!/usr/bin/env bash
# Plays the whole story on testnet with real signatures and writes every
# transaction hash to deployments/testnet-run.txt. Cash is testnet XLM.
set -uo pipefail
cd "$(dirname "$0")/.."; . deployments/testnet.env
export STELLAR_NETWORK=testnet
OUT=deployments/testnet-run.txt; : > "$OUT"
FAIL=0; ERR=$(mktemp)
say() { echo "$*" | tee -a "$OUT"; }
call() { local s=$1 c=$2; shift 2; stellar contract invoke --source "pledge-$s" --id "$c" "$@" 2>&1; }
ok() { # label source contract args...
  local l=$1 s=$2 c=$3 r h; shift 3
  if RET=$(stellar contract invoke --source "pledge-$s" --id "$c" --send yes -- "$@" 2>"$ERR"); then
    h=$(grep -oE 'tx/[0-9a-f]{64}' "$ERR" | tail -1 | cut -c4-); [ -n "$h" ] || h=$(grep -oE '\b[0-9a-f]{64}\b' "$ERR" | tail -1)
    say "PASS  $l  tx=$h"
  else say "FAIL  $l"; tail -8 "$ERR"; FAIL=1; RET=; fi; }
refused() { # label code source contract args... (rejected in simulation, so no tx)
  local l=$1 code=$2 s=$3 c=$4 r; shift 4
  if r=$(call "$s" "$c" --send no -- "$@"); then say "FAIL  $l was allowed"; FAIL=1
  elif grep -q "Error(Contract, #$code)" <<<"$r"; then say "PASS  $l  refused with error #$code"
  else say "FAIL  $l wrong error"; tail -8 <<<"$r"; FAIL=1; fi; }
view() { call lender "$1" --send no -- "${@:2}" | tail -1; }
want() { local g; g=$(view "${@:3}"); if [ "$g" = "$2" ]; then say "PASS  $1 = $2"; else say "FAIL  $1: got $g, want $2"; FAIL=1; fi; }
terms() { echo "{\"lender\":\"$LENDER\",\"borrower\":\"$BORROWER\",\"cash\":\"$CASH\",\"principal\":\"500000000\",\"repay_amount\":\"510000000\",\"collateral\":\"$TOKEN\",\"collateral_amount\":\"$1\",\"due\":$2}"; }
send() { echo transfer --from "$BORROWER" --to "$OTHER" --amount "$1"; }

say "== 0. Start with exactly 100 shares"
N=$(view "$TOKEN" balance --account "$BORROWER" | tr -d '"')
if [ "$N" -lt 1000000000 ]; then ok "issuer tops up" issuer "$TOKEN" mint --to "$BORROWER" --amount $((1000000000-N)) --operator "$ISSUER"
elif [ "$N" -gt 1000000000 ]; then ok "issuer burns extra" issuer "$TOKEN" burn --user_address "$BORROWER" --amount $((N-1000000000)) --operator "$ISSUER"; fi
say "== 1. Borrow: 60 of 100 shares pledged, none leave the wallet"
ok "lender offers loan A" lender "$LOAN" offer --terms "$(terms 600000000 $(($(date +%s)+86400)))"; A=$RET
ok "borrower accepts loan A" borrower "$LOAN" accept --id "$A"
want "borrower still holds all shares" '"1000000000"' "$TOKEN" balance --account "$BORROWER"
refused "moving 41 shares (only 40 are free)" 7 borrower "$TOKEN" $(send 410000000)
ok "moving 5 free shares" borrower "$TOKEN" $(send 50000000)
refused "lender claiming before the due date" 3 lender "$LOAN" claim_default --id "$A"
say "== 2. Repay: everything unlocks"
ok "repay loan A" borrower "$LOAN" repay --id "$A"
want "pledged amount" '"0"' "$REG" pledged --token "$TOKEN" --owner "$BORROWER"
ok "moving 50 shares, more than was free during the loan" borrower "$TOKEN" $(send 500000000)
say "== 3. Default: lender gets shares worth the debt, the rest unlocks"
DUE=$(($(date +%s)+35))
ok "lender offers loan B" lender "$LOAN" offer --terms "$(terms 300000000 $DUE)"; B=$RET
ok "borrower accepts loan B" borrower "$LOAN" accept --id "$B"
L0=$(view "$TOKEN" balance --account "$LENDER" | tr -d '"')
while [ "$(date +%s)" -le $((DUE+8)) ]; do sleep 2; done
XLM=$(view "$REFLECTOR" lastprice --asset '{"Other":"XLM"}' | grep -oE '"price":"[0-9]+"' | grep -oE '[0-9]+')
ok "lender claims after the due date" lender "$LOAN" claim_default --id "$B"
PAID=$(tr -d '"' <<<"$RET")
want "lender received exactly that" "\"$((L0+PAID))\"" "$TOKEN" balance --account "$LENDER"
want "borrower keeps every other share" "\"$((450000000-PAID))\"" "$TOKEN" balance --account "$BORROWER"
# Worked out again outside the contract: 51 XLM at Reflector's price plus 1%, shares at $1.
if python3 -c "import sys; p,x=int('$PAID'),int('$XLM'); w=510000000*x*1.01/1e14; print(f'shares paid {p/1e7:.4f} of 30 pledged, expected {w/1e7:.4f} at XLM \${x/1e14:.5f}'); sys.exit(abs(p-w)/w>0.02)" | tee -a "$OUT"
then say "PASS  payout matches an independent calculation (within 2%, the price can tick)"; else say "FAIL  payout"; FAIL=1; fi
want "pledged amount" '"0"' "$REG" pledged --token "$TOKEN" --owner "$BORROWER"
[ $FAIL = 0 ] && say "ALL PASSED" || { say "SOMETHING FAILED"; exit 1; }
