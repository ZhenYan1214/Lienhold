#!/usr/bin/env bash
# Builds and deploys everything to Stellar testnet with throwaway keys kept in the
# Stellar CLI keystore (never in this repo). Writes deployments/testnet.env.
set -euo pipefail
cd "$(dirname "$0")/.."
export STELLAR_NETWORK=testnet
W=${WASM_DIR:-$PWD/target/wasm-out}
if [ -z "${WASM_DIR:-}" ]; then scripts/build.sh "$W"; fi
(cd "$W" && sha256sum *.wasm) > deployments/wasm.sha256
for k in issuer lender borrower other; do
  stellar keys address "pledge-$k" >/dev/null 2>&1 || stellar keys generate "pledge-$k" --fund &
done; wait
addr() { stellar keys address "pledge-$1"; }
I=$(addr issuer); T=$(mktemp -d)
dep() { # out-file payer wasm constructor-args...
  local o=$1 p=$2 w=$3; shift 3
  stellar contract deploy --source "pledge-$p" --wasm "$W/$w.wasm" -- "$@" >"$T/$o" 2>"$T/$o.log" || { tail -5 "$T/$o.log" >&2; exit 1; }
}
par() { local r=0; for j in $(jobs -p); do wait "$j" || r=1; done; return $r; }
dep IDENT issuer demo_identity --admin "$I" &
dep COMP lender demo_compliance --admin "$I" --manager "$I" &
dep REG borrower pledge_registry --admin "$I" &
dep NAV other demo_oracle --admin "$I" --decimals 14 &
par
dep CASH other demo_cash &
par
IDENT=$(cat "$T/IDENT") COMP=$(cat "$T/COMP") REG=$(cat "$T/REG") NAV=$(cat "$T/NAV")
dep TOKEN issuer demo_token --name "Treasury Fund (demo)" --symbol DTF --admin "$I" --manager "$I" --compliance "$COMP" --identity_verifier "$IDENT" &
dep ENF lender enforcer --registry "$REG" &
par
TOKEN=$(cat "$T/TOKEN") ENF=$(cat "$T/ENF") CASH=$(cat "$T/CASH")
# Test dollars are priced with Reflector's live USDC feed on testnet. The demo fund has
# no market, so its price comes from the demo oracle.
REFLECTOR=CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63
# A loan may start at up to 85%. Above 90% the lender may make a margin call, and the
# borrower then has two minutes, so that a demo does not take a day.
CONFIG='{"max_ltv_bps":8500,"margin_ltv_bps":9000,"notice":120,"penalty_bps":100,"price_grace":259200}'
FEED="{\"token\":\"$CASH\",\"oracle\":\"$REFLECTOR\",\"asset\":{\"Other\":\"USDC\"},\"max_age\":1800}"
hash() { sha256sum "$W/$1.wasm" | cut -d' ' -f1; }
dep PLAY other demo_playground --token "$TOKEN" --identity "$IDENT" --cash "$CASH" \
  --market "{\"registry\":\"$REG\",\"enforcer\":\"$ENF\",\"loan_wasm\":\"$(hash loan)\",\"oracle_wasm\":\"$(hash demo_oracle)\",\"config\":$CONFIG,\"cash_feed\":$FEED}" &
dep LOAN lender loan --registry "$REG" --enforcer "$ENF" \
  --config "$CONFIG" \
  --feeds "[{\"token\":\"$TOKEN\",\"oracle\":\"$NAV\",\"asset\":{\"Stellar\":\"$TOKEN\"},\"max_age\":345600},$FEED]" &
par
LOAN=$(cat "$T/LOAN") PLAY=$(cat "$T/PLAY")
dep DESK borrower desk --registry "$REG" --enforcer "$ENF"
DESK=$(cat "$T/DESK")
cat > deployments/testnet.env <<X
IDENT=$IDENT
COMP=$COMP
REG=$REG
TOKEN=$TOKEN
ENF=$ENF
LOAN=$LOAN
NAV=$NAV
PLAY=$PLAY
REFLECTOR=$REFLECTOR
CASH=$CASH
ISSUER=$I
LENDER=$(addr lender)
BORROWER=$(addr borrower)
OTHER=$(addr other)
DESK=$DESK
X
{ echo "// Written by scripts/deploy.sh. Public testnet addresses only."
  echo "window.LIENHOLD = {"
  sed -E 's/^([A-Z]+)=(.*)$/  \1: "\2",/' deployments/testnet.env
  echo "};"; } > web/config.js
LAB='https://lab.stellar.org/smart-contracts/contract-explorer?$=smartContracts$explorer$contractId='
{ echo "# On Stellar testnet"; echo
  echo "Written by \`scripts/deploy.sh\`. Each link opens Stellar Lab: see *Build info* for where"
  echo "the code was built, and \`python3 scripts/verify.py\` to check all of it at once."; echo
  echo "| Contract | Address |"; echo "| --- | --- |"
  while read -r name id; do echo "| \`$name\` | [$id]($LAB$id;;) |"; done <<X
pledge-registry $REG
enforcer $ENF
loan $LOAN
desk $DESK
demo-token $TOKEN
demo-compliance $COMP
demo-identity $IDENT
demo-oracle $NAV
demo-cash $CASH
demo-playground $PLAY
X
} > deployments/README.md
cat deployments/testnet.env
