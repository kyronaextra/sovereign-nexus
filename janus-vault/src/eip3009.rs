//! EIP-3009 / EIP-712 domain helpers for allowlisted tokens.
//!
//! JANUS still settles with a payer-signed ERC-20 `transfer` (see [`crate::settlement`]). This
//! module does not change that path. It exists so that any EIP-3009 `transferWithAuthorization`
//! digest is hashed under the **per-token** EIP-712 domain taken from the allowlist:
//!
//! * Circle USDC: name `"USD Coin"`, version `"2"` (the contract's `version()` / domain).
//! * x402JANA:    name `"x402JANA"`, version `"1"` (the contract's `eip712Domain()`).
//! * Official WETH is **not** EIP-3009: [`Eip712Domain::for_token`] refuses it. Any future
//!   x402-exact 3009 path must fail closed for a non-3009 token rather than reuse another domain.
//!
//! Using USDC's domain for x402JANA (or the other way around) would produce a digest the token
//! would reject. Nothing here is a credential; the domains are public on-chain values.

use alloy::primitives::{keccak256, Address, B256, U256};

use crate::config::TokenSpec;

/// `keccak256("EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)")`
pub fn eip712_domain_typehash() -> B256 {
    keccak256(b"EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)")
}

/// `keccak256("TransferWithAuthorization(address from,address to,uint256 value,uint256 validAfter,uint256 validBefore,bytes32 nonce)")`
/// Same value as on Circle's FiatToken and on x402JANA.
pub fn transfer_with_authorization_typehash() -> B256 {
    keccak256(b"TransferWithAuthorization(address from,address to,uint256 value,uint256 validAfter,uint256 validBefore,bytes32 nonce)")
}

/// The EIP-712 domain of one allowlisted token (`verifyingContract` is the token itself).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Eip712Domain {
    pub name: String,
    pub version: String,
    pub chain_id: u64,
    pub verifying_contract: Address,
}

impl Eip712Domain {
    /// The domain of an allowlisted token. Name and version come from the allowlist entry
    /// (filled in for the built-in tokens; required for any other).
    /// Build the token's EIP-712 domain. Refuses a token that is not marked EIP-3009 (e.g. WETH)
    /// so a USDC/x402JANA domain cannot be applied silently. JANUS settlement itself is a
    /// payer-signed ERC-20 `transfer` and does not require 3009; this helper is only for a future
    /// or optional 3009 path, which must fail closed for WETH.
    pub fn for_token(spec: &TokenSpec) -> Result<Self, &'static str> {
        if !spec.eip3009 {
            return Err("token does not support EIP-3009; JANUS settles this token with a payer-signed ERC-20 transfer");
        }
        if spec.eip712_name.is_empty() || spec.eip712_version.is_empty() {
            return Err("EIP-3009 token is missing its EIP-712 domain");
        }
        Ok(Self { name: spec.eip712_name.clone(), version: spec.eip712_version.clone(), chain_id: spec.chain_id, verifying_contract: spec.address })
    }

    /// EIP-712 `DOMAIN_SEPARATOR`: `keccak256(abi.encode(typehash, keccak256(name), keccak256(version), chainId, verifyingContract))`.
    pub fn separator(&self) -> B256 {
        let mut buf = [0u8; 32 * 5];
        buf[0..32].copy_from_slice(eip712_domain_typehash().as_slice());
        buf[32..64].copy_from_slice(keccak256(self.name.as_bytes()).as_slice());
        buf[64..96].copy_from_slice(keccak256(self.version.as_bytes()).as_slice());
        buf[96..128].copy_from_slice(&U256::from(self.chain_id).to_be_bytes::<32>());
        buf[128 + 12..160].copy_from_slice(self.verifying_contract.as_slice());
        keccak256(buf)
    }
}

/// One EIP-3009 `TransferWithAuthorization` message (the values the payer would sign).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferWithAuthorization {
    pub from: Address,
    pub to: Address,
    pub value: U256,
    pub valid_after: U256,
    pub valid_before: U256,
    pub nonce: B256,
}

impl TransferWithAuthorization {
    /// `keccak256(abi.encode(TYPEHASH, from, to, value, validAfter, validBefore, nonce))`.
    pub fn struct_hash(&self) -> B256 {
        let mut buf = [0u8; 32 * 7];
        buf[0..32].copy_from_slice(transfer_with_authorization_typehash().as_slice());
        buf[32 + 12..64].copy_from_slice(self.from.as_slice());
        buf[64 + 12..96].copy_from_slice(self.to.as_slice());
        buf[96..128].copy_from_slice(&self.value.to_be_bytes::<32>());
        buf[128..160].copy_from_slice(&self.valid_after.to_be_bytes::<32>());
        buf[160..192].copy_from_slice(&self.valid_before.to_be_bytes::<32>());
        buf[192..224].copy_from_slice(self.nonce.as_slice());
        keccak256(buf)
    }

    /// EIP-712 digest to sign: `keccak256("\x19\x01" ‖ domainSeparator ‖ structHash)`.
    /// The domain MUST be the token's (`Eip712Domain::for_token`); a USDC domain on an x402JANA
    /// authorization would not verify, and vice versa.
    pub fn digest(&self, domain: &Eip712Domain) -> B256 {
        let mut buf = [0u8; 2 + 32 + 32];
        buf[0] = 0x19;
        buf[1] = 0x01;
        buf[2..34].copy_from_slice(domain.separator().as_slice());
        buf[34..66].copy_from_slice(self.struct_hash().as_slice());
        keccak256(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::JanusConfig;
    use crate::symmetry::{
        USDC_ARBITRUM_SEPOLIA, USDC_EIP712_NAME, USDC_EIP712_VERSION, X402JANA_ARBITRUM_SEPOLIA, X402JANA_EIP712_NAME, X402JANA_EIP712_VERSION,
    };
    use alloy::primitives::address;

    fn specs() -> (TokenSpec, TokenSpec) {
        let c = JanusConfig::default();
        let usdc = c.allowed_token(421_614, USDC_ARBITRUM_SEPOLIA).expect("default lists USDC");
        let x402 = c.allowed_token(421_614, X402JANA_ARBITRUM_SEPOLIA).expect("default lists x402JANA");
        (usdc, x402)
    }

    #[test]
    fn default_tokens_carry_their_on_chain_domains() {
        let (usdc, x402) = specs();
        assert_eq!((usdc.eip712_name.as_str(), usdc.eip712_version.as_str()), (USDC_EIP712_NAME, USDC_EIP712_VERSION));
        assert_eq!((x402.eip712_name.as_str(), x402.eip712_version.as_str()), (X402JANA_EIP712_NAME, X402JANA_EIP712_VERSION));
        assert_ne!(usdc.eip712_name, x402.eip712_name, "the two tokens must not share a domain name");
        assert_ne!(usdc.eip712_version, x402.eip712_version, "the two tokens must not share a domain version");
    }

    #[test]
    fn domain_separators_differ_and_a_swapped_domain_does_not_match() {
        let (usdc, x402) = specs();
        let usdc_d = Eip712Domain::for_token(&usdc).expect("USDC is EIP-3009");
        let x402_d = Eip712Domain::for_token(&x402).expect("x402JANA is EIP-3009");
        assert_ne!(usdc_d.separator(), x402_d.separator());
        // The classic foot-gun: sign x402JANA under USDC's name/version, or under the token symbol
        // and version "1" as if every token were the same. Neither matches the real x402JANA domain.
        let swapped =
            Eip712Domain { name: usdc.eip712_name.clone(), version: usdc.eip712_version.clone(), chain_id: x402.chain_id, verifying_contract: x402.address };
        assert_ne!(swapped.separator(), x402_d.separator());
        let symbol_as_name = Eip712Domain { name: "USDC".into(), version: "2".into(), chain_id: usdc.chain_id, verifying_contract: usdc.address };
        assert_ne!(symbol_as_name.separator(), usdc_d.separator(), "Circle's domain name is 'USD Coin', not the symbol");
    }

    #[test]
    fn transfer_with_authorization_digest_is_bound_to_the_token_domain() {
        let (usdc, x402) = specs();
        let auth = TransferWithAuthorization {
            from: address!("00000000000000000000000000000000000000aa"),
            to: address!("00000000000000000000000000000000000000bb"),
            value: U256::from(80_000u64),
            valid_after: U256::ZERO,
            valid_before: U256::from(4_102_444_800u64),
            nonce: B256::from([0x11u8; 32]),
        };
        let usdc_digest = auth.digest(&Eip712Domain::for_token(&usdc).expect("USDC is EIP-3009"));
        let x402_digest = auth.digest(&Eip712Domain::for_token(&x402).expect("x402JANA is EIP-3009"));
        assert_ne!(usdc_digest, x402_digest, "the same authorization must not verify under the other token's domain");
        // typehash is the well-known EIP-3009 one (same on both contracts)
        assert_eq!(
            transfer_with_authorization_typehash(),
            keccak256(b"TransferWithAuthorization(address from,address to,uint256 value,uint256 validAfter,uint256 validBefore,bytes32 nonce)")
        );
    }

    #[test]
    fn for_token_refuses_weth_and_any_non_3009_token() {
        use crate::symmetry::WETH_ARBITRUM_SEPOLIA;
        let (usdc, _) = specs();
        let c = JanusConfig::default();
        let weth = c.allowed_token(421_614, WETH_ARBITRUM_SEPOLIA).expect("default lists official WETH");
        assert!(!weth.eip3009);
        let err = Eip712Domain::for_token(&weth).expect_err("WETH must not get an EIP-3009 domain");
        assert!(err.contains("does not support EIP-3009"), "{err}");
        let mut broken = usdc;
        broken.eip712_name.clear();
        assert!(Eip712Domain::for_token(&broken).is_err());
    }
}
