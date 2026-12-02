package config

import (
	"fmt"
	"regexp"
	"strings"
)

// Token allowlist (IMPER side).
//
// This is a cheap PRE-FILTER: IMPER refuses a decree for a token that is not listed before it
// contacts any seller. JANUS has its own allowlist, which is the authority (it also checks code and
// decimals on chain). IMPER and JANUS are configured separately; if they disagree, the stricter
// one wins, and a token JANUS refuses can never be paid.
//
// The default is Circle USDC and the x402JANA test token on Arbitrum Sepolia (plus inert mainnet
// USDC). There is no mainnet x402JANA entry. Setting "allowed_tokens" in hermes.json REPLACES the
// default, so list both again to keep them. The rules mirror janus-vault/src/config.rs.

// Circle's USDC contracts (developers.circle.com/stablecoins/usdc-contract-addresses).
const (
	ArbitrumSepoliaChainID  = 421614
	ArbitrumOneChainID      = 42161
	USDCArbitrumSepolia     = "0x75faf114eafb1bdbe2f0316df893fd58ce46aa4d"
	USDCArbitrumOne         = "0xaf88d065e77c8cc2239327c5edb3a432268e5831"
	X402JANAArbitrumSepolia = "0x4d9b4ea6b9b2e629617dd3309fa90aac6368c6bc"
	SupportedDecimals       = 6
)

// AllowedToken is one approved token.
type AllowedToken struct {
	ChainID  uint64 `json:"chain_id"`
	Address  string `json:"address"`
	Symbol   string `json:"symbol"`
	Decimals uint8  `json:"decimals"`
}

// DefaultAllowedTokens is Circle USDC and x402JANA on Arbitrum Sepolia, plus Circle USDC on
// Arbitrum One (the latter is inert: JANUS refuses chain 42161 unless mainnet is explicitly allowed
// there). There is no mainnet x402JANA entry.
func DefaultAllowedTokens() []AllowedToken {
	return []AllowedToken{
		{ChainID: ArbitrumSepoliaChainID, Address: USDCArbitrumSepolia, Symbol: "USDC", Decimals: SupportedDecimals},
		{ChainID: ArbitrumSepoliaChainID, Address: X402JANAArbitrumSepolia, Symbol: "x402JANA", Decimals: SupportedDecimals},
		{ChainID: ArbitrumOneChainID, Address: USDCArbitrumOne, Symbol: "USDC", Decimals: SupportedDecimals},
	}
}

var (
	addrRe   = regexp.MustCompile(`^0x[0-9a-fA-F]{40}$`)
	symbolRe = regexp.MustCompile(`^[A-Za-z0-9._-]{1,32}$`)
)

func isCircle(chainID uint64, addr string) bool {
	a := strings.ToLower(addr)
	return (chainID == ArbitrumSepoliaChainID && a == USDCArbitrumSepolia) || (chainID == ArbitrumOneChainID && a == USDCArbitrumOne)
}

// TokenAllowed reports whether (chain id, token address) is on the allowlist. Address comparison is
// case-insensitive; the symbol is never consulted.
func (c Config) TokenAllowed(chainID uint64, address string) bool {
	a := strings.ToLower(strings.TrimSpace(address))
	for _, t := range c.AllowedTokens {
		if t.ChainID == chainID && strings.ToLower(t.Address) == a {
			return true
		}
	}
	return false
}

func (c Config) validateTokens() error {
	if len(c.AllowedTokens) == 0 {
		return fmt.Errorf("allowed_tokens must not be empty (an empty allowlist would refuse every payment)")
	}
	seenAddr := map[string]bool{}
	seenSym := map[string]bool{}
	for _, t := range c.AllowedTokens {
		if t.ChainID != ArbitrumSepoliaChainID && t.ChainID != ArbitrumOneChainID {
			return fmt.Errorf("allowed_tokens: %s is on chain %d; only Arbitrum is supported", t.Symbol, t.ChainID)
		}
		if !addrRe.MatchString(t.Address) {
			return fmt.Errorf("allowed_tokens: bad address %q", t.Address)
		}
		if strings.EqualFold(t.Address, "0x0000000000000000000000000000000000000000") {
			return fmt.Errorf("allowed_tokens: %s has the zero address", t.Symbol)
		}
		if !symbolRe.MatchString(t.Symbol) {
			return fmt.Errorf("allowed_tokens: bad symbol %q (1-32 chars of A-Z a-z 0-9 . _ -)", t.Symbol)
		}
		if t.Decimals != SupportedDecimals {
			return fmt.Errorf("allowed_tokens: %s has decimals = %d; only %d-decimal tokens are supported", t.Symbol, t.Decimals, SupportedDecimals)
		}
		// "USDC" is reserved for Circle's contract, and Circle's contract keeps that name.
		if strings.EqualFold(t.Symbol, "USDC") != isCircle(t.ChainID, t.Address) {
			return fmt.Errorf("allowed_tokens: symbol USDC is reserved for Circle's USDC contract (%s at %s)", t.Symbol, t.Address)
		}
		ka := fmt.Sprintf("%d/%s", t.ChainID, strings.ToLower(t.Address))
		ks := fmt.Sprintf("%d/%s", t.ChainID, strings.ToLower(t.Symbol))
		if seenAddr[ka] {
			return fmt.Errorf("allowed_tokens: %s is listed twice for chain %d", t.Address, t.ChainID)
		}
		if seenSym[ks] {
			return fmt.Errorf("allowed_tokens: symbol %s is used by two tokens on chain %d", t.Symbol, t.ChainID)
		}
		seenAddr[ka], seenSym[ks] = true, true
	}
	return nil
}
