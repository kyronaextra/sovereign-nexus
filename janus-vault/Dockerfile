# UNTESTED (no Docker on the build box). Build context: repo root.
# Generated Rust protobuf code is committed under shared-proto/generated/rust, so protoc is not needed.
FROM rust:1-bookworm AS build
WORKDIR /src
COPY shared-proto ./shared-proto
COPY janus-vault ./janus-vault
WORKDIR /src/janus-vault
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=build /src/janus-vault/target/release/janus-vault /usr/local/bin/janus-vault
COPY janus-vault/config ./config
EXPOSE 50052
CMD ["janus-vault", "serve"]
