#!/usr/bin/env bash
# What an issuer does once: register the module and link the enforcer, which gets no
# role on the token. Then approve holders, mint demo shares and publish the first fund
# price ($1.00).
set -euo pipefail
cd "$(dirname "$0")/.."; . deployments/testnet.env
export STELLAR_NETWORK=testnet
i() { local c=$1; shift; echo "> $1"; stellar contract invoke --source pledge-issuer --id "$c" --send yes -- "$@" 2>&1 | tail -1; }
i "$COMP" bind_token --token "$TOKEN" --operator "$ISSUER"
i "$COMP" add_module_to --hook '"Transferred"' --module "$REG" --operator "$ISSUER"
i "$COMP" add_module_to --hook '"Destroyed"' --module "$REG" --operator "$ISSUER"
i "$REG" set_compliance_address --token "$TOKEN" --compliance "$COMP" --operator "$ISSUER"
i "$REG" set_enforcer --enforcer "$ENF"
for a in "$LENDER" "$BORROWER" "$OTHER"; do i "$IDENT" approve_holder --account "$a" --operator "$ISSUER"; done
i "$IDENT" add_approver --approver "$PLAY"
i "$TOKEN" grant_role --account "$PLAY" --role manager --caller "$ISSUER"
i "$TOKEN" mint --to "$BORROWER" --amount 10000000000000 --operator "$ISSUER"
for w in lender borrower; do
  stellar contract invoke --source "pledge-$w" --id "$CASH" --send yes -- faucet \
    --account "$(stellar keys address "pledge-$w")" --amount 20000000000000 >/dev/null 2>&1
done
i "$NAV" set_price --asset "{\"Stellar\":\"$TOKEN\"}" --price 100000000000000 --timestamp "$(date +%s)"
i "$REG" is_protected --token "$TOKEN"
