#!/usr/bin/env bash
# S4-core-P04: curl examples against `sc devnet start` (defaults 127.0.0.1:8545).
# On Windows use curl.exe from PowerShell with the same arguments.
set -euo pipefail
RPC=${RPC:-http://127.0.0.1:8545/rpc}

post() {
  curl -sS -H 'content-type: application/json' --data "$1" "$RPC"
}

post '{"jsonrpc":"2.0","id":1,"method":"eth_chainId","params":[]}'
post '{"jsonrpc":"2.0","id":2,"method":"eth_blockNumber","params":[]}'
post '{"jsonrpc":"2.0","id":3,"method":"sc_getTip","params":[]}'
# All 10 DEV addresses are listed by src/devnet_core.rs::dev_account_addresses().
post '{"jsonrpc":"2.0","id":4,"method":"eth_getBalance","params":["rsc1...","latest"]}'
# Instant mining: hex quantity, 1..=10000. Regular nodes answer -32044.
post '{"jsonrpc":"2.0","id":5,"method":"sc_devnetMine","params":["0x64"]}'
