// Package engine ties IMPER (HERMES) together: W4RomanDecree in, x402 negotiation,
// SettlementProposal(s) to JANUS, delivery + Mush data filter, Receipt out.
//
// IMPER is NOT trusted by JANUS. Everything IMPER puts in a SettlementProposal is re-checked by
// JANUS against the decree JANA registered directly, and against JANUS's own RPC reads.
package engine

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"fmt"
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
	ZK     imper.ZKRouter // Venice.ai ZK routing seam: NOT IMPLEMENTED, unused for traffic today
	Now    func() time.Time
	// Reporter optionally fills ReportedChainState (round 3; nil = report nothing).
	Reporter ChainReporter
}

func New(cfg config.Config, v Vault) *Engine {
	c := imper.NewClient()
	e := &Engine{Cfg: cfg, Vault: v, Router: negotiator.New(cfg, c), Client: c, ZK: imper.VeniceZKRouter{}, Now: time.Now}
	if cfg.RPCURLEnv != "" {
		e.Reporter = NewRPCReporter(cfg.RPCURLEnv)
	}
	return e
}

// AssetName maps the closed AssetClass enum to the x402 resource name sellers expose.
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

// HexBytes decodes "0x"-prefixed or bare hex of an exact length.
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

// moved reports a JANUS status under which value may have moved (a broadcast tx with a hash).
func moved(s pb.SettlementStatus) bool {
	return s == pb.SettlementStatus_SETTLEMENT_STATUS_CONFIRMED || s == pb.SettlementStatus_SETTLEMENT_STATUS_SUBMITTED
}

// recordPart appends a payment to the receipt. Only a part that moved value (confirmed/submitted,
// with a hash) is folded into the receipt total and becomes the receipt's tx hash, so a later
// failure cannot erase an earlier confirmed part. A REVERTED part (round 2, fix 3) keeps its hash
// in Payments, and becomes the top-level hash only when nothing else moved; it never adds to the
// amount, because nothing was transferred.
func (e *Engine) recordPart(out *pb.Receipt, part uint32, r *pb.Receipt) {
	out.Payments = append(out.Payments, &pb.Payment{
		Part: part, AmountUnits: r.GetAmountUnits(), TxHash: r.GetTxHash(), Status: r.GetStatus(),
	})
	switch {
	case r.GetTxHash() != "" && moved(r.GetStatus()):
		out.TxHash = r.GetTxHash()
		out.AmountUnits += r.GetAmountUnits()
	case r.GetTxHash() != "" && r.GetStatus() == pb.SettlementStatus_SETTLEMENT_STATUS_REVERTED && out.AmountUnits == 0:
		out.TxHash = r.GetTxHash()
	}
}

// markPartial promotes NOT_SENT to PARTIAL when at least one earlier part already confirmed.
func markPartial(out *pb.Receipt) {
	if out.AmountUnits == 0 {
		return
	}
	out.Status = pb.SettlementStatus_SETTLEMENT_STATUS_PARTIAL
}

// SubmitDecree implements the Imper gRPC service.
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
	// Pre-filter: a token that is not on the allowlist never reaches a seller. JANUS re-checks this
	// with its own list and is the authority.
	if !e.Cfg.TokenAllowed(in.GetChainId(), token) {
		out.Reason = pb.RejectionReason_TOKEN_NOT_ALLOWLISTED
		return reject("token is not on the allowlist for this chain")
	}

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

	var delivered []byte
	for i, amt := range parts {
		part := uint32(i + 1)
		prop := &pb.SettlementProposal{
			Version: 1, DecreeId: in.GetDecreeId(), MerchantAddress: merchant, AmountUnits: amt,
			ChainId: in.GetChainId(), TokenAddress: tokenB,
			Proof:         &pb.ProofRequirement{Type: proofType, Sha256Commitment: commit},
			ProposalNonce: nonce(), DeadlineUnix: deadline, Part: part, TotalParts: uint32(len(parts)),
			// JANUS re-derives the split from the whole price, so a lying IMPER cannot skip part 1.
			TotalAmountUnits: deal.Amount,
		}
		// Reported state is read fresh for EVERY part (part 1 moves the payer's nonce and balance).
		// Optional; JANUS reads the chain itself either way and rejects any disagreement.
		if e.Reporter != nil {
			prop.Reported = e.Reporter.Report(ctx, tokenB, in.GetPayerAddress())
		}
		r, err := e.Vault.VerifyAndSettle(ctx, prop)
		if err != nil {
			// JANUS unreachable mid-flight: keep whatever earlier parts already confirmed.
			markPartial(out)
			out.Message = fmt.Sprintf("JANUS unavailable on part %d: %v", part, err)
			return out, nil
		}
		out.Symmetry = r.GetSymmetry()
		out.Reason = r.GetReason()
		out.GlyphTrace = r.GetGlyphTrace() // Lumina: JANUS's trace of the last part reached (display only, passed through)
		e.recordPart(out, part, r)
		if !sent(r.GetStatus()) {
			if out.AmountUnits == 0 {
				out.Status = r.GetStatus()
			} else {
				markPartial(out)
			}
			out.Message = fmt.Sprintf("part %d/%d: %s", part, len(parts), r.GetMessage())
			return out, nil
		}
		out.Status = r.GetStatus()

		body, err := e.Client.Fetch(ctx, deal.Seller.URL, asset, imper.PaymentPayload{
			X402Version: imper.Version, Scheme: imper.SchemeExact, Network: deal.Requirement.Network,
			TxHash: r.GetTxHash(), IntentID: decreeHex, Part: part, TotalParts: uint32(len(parts)),
			Amount: strconv.FormatUint(amt, 10),
		}, e.Cfg.Mush.MaxBytes)
		if err != nil {
			out.Message = fmt.Sprintf("paid part %d but seller did not deliver: %v", part, err)
			if int(part) < len(parts) {
				markPartial(out) // later parts withheld: only part of the price moved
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
