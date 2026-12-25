#!/usr/bin/env bash
# Leaves two open pledges, for two different lenders, on one wallet. The web page shows
# it as the sample for its wallet check. Run once after scripts/demo.sh.
set -euo pipefail
cd "$(dirname "$0")/.."; . deployments/testnet.env
export STELLAR_NETWORK=testnet
DUE=$(($(date +%s) + 60 * 86400))
for x in "$LENDER 250000" "$BORROWER 120000"; do set -- $x
  stellar contract invoke --source pledge-other --id "$REG" --send yes -- pledge --owner "$OTHER" --token "$TOKEN" \
    --secured_party "$1" --agent "$1" --amount "${2}0000000" --enforceable_after $DUE --notice 0 2>/dev/null
done
stellar contract invoke --source pledge-other --id "$REG" -- liens_of --token "$TOKEN" --owner "$OTHER" 2>/dev/null
