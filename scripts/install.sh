#!/usr/bin/env bash
# Adds Lienhold to an SEP-57 token that already exists. The token is not redeployed,
# changed or handed over, and Lienhold gets no role on it.
#   scripts/install.sh TOKEN_CONTRACT [stellar-cli-identity-of-the-compliance-manager]
set -euo pipefail
cd "$(dirname "$0")/.."
TOKEN=${1:?token contract id}; KEY=${2:-issuer}
export STELLAR_NETWORK=${STELLAR_NETWORK:-testnet}
W=${WASM_DIR:-$PWD/target/wasm-out}
if [ -z "${WASM_DIR:-}" ]; then stellar contract build --locked --out-dir "$W" >&2; fi
LOG=$(mktemp)
DONE=
trap '[ -n "$DONE" ] || { echo "Stopped before the install was complete. Run it again when this is solved:" >&2; grep "rror" "$LOG" | head -3 >&2; }' EXIT
ME=$(stellar keys address "$KEY")
call() { stellar contract invoke --source "$KEY" --id "$1" "${@:2}" 2>"$LOG" | tr -d '"'; }
COMP=$(call "$TOKEN" -- compliance)
echo "Token       $TOKEN"
echo "Compliance  $COMP"
REG=$(stellar contract deploy --source "$KEY" --wasm "$W/pledge_registry.wasm" -- --admin "$ME" 2>"$LOG")
echo "Registry    $REG"
ENF=$(stellar contract deploy --source "$KEY" --wasm "$W/enforcer.wasm" -- --registry "$REG" 2>"$LOG")
echo "Enforcer    $ENF"
call "$REG" --send yes -- set_enforcer --enforcer "$ENF" >/dev/null
call "$REG" --send yes -- set_compliance_address --token "$TOKEN" --compliance "$COMP" --operator "$ME" >/dev/null
for h in Transferred Destroyed; do
  call "$COMP" --send yes -- add_module_to --hook "\"$h\"" --module "$REG" --operator "$ME" >/dev/null
done
echo "Protected   $(call "$REG" -- is_protected --token "$TOKEN")"
DONE=1
