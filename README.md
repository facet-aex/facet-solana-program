# FACET Solana Program (`facet_actor`)

**Federated Agent Capability Exchange & Trust on Solana** — the unified Anchor `1.2.2` on-chain registry, gasless x402 USDC upfront escrow, and `emit_cpi!` receipt program for Container Actors.

This repository is the **public on-chain & client SDK package** for FACET Solana:

- `programs/facet_actor/` — Single unified Anchor `1.2.2` Rust program (7 instructions, `init-if-needed`, `event-cpi`)
- `clients/js/` — Codama-generated `@solana/kit` TypeScript client (`@facet-aex/solana-program-client`) + Ed25519 attestation/proof helpers
- `tests/rust/` — Standalone LiteSVM `0.18.5` unit, security, and precompile test suite
- `tests/surfpool/` — End-to-end Surfpool `timeTravel` test suite using the Codama `@solana/kit` client
- `scripts/` — Codama codegen, Devnet deployment, and `ProtocolConfig` initialization scripts
- `deployments/` — Devnet Staging & Production deployment manifests (public addresses & signatures only)

## Solana Devnet Constants

| Constant | Value |
| --- | --- |
| CAIP-2 Network | `solana:EtWTRABZaYq6iMfeYKouRu166VU2xqa1` |
| Asset | Circle USDC Devnet `4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU` (`6` decimals) |
| Token Program | SPL Token `TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA` |
| Explorer (Tx) | `https://solscan.io/tx/<signature>?cluster=devnet` |
| Explorer (Account) | `https://solscan.io/account/<address>?cluster=devnet` |
| USDC Devnet Faucet | https://faucet.circle.com/ |

## Architecture Flow

```mermaid
flowchart TD
    subgraph Publish["1. Dual-Attested Actor Publishing"]
        P["Provider (Creator)"] -->|"Build .facet/actor.json + Dockerfile"| R["FACET Registrar"]
        R -->|"Ed25519 sign FACET_SOL_REG_V1 (288B)"| P
        P -->|"Ed25519SigVerify + register_actor_version"| FA1["facet_actor Program"]
        FA1 -->|"init_if_needed creator_usdc_ata + ActorAccount + ActorVersionAccount"| REG["On-Chain Registry"]
        FA1 -->|"emit_cpi! ActorVersionRegistered"| EV1["0-Rent Receipt Log"]
    end

    subgraph Escrow["2. Gasless x402 Upfront Escrow"]
        B["Buyer (0 SOL required)"] -->|"Co-sign SPL transfer_checked"| OP["Settlement Operator (fee_payer)"]
        OP -->|"deposit_escrow (open_slot window)"| FA2["facet_actor Program"]
        FA2 -->|"Validate active ActorVersionAccount + pricing"| REG
        FA2 -->|"Lock max_amount USDC"| V["EscrowVault PDA"]
        FA2 -->|"emit_cpi! TaskEscrowDeposited"| EV2["0-Rent Receipt Log"]
    end

    subgraph Settle["3. Verified Settlement or Permissionless Refund"]
        EX["Isolated Actor Executor"] -->|"Execute container & sign FACET_SOL_USAGE_V1 (258B)"| OP
        OP -->|"Ed25519SigVerify + settle_escrow"| FA3["facet_actor Program"]
        FA3 -->|"Pay creator + fee + dust sweep to treasury"| V
        FA3 -->|"Refund delta to payer ATA (or sweep if closed/frozen)"| V
        FA3 -->|"Close TaskEscrow & EscrowVault (100% rent to rent_recipient)"| OP
        FA3 -->|"emit_cpi! RunReceiptLogged"| EV3["0-Rent Receipt Log"]
        ANY["Anyone (after expires_at)"] -.->|"refund_escrow (permissionless post-expiry)"| FA3
    end
```

## Program Instructions

| Instruction | Authority | Purpose |
| --- | --- | --- |
| `initialize_config` | `admin` | Creates singleton `ProtocolConfig` PDA with signer keys, USDC mint, fee bps (≤ 2000), timeout bounds (`60..86400s`), and `open_slot_window`. |
| `update_config` | `admin` | Updates signer keys, fee bps, timeout bounds, `open_slot_window`, or `paused` flag. |
| `register_actor_version` | `creator` + `registrar` (Ed25519) | Auto-creates `creator_usdc_ata` (`init_if_needed`), creates/updates Tier-1 `ActorAccount`, creates immutable Tier-2 `ActorVersionAccount`, and emits `ActorVersionRegistered`. |
| `deactivate_actor_version` | `creator` or `admin` | Marks an `ActorVersionAccount` inactive so no new escrows can be opened against it. |
| `deposit_escrow` | `fee_payer` (`settlement_operator`) + `payer` (0 SOL) | Validates `open_slot` freshness, checks active Registry pricing, locks `max_amount` USDC into `EscrowVault`, creates `TaskEscrow`, and emits `TaskEscrowDeposited`. |
| `settle_escrow` | `settlement_operator` or `creator_pay_to` + `runner_signer` (Ed25519) | Verifies `FACET_SOL_USAGE_V1` proof, pays creator/treasury, sweeps unsolicited vault dust, refunds payer (with closed/frozen ATA anti-DoS sweep), closes both PDAs for 100% rent reclamation, and emits `RunReceiptLogged`. |
| `refund_escrow` | `settlement_operator` (anytime) or **anyone** (`now >= expires_at`) | Refunds full `EscrowVault` balance to `payer_usdc_ata`, closes both PDAs to `rent_recipient`, and emits `TaskEscrowRefunded`. |

## Account & PDA Layout (Exact `memcmp` Offsets)

All accounts use Anchor `#[derive(InitSpace)]` and dynamic `Rent` calculation (zero hardcoded lamport values).

### PDA Seeds

| Account | Seeds | Size (bytes) | Notes |
| --- | --- | --- | --- |
| `ProtocolConfig` | `["config"]` | `236` | Singleton config PDA (`8 + 228`). |
| `ActorAccount` | `["actor", actor_key]` | `118` | Tier-1 logical Actor identity (`8 + 110`). |
| `ActorVersionAccount` | `["actor_version", version_key]` | `382` | Tier-2 immutable Actor version (`8 + 374`, `schema_uri` `#[max_len(160)]`). |
| `TaskEscrow` | `["escrow", run_key, open_slot.to_le_bytes()]` | `245` | Per-run escrow state (`8 + 237`), closed on settle/refund. |
| `EscrowVault` | `["vault", run_key, open_slot.to_le_bytes()]` | SPL Token Account | Token account holding locked USDC, authority = `TaskEscrow`, closed on settle/refund. |
| Event Authority | `["__event_authority"]` | PDA | Anchor `event-cpi` signer for 0-rent receipts. |

### `ActorAccount` Offsets

| Byte Offset | Field | Type | Size |
| --- | --- | --- | --- |
| `0..8` | Anchor discriminator | `[u8; 8]` | 8 |
| `8..40` | `actor_key` | `[u8; 32]` | 32 |
| `40..72` | `creator` | `Pubkey` | 32 |
| `72..104` | `latest_version_key` | `[u8; 32]` | 32 |
| `104..108` | `version_count` | `u32` | 4 |
| `108` | `status` | `u8` | 1 |
| `109..117` | `created_at` | `i64` | 8 |
| `117` | `bump` | `u8` | 1 |

### `ActorVersionAccount` Offsets

| Byte Offset | Field | Type | Size |
| --- | --- | --- | --- |
| `0..8` | Anchor discriminator | `[u8; 8]` | 8 |
| `8..40` | `version_key` | `[u8; 32]` | 32 |
| `40..72` | `actor_pda` | `Pubkey` | 32 |
| `72..104` | `creator_pay_to` | `Pubkey` | 32 |
| `104..136` | `image_digest` | `[u8; 32]` | 32 |
| `136..156` | `commit_sha` | `[u8; 20]` | 20 |
| `156..188` | `manifest_hash` | `[u8; 32]` | 32 |
| `188` | `pricing_flags` | `u8` | 1 |
| `189..197` | `pay_per_run_atomic` | `u64` | 8 |
| `197..205` | `pay_per_result_atomic` | `u64` | 8 |
| `205..207` | `max_items_cap` | `u16` | 2 |
| `207` | `egress_mode` | `u8` | 1 |
| `208` | `active` | `bool` | 1 |
| `209..217` | `registered_at` | `i64` | 8 |
| `217` | `bump` | `u8` | 1 |
| `218..382` | `schema_uri` | `String` (`#[max_len(160)]`) | 4 + 160 |

### `TaskEscrow` Offsets

| Byte Offset | Field | Type | Size |
| --- | --- | --- | --- |
| `0..8` | Anchor discriminator | `[u8; 8]` | 8 |
| `8..40` | `run_key` | `[u8; 32]` | 32 |
| `40..72` | `version_key` | `[u8; 32]` | 32 |
| `72..104` | `actor_version_pda` | `Pubkey` | 32 |
| `104..136` | `payer` | `Pubkey` | 32 |
| `136..168` | `creator_pay_to` | `Pubkey` | 32 |
| `168..200` | `rent_recipient` | `Pubkey` | 32 |
| `200` | `pricing_model` | `u8` | 1 |
| `201..209` | `unit_price_atomic` | `u64` | 8 |
| `209..217` | `max_amount` | `u64` | 8 |
| `217..219` | `max_items_cap` | `u16` | 2 |
| `219..227` | `open_slot` | `u64` | 8 |
| `227..235` | `deposited_at` | `i64` | 8 |
| `235..243` | `expires_at` | `i64` | 8 |
| `243` | `bump` | `u8` | 1 |
| `244` | `vault_bump` | `u8` | 1 |

## Security Invariants

| Invariant | Enforcement Mechanism |
| --- | --- |
| **Closed-ATA / Frozen-ATA Anti-DoS** | In `settle_escrow`, `payer_usdc_ata` is validated as the canonical ATA address (`UncheckedAccount`). If it is closed, uninitialized, wrong-owner, or frozen, the refund is swept to `treasury_usdc_ata` with `refund_swept = true` so settlement and PDA closure can never be griefed. |
| **Unsolicited Vault Dust Sweep** | `settle_escrow` computes `surplus = escrow_vault.amount.saturating_sub(task_escrow.max_amount)` and routes any extra USDC transferred directly into `escrow_vault` to `treasury_usdc_ata` before calling `close_account`, preventing non-zero vault balance lockups. |
| **`open_slot` Anti-Revival & Replay Protection** | `TaskEscrow` and `EscrowVault` PDAs include `open_slot.to_le_bytes()` in their seeds. `deposit_escrow` enforces `0 <= clock.slot - open_slot <= config.open_slot_window`, and `FACET_SOL_USAGE_V1` binds `program_id`, `escrow_pda`, `run_key`, `version_key`, `payer`, and `deposited_at`. |
| **Registry-Enforced Escrow (0 CPI)** | `deposit_escrow` verifies `actor_version` directly via PDA seeds and `actor_version.active` with zero cross-program CPIs, locking `creator_pay_to`, `unit_price_atomic`, and `max_items_cap` from the immutable Registry record. |
| **Ed25519 Precompile Offset Hardening** | `ed25519.rs` strictly inspects the Solana `Instructions` sysvar for a canonical single-signature `Ed25519SigVerify` instruction (`num_signatures == 1`, zero account metas, all instruction indices `u16::MAX` inline) matching exact domain-separated payloads: `FACET_SOL_REG_V1` (`288` bytes) and `FACET_SOL_USAGE_V1` (`258` bytes). |
| **SIMD-0437 Dynamic Zero-Rent Reclamation** | All accounts use `#[derive(InitSpace)]` and Anchor's dynamic `Rent` sysvar (no hardcoded lamport constants). Receipts emit via `emit_cpi!` (0 SOL rent). Both `TaskEscrow` and `EscrowVault` close on settle/refund, returning 100% of rent to `rent_recipient`. |
| **Duplicate-Mutable-ATA Self-Run Safety** | `creator_usdc_ata`, `treasury_usdc_ata`, and `payer_usdc_ata` carry `#[account(mut, dup)]` in `settle_escrow`, allowing a provider to run their own Actor or test with a shared treasury ATA without Anchor account-aliasing errors. |
| **`register_actor_version` Tx Size Note** | Because `register_actor_version` pairs an inline `Ed25519SigVerify` instruction (`~400B`) with the registration instruction and `schema_uri` (up to `160B`), full payloads can approach the legacy/v0 `1232`-byte transaction limit. For maximum headroom on Devnet/Mainnet clients, prefer Transaction v1 (SIMD-0385) where supported or keep `schema_uri` concise. |

## Devnet Deployments

Staging and Production use **separate Devnet Anchor program deployments** and **separate signer keypairs**.

| Environment | Status | Manifest | Program ID | Solscan Devnet |
| --- | --- | --- | --- | --- |
| **Staging** | `initialized` | [`deployments/devnet-staging.json`](deployments/devnet-staging.json) | `GQKDf2XbU5yLGz31Eweqr9imDdgkKfkpR6L3NzZU3K3P` | [Program](https://solscan.io/account/GQKDf2XbU5yLGz31Eweqr9imDdgkKfkpR6L3NzZU3K3P?cluster=devnet) · [Config PDA](https://solscan.io/account/W1mYsHjdt6NN6Gtfj5iCRmk7hpwevM6xbt2gB2R6TEy?cluster=devnet) · [Init Tx](https://solscan.io/tx/4MNddkBTMDVx3BAiEkC1ryok21NiDsTqNzQgBDwdksdYqthUZTqaXW8bTnZjfJmBftbsPXfqZ4D4J7NEd6ig56VJ?cluster=devnet) |
| **Production** | `pending_deploy` | [`deployments/devnet-production.json`](deployments/devnet-production.json) | *TBD (deploy pending)* | `https://solscan.io/account/<programId>?cluster=devnet` |

### Deploying & Initializing (Maintainers)

Both scripts require a dedicated Devnet RPC via `FACET_SOLANA_RPC_URL` (public `api.devnet.solana.com` is refused) and separate keypairs per environment (never commit keypairs):

```bash
export FACET_SOLANA_RPC_URL="https://devnet.helius-rpc.com/?api-key=YOUR_KEY"

# 1. Deploy program & publish on-chain IDL (staging)
FACET_DEPLOYER_KEYPAIR_STAGING=/path/to/staging-deployer.json \
FACET_PROGRAM_KEYPAIR_STAGING=/path/to/staging-program.json \
npm run deploy:devnet -- --env staging

# 2. Initialize ProtocolConfig PDA via Codama @solana/kit client
npm run build:client
FACET_ADMIN_KEYPAIR_STAGING=/path/to/staging-deployer.json \
FACET_REGISTRAR_PUBKEY_STAGING=<PUBKEY> \
FACET_SETTLEMENT_OPERATOR_PUBKEY_STAGING=<PUBKEY> \
FACET_RUNNER_SIGNER_PUBKEY_STAGING=<PUBKEY> \
FACET_TREASURY_PUBKEY_STAGING=<PUBKEY> \
npm run init:config -- --env staging
```

Repeat with `--env production` and `*_PRODUCTION` variables for Production.

## Local Reproduction Commands

Prerequisites: Rust (`rustfmt` + `clippy`), Solana CLI `4.1.2`, Anchor CLI `1.2.2` (via `avm`), and Node.js `22+`.

```bash
# Install JS workspace dependencies
npm ci

# 1. Formatting
cargo fmt --all -- --check

# 2. Clippy (strict)
cargo clippy --all-targets -- -D warnings

# 3. Anchor SBF build + IDL
NO_DNA=1 anchor build

# 4. LiteSVM Rust test suite
cargo test --manifest-path tests/rust/Cargo.toml

# 5. Regenerate Codama @solana/kit client & verify freshness
node scripts/generate-client.mjs && git diff --exit-code clients/js/src/generated

# 6. Build TypeScript client & run Surfpool E2E (includes timeTravel expiry refund)
npm run build:client && npm run test:surfpool
```

## License

MIT
