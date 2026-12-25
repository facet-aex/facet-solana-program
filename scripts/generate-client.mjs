import { readFileSync, rmSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createFromRoot } from "codama";
import { rootNodeFromAnchor } from "@codama/nodes-from-anchor";
import { renderVisitor } from "@codama/renderers-js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "..");
const idlPath = path.join(repoRoot, "target", "idl", "facet_actor.json");
const clientPkgDir = path.join(repoRoot, "clients", "js");
const generatedDir = path.join(clientPkgDir, "src", "generated");

rmSync(generatedDir, { recursive: true, force: true });

const anchorIdl = JSON.parse(readFileSync(idlPath, "utf8"));
const codama = createFromRoot(rootNodeFromAnchor(anchorIdl));

await codama.accept(
  renderVisitor(clientPkgDir, {
    deleteFolderBeforeRendering: false,
    formatCode: false,
    generatedFolder: "src/generated",
    importExtension: "js",
    kitImportStrategy: "rootOnly",
    syncPackageJson: false,
  })
);

console.log(`Generated Codama @solana/kit client into ${generatedDir}`);
