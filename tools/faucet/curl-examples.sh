#!/bin/sh
# S4-core-P06: faucet REST smoke examples (loopback only).
FAUCET=${FAUCET:-http://127.0.0.1:8548}

curl -sS "$FAUCET/status"

curl -sS -X POST "$FAUCET/fund" \
  -H 'content-type: application/json' \
  --data '{"address":"rsc1...","captcha_token":""}'
