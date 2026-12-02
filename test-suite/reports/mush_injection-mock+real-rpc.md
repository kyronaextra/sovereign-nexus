# mush_injection — 2026-12-02 05:47 PST

Mode: mock chain + real Arbitrum Sepolia (read-only). Nothing sent.

| mode | case | expected | got | glyph trace | result |
|---|---|---|---|---|---|
| mock | inject_unknown_field | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| real | inject_unknown_field | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | inject_decree_unknown_field | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | S ↓ × ❽ ⚠☠ | PASS |
| real | inject_decree_unknown_field | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | S ↓ × ❽ ⚠☠ | PASS |
| mock | inject_in_merchant_bytes | PARSE_BAD_LENGTH | PARSE_BAD_LENGTH | S ↑ ◇ ↓ × | PASS |
| real | inject_in_merchant_bytes | PARSE_BAD_LENGTH | PARSE_BAD_LENGTH | S ↑ ◇ ↓ × | PASS |
| mock | inject_in_decree_id | PARSE_BAD_LENGTH | PARSE_BAD_LENGTH | S ↓ × | PASS |
| real | inject_in_decree_id | PARSE_BAD_LENGTH | PARSE_BAD_LENGTH | S ↓ × | PASS |
| mock | nested_proof_extra_field | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| real | nested_proof_extra_field | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | duplicate_amount | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| real | duplicate_amount | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | out_of_order | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| real | out_of_order | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | explicit_default | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | S ↓ × ❽ ⚠☠ | PASS |
| real | explicit_default | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | S ↓ × ❽ ⚠☠ | PASS |
| mock | non_minimal_varint | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| real | non_minimal_varint | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | truncated | PARSE_MALFORMED | PARSE_MALFORMED | S ↑ ◇ ↓ × | PASS |
| real | truncated | PARSE_MALFORMED | PARSE_MALFORMED | S ↑ ◇ ↓ × | PASS |
| mock | wrong_wire_type | PARSE_MALFORMED | PARSE_MALFORMED | S ↑ ◇ ↓ × | PASS |
| real | wrong_wire_type | PARSE_MALFORMED | PARSE_MALFORMED | S ↑ ◇ ↓ × | PASS |
| mock | unknown_enum | PARSE_UNKNOWN_ENUM | PARSE_UNKNOWN_ENUM | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| real | unknown_enum | PARSE_UNKNOWN_ENUM | PARSE_UNKNOWN_ENUM | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | bad_version | PARSE_BAD_VERSION | PARSE_BAD_VERSION | S ↑ ◇ ↓ × | PASS |
| real | bad_version | PARSE_BAD_VERSION | PARSE_BAD_VERSION | S ↑ ◇ ↓ × | PASS |
| mock | oversize | PARSE_TOO_LARGE | PARSE_TOO_LARGE | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| real | oversize | PARSE_TOO_LARGE | PARSE_TOO_LARGE | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | json_instead_of_protobuf | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| real | json_instead_of_protobuf | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | missing_proof | PARSE_MISSING_FIELD | PARSE_MISSING_FIELD | S ↑ ◇ ↓ × | PASS |
| real | missing_proof | PARSE_MISSING_FIELD | PARSE_MISSING_FIELD | S ↑ ◇ ↓ × | PASS |

**PASS 32 / FAIL 0 / SKIP 0**
