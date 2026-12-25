import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { address, getAddressEncoder, getProgramDerivedAddress } from "@solana/kit";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "..");

const CAIP2_SOLANA_DEVNET = "solana:EtWTRABZaYq6iMfeYKouRu166VU2xqa1";
const CIRCLE_USDC_DEVNET_MINT = "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU";
const CONFIG_SEED = new TextEncoder().encode("config");

function parseArgs(argv) {
  let env = null;
  let deployerKeypair = null;
  let programKeypair = null;
  let dryRun = false;

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--env" && argv[i + 1]) {
      env = argv[++i];
    } else if (arg === "--deployer-keypair" && argv[i + 1]) {
      deployerKeypair = argv[++i];
    } else if (arg === "--program-keypair" && argv[i + 1]) {
      programKeypair = argv[++i];
    } else if (arg === "--dry-run") {
      dryRun = true;
    } else if (arg === "--help" || arg === "-h") {
      console.log(
        "Usage: node scripts/deploy-devnet.mjs --env <staging|production> [--deployer-keypair <path>] [--program-keypair <path>] [--dry-run]"
      );
      process.exit(0);
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }

  if (env !== "staging" && env !== "production") {
    throw new Error(`--env must be "staging" or "production" (got: ${env ?? "missing"})`);
  }

  return { env, deployerKeypair, programKeypair, dryRun };
}

function requireEnvVar(baseName, env) {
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
      "Refusing to deploy using public api.devnet.solana.com. Provide a dedicated Devnet RPC via FACET_SOLANA_RPC_URL."
    );
  }
  return rpcUrl;
}

function requireKeypairFile(filePath, label) {
  if (!filePath) {
    throw new Error(`Missing required ${label} path.`);
  }
  const resolved = path.resolve(filePath);
  if (!existsSync(resolved)) {
    throw new Error(`${label} file not found: ${resolved}`);
  }
  return resolved;
}

function runCmd(bin, args, opts = {}) {
  return execFileSync(bin, args, {
    cwd: repoRoot,
    encoding: "utf8",
    stdio: opts.capture ? ["ignore", "pipe", "pipe"] : "inherit",
    env: {
      ...process.env,
      NO_DNA: "1",
    },
  });
}

function extractSignature(output) {
  if (!output) return null;
  const match = output.match(/Signature:\s*([1-9A-HJ-NP-Za-km-z]{64,96})/);
  return match ? match[1] : null;
}

function solscanAccountUrl(addr) {
  return `https://solscan.io/account/${addr}?cluster=devnet`;
}

function solscanTxUrl(sig) {
  return `https://solscan.io/tx/${sig}?cluster=devnet`;
}

async function main() {
  const { env, deployerKeypair: cliDeployer, programKeypair: cliProgram, dryRun } = parseArgs(
    process.argv.slice(2)
  );
  const rpcUrl = requireDedicatedRpcUrl();

  const deployerPath = requireKeypairFile(
    cliDeployer || requireEnvVar("FACET_DEPLOYER_KEYPAIR", env),
    `deployer keypair for ${env} (FACET_DEPLOYER_KEYPAIR_${env.toUpperCase()} or --deployer-keypair)`
  );
  const programPath = requireKeypairFile(
    cliProgram || requireEnvVar("FACET_PROGRAM_KEYPAIR", env),
    `program keypair for ${env} (FACET_PROGRAM_KEYPAIR_${env.toUpperCase()} or --program-keypair)`
  );

  const soPath = path.join(repoRoot, "target", "deploy", "facet_actor.so");
  const idlPath = path.join(repoRoot, "target", "idl", "facet_actor.json");
  if (!existsSync(soPath)) {
    throw new Error(`Missing SBF artifact: ${soPath}. Run "NO_DNA=1 anchor build" first.`);
  }
  if (!existsSync(idlPath)) {
    throw new Error(`Missing IDL artifact: ${idlPath}. Run "NO_DNA=1 anchor build" first.`);
  }

  const programId = runCmd("solana-keygen", ["pubkey", programPath], { capture: true }).trim();
  const deployerPubkey = runCmd("solana-keygen", ["pubkey", deployerPath], {
    capture: true,
  }).trim();

  const idl = JSON.parse(readFileSync(idlPath, "utf8"));
  if (!idl.address || idl.address !== programId) {
    throw new Error(
      `Program ID mismatch: --program-keypair derives ${programId}, but ${idlPath} has address ${idl.address ?? "(missing)"}. ` +
        `Anchor 1.2.2 enforces declare_id! in entry.rs (would fail with DeclaredProgramIdMismatch / 4100). ` +
        `To deploy a separate Staging or Production program ID, update declare_id! in programs/facet_actor/src/lib.rs and [programs.devnet] in Anchor.toml, ` +
        `then run "NO_DNA=1 anchor build && npm run codegen" before deploying.`
    );
  }

  // Sanity check that encoder imports cleanly and derive ProtocolConfig PDA
  void getAddressEncoder();
  const [configPda] = await getProgramDerivedAddress({
    programAddress: address(programId),
    seeds: [CONFIG_SEED],
  });

  console.log(`Target environment : ${env} (${CAIP2_SOLANA_DEVNET})`);
  console.log(`Program ID         : ${programId}`);
  console.log(`ProtocolConfig PDA : ${configPda}`);
  console.log(`Deployer pubkey    : ${deployerPubkey}`);
  console.log(`USDC Devnet mint   : ${CIRCLE_USDC_DEVNET_MINT}`);

  if (dryRun) {
    console.log("Dry run complete. No transactions were broadcast.");
    return;
  }

  const deployArgs = [
    "deploy",
    "--provider.cluster",
    rpcUrl,
    "--provider.wallet",
    deployerPath,
    "--program-name",
    "facet_actor",
    "--program-keypair",
    programPath,
  ];
  const deployOut = runCmd("anchor", deployArgs, { capture: true });
  process.stdout.write(deployOut);
  const deploySignature = extractSignature(deployOut);

  let idlSignature = null;
  let idlAction = "init";
  try {
    const initOut = runCmd(
      "anchor",
      [
        "idl",
        "init",
        "--filepath",
        idlPath,
        "--provider.cluster",
        rpcUrl,
        "--provider.wallet",
        deployerPath,
        programId,
      ],
      { capture: true }
    );
    process.stdout.write(initOut);
    idlSignature = extractSignature(initOut);
  } catch {
    idlAction = "upgrade";
    const upgradeOut = runCmd(
      "anchor",
      [
        "idl",
        "upgrade",
        "--filepath",
        idlPath,
        "--provider.cluster",
        rpcUrl,
        "--provider.wallet",
        deployerPath,
        programId,
      ],
      { capture: true }
    );
    process.stdout.write(upgradeOut);
    idlSignature = extractSignature(upgradeOut);
  }

  const deploymentsDir = path.join(repoRoot, "deployments");
  mkdirSync(deploymentsDir, { recursive: true });
  const manifestPath = path.join(deploymentsDir, `devnet-${env}.json`);

  let existing = {};
  if (existsSync(manifestPath)) {
    try {
      existing = JSON.parse(readFileSync(manifestPath, "utf8"));
    } catch {
      existing = {};
    }
  }

  const manifest = {
    ...existing,
    environment: env,
    network: CAIP2_SOLANA_DEVNET,
    cluster: "devnet",
    status: existing.initSignature ? "initialized" : "deployed",
    programId,
    configPda,
    usdcMint: CIRCLE_USDC_DEVNET_MINT,
    deployer: deployerPubkey,
    deploySignature,
    idlAction,
    idlSignature,
    initSignature: existing.initSignature ?? null,
    solscanUrl: solscanAccountUrl(programId),
    configSolscanUrl: solscanAccountUrl(configPda),
    deployTxSolscanUrl: deploySignature ? solscanTxUrl(deploySignature) : null,
    idlTxSolscanUrl: idlSignature ? solscanTxUrl(idlSignature) : null,
    deployedAt: new Date().toISOString(),
  };

  writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`, "utf8");
  console.log(`Wrote deployment manifest to ${manifestPath}`);
}

main().catch((err) => {
  console.error(err instanceof Error ? err.message : err);
  process.exit(1);
});
