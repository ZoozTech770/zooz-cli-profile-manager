# Auto-update setup (Tauri updater + Azure Blob feed)

The flow once finished: MCP repo publishes a new `server.mjs` → it dispatches the
app repo → `release-app.yml` rebuilds, signs, and publishes the feed → installed
apps update on next launch and ship the latest bundled server.

## ✅ Already done (by automation)

- **Signing keypair generated** (password-less) at `~/.tauri/zooz-cli-updater.key`
  (+ `.pub`). **Keep the private key safe / back it up — losing it breaks updates.**
- **`TAURI_SIGNING_PRIVATE_KEY` secret** set on `ZoozTech770/zooz-cli-profile-manager`.
  (No password secret needed — the key is password-less, so the empty
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` env resolves correctly.)
- **Updater wired into the app:** public key + `endpoints` in `tauri.conf.json`;
  `tauri-plugin-updater` + `tauri-plugin-process` in `Cargo.toml`; both registered
  in `lib.rs`; `capabilities/default.json` created; startup check
  (`checkForAppUpdate`) added to `src/main.js`.
- **CI workflow** `.github/workflows/release-app.yml` is in place (guarded so it
  no-ops until the secrets/vars below exist).

## ⏳ Remaining (needs your cloud + credentials)

### 1. Azure Blob feed + OIDC

```bash
# Storage + container (public read is simplest; for private, use a SAS in the endpoint URL)
az storage account create -n REPLACE_WITH_STORAGE_ACCOUNT -g <rg> -l westeurope --sku Standard_LRS
az storage container create -n releases --account-name REPLACE_WITH_STORAGE_ACCOUNT --public-access blob

# App registration for GitHub OIDC (no stored Azure secret)
az ad app create --display-name "github-zooz-cli-releases"
az ad sp create --id <appId>
az ad app federated-credential create --id <appId> --parameters '{
  "name":"gh-zooz-cli-main",
  "issuer":"https://token.actions.githubusercontent.com",
  "subject":"repo:ZoozTech770/zooz-cli-profile-manager:ref:refs/heads/main",
  "audiences":["api://AzureADTokenExchange"]
}'
# add a second federated-credential for tags if you release by tag:
#   "subject":"repo:ZoozTech770/zooz-cli-profile-manager:ref:refs/tags/v*"
az role assignment create --assignee <appId> \
  --role "Storage Blob Data Contributor" \
  --scope "/subscriptions/<sub>/resourceGroups/<rg>/providers/Microsoft.Storage/storageAccounts/REPLACE_WITH_STORAGE_ACCOUNT"
```

Then update the **storage account name** in two places:
- `tauri.conf.json` → `plugins.updater.endpoints` (currently `REPLACE_WITH_STORAGE_ACCOUNT`)
- `.github/workflows/release-app.yml` → `env.AZURE_STORAGE_ACCOUNT`

### 2. Remaining GitHub secrets / variables

On `ZoozTech770/zooz-cli-profile-manager` (Settings → Secrets and variables → Actions):

| Name | Type | Purpose |
|---|---|---|
| `AZURE_CLIENT_ID` / `AZURE_TENANT_ID` / `AZURE_SUBSCRIPTION_ID` | secrets | from the app registration above (OIDC login) |
| `MCP_REPO_READ_TOKEN` | secret | fine-grained PAT, **Contents: Read** on `powerplatform-mcp-yossi` (to download the latest `server.mjs`). Optional — without it CI uses the `server.mjs` vendored in `src-tauri/resources`. |
| `ENABLE_BLOB_FEED` | **variable** = `true` | turns on the `publish-feed` job |

On `ZoozTech770/powerplatform-mcp-yossi`:

| Name | Type | Purpose |
|---|---|---|
| `APP_REPO_DISPATCH_TOKEN` | secret | PAT with **Contents: Write** on the app repo, so a new server auto-triggers the app build |

> Fine-grained PATs are created at github.com → Settings → Developer settings →
> Fine-grained tokens (can't be minted via CLI).

### 3. Cut over from the old workflow

`build-all.yml` builds on every push to `main` and would double-release. Once
`release-app.yml` works, delete `build-all.yml` (or remove its `push` trigger).
Release thereafter by pushing a `vX.Y.Z` tag, or let the MCP repo's
`mcp-server-updated` dispatch trigger it.

### 4. Sanity check

1. Push a `vX.Y.Z` tag on the app repo → `release-app.yml` produces signed
   installers + `latest.json`, mirrors them to Blob.
2. Install that version. Bump to the next tag, reopen the app → it should detect
   and install the update, then relaunch with the new bundled server.
