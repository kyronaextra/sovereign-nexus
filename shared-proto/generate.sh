#!/usr/bin/env bash
# Regenerate ALL language bindings from nexus.proto + lumina.proto into shared-proto/generated.
# Needs: protoc, protoc-gen-go, protoc-gen-go-grpc, python grpcio-tools, cargo.
#   source ../tools/env.sh   (on the build box)   then   ./shared-proto/generate.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
cd "$HERE"
PY="${PYTHON:-python3}"
GOMOD=github.com/kyronaextra/sovereign-nexus/shared-proto/generated/go

# Python
mkdir -p generated/python
"$PY" -m grpc_tools.protoc -I . --python_out=generated/python --grpc_python_out=generated/python nexus.proto lumina.proto

# Go (own module so imper-command can `replace` it)
mkdir -p generated/go
protoc -I . --go_out=generated/go --go_opt=module=$GOMOD \
  --go-grpc_out=generated/go --go-grpc_opt=module=$GOMOD nexus.proto lumina.proto

# Rust (prost + tonic server stubs using JANUS's strict codec)
(cd tools/rust-gen && CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HERE/tools/rust-gen/target}" cargo run -q -- "$HERE")
echo "generated: $(find generated -type f -not -name go.mod -not -name go.sum | sort | tr '\n' ' ')"
