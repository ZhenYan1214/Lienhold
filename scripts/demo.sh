#!/usr/bin/env bash
# Plays the whole story on testnet with real signatures and writes every
# transaction hash to deployments/testnet-run.txt. Cash is test dollars.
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
terms() { echo "{\"lender\":\"$LENDER\",\"borrower\":\"$BORROWER\",\"cash\":\"$CASH\",\"principal\":\"5000000000000\",\"repay_amount\":\"5002500000000\",\"collateral\":\"$TOKEN\",\"collateral_amount\":\"$1\",\"due\":$2}"; }
send() { echo transfer --from "$BORROWER" --to "$OTHER" --amount "$1"; }

# Wallets stop at the simulation, so a refusal leaves no trace. This one is sent anyway:
# simulate the largest allowed transfer, put the forbidden amount in, sign and send.
on_ledger() { # forbidden allowed
  local x h l="the same transfer sent anyway, failed on the ledger"
  x=$(stellar contract invoke --source pledge-borrower --id "$TOKEN" --build-only -- $(send "$2") 2>/dev/null)
  x=$(stellar tx simulate --source pledge-borrower "$x" 2>/dev/null | stellar tx decode 2>/dev/null | sed "s/{\"i128\":\"$2\"}/{\"i128\":\"$1\"}/g" | stellar tx encode 2>/dev/null)
  x=$(stellar tx sign --sign-with-key pledge-borrower "$x" 2>/dev/null); h=$(stellar tx hash "$x" 2>/dev/null)
  stellar tx send "$x" >"$ERR" 2>&1 || true
  if curl -s "https://horizon-testnet.stellar.org/transactions/$h" | grep -q '"successful": *false'; then say "PASS  $l  tx=$h"
  else say "FAIL  $l"; tail -5 "$ERR"; FAIL=1; fi; }

M=10000000000000
say "== 0. Start with exactly 1,000,000 shares"
top_up() {
N=$(view "$TOKEN" balance --account "$BORROWER" | tr -d '"')
if [ "$N" -lt $M ]; then ok "issuer tops up" issuer "$TOKEN" mint --to "$BORROWER" --amount $((M-N)) --operator "$ISSUER"
elif [ "$N" -gt $M ]; then ok "issuer burns extra" issuer "$TOKEN" burn --user_address "$BORROWER" --amount $((N-M)) --operator "$ISSUER"; fi; }
top_up
ok "lender gets \$1,500,000 to lend" lender "$CASH" faucet --account "$LENDER" --amount 15000000000000
say "== 1. Borrow: 600,000 of 1,000,000 shares pledged, none leave the wallet"
ok "lender offers loan A" lender "$LOAN" offer --terms "$(terms 6000000000000 $(($(date +%s)+86400)))"; A=$RET
ok "borrower accepts loan A" borrower "$LOAN" accept --id "$A"
want "borrower still holds all shares" "\"$M\"" "$TOKEN" balance --account "$BORROWER"
refused "moving 410,000 shares (only 400,000 are free)" 7 borrower "$TOKEN" $(send 4100000000000)
on_ledger 4100000000000 4000000000000
ok "moving 50,000 free shares" borrower "$TOKEN" $(send 500000000000)
refused "lender claiming before the due date" 3 lender "$LOAN" claim_default --id "$A"
say "== 2. Repay: everything unlocks"
ok "repay loan A" borrower "$LOAN" repay --id "$A"
want "pledged amount" '"0"' "$REG" pledged --token "$TOKEN" --owner "$BORROWER"
ok "moving 360,000 shares, more than was free during the loan" borrower "$TOKEN" $(send 3600000000000)
say "== 3. Default: lender gets shares worth the debt, the rest unlocks"
DUE=$(($(date +%s)+35))
ok "lender offers loan B" lender "$LOAN" offer --terms "$(terms 5900000000000 $DUE)"; B=$RET
ok "borrower accepts loan B" borrower "$LOAN" accept --id "$B"
L0=$(view "$TOKEN" balance --account "$LENDER" | tr -d '"')
while [ "$(date +%s)" -le $((DUE+8)) ]; do sleep 2; done
USD=$(view "$REFLECTOR" lastprice --asset '{"Other":"USDC"}' | grep -oE '"price":"[0-9]+"' | grep -oE '[0-9]+')
ok "lender claims after the due date" lender "$LOAN" claim_default --id "$B"
PAID=$(tr -d '"' <<<"$RET")
want "lender received exactly that" "\"$((L0+PAID))\"" "$TOKEN" balance --account "$LENDER"
want "borrower keeps every other share" "\"$((5900000000000-PAID))\"" "$TOKEN" balance --account "$BORROWER"
# Worked out again outside the contract: 500,250 dollars at Reflector's USDC price plus 1%, shares at $1.
if python3 -c "import sys; p,x=int('$PAID'),int('$USD'); w=5002500000000*x*1.01/1e14; print(f'shares paid {p/1e7:,.2f} of 590,000 pledged, expected {w/1e7:,.2f} at USDC \${x/1e14:.5f}'); sys.exit(abs(p-w)/w>0.02)" | tee -a "$OUT"
then say "PASS  payout matches an independent calculation (within 2%, the price can tick)"; else say "FAIL  payout"; FAIL=1; fi
want "pledged amount" '"0"' "$REG" pledged --token "$TOKEN" --owner "$BORROWER"
say "== 4. Margin call: the borrower adds shares at \$0.92 and takes them back at \$1.00"
nav() { ok "fund price is now \$$1.$2" issuer "$NAV" publish --asset "{\"Stellar\":\"$TOKEN\"}" --price $((10#$1$2))000000000000; }
top_up
DAY=$(($(date +%s)+86400))
ok "lender offers loan C" lender "$LOAN" offer --terms "$(terms 6000000000000 $DAY)"; C=$RET
ok "borrower accepts loan C" borrower "$LOAN" accept --id "$C"
refused "margin call at \$1.00" 11 lender "$LOAN" margin_call --id "$C"
nav 0 92
ok "margin call" lender "$LOAN" margin_call --id "$C"
refused "lender claiming during the notice" 3 lender "$LOAN" claim_default --id "$C"
refused "adding 10,000 shares, too few" 8 borrower "$LOAN" add_collateral --id "$C" --amount 100000000000
ok "borrower adds 40,000 shares" borrower "$LOAN" add_collateral --id "$C" --amount 400000000000
want "pledged amount" '"6400000000000"' "$REG" pledged --token "$TOKEN" --owner "$BORROWER"
nav 1 00
refused "taking back 60,000 shares, too many" 8 borrower "$LOAN" remove_collateral --id "$C" --amount 600000000000
ok "borrower takes back 40,000 shares" borrower "$LOAN" remove_collateral --id "$C" --amount 400000000000
want "pledged amount" '"6000000000000"' "$REG" pledged --token "$TOKEN" --owner "$BORROWER"
say "== 5. The price falls to \$0.86 and nobody answers: the lender collects a day early"
nav 0 86
ok "second margin call" lender "$LOAN" margin_call --id "$C"; UNTIL=$(tr -d '"' <<<"$RET")
while [ "$(date +%s)" -le $((UNTIL+8)) ]; do sleep 2; done
ok "lender claims after the notice" lender "$LOAN" claim_default --id "$C"
PAID=$(tr -d '"' <<<"$RET")
if python3 -c "import sys; p,x=int('$PAID'),int('$USD'); w=5002500000000*x*1.01/0.86e14; print(f'shares paid {p/1e7:,.2f} of 600,000 pledged, expected {w/1e7:,.2f} at \$0.86'); sys.exit(abs(p-w)/w>0.02)" | tee -a "$OUT"
then say "PASS  payout matches an independent calculation (within 2%)"; else say "FAIL  payout"; FAIL=1; fi
want "pledged amount" '"0"' "$REG" pledged --token "$TOKEN" --owner "$BORROWER"
nav 1 00
say "== 6. The borrower loses the wallet: the issuer moves the shares, the loan follows"
top_up
STRANGER=$(stellar keys address pledge-stranger 2>/dev/null) || { stellar keys generate pledge-stranger --fund >/dev/null 2>&1; STRANGER=$(stellar keys address pledge-stranger); }
refused "a loan offer from a bank the issuer has not approved" 14 stranger "$LOAN" offer --terms "$(LENDER=$STRANGER terms 6000000000000 $DAY)"
ok "lender offers loan D" lender "$LOAN" offer --terms "$(terms 6000000000000 $DAY)"; D=$RET
ok "borrower accepts loan D" borrower "$LOAN" accept --id "$D"
P0=$(view "$REG" pledged --token "$TOKEN" --owner "$OTHER" | tr -d '"')
ok "issuer names the new wallet" issuer "$IDENT" set_recovery --old "$BORROWER" --new "$OTHER"
ok "issuer moves the lost wallet's shares to the new one" issuer "$TOKEN" recover_balance --old_account "$BORROWER" --new_account "$OTHER" --operator "$ISSUER"
want "pledged in the lost wallet" '"0"' "$REG" pledged --token "$TOKEN" --owner "$BORROWER"
want "pledged in the new wallet" "\"$((P0+6000000000000))\"" "$REG" pledged --token "$TOKEN" --owner "$OTHER"
ok "new wallet gets test dollars" other "$CASH" faucet --account "$OTHER" --amount 5002500000000
ok "new wallet repays the loan" other "$LOAN" repay --id "$D"
want "pledged in the new wallet" "\"$P0\"" "$REG" pledged --token "$TOKEN" --owner "$OTHER"
[ $FAIL = 0 ] && say "ALL PASSED" || { say "SOMETHING FAILED"; exit 1; }
