// Package engine ties IMPER (HERMES) together: W4RomanDecree in, x402 negotiation,
// SettlementProposal(s) to JANUS, delivery + Mush data filter, Receipt out.
//
// IMPER is NOT trusted by JANUS. Everything IMPER puts in a SettlementProposal is re-checked by
// JANUS against the decree JANA registered directly, and against JANUS's own RPC reads.
package engine

import (
	"bytes"
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"strconv"
	"strings"
	"time"

	"google.golang.org/grpc"

	imper "github.com/kyronaextra/sovereign-nexus/imper-command/internal"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/config"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/directives"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/mush"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/negotiator"
	pb "github.com/kyronaextra/sovereign-nexus/shared-proto/generated/go/nexusv1"
)

// Vault is the slice of JANUS that IMPER uses.
type Vault interface {
	VerifyAndSettle(ctx context.Context, p *pb.SettlementProposal) (*pb.Receipt, error)
}

// GRPCVault adapts the generated JANUS client.
type GRPCVault struct{ C pb.JanusClient }

func (g GRPCVault) VerifyAndSettle(ctx context.Context, p *pb.SettlementProposal) (*pb.Receipt, error) {
	return g.C.VerifyAndSettle(ctx, p, grpc.WaitForReady(true))
}

type Engine struct {
	pb.UnimplementedImperServer
	Cfg    config.Config
	Vault  Vault
	Router *negotiator.Router
	Client *imper.Client
	ZK     imper.ZKRouter
	Now    func() time.Time
	// HTTP used for the optional read-only RPC (fix 9). Never signs.
	RPC *http.Client
}

func New(cfg config.Config, v Vault) *Engine {
	c := imper.NewClient()
	return &Engine{Cfg: cfg, Vault: v, Router: negotiator.New(cfg, c), Client: c, ZK: imper.VeniceZKRouter{}, Now: time.Now, RPC: &http.Client{Timeout: 3 * time.Second}}
}

func AssetName(a pb.AssetClass) string {
	switch a {
	case pb.AssetClass_ASSET_CLASS_TRAFFIC_DATA:
		return "traffic_data"
	case pb.AssetClass_ASSET_CLASS_WEATHER_DATA:
		return "weather_data"
	case pb.AssetClass_ASSET_CLASS_PRICE_FEED:
		return "price_feed"
	case pb.AssetClass_ASSET_CLASS_COMPUTE:
		return "compute"
	}
	return ""
}

func nonce() []byte {
	b := make([]byte, 16)
	_, _ = rand.Read(b)
	return b
}

func HexBytes(s string, n int) ([]byte, error) {
	b, err := hex.DecodeString(strings.TrimPrefix(strings.TrimPrefix(strings.TrimSpace(s), "0x"), "0X"))
	if err != nil || len(b) != n {
		return nil, fmt.Errorf("want %d hex bytes, got %q", n, s)
	}
	return b, nil
}

func sent(s pb.SettlementStatus) bool {
	return s == pb.SettlementStatus_SETTLEMENT_STATUS_CONFIRMED
}

func attempted(s pb.SettlementStatus) bool {
	return s == pb.SettlementStatus_SETTLEMENT_STATUS_CONFIRMED || s == pb.SettlementStatus_SETTLEMENT_STATUS_REVERTED
}

func (e *Engine) recordPart(out *pb.Receipt, part uint32, r *pb.Receipt) {
	out.Payments = append(out.Payments, &pb.Payment{
		Part: part, AmountUnits: r.GetAmountUnits(), TxHash: r.GetTxHash(), Status: r.GetStatus(),
	})
	if r.GetTxHash() != "" {
		out.TxHash = r.GetTxHash()
		out.AmountUnits += r.GetAmountUnits()
	}
}

func markPartial(out *pb.Receipt) {
	if out.AmountUnits == 0 {
		return
	}
	out.Status = pb.SettlementStatus_SETTLEMENT_STATUS_PARTIAL
}

// --- fix 9: optional read-only ReportedChainState ---

func (e *Engine) rpcCall(ctx context.Context, method string, params []any) (json.RawMessage, error) {
	url := ""
	if e.Cfg.RPCURLEnv != "" {
		url = os.Getenv(e.Cfg.RPCURLEnv)
	}
	if url == "" {
		return nil, fmt.Errorf("no rpc")
	}
	body, _ := json.Marshal(map[string]any{"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, url, bytes.NewReader(body))
	if err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/json")
	resp, err := e.RPC.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	var out struct {
		Result json.RawMessage `json:"result"`
		Error  any             `json:"error"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&out); err != nil {
		return nil, err
	}
	if out.Error != nil {
		return nil, fmt.Errorf("rpc error")
	}
	return out.Result, nil
}

// reported builds a ReportedChainState from the optional RPC, or nil on any failure.
func (e *Engine) reported(ctx context.Context, chainID uint64, token, payer []byte) *pb.ReportedChainState {
	if e.Cfg.RPCURLEnv == "" {
		return nil
	}
	idRaw, err := e.rpcCall(ctx, "eth_chainId", []any{})
	if err != nil {
		return nil
	}
	var idHex string
	if json.Unmarshal(idRaw, &idHex) != nil {
		return nil
	}
	id, err := strconv.ParseUint(strings.TrimPrefix(idHex, "0x"), 16, 64)
	if err != nil || id != chainID {
		return nil
	}
	balRaw, err := e.rpcCall(ctx, "eth_call", []any{
		map[string]string{"to": "0x" + hex.EncodeToString(token), "data": "0x70a08231" + strings.Repeat("0", 24) + hex.EncodeToString(payer)},
		"latest",
	})
	if err != nil {
		return nil
	}
	var balHex string
	if json.Unmarshal(balRaw, &balHex) != nil {
		return nil
	}
	bal, err := strconv.ParseUint(strings.TrimPrefix(balHex, "0x"), 16, 64)
	if err != nil {
		return nil
	}
	nRaw, err := e.rpcCall(ctx, "eth_getTransactionCount", []any{"0x" + hex.EncodeToString(payer), "pending"})
	if err != nil {
		return nil
	}
	var nHex string
	if json.Unmarshal(nRaw, &nHex) != nil {
		return nil
	}
	n, err := strconv.ParseUint(strings.TrimPrefix(nHex, "0x"), 16, 64)
	if err != nil {
		return nil
	}
	return &pb.ReportedChainState{ChainId: chainID, PayerUsdcUnits: bal, PayerNonce: n}
}

func (e *Engine) SubmitDecree(ctx context.Context, in *pb.W4RomanDecree) (*pb.Receipt, error) {
	out := &pb.Receipt{DecreeId: in.GetDecreeId(), ChainId: in.GetChainId(), Status: pb.SettlementStatus_SETTLEMENT_STATUS_NOT_SENT}
	reject := func(msg string) (*pb.Receipt, error) {
		out.Status, out.Message = pb.SettlementStatus_SETTLEMENT_STATUS_REJECTED, msg
		return out, nil
	}
	now := e.Now()
	asset := AssetName(in.GetAsset())
	if len(in.GetDecreeId()) != 16 || in.GetMaxPriceUnits() == 0 || asset == "" || len(in.GetTokenAddress()) != 20 {
		return reject("decree needs a 16-byte decree_id, a known asset, max_price_units and a 20-byte token")
	}
	if in.GetExpiresAtUnix() <= now.Unix() {
		return reject("decree expired")
	}
	decreeHex := hex.EncodeToString(in.GetDecreeId())
	token := "0x" + hex.EncodeToString(in.GetTokenAddress())

	deal, attempts, err := e.Router.Negotiate(ctx, negotiator.Want{
		IntentID: decreeHex, Asset: asset, MaxPrice: in.GetMaxPriceUnits(), ChainID: in.GetChainId(), Token: token,
	})
	if err != nil {
		var parts []string
		for _, a := range attempts {
			parts = append(parts, fmt.Sprintf("%s=%s(%s)", a.SellerID, a.Outcome, a.Detail))
		}
		return reject("no deal: " + strings.Join(parts, "; "))
	}
	out.SellerId = deal.Seller.ID

	merchant, err := HexBytes(deal.Requirement.PayTo, 20)
	if err != nil {
		return reject("seller payTo is not an address: " + err.Error())
	}
	tokenB, err := HexBytes(deal.Requirement.Asset, 20)
	if err != nil {
		return reject("seller asset is not an address: " + err.Error())
	}
	commitHex := strings.ToLower(deal.Requirement.Extra.SHA256)
	commit, err := HexBytes(commitHex, 32)
	if err != nil {
		return reject("seller sha256 commitment invalid")
	}
	proofType := pb.ProofType_PROOF_TYPE_HASH
	if e.Cfg.Directives.QualityFloor.Mode == "two_part" {
		proofType = pb.ProofType_PROOF_TYPE_TWO_PART
	}
	parts := directives.PlanParts(e.Cfg, deal.Amount)
	deadline := now.Unix() + e.Cfg.ProposalTTLSecs
	if deadline > in.GetExpiresAtUnix() {
		deadline = in.GetExpiresAtUnix()
	}

	// fix 9: read chain state once (best-effort). JANUS still reads it itself.
	reported := e.reported(ctx, in.GetChainId(), in.GetTokenAddress(), in.GetPayerAddress())

	var delivered []byte
	for i, amt := range parts {
		part := uint32(i + 1)
		prop := &pb.SettlementProposal{
			Version: 1, DecreeId: in.GetDecreeId(), MerchantAddress: merchant, AmountUnits: amt,
			ChainId: in.GetChainId(), TokenAddress: tokenB,
			Proof:         &pb.ProofRequirement{Type: proofType, Sha256Commitment: commit},
			ProposalNonce: nonce(), DeadlineUnix: deadline, Part: part, TotalParts: uint32(len(parts)),
			TotalAmountUnits: deal.Amount,
			Reported:         reported,
		}
		r, err := e.Vault.VerifyAndSettle(ctx, prop)
		if err != nil {
			markPartial(out)
			out.Message = fmt.Sprintf("JANUS unavailable on part %d: %v", part, err)
			return out, nil
		}
		out.Symmetry = r.GetSymmetry()
		out.Reason = r.GetReason()
		e.recordPart(out, part, r)
		if !sent(r.GetStatus()) {
			if out.AmountUnits == 0 {
				out.Status = r.GetStatus()
			} else {
				markPartial(out)
			}
			out.Message = fmt.Sprintf("part %d/%d: %s", part, len(parts), r.GetMessage())
			if !attempted(r.GetStatus()) {
				return out, nil
			}
		} else {
			out.Status = r.GetStatus()
		}

		body, err := e.Client.Fetch(ctx, deal.Seller.URL, asset, imper.PaymentPayload{
			X402Version: imper.Version, Scheme: imper.SchemeExact, Network: deal.Requirement.Network,
			TxHash: r.GetTxHash(), IntentID: decreeHex, Part: part, TotalParts: uint32(len(parts)),
			Amount: strconv.FormatUint(amt, 10),
		}, e.Cfg.Mush.MaxBytes)
		if err != nil {
			out.Message = fmt.Sprintf("part %d: seller did not deliver: %v", part, err)
			if int(part) < len(parts) {
				markPartial(out)
				out.Message += "; remaining payment withheld"
			}
			return out, nil
		}
		if delivered == nil {
			if err := directives.VerifyProof(body, commitHex); err != nil {
				out.Message = err.Error()
				if int(part) < len(parts) {
					markPartial(out)
					out.Message += "; remaining payment withheld"
				}
				return out, nil
			}
			delivered = body
		}
	}

	clean, err := mush.Clean(delivered, e.Cfg.Mush)
	if err != nil {
		out.Message = "paid, but Mush filter rejected data: " + err.Error()
		return out, nil
	}
	out.Data = clean
	out.Message = "delivered"
	return out, nil
}
