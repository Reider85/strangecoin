# S4-res-P04 — multi-stage production image (headless node + devnet + faucet).
# Build from the repository root:
#   docker build -t strangecoin:local .
# The runtime image is non-root and healthchecks the RPC listener. All Stage 4
# listeners bind 127.0.0.1 by construction; use host networking (compose profile)
# or an operator reverse proxy — see docs/ops/README.md.

FROM rust:1-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
        build-essential clang libclang-dev cmake pkg-config libssl-dev \
        ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /build
COPY . .
# GUI (eframe) is desktop-only and excluded; `ui` is still required because
# the in-process backend in src/api/mod.rs uses strangecoin_ui record types.
# The headless runtime keeps net + VM + RPC/MCP + explorer/indexer/metrics +
# the standalone faucet binary.
RUN cargo build --release --locked \
        --no-default-features \
        --features net,vm-wasm,ui,rpc,mcp,explorer,indexer,metrics,faucet \
        --bin strangecoin --bin sc --bin faucet

FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --uid 10001 strangecoin \
    && mkdir -p /data/chain /data/indexer /data/faucet /etc/strangecoin \
    && chown -R strangecoin:strangecoin /data

COPY --from=builder /build/target/release/strangecoin /usr/local/bin/strangecoin
COPY --from=builder /build/target/release/sc /usr/local/bin/sc
COPY --from=builder /build/target/release/faucet /usr/local/bin/faucet
COPY docker/config/node.toml /etc/strangecoin/config.toml
COPY docker/config/faucet.toml /etc/strangecoin/faucet.toml
COPY docker/faucet-entrypoint.sh /usr/local/bin/faucet-entrypoint.sh
RUN chmod 0755 /usr/local/bin/faucet-entrypoint.sh \
    && chown root:root /etc/strangecoin/*.toml

USER strangecoin
WORKDIR /data
VOLUME ["/data"]

# Node: 8545/8546 RPC+WS, 8547 explorer, 8550 indexer (GraphQL),
# 9001 MCP SSE, 9002 agent RPC, 9595 metrics. Devnet: 18545/18546.
# Faucet: 18548.
EXPOSE 8545 8546 8547 8550 9001 9002 9595 18545 18546 18548

HEALTHCHECK --interval=30s --timeout=5s --start-period=60s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8545/health || exit 1

ENTRYPOINT ["strangecoin", "--headless", "--config", "/etc/strangecoin/config.toml"]
