#!/bin/sh
# S4-res-P04: initialize the DEVNET-ONLY hot wallet once, then serve.
# Mnemonic/password come from the environment (see docker/.env.example).
set -eu

CONFIG=/etc/strangecoin/faucet.toml

if [ ! -f /data/faucet/keystore.json ]; then
  echo "faucet: initializing devnet hot wallet from env"
  faucet init-wallet --config "$CONFIG"
fi

exec faucet serve --config "$CONFIG"
