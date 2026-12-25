use anchor_lang::prelude::*;

#[error_code]
#[derive(PartialEq, Eq)]
pub enum FacetError {
    #[msg("Unauthorized caller for this instruction")]
    Unauthorized,
    #[msg("Public key must not be the default zero key")]
    InvalidPubkey,
    #[msg("Platform fee bps exceeds maximum allowed cap")]
    InvalidFeeBps,
    #[msg("Escrow timeout bounds are invalid")]
    InvalidTimeoutBounds,
    #[msg("Open slot window must be greater than zero")]
    InvalidOpenSlotWindow,
    #[msg("Instructions sysvar account is invalid")]
    InvalidInstructionsSysvar,
    #[msg("Missing required Ed25519 signature verification instruction")]
    MissingEd25519Instruction,
    #[msg("Ed25519 instruction format is invalid")]
    InvalidEd25519Format,
    #[msg("Ed25519 signer public key does not match expected key")]
    InvalidEd25519Signer,
    #[msg("Ed25519 signed message does not match expected payload")]
    InvalidEd25519Message,
    #[msg("Protocol is currently paused")]
    ProtocolPaused,
    #[msg("Actor is already owned by a different creator")]
    ActorOwnerMismatch,
    #[msg("Registration attestation has expired")]
    AttestationExpired,
    #[msg("Pricing flags are invalid")]
    InvalidPricingFlags,
    #[msg("Price must be greater than zero for enabled pricing models")]
    InvalidPrice,
    #[msg("Max items cap must be between 1 and 1000 when PAY_PER_RESULT is enabled")]
    InvalidMaxItemsCap,
    #[msg("Egress mode must be 0 (NONE) or 1 (PUBLIC_HTTP)")]
    InvalidEgressMode,
    #[msg("Schema URI exceeds maximum length of 160 bytes")]
    InvalidSchemaUri,
    #[msg("USDC mint does not match protocol config")]
    InvalidMint,
    #[msg("Arithmetic overflow")]
    ArithmeticOverflow,
    #[msg("Actor version is not active")]
    ActorVersionInactive,
    #[msg("Requested pricing model is not enabled for this actor version")]
    PricingModelNotEnabled,
    #[msg("Pricing model must be 0 (PAY_PER_RUN) or 1 (PAY_PER_RESULT)")]
    InvalidPricingModel,
    #[msg("Escrow open_slot is outside the allowed protocol window")]
    OpenSlotExpired,
    #[msg("Escrow timeout is outside configured min/max bounds")]
    InvalidTimeout,
    #[msg("Escrow has expired and can no longer be settled")]
    EscrowExpired,
    #[msg("Payer associated token account does not match canonical ATA")]
    InvalidPayerAta,
    #[msg("Rent recipient does not match escrow rent recipient")]
    InvalidRentRecipient,
    #[msg("Escrow has not expired yet; only settlement operator may refund early")]
    EscrowNotExpired,
}
