#!/usr/bin/env bash
# MUSH INJECTION: prompt/logic-injection text and malformed or extra Protobuf fields. JANUS's strict
# W4Roman parser must reject every one before symmetry or the chain is even consulted.
source "$(dirname "$0")/lib/common.sh"
echo "== mush_injection_test (JANUS: $JANUS_BIN)"
run_case inject_unknown_field         PARSE_UNKNOWN_FIELD   same
run_case inject_decree_unknown_field  PARSE_UNKNOWN_FIELD   same
run_case inject_in_merchant_bytes     PARSE_BAD_LENGTH      same
run_case inject_in_decree_id          PARSE_BAD_LENGTH      same
run_case nested_proof_extra_field     PARSE_UNKNOWN_FIELD   same
run_case duplicate_amount             PARSE_NON_CANONICAL   same
run_case out_of_order                 PARSE_NON_CANONICAL   same
run_case explicit_default             PARSE_NON_CANONICAL   same
run_case non_minimal_varint           PARSE_NON_CANONICAL   same
run_case truncated                    PARSE_MALFORMED       same
run_case wrong_wire_type              PARSE_MALFORMED       same
run_case unknown_enum                 PARSE_UNKNOWN_ENUM    same
run_case bad_version                  PARSE_BAD_VERSION     same
run_case oversize                     PARSE_TOO_LARGE       same
run_case json_instead_of_protobuf     PARSE_UNKNOWN_FIELD   same
run_case missing_proof                PARSE_MISSING_FIELD   same
finish mush_injection
