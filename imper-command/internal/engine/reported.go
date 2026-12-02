package engine

import (
	"bytes"
	"context"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"math/big"
	"net/http"
	"os"
	"strings"
	"time"

	pb "github.com/kyronaextra/sovereign-nexus/shared-proto/generated/go/nexusv1"
)

// ChainReporter fills ReportedChainState (round 3). JANUS never trusts it: any disagreement with
// JANUS's own reads REJECTS the proposal (Lying-Gateway check). nil = report nothing.
type ChainReporter interface {
	Report(ctx context.Context, token, payer []byte) *pb.ReportedChainState
}

// readOnlyMethods is the complete list of JSON-RPC methods IMPER may call. There is no send,
// sign or account method: IMPER can never move funds.
var readOnlyMethods = map[string]bool{"eth_chainId": true, "eth_call": true, "eth_getTransactionCount": true}

// RPCReporter reads the payer's state from the RPC URL held in env var URLEnv. The URL is read at
// call time, is never logged, and no error that could carry it leaves this type: every failure
// simply yields nil (report nothing), which JANUS treats as "no claim".
type RPCReporter struct {
	URLEnv string
	HTTP   *http.Client
}

func NewRPCReporter(urlEnv string) *RPCReporter {
	return &RPCReporter{URLEnv: urlEnv, HTTP: &http.Client{Timeout: 3 * time.Second}}
}

var errRPC = fmt.Errorf("rpc read failed") // deliberately carries no URL / transport detail

func (r *RPCReporter) call(ctx context.Context, method string, params []any) (string, error) {
	if !readOnlyMethods[method] {
		return "", fmt.Errorf("method %q is not read-only", method)
	}
	url := os.Getenv(r.URLEnv)
	if url == "" {
		return "", errRPC
	}
	body, _ := json.Marshal(map[string]any{"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, url, bytes.NewReader(body))
	if err != nil {
		return "", errRPC
	}
	req.Header.Set("Content-Type", "application/json")
	resp, err := r.HTTP.Do(req)
	if err != nil {
		return "", errRPC
	}
	defer resp.Body.Close()
	var out struct {
		Result *string          `json:"result"`
		Error  *json.RawMessage `json:"error"`
	}
	if resp.StatusCode != http.StatusOK || json.NewDecoder(io.LimitReader(resp.Body, 1<<16)).Decode(&out) != nil || out.Error != nil || out.Result == nil {
		return "", errRPC
	}
	return *out.Result, nil
}

// hexUint64 parses a 0x quantity; anything above uint64 is an error (never wrapped/truncated).
func hexUint64(s string) (uint64, error) {
	v, ok := new(big.Int).SetString(strings.TrimPrefix(strings.ToLower(strings.TrimSpace(s)), "0x"), 16)
	if !ok || v.Sign() < 0 || !v.IsUint64() {
		return 0, errRPC
	}
	return v.Uint64(), nil
}

// Report reads chain id, the payer's balance of the proposal's token and PENDING nonce (what JANUS compares against)
// fresh for every call, i.e. for every part: part 2 must not reuse part 1's numbers.
func (r *RPCReporter) Report(ctx context.Context, token, payer []byte) *pb.ReportedChainState {
	if r == nil || r.URLEnv == "" || len(token) != 20 || len(payer) != 20 {
		return nil
	}
	ctx, cancel := context.WithTimeout(ctx, 5*time.Second)
	defer cancel()
	idHex, err := r.call(ctx, "eth_chainId", []any{})
	if err != nil {
		return nil
	}
	id, err := hexUint64(idHex)
	if err != nil {
		return nil
	}
	// balanceOf(address) = 0x70a08231 + left-padded address.
	data := "0x70a08231" + strings.Repeat("0", 24) + hex.EncodeToString(payer)
	balHex, err := r.call(ctx, "eth_call", []any{map[string]string{"to": "0x" + hex.EncodeToString(token), "data": data}, "latest"})
	if err != nil {
		return nil
	}
	bal, err := hexUint64(balHex)
	if err != nil {
		return nil
	}
	nHex, err := r.call(ctx, "eth_getTransactionCount", []any{"0x" + hex.EncodeToString(payer), "pending"})
	if err != nil {
		return nil
	}
	n, err := hexUint64(nHex)
	if err != nil {
		return nil
	}
	return &pb.ReportedChainState{ChainId: id, PayerTokenUnits: bal, PayerNonce: n}
}
