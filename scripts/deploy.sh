#!/usr/bin/env bash
# Deploys all three CreatorPesa contracts to the given network.
#
# This is a scaffold, not a production deploy pipeline: it builds,
# optimizes, and deploys each contract and prints the resulting IDs, but
# does not yet persist addresses into a tracked per-environment file. It
# does, however, call `initialize` on Registry and Escrow itself,
# immediately after each deploy — `initialize` has no access control
# beyond "whoever calls it first becomes verifier" (see
# creatorpesa_common::initialize_singleton), so leaving it as a manual
# follow-up step would leave every freshly-deployed contract in a window
# where anyone watching the network could front-run the real operator and
# permanently claim the verifier role. Deploy order matches the
# escrow -> splitter path dependency: splitter and registry have no
# inter-contract dependency, escrow calls into splitter's client at
# runtime, so splitter must exist first.
set -euo pipefail

NETWORK="${1:-}"
if [[ -z "$NETWORK" ]]; then
  echo "usage: $0 <local|testnet|mainnet>" >&2
  exit 1
fi

case "$NETWORK" in
  local|testnet|mainnet) ;;
  *)
    echo "error: unknown network '$NETWORK' (expected local|testnet|mainnet)" >&2
    exit 1
    ;;
esac

if [[ -z "${DEPLOYER_IDENTITY:-}" ]]; then
  echo "error: set DEPLOYER_IDENTITY to a configured 'stellar keys' identity name" >&2
  exit 1
fi

if [[ -z "${VERIFIER_ADDRESS:-}" ]]; then
  echo "error: set VERIFIER_ADDRESS to the address that should be initialized as Registry/Escrow's verifier" >&2
  exit 1
fi

WASM_TARGET="wasm32v1-none"
WASM_DIR="target/${WASM_TARGET}/release"

echo "==> Building contracts for release"
cargo build --target "$WASM_TARGET" --release --workspace

echo "==> Optimizing wasm"
for name in creatorpesa_registry creatorpesa_splitter creatorpesa_escrow; do
  stellar contract optimize --wasm "${WASM_DIR}/${name}.wasm"
done

deploy_contract() {
  local name="$1"
  stellar contract deploy \
    --wasm "${WASM_DIR}/${name}.optimized.wasm" \
    --source "$DEPLOYER_IDENTITY" \
    --network "$NETWORK"
}

initialize_contract() {
  local contract_id="$1"
  stellar contract invoke \
    --id "$contract_id" \
    --source "$DEPLOYER_IDENTITY" \
    --network "$NETWORK" \
    -- initialize --verifier "$VERIFIER_ADDRESS"
}

echo "==> Deploying Creator Registry"
REGISTRY_ID="$(deploy_contract creatorpesa_registry)"
echo "    Registry: ${REGISTRY_ID}"
echo "==> Initializing Creator Registry"
initialize_contract "$REGISTRY_ID"

echo "==> Deploying Payment Splitter"
SPLITTER_ID="$(deploy_contract creatorpesa_splitter)"
echo "    Splitter: ${SPLITTER_ID}"

echo "==> Deploying Escrow"
ESCROW_ID="$(deploy_contract creatorpesa_escrow)"
echo "    Escrow:   ${ESCROW_ID}"
echo "==> Initializing Escrow"
initialize_contract "$ESCROW_ID"

cat <<EOF

Deployed and initialized on ${NETWORK}:
  Registry:  ${REGISTRY_ID}
  Splitter:  ${SPLITTER_ID}
  Escrow:    ${ESCROW_ID}
  Verifier:  ${VERIFIER_ADDRESS}

Next steps (not automated by this script yet):
  - Record these addresses in your environment's config.
EOF
