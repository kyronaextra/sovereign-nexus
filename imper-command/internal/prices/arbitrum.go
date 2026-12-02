package prices

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"math/big"
	"net/http"
	"strings"
)

// Official Arbitrum One addresses (also listed on the token allowlist).
const (
	WETHArbitrumOne = "0x82af49447d8a07e3bd95bd0d56f35241523fbab1"
	USDCArbitrumOne = "0xaf88d065e77c8cc2239327c5edb3a432268e5831"
	// Uniswap v3 WETH/USDC 0.05% pool on Arbitrum One.
	UniswapV3WETHUSDC500 = "0xc6962004f452be9203591991d15f6b388e09e8d0"
)

const (
	selToken0 = "0x0dfe1681"
	selToken1 = "0xd21220a7"
	selSlot0  = "0x3850c7bd"
)

func (s *Service) arbitrumWETH(ctx context.Context) Quote {
	key := "arbitrum:WETH-USDC"
	return s.getOrFetch(ctx, key, SourceArbitrum, "WETH-USDC", func(ctx context.Context) (Quote, error) {
		return s.readUniswapV3WETHUSDC(ctx)
	})
}

func (s *Service) x402janaNote() Quote {
	return Quote{
		Source:     SourceX402JANA,
		Symbol:     "x402JANA",
		Instrument: "x402JANA (Arbitrum Sepolia test token)",
		FetchedAt:  s.now().UTC(),
		Live:       false,
		Stale:      false,
		Status:     StatusNoMarket,
		Detail:     "no market price: x402JANA is a test token on Arbitrum Sepolia (421614), not listed on an exchange or AMM used here",
	}
}

func (s *Service) readUniswapV3WETHUSDC(ctx context.Context) (Quote, error) {
	token0, err := s.ethCall(ctx, UniswapV3WETHUSDC500, selToken0)
	if err != nil {
		return Quote{}, err
	}
	token1, err := s.ethCall(ctx, UniswapV3WETHUSDC500, selToken1)
	if err != nil {
		return Quote{}, err
	}
	slot, err := s.ethCall(ctx, UniswapV3WETHUSDC500, selSlot0)
	if err != nil {
		return Quote{}, err
	}
	block, _ := s.ethBlockNumber(ctx)

	t0 := decodeAddress(token0)
	t1 := decodeAddress(token1)
	sqrt, err := decodeSqrtPriceX96(slot)
	if err != nil {
		return Quote{}, err
	}

	var token0IsWETH bool
	switch {
	case t0 == WETHArbitrumOne && t1 == USDCArbitrumOne:
		token0IsWETH = true
	case t0 == USDCArbitrumOne && t1 == WETHArbitrumOne:
		token0IsWETH = false
	default:
		return Quote{}, fmt.Errorf("unexpected pool tokens")
	}

	price, err := usdcPerWETH(sqrt, token0IsWETH)
	if err != nil {
		return Quote{}, err
	}
	now := s.now().UTC()
	return Quote{
		Source:     SourceArbitrum,
		Symbol:     "WETH-USDC",
		Instrument: "Uniswap v3 WETH/USDC 0.05% pool, Arbitrum One",
		Price:      formatUSD(price),
		Currency:   "USDC",
		AsOf:       stamp(now),
		FetchedAt:  now,
		Block:      block,
		Detail:     "on-chain slot0 via public RPC; not an exchange ticker",
	}, nil
}

func usdcPerWETH(sqrtX96 *big.Int, token0IsWETH bool) (*big.Rat, error) {
	if sqrtX96 == nil || sqrtX96.Sign() <= 0 {
		return nil, fmt.Errorf("invalid sqrtPriceX96")
	}
	// raw token1 per token0 = (sqrtPriceX96)^2 / 2^192
	num := new(big.Int).Mul(sqrtX96, sqrtX96)
	den := new(big.Int).Lsh(big.NewInt(1), 192)
	raw := new(big.Rat).SetFrac(num, den)
	// 10^(18-6) = 10^12 adjusts WETH(18) vs USDC(6).
	scale := new(big.Int).Exp(big.NewInt(10), big.NewInt(12), nil)
	scaleRat := new(big.Rat).SetInt(scale)
	if token0IsWETH {
		return raw.Mul(raw, scaleRat), nil
	}
	// token0 = USDC, token1 = WETH: raw is WETH per USDC in human units after / 10^12.
	if raw.Sign() == 0 {
		return nil, fmt.Errorf("zero price")
	}
	return new(big.Rat).Quo(scaleRat, raw), nil
}

func formatUSD(r *big.Rat) string {
	if r == nil {
		return ""
	}
	s := r.FloatString(6)
	// Keep at least 2 decimal places, trim extra trailing zeros.
	if i := strings.IndexByte(s, '.'); i >= 0 {
		whole, frac := s[:i], s[i+1:]
		for len(frac) > 2 && frac[len(frac)-1] == '0' {
			frac = frac[:len(frac)-1]
		}
		return whole + "." + frac
	}
	return s + ".00"
}

func decodeAddress(hexData string) string {
	h := strings.TrimPrefix(strings.ToLower(hexData), "0x")
	if len(h) < 40 {
		return ""
	}
	return "0x" + h[len(h)-40:]
}

func decodeSqrtPriceX96(hexData string) (*big.Int, error) {
	h := strings.TrimPrefix(hexData, "0x")
	if len(h) < 64 {
		return nil, fmt.Errorf("short slot0 result")
	}
	n := new(big.Int)
	if _, ok := n.SetString(h[:64], 16); !ok {
		return nil, fmt.Errorf("bad slot0 word")
	}
	return n, nil
}

type rpcRequest struct {
	JSONRPC string        `json:"jsonrpc"`
	ID      int           `json:"id"`
	Method  string        `json:"method"`
	Params  []interface{} `json:"params"`
}

type rpcResponse struct {
	Result string `json:"result"`
	Error  *struct {
		Message string `json:"message"`
	} `json:"error"`
}

func (s *Service) ethCall(ctx context.Context, to, data string) (string, error) {
	params := []interface{}{map[string]string{"to": to, "data": data}, "latest"}
	return s.rpc(ctx, "eth_call", params)
}

func (s *Service) ethBlockNumber(ctx context.Context) (string, error) {
	hex, err := s.rpc(ctx, "eth_blockNumber", []interface{}{})
	if err != nil {
		return "", err
	}
	n := new(big.Int)
	if _, ok := n.SetString(strings.TrimPrefix(hex, "0x"), 16); ok {
		return n.String(), nil
	}
	return hex, nil
}

func (s *Service) rpc(ctx context.Context, method string, params []interface{}) (string, error) {
	payload, err := json.Marshal(rpcRequest{JSONRPC: "2.0", ID: 1, Method: method, Params: params})
	if err != nil {
		return "", err
	}
	req, err := httpNewRequest(ctx, s.cfg.ArbRPC, payload)
	if err != nil {
		return "", err
	}
	resp, err := s.client.Do(req)
	if err != nil {
		return "", err
	}
	defer resp.Body.Close()
	var out rpcResponse
	if err := json.NewDecoder(resp.Body).Decode(&out); err != nil {
		return "", fmt.Errorf("rpc decode: %w", err)
	}
	if out.Error != nil && out.Error.Message != "" {
		return "", fmt.Errorf("rpc: %s", out.Error.Message)
	}
	if out.Result == "" {
		return "", fmt.Errorf("rpc empty result")
	}
	return out.Result, nil
}

func httpNewRequest(ctx context.Context, rpcURL string, payload []byte) (*http.Request, error) {
	req, err := http.NewRequestWithContext(ctx, "POST", rpcURL, bytes.NewReader(payload))
	if err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("User-Agent", UserAgent)
	return req, nil
}
