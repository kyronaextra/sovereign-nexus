# UNTESTED (no Docker on the build box). Build context: repo root.
# Generated Rust protobuf code is committed under shared-proto/generated/rust, so protoc is not needed.
# Base images are pinned by tag and digest so a floating latest tag cannot slip in.
FROM rust:1.100.1-bookworm@sha256:49b7b30d7c9511319995d1d5f6ad7a1859588064d6d8cb67dac487c548d71d86 AS build
WORKDIR /src
COPY shared-proto ./shared-proto
COPY janus-vault ./janus-vault
WORKDIR /src/janus-vault
RUN cargo build --release --locked

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e
# ca-certificates is deliberately unpinned: the base image is pinned by digest, and pinning the apt version
# would break the build whenever Debian security updates replace it.
# hadolint ignore=DL3008
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 janus \
    && useradd --system --uid 10001 --gid janus --home-dir /app --shell /usr/sbin/nologin janus
WORKDIR /app
COPY --from=build --chown=janus:janus /src/janus-vault/target/release/janus-vault /usr/local/bin/janus-vault
COPY --chown=janus:janus janus-vault/config ./config
# Default ledger path is data/janus-ledger.sqlite (relative to /app). The directory must be
# writable by the non-root user; compose mounts a named volume here.
RUN mkdir -p /app/data && chown -R janus:janus /app
USER 10001:10001
VOLUME ["/app/data"]
EXPOSE 57052
CMD ["janus-vault", "serve"]
