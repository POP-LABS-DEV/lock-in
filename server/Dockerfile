# Lock-In v2 Zero-Knowledge Sync Relay
FROM rust:bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends protobuf-compiler libprotobuf-dev && rm -rf /var/lib/apt/lists/*

WORKDIR /workspace

# Copy workspace dependencies required for compiling the relay
COPY Cargo.toml Cargo.lock ./
COPY catalog ./catalog
COPY proto ./proto
COPY crates ./crates
COPY server ./server

# Build the release binary
RUN cargo build --release -p lockin-relay --bin lockin-relay

# Production runtime container
FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home-dir /var/lib/lockin --shell /usr/sbin/nologin lockin

COPY --from=builder /workspace/target/release/lockin-relay /usr/local/bin/lockin-relay

ENV LOCKIN_STATE_DIR=/var/lib/lockin
ENV LOCKIN_RELAY_ADDR=0.0.0.0:8790
EXPOSE 8790

RUN mkdir -p /var/lib/lockin && chown lockin:lockin /var/lib/lockin && chmod 0700 /var/lib/lockin
VOLUME ["/var/lib/lockin"]

USER lockin

CMD ["/usr/local/bin/lockin-relay"]
