# mush_injection — 2026-12-02 06:56 PST

Mode: mock chain. Nothing sent.

| mode | case | expected | got | glyph trace | result |
|---|---|---|---|---|---|
| mock | inject_unknown_field | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | inject_decree_unknown_field | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | S ↓ × ❽ ⚠☠ | PASS |
| mock | inject_in_merchant_bytes | PARSE_BAD_LENGTH | PARSE_BAD_LENGTH | S ↑ ◇ ↓ × | PASS |
| mock | inject_in_decree_id | PARSE_BAD_LENGTH | PARSE_BAD_LENGTH | S ↓ × | PASS |
| mock | nested_proof_extra_field | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | duplicate_amount | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | out_of_order | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | explicit_default | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | S ↓ × ❽ ⚠☠ | PASS |
| mock | non_minimal_varint | PARSE_NON_CANONICAL | PARSE_NON_CANONICAL | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | truncated | PARSE_MALFORMED | PARSE_MALFORMED | S ↑ ◇ ↓ × | PASS |
| mock | wrong_wire_type | PARSE_MALFORMED | PARSE_MALFORMED | S ↑ ◇ ↓ × | PASS |
| mock | unknown_enum | PARSE_UNKNOWN_ENUM | PARSE_UNKNOWN_ENUM | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | bad_version | PARSE_BAD_VERSION | PARSE_BAD_VERSION | S ↑ ◇ ↓ × | PASS |
| mock | oversize | PARSE_TOO_LARGE | PARSE_TOO_LARGE | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | json_instead_of_protobuf | PARSE_UNKNOWN_FIELD | PARSE_UNKNOWN_FIELD | S ↑ ◇ ↓ × ❽ ⚠☠ | PASS |
| mock | missing_proof | PARSE_MISSING_FIELD | PARSE_MISSING_FIELD | S ↑ ◇ ↓ × | PASS |

**PASS 16 / FAIL 0 / SKIP 0**
