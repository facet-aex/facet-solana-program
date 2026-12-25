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
}
