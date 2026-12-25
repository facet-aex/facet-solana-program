import { existsSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  address,
  appendTransactionMessageInstructions,
  assertIsSendableTransaction,
  assertIsTransactionWithBlockhashLifetime,
  createKeyPairSignerFromBytes,
  createSolanaRpc,
  createTransactionMessage,
  getBase64EncodedWireTransaction,
  getSignatureFromTransaction,
  pipe,
  setTransactionMessageFeePayerSigner,
  setTransactionMessageLifetimeUsingBlockhash,
  signTransactionMessageWithSigners,
} from "@solana/kit";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "..");

const CAIP2_SOLANA_DEVNET = "solana:EtWTRABZaYq6iMfeYKouRu166VU2xqa1";
const CIRCLE_USDC_DEVNET_MINT = "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU";
const SYSTEM_PROGRAM_ADDRESS = address("11111111111111111111111111111111");

function parseArgs(argv) {
  let env = null;
  let adminKeypair = null;
  let programIdOverride = null;
  let dryRun = false;

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--env" && argv[i + 1]) {
      env = argv[++i];
    } else if (arg === "--admin-keypair" && argv[i + 1]) {
      adminKeypair = argv[++i];
    } else if (arg === "--program-id" && argv[i + 1]) {
      programIdOverride = argv[++i];
    } else if (arg === "--dry-run") {
      dryRun = true;
    } else if (arg === "--help" || arg === "-h") {
      console.log(
        "Usage: node scripts/init-config.mjs --env <staging|production> [--admin-keypair <path>] [--program-id <address>] [--dry-run]"
      );
      process.exit(0);
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }

  if (env !== "staging" && env !== "production") {
    throw new Error(`--env must be "staging" or "production" (got: ${env ?? "missing"})`);
  }

  return { env, adminKeypair, programIdOverride, dryRun };
}

function resolveEnvVar(baseName, env) {
  const suffix = env.toUpperCase();
  return process.env[`${baseName}_${suffix}`] || process.env[baseName] || "";
}

function requireEnvVarStrict(baseName, env) {
  const name = `${baseName}_${env.toUpperCase()}`;
  return process.env[name]?.trim() || "";
}

function requireDedicatedRpcUrl() {
  const rpcUrl = process.env.FACET_SOLANA_RPC_URL?.trim();
  if (!rpcUrl) {
    throw new Error(
      "FACET_SOLANA_RPC_URL is required (use a dedicated Helius or QuickNode Solana Devnet RPC URL)."
    );
  }
  let parsed;
  try {
    parsed = new URL(rpcUrl);
  } catch {
    throw new Error("FACET_SOLANA_RPC_URL must be a valid URL.");
  }
  if (parsed.hostname === "api.devnet.solana.com") {
    throw new Error(
      "Refusing to initialize config using public api.devnet.solana.com. Provide a dedicated Devnet RPC via FACET_SOLANA_RPC_URL."
    );
  }
  return rpcUrl;
}

function requirePubkeyEnv(baseName, env) {
  const name = `${baseName}_${env.toUpperCase()}`;
  const raw = requireEnvVarStrict(baseName, env);
  if (!raw) {
    throw new Error(`Missing required pubkey env var: ${name}.`);
  }
  return address(raw);
}

function parseIntEnv(baseName, env, fallback) {
  const raw = resolveEnvVar(baseName, env).trim();
  if (!raw) return fallback;
  const num = Number(raw);
  if (!Number.isInteger(num) || num < 0) {
    throw new Error(`Invalid integer for ${baseName}: ${raw}`);
  }
  return num;
}

async function loadKeyPairSigner(filePath) {
  const resolved = path.resolve(filePath);
  if (!existsSync(resolved)) {
    throw new Error(`Keypair file not found: ${resolved}`);
  }
  const secretBytes = new Uint8Array(JSON.parse(readFileSync(resolved, "utf8")));
  return createKeyPairSignerFromBytes(secretBytes);
}

async function loadClient() {
  const clientDistPath = path.join(repoRoot, "clients", "js", "dist", "index.js");
  if (!existsSync(clientDistPath)) {
    throw new Error(
      `Built Codama client not found at ${clientDistPath}. Run "npm run build:client" first.`
    );
  }
  return import(clientDistPath);
}

async function confirmSignature(rpc, signature) {
  for (let i = 0; i < 60; i++) {
    const res = await rpc
      .getSignatureStatuses([signature], { searchTransactionHistory: true })
      .send();
    const status = res.value[0];
    if (status?.err) {
      throw new Error(`initialize_config failed on-chain: ${JSON.stringify(status.err)}`);
    }
    if (status?.confirmationStatus === "confirmed" || status?.confirmationStatus === "finalized") {
      return;
    }
    await new Promise((r) => setTimeout(r, 1000));
  }
  throw new Error(`Timed out confirming initialize_config signature: ${signature}`);
}

function solscanAccountUrl(addr) {
  return `https://solscan.io/account/${addr}?cluster=devnet`;
}

function solscanTxUrl(sig) {
  return `https://solscan.io/tx/${sig}?cluster=devnet`;
}

async function main() {
  const { env, adminKeypair: cliAdmin, programIdOverride, dryRun } = parseArgs(
    process.argv.slice(2)
  );
  const rpcUrl = requireDedicatedRpcUrl();

  const manifestPath = path.join(repoRoot, "deployments", `devnet-${env}.json`);
  const existing = existsSync(manifestPath)
    ? JSON.parse(readFileSync(manifestPath, "utf8"))
    : {};

  const programIdRaw = programIdOverride || existing.programId;
  if (!programIdRaw) {
    throw new Error(
      `No programId found in ${manifestPath}. Run scripts/deploy-devnet.mjs --env ${env} first or pass --program-id.`
    );
  }
  const programId = address(programIdRaw);
  const usdcMint = address(CIRCLE_USDC_DEVNET_MINT);

  const registrar = requirePubkeyEnv("FACET_REGISTRAR_PUBKEY", env);
  const settlementOperator = requirePubkeyEnv("FACET_SETTLEMENT_OPERATOR_PUBKEY", env);
  const runnerSigner = requirePubkeyEnv("FACET_RUNNER_SIGNER_PUBKEY", env);
  const treasury = requirePubkeyEnv("FACET_TREASURY_PUBKEY", env);

  const platformFeeBps = parseIntEnv("FACET_PLATFORM_FEE_BPS", env, 500);
  const defaultEscrowTimeout = BigInt(parseIntEnv("FACET_DEFAULT_ESCROW_TIMEOUT", env, 900));
  const minEscrowTimeout = BigInt(parseIntEnv("FACET_MIN_ESCROW_TIMEOUT", env, 300));
  const maxEscrowTimeout = BigInt(parseIntEnv("FACET_MAX_ESCROW_TIMEOUT", env, 3600));
  const openSlotWindow = BigInt(parseIntEnv("FACET_OPEN_SLOT_WINDOW", env, 150));

  const adminPath =
    cliAdmin ||
    requireEnvVarStrict("FACET_ADMIN_KEYPAIR", env) ||
    requireEnvVarStrict("FACET_DEPLOYER_KEYPAIR", env);
  if (!adminPath) {
    throw new Error(
      `Missing admin keypair path (FACET_ADMIN_KEYPAIR_${env.toUpperCase()} or --admin-keypair).`
    );
  }

  const adminSigner = await loadKeyPairSigner(adminPath);
  const { deriveConfigPda, getInitializeConfigInstruction } = await loadClient();
  const configPda = await deriveConfigPda(programId);

  console.log(`Target environment  : ${env} (${CAIP2_SOLANA_DEVNET})`);
  console.log(`Program ID          : ${programId}`);
  console.log(`ProtocolConfig PDA  : ${configPda}`);
  console.log(`Admin pubkey        : ${adminSigner.address}`);
  console.log(`Registrar pubkey    : ${registrar}`);
  console.log(`Settlement operator : ${settlementOperator}`);
  console.log(`Runner signer       : ${runnerSigner}`);
  console.log(`Treasury pubkey     : ${treasury}`);
  console.log(`USDC Devnet mint    : ${usdcMint}`);
  console.log(`Platform fee (bps)  : ${platformFeeBps}`);
  console.log(
    `Timeouts (s)        : min=${minEscrowTimeout} default=${defaultEscrowTimeout} max=${maxEscrowTimeout}`
  );
  console.log(`Open slot window    : ${openSlotWindow}`);

  if (dryRun) {
    console.log("Dry run complete. No transactions were broadcast.");
    return;
  }

  const ix = getInitializeConfigInstruction(
    {
      admin: adminSigner,
      usdcMint,
      config: configPda,
      systemProgram: SYSTEM_PROGRAM_ADDRESS,
      registrar,
      settlementOperator,
      runnerSigner,
      treasury,
      platformFeeBps,
      defaultEscrowTimeout,
      minEscrowTimeout,
      maxEscrowTimeout,
      openSlotWindow,
    },
    { programAddress: programId }
  );

  const rpc = createSolanaRpc(rpcUrl);
  const { value: latestBlockhash } = await rpc.getLatestBlockhash().send();

  const message = pipe(
    createTransactionMessage({ version: 0 }),
    (tx) => setTransactionMessageFeePayerSigner(adminSigner, tx),
    (tx) => setTransactionMessageLifetimeUsingBlockhash(latestBlockhash, tx),
    (tx) => appendTransactionMessageInstructions([ix], tx)
  );

  const signedTx = await signTransactionMessageWithSigners(message);
  assertIsSendableTransaction(signedTx);
  assertIsTransactionWithBlockhashLifetime(signedTx);
  const signature = getSignatureFromTransaction(signedTx);
  const wire = getBase64EncodedWireTransaction(signedTx);

  await rpc.sendTransaction(wire, { encoding: "base64" }).send();
  await confirmSignature(rpc, signature);

  const manifest = {
    ...existing,
    environment: env,
    network: CAIP2_SOLANA_DEVNET,
    cluster: "devnet",
    status: "initialized",
    programId,
    configPda,
    usdcMint: CIRCLE_USDC_DEVNET_MINT,
    admin: adminSigner.address,
    registrar,
    settlementOperator,
    runnerSigner,
    treasury,
    platformFeeBps,
    escrowTimeoutSeconds: {
      min: Number(minEscrowTimeout),
      default: Number(defaultEscrowTimeout),
      max: Number(maxEscrowTimeout),
    },
    openSlotWindow: Number(openSlotWindow),
    initSignature: signature,
    solscanUrl: solscanAccountUrl(programId),
    configSolscanUrl: solscanAccountUrl(configPda),
    initTxSolscanUrl: solscanTxUrl(signature),
    initializedAt: new Date().toISOString(),
  };

  writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`, "utf8");
  console.log(`Initialized ProtocolConfig (${configPda}) tx: ${signature}`);
  console.log(`Updated deployment manifest at ${manifestPath}`);
}

main().catch((err) => {
  console.error(err instanceof Error ? err.message : err);
  process.exit(1);
});
