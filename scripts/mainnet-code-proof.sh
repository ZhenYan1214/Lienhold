#!/usr/bin/env bash
# Does Lienhold work with the SEP-57 tokens already on mainnet? Takes the code of one from
# mainnet, puts the same bytes on testnet, installs Lienhold and runs a pledge.
# Mainnet is only read. The identity check is the demo's allowlist, so that test accounts
# can hold the token.
#   scripts/mainnet-code-proof.sh [MAINNET_TOKEN]
set -euo pipefail
cd "$(dirname "$0")/.."
REAL=${1:-CCWXGSHWM235OWOE7JPFKFAIWJYPF2JKXDABMQOMB6BXTBLAT5CK5YT2}
export STELLAR_NETWORK=testnet
export WASM_DIR=${WASM_DIR:-$PWD/target/wasm-out}
if [ ! -f "$WASM_DIR/demo_identity.wasm" ]; then scripts/build.sh "$WASM_DIR" >&2; fi
MAINNET=(--rpc-url https://mainnet.sorobanrpc.com --network-passphrase "Public Global Stellar Network ; September 2015")
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
I=$(stellar keys address pledge-issuer)
code() { stellar contract fetch --id "$1" "${MAINNET[@]}" --out-file "$T/$2.wasm" 2>/dev/null; }
sum() { sha256sum "$1" | cut -d' ' -f1; }
deploy() { stellar contract deploy --source pledge-issuer --wasm "$1" -- "${@:2}" 2>/dev/null; }
as_issuer() { stellar contract invoke --source pledge-issuer --id "$1" --send yes -- "${@:2}" >/dev/null 2>&1; }

REAL_COMP=$(stellar contract invoke --id "$REAL" "${MAINNET[@]}" --source "$I" --send no -- compliance 2>/dev/null | tr -d '"')
code "$REAL" token; code "$REAL_COMP" compliance
echo "== The code of a token on mainnet, copied to testnet"
echo "Mainnet token       $REAL"
echo "   code             $(sum "$T/token.wasm")"
echo "Mainnet compliance  $REAL_COMP"
echo "   code             $(sum "$T/compliance.wasm")"

IDENT=$(deploy "$WASM_DIR/demo_identity.wasm" --admin "$I")
COMP=$(deploy "$T/compliance.wasm" --admin "$I" --manager "$I")
TOKEN=$(deploy "$T/token.wasm" --name "Copy of a mainnet token" --symbol COPY --admin "$I" --manager "$I" --compliance "$COMP" --identity_verifier "$IDENT")
as_issuer "$COMP" bind_token --token "$TOKEN" --operator "$I"
for k in issuer borrower lender other; do
  as_issuer "$IDENT" approve_holder --account "$(stellar keys address "pledge-$k")" --operator "$I"
done
as_issuer "$TOKEN" mint --to "$(stellar keys address pledge-borrower)" --amount 1000000 --operator "$I"
scripts/pledge-proof.sh "$TOKEN"
