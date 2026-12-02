#!/usr/bin/env bash
# S4-core-P05: read-only explorer REST examples. Start the node with
# `[explorer] enabled = true` and --features explorer first.
set -euo pipefail

BASE="${EXPLORER_URL:-http://127.0.0.1:8547}"

get() {
  printf '\n>>> %s\n' "$1"
  curl -sS -i "$BASE$1"
  printf '\n'
}

get '/health'
get '/api/v1/blocks?limit=5'
get '/api/v1/blocks/1/txs?limit=10'
get '/api/v1/search?q=7'
get '/api/v1/events?limit=10'
# Substitute a real 0x-prefixed txid/address from the blocks response:
# get '/api/v1/txs/0x<txid>'
# get '/api/v1/addresses/rsc1<address>'
# get '/api/v1/contracts/rsc1<address>'
printf '\n>>> POST must be refused (405)\n'
curl -sS -i -X POST "$BASE/api/v1/blocks"
