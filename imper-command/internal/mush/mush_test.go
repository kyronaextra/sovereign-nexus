package mush

import (
	"testing"

	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/config"
)

func TestCleanJSONDropsEmpty(t *testing.T) {
	out, err := Clean([]byte("  {\"a\":1,\"b\":null,\"c\":\"  x \",\"d\":[],\"e\":{\"f\":\"\"}}\n"), config.Default().Mush)
	if err != nil {
		t.Fatal(err)
	}
	if string(out) != `{"a":1,"c":"x"}` {
		t.Fatalf("got %s", out)
	}
}

func TestCleanStripsControlAndLimits(t *testing.T) {
	out, err := Clean([]byte("hi\x00\x07 there"), config.Default().Mush)
	if err != nil || string(out) != "hi there" {
		t.Fatalf("got %q %v", out, err)
	}
	if _, err := Clean([]byte{0xff, 0xfe}, config.Default().Mush); err != ErrNotUTF8 {
		t.Fatalf("want utf8 error, got %v", err)
	}
	m := config.Mush{MaxBytes: 3}
	if _, err := Clean([]byte("toolong"), m); err == nil {
		t.Fatal("want size error")
	}
	m = config.Mush{RequireJSON: true}
	if _, err := Clean([]byte("not json"), m); err == nil {
		t.Fatal("want json error")
	}
}
