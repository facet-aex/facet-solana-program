import { createHash } from "node:crypto";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import {
  address,
  appendTransactionMessageInstructions,
  assertIsSendableTransaction,
  assertIsTransactionWithBlockhashLifetime,
  compileTransaction,
  createClient,
  createKeyPairSignerFromBytes,
  createTransactionMessage,
  generateKeyPairSigner,
  getAddressEncoder,
  getBase64EncodedWireTransaction,
  getSignatureFromTransaction,
  partiallySignTransaction,
  partiallySignTransactionMessageWithSigners,
  pipe,
  setTransactionMessageFeePayerSigner,
  setTransactionMessageLifetimeUsingBlockhash,
  signBytes,
  signTransaction,
  type Address,
  type Instruction,
  type KeyPairSigner,
} from "@solana/kit";
import { surfpool } from "@solana/surfpool/kit";
import { getSetComputeUnitLimitInstruction } from "@solana-program/compute-budget";
import {
  findAssociatedTokenPda,
  getCreateAssociatedTokenIdempotentInstruction,
  getInitializeMintInstruction,
  TOKEN_PROGRAM_ADDRESS,
} from "@solana-program/token";

import {
  FACET_ACTOR_PROGRAM_ADDRESS,
  createEd25519VerifyInstruction,
  decodeRunReceiptLoggedFromTx,
  deriveActorPda,
  deriveActorVersionPda,
  deriveConfigPda,
  deriveEscrowPda,
  deriveEventAuthorityPda,
  deriveVaultPda,
  encodeRegistrationAttestation,
  encodeUsageProof,
  fetchActorVersionAccount,
  getDepositEscrowInstruction,
  getInitializeConfigInstruction,
  getRefundEscrowInstruction,
  getRegisterActorVersionInstruction,
  getSettleEscrowInstruction,
} from "../../clients/js/src/index.js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "..", "..");
const programSoPath = path.join(repoRoot, "target", "deploy", "facet_actor.so");

const SYSTEM_PROGRAM_ADDRESS = address("11111111111111111111111111111111");
const SOL = 1_000_000_000;
const USDC_DECIMALS = 6;
const ONE_USDC = 1_000_000n;
const PRICING_FLAG_PAY_PER_RUN = 0b0000_0001;
const PRICING_FLAG_PAY_PER_RESULT = 0b0000_0010;
const PRICING_MODEL_PAY_PER_RESULT = 1;

function sha256(input: string | Uint8Array): Uint8Array {
  return new Uint8Array(createHash("sha256").update(input).digest());
}

function addressBytes(addr: Address): Uint8Array {
  return new Uint8Array(getAddressEncoder().encode(addr));
}

async function generateEd25519Keypair() {
  const pair = (await crypto.subtle.generateKey("Ed25519", true, [
    "sign",
    "verify",
  ])) as CryptoKeyPair;
  const rawPub = new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey));
  const pkcs8 = new Uint8Array(await crypto.subtle.exportKey("pkcs8", pair.privateKey));
  // PKCS#8 Ed25519 private key holds the 32-byte seed at offset 16..48
  const seed = pkcs8.slice(16, 48);
  const full64 = new Uint8Array(64);
  full64.set(seed, 0);
  full64.set(rawPub, 32);
  const signer = await createKeyPairSignerFromBytes(full64);
  return { signer, cryptoKeyPair: pair, pubkeyBytes: rawPub };
}

async function createAtaIfNeeded(
  rpcClient: any,
  payer: KeyPairSigner,
  owner: Address,
  mint: Address
): Promise<Address> {
  const [ata] = await findAssociatedTokenPda({
    owner,
    mint,
    tokenProgram: TOKEN_PROGRAM_ADDRESS,
  });
  const ix = getCreateAssociatedTokenIdempotentInstruction({
    payer,
    ata,
    owner,
    mint,
    tokenProgram: TOKEN_PROGRAM_ADDRESS,
  });
  await sendAndConfirm(rpcClient, payer, [ix]);
  return ata;
}

async function confirmSig(rpcClient: any, signature: string) {
  for (let i = 0; i < 60; i++) {
    const res = await rpcClient.rpc
      .getSignatureStatuses([signature as any], { searchTransactionHistory: true })
      .send();
    const status = res.value[0];
    if (status) {
      if (status.err) {
        throw new Error(`Transaction ${signature} failed: ${JSON.stringify(status.err)}`);
      }
      if (status.confirmationStatus === "confirmed" || status.confirmationStatus === "finalized") {
        return;
      }
    }
    await new Promise((r) => setTimeout(r, 50));
  }
  throw new Error(`Timed out confirming signature ${signature}`);
}

async function sendAndConfirm(
  rpcClient: any,
  feePayer: KeyPairSigner,
  instructions: readonly Instruction[],
  additionalSigners: readonly KeyPairSigner[] = []
): Promise<string> {
  const { value: latestBlockhash } = await rpcClient.rpc.getLatestBlockhash().send();
  const msg = pipe(
    createTransactionMessage({ version: 0 }),
    (tx) => setTransactionMessageFeePayerSigner(feePayer, tx),
    (tx) => setTransactionMessageLifetimeUsingBlockhash(latestBlockhash, tx),
    (tx) => appendTransactionMessageInstructions(instructions, tx)
  );
  const signed = await partiallySignTransactionMessageWithSigners(msg);
  let fullySigned = signed;
  if (additionalSigners.length > 0) {
    fullySigned = await signTransaction(
      additionalSigners.map((s) => s.keyPair),
      fullySigned
    );
  }
  assertIsSendableTransaction(fullySigned);
  assertIsTransactionWithBlockhashLifetime(fullySigned);
  const sig = getSignatureFromTransaction(fullySigned);
  const wire = getBase64EncodedWireTransaction(fullySigned);
  await rpcClient.rpc.sendTransaction(wire, { encoding: "base64", skipPreflight: false }).send();
  await confirmSig(rpcClient, sig);
  return sig;
}

async function getTokenBalance(rpcClient: any, ata: Address): Promise<bigint> {
  const res = await rpcClient.rpc.getTokenAccountBalance(ata).send();
  return BigInt(res.value.amount);
}

describe("FACET Solana Actor Program — Surfpool E2E", () => {
  let client: any;
  let admin: KeyPairSigner;
  let settlementOperator: KeyPairSigner;
  let treasury: KeyPairSigner;
  let registrar: Awaited<ReturnType<typeof generateEd25519Keypair>>;
  let runner: Awaited<ReturnType<typeof generateEd25519Keypair>>;
  let usdcMint: KeyPairSigner;
  let treasuryUsdcAta: Address;
  let configPda: Address;
  let eventAuthorityPda: Address;

  beforeAll(async () => {
    client = await createClient().use(surfpool({ surfnet: { offline: true } }));

    client.surfnet.deploy({
      programId: FACET_ACTOR_PROGRAM_ADDRESS,
      soPath: programSoPath,
    });

    admin = await generateKeyPairSigner();
    settlementOperator = await generateKeyPairSigner();
    treasury = await generateKeyPairSigner();
    registrar = await generateEd25519Keypair();
    runner = await generateEd25519Keypair();
    usdcMint = await generateKeyPairSigner();

    client.surfnet.fundSol(admin.address, 20 * SOL);
    client.surfnet.fundSol(settlementOperator.address, 20 * SOL);
    client.surfnet.fundSol(treasury.address, 2 * SOL);

    // Create 6-decimal mock USDC mint via SystemProgram createAccount + InitializeMint
    const mintSpace = 82n;
    const mintRent = await client.rpc.getMinimumBalanceForRentExemption(mintSpace).send();
    const createMintAccountIx: Instruction = {
      programAddress: SYSTEM_PROGRAM_ADDRESS,
      accounts: [
        { address: admin.address, role: 3 }, // WritableSigner
        { address: usdcMint.address, role: 3 }, // WritableSigner
      ],
      data: (() => {
        const buf = new Uint8Array(4 + 8 + 8 + 32);
        const view = new DataView(buf.buffer);
        view.setUint32(0, 0, true); // CreateAccount
        view.setBigUint64(4, mintRent, true);
        view.setBigUint64(12, mintSpace, true);
        buf.set(addressBytes(TOKEN_PROGRAM_ADDRESS), 20);
        return buf;
      })(),
    };
    const initMintIx = getInitializeMintInstruction({
      mint: usdcMint.address,
      decimals: USDC_DECIMALS,
      mintAuthority: admin.address,
      freezeAuthority: null,
    });
    await sendAndConfirm(client, admin, [createMintAccountIx, initMintIx], [usdcMint]);

    treasuryUsdcAta = await createAtaIfNeeded(client, admin, treasury.address, usdcMint.address);

    configPda = await deriveConfigPda(FACET_ACTOR_PROGRAM_ADDRESS);
    eventAuthorityPda = await deriveEventAuthorityPda(FACET_ACTOR_PROGRAM_ADDRESS);

    const initConfigIx = getInitializeConfigInstruction({
      admin,
      config: configPda,
      usdcMint: usdcMint.address,
      treasury: treasury.address,
      registrar: registrar.signer.address,
      runnerSigner: runner.signer.address,
      settlementOperator: settlementOperator.address,
      platformFeeBps: 500, // 5%
      defaultEscrowTimeout: 900n,
      minEscrowTimeout: 60n,
      maxEscrowTimeout: 86_400n,
      openSlotWindow: 150n,
    });
    await sendAndConfirm(client, admin, [initConfigIx]);
  }, 60_000);

  afterAll(() => {
    client?.surfnet?.stop();
  });

  it("matches Rust ed25519.rs byte layouts for FACET_SOL_REG_V1 (288B) and FACET_SOL_USAGE_V1 (258B)", () => {
    const schemaUriHash = sha256(
      "https://staging.facet-solana.briandev.space/v1/actors/demo/1.0.0/schema"
    );
    const regBytes = encodeRegistrationAttestation({
      programId: FACET_ACTOR_PROGRAM_ADDRESS,
      actorKey: new Uint8Array(32).fill(0x22),
      versionKey: new Uint8Array(32).fill(0x33),
      creator: admin.address,
      imageDigest: new Uint8Array(32).fill(0x55),
      commitSha: new Uint8Array(20).fill(0x66),
      manifestHash: new Uint8Array(32).fill(0x77),
      pricingFlags: PRICING_FLAG_PAY_PER_RUN | PRICING_FLAG_PAY_PER_RESULT,
      payPerRunAtomic: 1_500_000n,
      payPerResultAtomic: 25_000n,
      maxItemsCap: 250,
      egressMode: 1,
      schemaUriHash,
      expiresAt: 1_766_650_000n,
    });
    expect(regBytes.length).toBe(288);
    expect(new TextDecoder().decode(regBytes.slice(0, 16))).toBe("FACET_SOL_REG_V1");
    expect(new DataView(regBytes.buffer, regBytes.byteOffset).getBigUint64(229, true)).toBe(
      1_500_000n
    );
    expect(new DataView(regBytes.buffer, regBytes.byteOffset).getBigUint64(237, true)).toBe(
      25_000n
    );
    expect(new DataView(regBytes.buffer, regBytes.byteOffset).getUint16(245, true)).toBe(250);
    expect(regBytes[247]).toBe(1);
    expect(new DataView(regBytes.buffer, regBytes.byteOffset).getBigInt64(280, true)).toBe(
      1_766_650_000n
    );

    const usageBytes = encodeUsageProof({
      programId: FACET_ACTOR_PROGRAM_ADDRESS,
      escrowPda: configPda,
      runKey: new Uint8Array(32).fill(0xa3),
      versionKey: new Uint8Array(32).fill(0xa4),
      payer: treasury.address,
      depositedAt: 1_766_600_123n,
      inputHash: new Uint8Array(32).fill(0xa6),
      outputHash: new Uint8Array(32).fill(0xa7),
      itemCount: 42n,
    });
    expect(usageBytes.length).toBe(258);
    expect(new TextDecoder().decode(usageBytes.slice(0, 18))).toBe("FACET_SOL_USAGE_V1");
    expect(new DataView(usageBytes.buffer, usageBytes.byteOffset).getBigInt64(178, true)).toBe(
      1_766_600_123n
    );
    expect(new DataView(usageBytes.buffer, usageBytes.byteOffset).getBigUint64(250, true)).toBe(
      42n
    );
  });

  it("test_e2e_register_gasless_deposit_and_atomic_settle_with_emit_cpi_receipt", async () => {
    // 1. Fresh Provider wallet (creator) with SOL for rent, NO USDC ATA yet
    const creator = await generateKeyPairSigner();
    client.surfnet.fundSol(creator.address, 5 * SOL);
    const [creatorUsdcAta] = await findAssociatedTokenPda({
      owner: creator.address,
      mint: usdcMint.address,
      tokenProgram: TOKEN_PROGRAM_ADDRESS,
    });
    expect((await client.rpc.getAccountInfo(creatorUsdcAta).send()).value).toBeNull();

    const actorKey = sha256("provider:vn-scraper");
    const versionKey = sha256("provider:vn-scraper:1.0.0");
    const imageDigest = sha256("ghcr.io/facet-aex/vn-scraper@sha256:demo");
    const commitSha = sha256("commit-1").slice(0, 20);
    const manifestHash = sha256("manifest-v1");
    const schemaUri = "https://staging.facet-solana.briandev.space/a/vn-scraper/1.0.0";
    const schemaUriHash = sha256(schemaUri);
    const clockBeforeReg = client.surfnet.vm.clock();
    const regExpiresAt = BigInt(clockBeforeReg.unixTimestamp + 600);

    const regMsg = encodeRegistrationAttestation({
      programId: FACET_ACTOR_PROGRAM_ADDRESS,
      actorKey,
      versionKey,
      creator: creator.address,
      imageDigest,
      commitSha,
      manifestHash,
      pricingFlags: PRICING_FLAG_PAY_PER_RESULT,
      payPerRunAtomic: 0n,
      payPerResultAtomic: 100_000n, // 0.10 USDC per result
      maxItemsCap: 10,
      egressMode: 1,
      schemaUriHash,
      expiresAt: regExpiresAt,
    });
    const regSig = new Uint8Array(await signBytes(registrar.cryptoKeyPair.privateKey, regMsg));
    const ed25519RegIx = createEd25519VerifyInstruction(registrar.pubkeyBytes, regSig, regMsg);

    const actorPda = await deriveActorPda(FACET_ACTOR_PROGRAM_ADDRESS, actorKey);
    const actorVersionPda = await deriveActorVersionPda(FACET_ACTOR_PROGRAM_ADDRESS, versionKey);

    const registerIx = getRegisterActorVersionInstruction({
      creator,
      config: configPda,
      usdcMint: usdcMint.address,
      creatorUsdcAta,
      actorAccount: actorPda,
      actorVersion: actorVersionPda,
      eventAuthority: eventAuthorityPda,
      program: FACET_ACTOR_PROGRAM_ADDRESS,
      actorKey,
      versionKey,
      imageDigest,
      commitSha,
      manifestHash,
      pricingFlags: PRICING_FLAG_PAY_PER_RESULT,
      payPerRunAtomic: 0n,
      payPerResultAtomic: 100_000n,
      maxItemsCap: 10,
      egressMode: 1,
      schemaUri,
      expiresAt: regExpiresAt,
    });

    await sendAndConfirm(client, creator, [
      ed25519RegIx,
      registerIx,
    ]);

    // Creator ATA was created automatically via init_if_needed
    expect((await client.rpc.getAccountInfo(creatorUsdcAta).send()).value).not.toBeNull();
    const versionAcct = await fetchActorVersionAccount(client.rpc, actorVersionPda);
    expect(versionAcct.data.creatorPayTo).toBe(creator.address);
    expect(versionAcct.data.payPerResultAtomic).toBe(100_000n);
    expect(versionAcct.data.maxItemsCap).toBe(10);
    expect(versionAcct.data.active).toBe(true);
    expect(versionAcct.data.schemaUri).toBe(schemaUri);

    // 2. Fresh Buyer wallet with 0 SOL and 1.000000 USDC
    const buyer = await generateKeyPairSigner();
    client.surfnet.fundToken(buyer.address, usdcMint.address, Number(ONE_USDC));
    const buyerUsdcAta = client.surfnet.getAta(buyer.address, usdcMint.address) as Address;
    expect((await client.rpc.getBalance(buyer.address).send()).value).toBe(0n);
    expect(await getTokenBalance(client, buyerUsdcAta)).toBe(ONE_USDC);

    const runId = "run-e2e-0001";
    const runKey = sha256(runId);
    const openSlot = BigInt(await client.rpc.getSlot().send());
    const taskEscrowPda = await deriveEscrowPda(FACET_ACTOR_PROGRAM_ADDRESS, runKey, openSlot);
    const escrowVaultPda = await deriveVaultPda(FACET_ACTOR_PROGRAM_ADDRESS, runKey, openSlot);

    const opLamportsBeforeDeposit = (
      await client.rpc.getBalance(settlementOperator.address).send()
    ).value;

    const depositIx = getDepositEscrowInstruction({
      feePayer: settlementOperator,
      payer: buyer,
      config: configPda,
      actorVersion: actorVersionPda,
      usdcMint: usdcMint.address,
      payerUsdcAta: buyerUsdcAta,
      taskEscrow: taskEscrowPda,
      escrowVault: escrowVaultPda,
      eventAuthority: eventAuthorityPda,
      program: FACET_ACTOR_PROGRAM_ADDRESS,
      runKey,
      openSlot,
      pricingModel: PRICING_MODEL_PAY_PER_RESULT,
      maxItemsCap: 10,
      timeoutSeconds: 900n,
    });

    // Gasless partial-sign flow: Buyer signs first, Operator co-signs second & broadcasts
    const { value: depositBh } = await client.rpc.getLatestBlockhash().send();
    // Note: embedded offline Surfpool does not preload SPL Memo (MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr);
    // on Devnet/remote Surfpool, append getAddMemoInstruction({ memo: runId }) after depositIx.
    const depositMsg = pipe(
      createTransactionMessage({ version: 0 }),
      (tx) => setTransactionMessageFeePayerSigner(settlementOperator, tx),
      (tx) => setTransactionMessageLifetimeUsingBlockhash(depositBh, tx),
      (tx) =>
        appendTransactionMessageInstructions(
          [
            getSetComputeUnitLimitInstruction({ units: 300_000 }),
            depositIx,
          ],
          tx
        )
    );
    const compiledDeposit = compileTransaction(depositMsg);
    const buyerPartial = await partiallySignTransaction([buyer.keyPair], compiledDeposit);
    const fullySignedDeposit = await signTransaction([settlementOperator.keyPair], buyerPartial);
    assertIsSendableTransaction(fullySignedDeposit);
    const depositSig = getSignatureFromTransaction(fullySignedDeposit);
    await client.rpc
      .sendTransaction(getBase64EncodedWireTransaction(fullySignedDeposit), {
        encoding: "base64",
        skipPreflight: false,
      })
      .send();
    await confirmSig(client, depositSig);

    // Fetch deposited_at from TaskEscrow
    const escrowInfo = await client.rpc.getAccountInfo(taskEscrowPda, { encoding: "base64" }).send();
    expect(escrowInfo.value).not.toBeNull();
    const depositTx = await client.rpc
      .getTransaction(depositSig as any, { encoding: "json", maxSupportedTransactionVersion: 0 })
      .send();
    const depositFee = BigInt(depositTx.meta.fee);
    const opLamportsAfterDeposit = (
      await client.rpc.getBalance(settlementOperator.address).send()
    ).value;
    expect(opLamportsAfterDeposit).toBeLessThan(opLamportsBeforeDeposit - depositFee);

    // Decode deposited_at directly from account via Codama decoder
    const { getTaskEscrowDecoder } = await import("../../clients/js/src/index.js");
    const escrowBytes = Buffer.from(escrowInfo.value.data[0], "base64");
    const escrowData = getTaskEscrowDecoder().decode(new Uint8Array(escrowBytes));

    // Buyer spent 1.000000 USDC into vault; still holds 0 SOL
    expect(await getTokenBalance(client, buyerUsdcAta)).toBe(0n);
    expect(await getTokenBalance(client, escrowVaultPda)).toBe(ONE_USDC);
    expect((await client.rpc.getBalance(buyer.address).send()).value).toBe(0n);

    // 3. Operator settles atomically with Ed25519SigVerify(runnerProof), item_count = 3 of 10
    const inputHash = sha256('{"query":"vietnam"}');
    const outputHash = sha256('[{"item":1},{"item":2},{"item":3}]');
    const itemCount = 3n;

    const usageMsg = encodeUsageProof({
      programId: FACET_ACTOR_PROGRAM_ADDRESS,
      escrowPda: taskEscrowPda,
      runKey,
      versionKey,
      payer: buyer.address,
      depositedAt: escrowData.depositedAt,
      inputHash,
      outputHash,
      itemCount,
    });
    const usageSig = new Uint8Array(await signBytes(runner.cryptoKeyPair.privateKey, usageMsg));
    const ed25519UsageIx = createEd25519VerifyInstruction(runner.pubkeyBytes, usageSig, usageMsg);

    const settleIx = getSettleEscrowInstruction({
      settler: settlementOperator,
      config: configPda,
      taskEscrow: taskEscrowPda,
      escrowVault: escrowVaultPda,
      usdcMint: usdcMint.address,
      creatorUsdcAta,
      treasuryUsdcAta,
      payerUsdcAta: buyerUsdcAta,
      rentRecipient: settlementOperator.address,
      eventAuthority: eventAuthorityPda,
      program: FACET_ACTOR_PROGRAM_ADDRESS,
      inputHash,
      outputHash,
      itemCount,
    });

    const settleSig = await sendAndConfirm(client, settlementOperator, [
      getSetComputeUnitLimitInstruction({ units: 300_000 }),
      ed25519UsageIx,
      settleIx,
    ]);

    const settleTx = await client.rpc
      .getTransaction(settleSig as any, { encoding: "json", maxSupportedTransactionVersion: 0 })
      .send();
    const settleFee = BigInt(settleTx.meta.fee);

    // 95/5 split on 0.300000 USDC + 70% refund (0.700000 USDC)
    expect(await getTokenBalance(client, creatorUsdcAta)).toBe(285_000n);
    expect(await getTokenBalance(client, treasuryUsdcAta)).toBe(15_000n);
    expect(await getTokenBalance(client, buyerUsdcAta)).toBe(700_000n);

    // emit_cpi! RunReceiptLogged decoded from inner instructions (strict fail-closed programId match)
    const settleAccountKeys: string[] = settleTx.transaction.message.accountKeys.map((k: any) =>
      typeof k === "string" ? k : k.pubkey
    );
    expect(decodeRunReceiptLoggedFromTx(settleTx.meta, FACET_ACTOR_PROGRAM_ADDRESS)).toBeNull();
    expect(
      decodeRunReceiptLoggedFromTx(settleTx.meta, SYSTEM_PROGRAM_ADDRESS, settleAccountKeys)
    ).toBeNull();
    const receipt = decodeRunReceiptLoggedFromTx(
      settleTx.meta,
      FACET_ACTOR_PROGRAM_ADDRESS,
      settleAccountKeys
    );
    expect(receipt).not.toBeNull();
    expect(receipt!.itemCount).toBe(3n);
    expect(receipt!.actualAmount).toBe(300_000n);
    expect(receipt!.creatorAmount).toBe(285_000n);
    expect(receipt!.platformFee).toBe(15_000n);
    expect(receipt!.refundAmount).toBe(700_000n);
    expect(receipt!.refundSwept).toBe(false);
    expect(receipt!.payer).toBe(buyer.address);
    expect(receipt!.creatorPayTo).toBe(creator.address);

    // Both TaskEscrow and EscrowVault closed
    expect((await client.rpc.getAccountInfo(taskEscrowPda).send()).value).toBeNull();
    expect((await client.rpc.getAccountInfo(escrowVaultPda).send()).value).toBeNull();

    // Operator reclaimed 100% of rent lamports (net change = tx fees only)
    const opLamportsAfterSettle = (
      await client.rpc.getBalance(settlementOperator.address).send()
    ).value;
    expect(opLamportsAfterSettle).toBe(opLamportsBeforeDeposit - depositFee - settleFee);
  }, 60_000);

  it("test_e2e_surfpool_time_travel_permissionless_reclaim", async () => {
    const creator = await generateKeyPairSigner();
    client.surfnet.fundSol(creator.address, 5 * SOL);
    const [creatorUsdcAta] = await findAssociatedTokenPda({
      owner: creator.address,
      mint: usdcMint.address,
      tokenProgram: TOKEN_PROGRAM_ADDRESS,
    });

    const actorKey = sha256("provider:timeout-actor");
    const versionKey = sha256("provider:timeout-actor:1.0.0");
    const imageDigest = sha256("ghcr.io/facet-aex/timeout-actor@sha256:demo");
    const commitSha = sha256("commit-timeout").slice(0, 20);
    const manifestHash = sha256("manifest-timeout");
    const schemaUri = "https://staging.facet-solana.briandev.space/a/timeout-actor/1.0.0";
    const schemaUriHash = sha256(schemaUri);
    const clockNow = client.surfnet.vm.clock();
    const regExpiresAt = BigInt(clockNow.unixTimestamp + 600);

    const regMsg = encodeRegistrationAttestation({
      programId: FACET_ACTOR_PROGRAM_ADDRESS,
      actorKey,
      versionKey,
      creator: creator.address,
      imageDigest,
      commitSha,
      manifestHash,
      pricingFlags: PRICING_FLAG_PAY_PER_RESULT,
      payPerRunAtomic: 0n,
      payPerResultAtomic: 100_000n,
      maxItemsCap: 5,
      egressMode: 0,
      schemaUriHash,
      expiresAt: regExpiresAt,
    });
    const regSig = new Uint8Array(await signBytes(registrar.cryptoKeyPair.privateKey, regMsg));
    const ed25519RegIx = createEd25519VerifyInstruction(registrar.pubkeyBytes, regSig, regMsg);
    const actorPda = await deriveActorPda(FACET_ACTOR_PROGRAM_ADDRESS, actorKey);
    const actorVersionPda = await deriveActorVersionPda(FACET_ACTOR_PROGRAM_ADDRESS, versionKey);

    await sendAndConfirm(client, creator, [
      ed25519RegIx,
      getRegisterActorVersionInstruction({
        creator,
        config: configPda,
        usdcMint: usdcMint.address,
        creatorUsdcAta,
        actorAccount: actorPda,
        actorVersion: actorVersionPda,
        eventAuthority: eventAuthorityPda,
        program: FACET_ACTOR_PROGRAM_ADDRESS,
        actorKey,
        versionKey,
        imageDigest,
        commitSha,
        manifestHash,
        pricingFlags: PRICING_FLAG_PAY_PER_RESULT,
        payPerRunAtomic: 0n,
        payPerResultAtomic: 100_000n,
        maxItemsCap: 5,
        egressMode: 0,
        schemaUri,
        expiresAt: regExpiresAt,
      }),
    ]);

    const buyer = await generateKeyPairSigner();
    client.surfnet.fundSol(buyer.address, 2 * SOL);
    client.surfnet.fundToken(buyer.address, usdcMint.address, 500_000);
    const buyerUsdcAta = client.surfnet.getAta(buyer.address, usdcMint.address) as Address;

    const runKey = sha256("run-timeout-0001");
    const openSlot = BigInt(await client.rpc.getSlot().send());
    const taskEscrowPda = await deriveEscrowPda(FACET_ACTOR_PROGRAM_ADDRESS, runKey, openSlot);
    const escrowVaultPda = await deriveVaultPda(FACET_ACTOR_PROGRAM_ADDRESS, runKey, openSlot);

    const opLamportsBefore = (
      await client.rpc.getBalance(settlementOperator.address).send()
    ).value;

    const depositSig = await sendAndConfirm(
      client,
      settlementOperator,
      [
        getSetComputeUnitLimitInstruction({ units: 300_000 }),
        getDepositEscrowInstruction({
          feePayer: settlementOperator,
          payer: buyer,
          config: configPda,
          actorVersion: actorVersionPda,
          usdcMint: usdcMint.address,
          payerUsdcAta: buyerUsdcAta,
          taskEscrow: taskEscrowPda,
          escrowVault: escrowVaultPda,
          eventAuthority: eventAuthorityPda,
          program: FACET_ACTOR_PROGRAM_ADDRESS,
          runKey,
          openSlot,
          pricingModel: PRICING_MODEL_PAY_PER_RESULT,
          maxItemsCap: 5,
          timeoutSeconds: 900n,
        }),
      ],
      [buyer]
    );
    const depositTx = await client.rpc
      .getTransaction(depositSig as any, { encoding: "json", maxSupportedTransactionVersion: 0 })
      .send();
    const depositFee = BigInt(depositTx.meta.fee);

    // Buyer cannot refund before expiry
    const earlyRefundIx = getRefundEscrowInstruction({
      caller: buyer,
      config: configPda,
      taskEscrow: taskEscrowPda,
      escrowVault: escrowVaultPda,
      usdcMint: usdcMint.address,
      payerUsdcAta: buyerUsdcAta,
      rentRecipient: settlementOperator.address,
      eventAuthority: eventAuthorityPda,
      program: FACET_ACTOR_PROGRAM_ADDRESS,
    });
    await expect(sendAndConfirm(client, buyer, [earlyRefundIx])).rejects.toThrow();

    // Advance past expires_at (+910s) using Surfpool cheatcodes.timeTravel
    const clockAfterDeposit = client.surfnet.vm.clock();
    await client.cheatcodes
      .timeTravel({ absoluteTimestamp: (clockAfterDeposit.unixTimestamp + 910) * 1000 })
      .send();

    // Random third-party wallet calls refund_escrow permissionlessly
    const stranger = await generateKeyPairSigner();
    client.surfnet.fundSol(stranger.address, 2 * SOL);
    const strangerRefundIx = getRefundEscrowInstruction({
      caller: stranger,
      config: configPda,
      taskEscrow: taskEscrowPda,
      escrowVault: escrowVaultPda,
      usdcMint: usdcMint.address,
      payerUsdcAta: buyerUsdcAta,
      rentRecipient: settlementOperator.address,
      eventAuthority: eventAuthorityPda,
      program: FACET_ACTOR_PROGRAM_ADDRESS,
    });
    await sendAndConfirm(client, stranger, [strangerRefundIx]);

    // 100% USDC returned to buyer, both accounts closed, 100% rent returned to settlementOperator
    expect(await getTokenBalance(client, buyerUsdcAta)).toBe(500_000n);
    expect((await client.rpc.getAccountInfo(taskEscrowPda).send()).value).toBeNull();
    expect((await client.rpc.getAccountInfo(escrowVaultPda).send()).value).toBeNull();
    const opLamportsAfter = (
      await client.rpc.getBalance(settlementOperator.address).send()
    ).value;
    expect(opLamportsAfter).toBe(opLamportsBefore - depositFee);
  }, 60_000);
});
