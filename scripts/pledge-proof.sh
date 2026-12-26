#!/usr/bin/env bash
# Installs Lienhold on a token, then runs one pledge from start to default.
# Called by wizard-proof.sh and mainnet-code-proof.sh, which make the token, approve the
# test accounts and mint 1,000,000 shares to the borrower.
#   scripts/pledge-proof.sh TOKEN_CONTRACT
set -euo pipefail
cd "$(dirname "$0")/.."
TOKEN=${1:?token contract id}
export STELLAR_NETWORK=testnet
addr() { stellar keys address "pledge-$1"; }
I=$(addr issuer) B=$(addr borrower) L=$(addr lender) O=$(addr other)
tx() { stellar contract invoke --source "pledge-$1" --id "$2" --send yes -- "${@:3}" 2>&1; }
view() { stellar contract invoke --source pledge-other --id "$1" -- "${@:2}" 2>/dev/null | tr -d '"'; }
bal() { view "$TOKEN" balance --account "$1"; }
bad=0; ck() { if [ "$2" = "$3" ]; then echo "   PASS $1 ($2)"; else echo "   FAIL $1: got $2, want $3"; bad=1; fi; }
link() { grep -o 'https://stellar.expert[^ ]*tx/[0-9a-f]*' <<<"$1" | head -1 || true; }

echo "== Install"
OUT=$(scripts/install.sh "$TOKEN" pledge-issuer); echo "$OUT"
REG=$(awk '/^Registry/{print $2}' <<<"$OUT") ENF=$(awk '/^Enforcer/{print $2}' <<<"$OUT")
ck "module is active" "$(awk '/^Protected/{print $2}' <<<"$OUT")" true
S=$(bal "$B")
echo "== Borrower pledges 600,000"
R=$(tx borrower "$REG" pledge --owner "$B" --token "$TOKEN" --secured_party "$L" --agent "$L" --amount 600000 --enforceable_after $(($(date +%s) + 25)) --notice 0)
ID=$(tail -1 <<<"$R" | tr -d '"'); link "$R"
ck "shares did not leave the wallet" "$(bal "$B")" "$S"
echo "== Moving one more than is free is refused"
R=$(tx borrower "$TOKEN" transfer --from "$B" --to "$O" --amount $((S - 600000 + 1)) || true)
ck "refused by the registry, error 7 TokensPledged" "$(grep -c 'Error(Contract, #7)' <<<"$R" | sed 's/^[1-9].*/yes/')" yes
echo "== Free shares still move"
R=$(tx borrower "$TOKEN" transfer --from "$B" --to "$O" --amount 50000); link "$R"
ck "balance after sending 50,000" "$(bal "$B")" $((S - 50000))
echo "== After the due date the lender collects"
sleep 28; LB=$(bal "$L")
R=$(tx lender "$ENF" enforce --lien_id "$ID" --to "$L" --amount 600000); link "$R"
ck "lender received" $(($(bal "$L") - LB)) 600000
ck "borrower keeps the rest" "$(bal "$B")" $((S - 650000))
ck "admin of the token is still the issuer" "$(view "$TOKEN" get_admin)" "$I"
[ $bad = 0 ] && echo "ALL PASSED" || { echo "SOME FAILED"; exit 1; }
