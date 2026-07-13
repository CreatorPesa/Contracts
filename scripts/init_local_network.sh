#!/usr/bin/env bash
# Generates and funds a handful of local Stellar identities (deployer,
# verifier, arbiter, sponsor, creator) against the local quickstart
# network started via `docker compose up`, so contracts.sh/deploy.sh have
# something to work with without manual `stellar keys` setup each time.
set -euo pipefail

NETWORK="local"
IDENTITIES=(deployer verifier arbiter sponsor creator)

for id in "${IDENTITIES[@]}"; do
  if stellar keys address "$id" &>/dev/null; then
    echo "==> Identity '${id}' already exists, skipping generation"
  else
    echo "==> Generating identity '${id}'"
    stellar keys generate --network "$NETWORK" "$id"
  fi
  stellar keys fund "$id" --network "$NETWORK"
  echo "    ${id}: $(stellar keys address "$id")"
done

echo
echo "Local identities ready. Set DEPLOYER_IDENTITY=deployer before running scripts/deploy.sh local."
