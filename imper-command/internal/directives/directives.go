// Package directives implements the four HERMES Diplomatic Rules, all driven by config.
//
//  1. Price Ceiling   – state our max; any offer above it ends the connection.
//  2. Quality Floor   – no payment for promises: require a sha256 commitment, and (two_part) pay a
//     small first part, verify the delivered data against the commitment, then pay the rest.
//  3. Privacy Mandate – never reveal identity, keys, or wallet; refuse sellers who ask.
//  4. Latency Timeout – enforced by the router with config.HandshakeTimeout() (default 500 ms).
package directives

import (
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"math/big"
	"regexp"
	"strings"

	imper "github.com/kyronaextra/sovereign-nexus/imper-command/internal"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/config"
)

var (
	ErrAboveCeiling  = errors.New("directive 1: offer above price ceiling; connection terminated")
	ErrNoProof       = errors.New("directive 2: seller offers no sha256 commitment; no payment for promises")
	ErrNoTwoPart     = errors.New("directive 2: seller does not accept two-part payment")
	ErrProofMismatch = errors.New("directive 2: delivered data does not match the sha256 commitment")
)

// PrivacyError carries the Ghost Requirement line HERMES answers with.
type PrivacyError struct {
	Field string
	Line  string
}

func (e *PrivacyError) Error() string {
	return fmt.Sprintf("directive 3: seller asked for %q. %s", e.Field, e.Line)
}

// --- Directive 1 ---

func CheckPriceCeiling(cfg config.Config, offer uint64, maxPrice uint64) error {
	if offer == 0 {
		return fmt.Errorf("directive 1: zero-price offer is invalid")
	}
	if offer > maxPrice {
		return fmt.Errorf("%w (offer %d > max %d)", ErrAboveCeiling, offer, maxPrice)
	}
	return nil
}

// --- Directive 2 ---

func CheckQualityTerms(cfg config.Config, req imper.PaymentRequirement) error {
	c := req.Extra.SHA256
	if len(c) != 64 {
		return ErrNoProof
	}
	if _, err := hex.DecodeString(c); err != nil {
		return ErrNoProof
	}
	if cfg.Directives.QualityFloor.Mode == "two_part" && !req.Extra.TwoPart {
		return ErrNoTwoPart
	}
	return nil
}

// PlanParts splits the price into payments per the Quality Floor mode.
func PlanParts(cfg config.Config, amount uint64) []uint64 {
	if cfg.Directives.QualityFloor.Mode != "two_part" || amount < 2 {
		return []uint64{amount}
	}
	// big.Int: amount * bps overflows uint64 at 18-dec sizes (1e18 * 1000).
	var a, b, tenk, firstBI big.Int
	a.SetUint64(amount)
	b.SetUint64(uint64(cfg.Directives.QualityFloor.FirstPartBps))
	tenk.SetUint64(10000)
	firstBI.Mul(&a, &b)
	firstBI.Div(&firstBI, &tenk)
	if firstBI.Sign() == 0 {
		firstBI.SetUint64(1)
	}
	first := firstBI.Uint64()
	return []uint64{first, amount - first}
}

func SHA256Hex(b []byte) string {
	s := sha256.Sum256(b)
	return hex.EncodeToString(s[:])
}

func VerifyProof(data []byte, commitment string) error {
	if !strings.EqualFold(SHA256Hex(data), commitment) {
		return ErrProofMismatch
	}
	return nil
}

// --- Directive 3 ---

func norm(s string) string {
	s = strings.ToLower(strings.TrimSpace(s))
	return strings.NewReplacer(" ", "_", "-", "_").Replace(s)
}

// CheckPrivacy refuses any 402 that asks for identity, keys, or wallet details.
func CheckPrivacy(cfg config.Config, pr *imper.PaymentRequired) error {
	line := cfg.Directives.Privacy.Line
	fields := cfg.Directives.Privacy.RefuseFields
	for _, r := range pr.Requires {
		nr := norm(r)
		for _, f := range fields {
			if nr == norm(f) || strings.Contains(nr, norm(f)) {
				return &PrivacyError{Field: r, Line: line}
			}
		}
	}
	texts := []string{pr.Error}
	for _, a := range pr.Accepts {
		texts = append(texts, a.Extra.Description)
	}
	for _, t := range texts {
		if t == "" {
			continue
		}
		for _, f := range fields {
			pat := strings.ReplaceAll(regexp.QuoteMeta(norm(f)), "_", "[ _-]?")
			if regexp.MustCompile(`(?i)\b` + pat + `\b`).MatchString(t) {
				return &PrivacyError{Field: f, Line: line}
			}
		}
	}
	return nil
}
