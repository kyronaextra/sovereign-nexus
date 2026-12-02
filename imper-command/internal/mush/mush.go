// Package mush is the Mush filter: cleans and validates seller data before it reaches JANA.
//
// STUB: v1 does size limits, UTF-8 validation, control-character stripping, and (for JSON)
// recursive removal of null/empty values with compact re-encoding. Schema validation per asset
// type, dedup, and anomaly scoring are TODO.
package mush

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"strings"
	"unicode"
	"unicode/utf8"

	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/config"
)

var ErrNotUTF8 = errors.New("mush: payload is not valid UTF-8")

func Clean(raw []byte, cfg config.Mush) ([]byte, error) {
	if cfg.MaxBytes > 0 && len(raw) > cfg.MaxBytes {
		return nil, fmt.Errorf("mush: payload %d bytes exceeds max %d", len(raw), cfg.MaxBytes)
	}
	if !utf8.Valid(raw) {
		return nil, ErrNotUTF8
	}
	s := strings.Map(func(r rune) rune {
		if r == '\n' || r == '\t' || r == '\r' || !unicode.IsControl(r) {
			return r
		}
		return -1
	}, string(raw))
	s = strings.TrimSpace(s)

	var v any
	dec := json.NewDecoder(strings.NewReader(s))
	dec.UseNumber()
	if err := dec.Decode(&v); err == nil && !dec.More() {
		if cfg.DropEmpty {
			v = dropEmpty(v)
		}
		var buf bytes.Buffer
		enc := json.NewEncoder(&buf)
		enc.SetEscapeHTML(false)
		if err := enc.Encode(v); err != nil {
			return nil, err
		}
		return bytes.TrimSpace(buf.Bytes()), nil
	}
	if cfg.RequireJSON {
		return nil, errors.New("mush: payload is not JSON")
	}
	return []byte(s), nil
}

func dropEmpty(v any) any {
	switch t := v.(type) {
	case map[string]any:
		out := map[string]any{}
		for k, x := range t {
			x = dropEmpty(x)
			if !isEmpty(x) {
				out[k] = x
			}
		}
		return out
	case []any:
		out := make([]any, 0, len(t))
		for _, x := range t {
			x = dropEmpty(x)
			if !isEmpty(x) {
				out = append(out, x)
			}
		}
		return out
	case string:
		return strings.TrimSpace(t)
	}
	return v
}

func isEmpty(v any) bool {
	switch t := v.(type) {
	case nil:
		return true
	case string:
		return t == ""
	case map[string]any:
		return len(t) == 0
	case []any:
		return len(t) == 0
	}
	return false
}
