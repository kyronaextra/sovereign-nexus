#!/usr/bin/env bash
# MUSH INJECTION: prompt/logic-injection text and malformed or extra Protobuf fields. JANUS's strict
# W4Roman parser must reject every one before symmetry or the chain is even consulted.
source "$(dirname "$0")/lib/common.sh"
echo "== mush_injection_test (JANUS: $JANUS_BIN)"
# Lumina glyph traces (docs/LUMINA.md): every case asserts its trace as well as its reason.
PARSE_ATTACK='S ↑ ◇ ↓ × ❽ ⚠☠'   # Mush injection at the proposal wire: invalid, and an attack
PARSE_BAD='S ↑ ◇ ↓ ×'           # invalid wire, no attack shown
WILL_ATTACK='S ↓ × ❽ ⚠☠'        # the decree (the Will) failed the Mush filter as an attack
WILL_BAD='S ↓ ×'
run_case inject_unknown_field         PARSE_UNKNOWN_FIELD   same "$PARSE_ATTACK"
run_case inject_decree_unknown_field  PARSE_UNKNOWN_FIELD   same "$WILL_ATTACK"
run_case inject_in_merchant_bytes     PARSE_BAD_LENGTH      same "$PARSE_BAD"
run_case inject_in_decree_id          PARSE_BAD_LENGTH      same "$WILL_BAD"
run_case nested_proof_extra_field     PARSE_UNKNOWN_FIELD   same "$PARSE_ATTACK"
run_case duplicate_amount             PARSE_NON_CANONICAL   same "$PARSE_ATTACK"
run_case out_of_order                 PARSE_NON_CANONICAL   same "$PARSE_ATTACK"
run_case explicit_default             PARSE_NON_CANONICAL   same "$WILL_ATTACK"
run_case non_minimal_varint           PARSE_NON_CANONICAL   same "$PARSE_ATTACK"
run_case truncated                    PARSE_MALFORMED       same "$PARSE_BAD"
run_case wrong_wire_type              PARSE_MALFORMED       same "$PARSE_BAD"
run_case unknown_enum                 PARSE_UNKNOWN_ENUM    same "$PARSE_ATTACK"
run_case bad_version                  PARSE_BAD_VERSION     same "$PARSE_BAD"
run_case oversize                     PARSE_TOO_LARGE       same "$PARSE_ATTACK"
run_case json_instead_of_protobuf     PARSE_UNKNOWN_FIELD   same "$PARSE_ATTACK"
run_case missing_proof                PARSE_MISSING_FIELD   same "$PARSE_BAD"
finish mush_injection
