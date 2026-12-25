use anchor_lang::prelude::*;

#[error_code]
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
}
