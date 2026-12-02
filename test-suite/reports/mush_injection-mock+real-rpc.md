# mush_injection — 2026-12-02 03:01 PST

Mode: mock chain + real Arbitrum Sepolia (read-only). Nothing sent.

| mode | case | expected | got | result |
|---|---|---|---|---|
| mock | inject_unknown_field | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | PASS |
| real | inject_unknown_field | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | PASS |
| mock | inject_decree_unknown_field | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | PASS |
| real | inject_decree_unknown_field | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | PASS |
| mock | inject_in_merchant_bytes | PARSE_BAD_LENGTH | PARSE_BAD_LENGTH | PASS |
| real | inject_in_merchant_bytes | PARSE_BAD_LENGTH | PARSE_BAD_LENGTH | PASS |
| mock | inject_in_decree_id | PARSE_BAD_LENGTH | PARSE_BAD_LENGTH | PASS |
| real | inject_in_decree_id | PARSE_BAD_LENGTH | PARSE_BAD_LENGTH | PASS |
| mock | nested_proof_extra_field | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | PASS |
| real | nested_proof_extra_field | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | PASS |
| mock | duplicate_amount | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | PASS |
| real | duplicate_amount | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | PASS |
| mock | out_of_order | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | PASS |
| real | out_of_order | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | PASS |
| mock | explicit_default | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | PASS |
| real | explicit_default | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | PASS |
| mock | non_minimal_varint | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | PASS |
| real | non_minimal_varint | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | PASS |
| mock | truncated | PARSE_MALFORMED | PARSE_MALFORMED | PASS |
| real | truncated | PARSE_MALFORMED | PARSE_MALFORMED | PASS |
| mock | wrong_wire_type | PARSE_MALFORMED | PARSE_MALFORMED | PASS |
| real | wrong_wire_type | PARSE_MALFORMED | PARSE_MALFORMED | PASS |
| mock | unknown_enum | PARSE_UNKNOWN_ENUM | PARSE_UNKNOWN_ENUM | PASS |
| real | unknown_enum | PARSE_UNKNOWN_ENUM | PARSE_UNKNOWN_ENUM | PASS |
| mock | bad_version | PARSE_BAD_VERSION | PARSE_BAD_VERSION | PASS |
| real | bad_version | PARSE_BAD_VERSION | PARSE_BAD_VERSION | PASS |
| mock | oversize | PARSE_TOO_LARGE | PARSE_TOO_LARGE | PASS |
| real | oversize | PARSE_TOO_LARGE | PARSE_TOO_LARGE | PASS |
| mock | json_instead_of_protobuf | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | PASS |
| real | json_instead_of_protobuf | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | PASS |
| mock | missing_proof | PARSE_MISSING_FIELD | PARSE_MISSING_FIELD | PASS |
| real | missing_proof | PARSE_MISSING_FIELD | PARSE_MISSING_FIELD | PASS |

**PASS 32 / FAIL 0 / SKIP 0**
