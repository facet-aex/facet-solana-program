import {
  address,
  getAddressEncoder,
  getBase58Encoder,
  getProgramDerivedAddress,
  type Address,
  type Instruction,
} from "@solana/kit";
import {
  RUN_RECEIPT_LOGGED_EVENT_DISCRIMINATOR,
  getRunReceiptLoggedEventDecoder,
  type RunReceiptLoggedEvent,
} from "./generated/events/runReceiptLogged.js";

export const ED25519_PROGRAM_ADDRESS: Address = address(
  "Ed25519SigVerify111111111111111111111111111"
);

export const REG_ATTESTATION_LEN = 288;
export const USAGE_PROOF_LEN = 258;

const CONFIG_SEED = new TextEncoder().encode("config");
const ACTOR_SEED = new TextEncoder().encode("actor");
const ACTOR_VERSION_SEED = new TextEncoder().encode("actor_version");
const ESCROW_SEED = new TextEncoder().encode("escrow");
const VAULT_SEED = new TextEncoder().encode("vault");
const EVENT_AUTHORITY_SEED = new TextEncoder().encode("__event_authority");

const REG_ATTESTATION_DOMAIN = new TextEncoder().encode("FACET_SOL_REG_V1");
const USAGE_PROOF_DOMAIN = new TextEncoder().encode("FACET_SOL_USAGE_V1");

const ANCHOR_EVENT_CPI_TAG = new Uint8Array([0xe4, 0x45, 0xa5, 0x2e, 0x51, 0xcb, 0x9a, 0x1d]);

const addressEncoder = getAddressEncoder();
const base58Encoder = getBase58Encoder();

function toAddressBytes(addr: Address): Uint8Array {
  return new Uint8Array(addressEncoder.encode(addr));
}

function assertLength(bytes: Uint8Array, expected: number, label: string): void {
  if (bytes.length !== expected) {
    throw new Error(`Expected ${label} to be ${expected} bytes, got ${bytes.length}`);
  }
}

function u64ToLeBytes(value: bigint | number): Uint8Array {
  const buf = new Uint8Array(8);
  new DataView(buf.buffer).setBigUint64(0, BigInt(value), true);
  return buf;
}

function bytesEqual(a: ArrayLike<number>, b: ArrayLike<number>, offset = 0): boolean {
  if (a.length < offset + b.length) return false;
  for (let i = 0; i < b.length; i++) {
    if (a[offset + i] !== b[i]) return false;
  }
  return true;
}

export async function deriveConfigPda(programId: Address): Promise<Address> {
  const [pda] = await getProgramDerivedAddress({
    programAddress: programId,
    seeds: [CONFIG_SEED],
  });
  return pda;
}

export async function deriveActorPda(programId: Address, actorKey: Uint8Array): Promise<Address> {
  assertLength(actorKey, 32, "actorKey");
  const [pda] = await getProgramDerivedAddress({
    programAddress: programId,
    seeds: [ACTOR_SEED, actorKey],
  });
  return pda;
}

export async function deriveActorVersionPda(
  programId: Address,
  versionKey: Uint8Array
): Promise<Address> {
  assertLength(versionKey, 32, "versionKey");
  const [pda] = await getProgramDerivedAddress({
    programAddress: programId,
    seeds: [ACTOR_VERSION_SEED, versionKey],
  });
  return pda;
}

export async function deriveEscrowPda(
  programId: Address,
  runKey: Uint8Array,
  openSlot: bigint | number
): Promise<Address> {
  assertLength(runKey, 32, "runKey");
  const [pda] = await getProgramDerivedAddress({
    programAddress: programId,
    seeds: [ESCROW_SEED, runKey, u64ToLeBytes(openSlot)],
  });
  return pda;
}

export async function deriveVaultPda(
  programId: Address,
  runKey: Uint8Array,
  openSlot: bigint | number
): Promise<Address> {
  assertLength(runKey, 32, "runKey");
  const [pda] = await getProgramDerivedAddress({
    programAddress: programId,
    seeds: [VAULT_SEED, runKey, u64ToLeBytes(openSlot)],
  });
  return pda;
}

export async function deriveEventAuthorityPda(programId: Address): Promise<Address> {
  const [pda] = await getProgramDerivedAddress({
    programAddress: programId,
    seeds: [EVENT_AUTHORITY_SEED],
  });
  return pda;
}

export type RegistrationAttestationParams = {
  programId: Address;
  actorKey: Uint8Array;
  versionKey: Uint8Array;
  creator: Address;
  imageDigest: Uint8Array;
  commitSha: Uint8Array;
  manifestHash: Uint8Array;
  pricingFlags: number;
  payPerRunAtomic: bigint | number;
  payPerResultAtomic: bigint | number;
  maxItemsCap: number;
  egressMode: number;
  schemaUriHash: Uint8Array;
  expiresAt: bigint | number;
};

/**
 * Encodes a dual-attested registration payload (`FACET_SOL_REG_V1`, exact 288 bytes),
 * byte-for-byte identical to `programs/facet_actor/src/ed25519.rs`.
 */
export function encodeRegistrationAttestation(params: RegistrationAttestationParams): Uint8Array {
  assertLength(params.actorKey, 32, "actorKey");
  assertLength(params.versionKey, 32, "versionKey");
  assertLength(params.imageDigest, 32, "imageDigest");
  assertLength(params.commitSha, 20, "commitSha");
  assertLength(params.manifestHash, 32, "manifestHash");
  assertLength(params.schemaUriHash, 32, "schemaUriHash");

  const out = new Uint8Array(REG_ATTESTATION_LEN);
  const view = new DataView(out.buffer);
  let offset = 0;

  out.set(REG_ATTESTATION_DOMAIN, offset);
  offset += 16;
  out.set(toAddressBytes(params.programId), offset);
  offset += 32;
  out.set(params.actorKey, offset);
  offset += 32;
  out.set(params.versionKey, offset);
  offset += 32;
  out.set(toAddressBytes(params.creator), offset);
  offset += 32;
  out.set(params.imageDigest, offset);
  offset += 32;
  out.set(params.commitSha, offset);
  offset += 20;
  out.set(params.manifestHash, offset);
  offset += 32;
  view.setUint8(offset, params.pricingFlags);
  offset += 1;
  view.setBigUint64(offset, BigInt(params.payPerRunAtomic), true);
  offset += 8;
  view.setBigUint64(offset, BigInt(params.payPerResultAtomic), true);
  offset += 8;
  view.setUint16(offset, params.maxItemsCap, true);
  offset += 2;
  view.setUint8(offset, params.egressMode);
  offset += 1;
  out.set(params.schemaUriHash, offset);
  offset += 32;
  view.setBigInt64(offset, BigInt(params.expiresAt), true);
  offset += 8;

  if (offset !== REG_ATTESTATION_LEN) {
    throw new Error(`Internal encoding error: expected ${REG_ATTESTATION_LEN}, wrote ${offset}`);
  }
  return out;
}

export type UsageProofParams = {
  programId: Address;
  escrowPda: Address;
  runKey: Uint8Array;
  versionKey: Uint8Array;
  payer: Address;
  depositedAt: bigint | number;
  inputHash: Uint8Array;
  outputHash: Uint8Array;
  itemCount: bigint | number;
};

/**
 * Encodes a runner usage proof payload (`FACET_SOL_USAGE_V1`, exact 258 bytes),
 * byte-for-byte identical to `programs/facet_actor/src/ed25519.rs`.
 */
export function encodeUsageProof(params: UsageProofParams): Uint8Array {
  assertLength(params.runKey, 32, "runKey");
  assertLength(params.versionKey, 32, "versionKey");
  assertLength(params.inputHash, 32, "inputHash");
  assertLength(params.outputHash, 32, "outputHash");

  const out = new Uint8Array(USAGE_PROOF_LEN);
  const view = new DataView(out.buffer);
  let offset = 0;

  out.set(USAGE_PROOF_DOMAIN, offset);
  offset += 18;
  out.set(toAddressBytes(params.programId), offset);
  offset += 32;
  out.set(toAddressBytes(params.escrowPda), offset);
  offset += 32;
  out.set(params.runKey, offset);
  offset += 32;
  out.set(params.versionKey, offset);
  offset += 32;
  out.set(toAddressBytes(params.payer), offset);
  offset += 32;
  view.setBigInt64(offset, BigInt(params.depositedAt), true);
  offset += 8;
  out.set(params.inputHash, offset);
  offset += 32;
  out.set(params.outputHash, offset);
  offset += 32;
  view.setBigUint64(offset, BigInt(params.itemCount), true);
  offset += 8;

  if (offset !== USAGE_PROOF_LEN) {
    throw new Error(`Internal encoding error: expected ${USAGE_PROOF_LEN}, wrote ${offset}`);
  }
  return out;
}

/**
 * Builds a canonical single-signature `Ed25519SigVerify` instruction with inline
 * `u16::MAX` instruction indices and zero account metas.
 */
export function createEd25519VerifyInstruction(
  pubkeyBytes: Uint8Array,
  signatureBytes: Uint8Array,
  messageBytes: Uint8Array
): Instruction {
  assertLength(pubkeyBytes, 32, "pubkeyBytes");
  assertLength(signatureBytes, 64, "signatureBytes");
  if (messageBytes.length > 0xffff) {
    throw new Error(`Ed25519 message too large: ${messageBytes.length} bytes`);
  }

  const pkOffset = 16;
  const sigOffset = pkOffset + 32;
  const msgOffset = sigOffset + 64;
  const data = new Uint8Array(msgOffset + messageBytes.length);
  const view = new DataView(data.buffer);

  view.setUint8(0, 1); // num_signatures
  view.setUint8(1, 0); // padding
  view.setUint16(2, sigOffset, true);
  view.setUint16(4, 0xffff, true); // signature_instruction_index = inline
  view.setUint16(6, pkOffset, true);
  view.setUint16(8, 0xffff, true); // public_key_instruction_index = inline
  view.setUint16(10, msgOffset, true);
  view.setUint16(12, messageBytes.length, true);
  view.setUint16(14, 0xffff, true); // message_instruction_index = inline

  data.set(pubkeyBytes, pkOffset);
  data.set(signatureBytes, sigOffset);
  data.set(messageBytes, msgOffset);

  return {
    programAddress: ED25519_PROGRAM_ADDRESS,
    accounts: [],
    data,
  };
}

export type InnerInstructionLike = {
  programId?: string | null;
  programIdIndex?: number | null;
  data?: string | Uint8Array | null;
};

export type InnerInstructionGroupLike = {
  index?: number;
  instructions?: readonly InnerInstructionLike[] | null;
};

export type TxMetaLike = {
  innerInstructions?: readonly InnerInstructionGroupLike[] | null;
  loadedAddresses?: {
    writable?: readonly string[] | null;
    readonly?: readonly string[] | null;
  } | null;
} | null;

/**
 * Decodes the Anchor `emit_cpi!` `RunReceiptLogged` event from transaction metadata
 * inner instructions. Optionally verifies the emitting `programId` when available.
 */
export function decodeRunReceiptLoggedFromTx(
  txMeta: TxMetaLike,
  programId?: Address,
  accountKeys?: readonly string[]
): RunReceiptLoggedEvent | null {
  const groups = txMeta?.innerInstructions;
  if (!groups || groups.length === 0) return null;

  const decoder = getRunReceiptLoggedEventDecoder();
  const fullAccountKeys: readonly string[] = accountKeys
    ? [
        ...accountKeys,
        ...(txMeta?.loadedAddresses?.writable ?? []),
        ...(txMeta?.loadedAddresses?.readonly ?? []),
      ]
    : [];

  for (const group of groups) {
    const ixs = group.instructions;
    if (!ixs) continue;
    for (const ix of ixs) {
      if (programId) {
        const ixProgramId =
          ix.programId ??
          (typeof ix.programIdIndex === "number" ? fullAccountKeys[ix.programIdIndex] : undefined);
        if (ixProgramId && ixProgramId !== programId) {
          continue;
        }
      }

      if (!ix.data) continue;
      let rawBytes: Uint8Array;
      if (typeof ix.data === "string") {
        try {
          rawBytes = new Uint8Array(base58Encoder.encode(ix.data));
        } catch {
          continue;
        }
      } else {
        rawBytes = ix.data;
      }

      if (rawBytes.length < 16) continue;
      if (!bytesEqual(rawBytes, ANCHOR_EVENT_CPI_TAG, 0)) continue;
      if (!bytesEqual(rawBytes, RUN_RECEIPT_LOGGED_EVENT_DISCRIMINATOR, 8)) continue;

      return decoder.decode(rawBytes.subarray(8));
    }
  }

  return null;
}
