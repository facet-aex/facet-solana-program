/// PDA seed prefixes.
pub const CONFIG_SEED: &[u8] = b"config";
pub const ACTOR_SEED: &[u8] = b"actor";
pub const ACTOR_VERSION_SEED: &[u8] = b"actor_version";
pub const ESCROW_SEED: &[u8] = b"escrow";
pub const VAULT_SEED: &[u8] = b"vault";

/// Domain separators for Ed25519 off-chain attestations.
pub const REG_ATTESTATION_DOMAIN: &[u8] = b"FACET_SOL_REG_V1";
pub const USAGE_PROOF_DOMAIN: &[u8] = b"FACET_SOL_USAGE_V1";

/// Protocol parameter bounds.
pub const MAX_PLATFORM_FEE_BPS: u16 = 2000;
pub const MIN_TIMEOUT_FLOOR: i64 = 60;
pub const MAX_TIMEOUT_CEIL: i64 = 86_400;
pub const MAX_ITEMS_CAP_LIMIT: u16 = 1000;
pub const MAX_SCHEMA_URI_LEN: usize = 160;
