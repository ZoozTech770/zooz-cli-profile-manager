# Updates: two channels

The app keeps itself current through **two independent channels**:

1. **MCP server** (frequent, small) — *decoupled, signed self-update.* The app
   polls a signed feed on Azure Blob, and when a newer `server.mjs` is
   published it downloads it, **verifies the minisign signature + sha256**, and
   swaps it in. **No app release needed.** ✅ Built and live.
2. **App shell** (rare) — the Tauri updater self-installs new signed app
   versions. Needs one first release to activate (below).

---

## ✅ Already done (by automation)

- **Signing keypair** generated at `~/.tauri/zooz-cli-updater.key` (password-less).
  **Back this up — losing it breaks both channels.** Public key embedded in
  `tauri.conf.json` (app updater) and `src-tauri/src/mcp.rs` (server verify).
- **Secrets set:** `TAURI_SIGNING_PRIVATE_KEY` on both repos; `AZURE_FEED_SAS`
  (container-scoped write SAS, expires 2027-12-31) on the MCP repo;
  `AZURE_CLIENT_ID` / `AZURE_TENANT_ID` / `AZURE_SUBSCRIPTION_ID` + variable
  `ENABLE_BLOB_FEED=true` on the app repo.
- **Azure:** public `releases` container in storage account
  `stzooztechautoresourcema` (RG `auto-deployment`); GitHub→Azure OIDC app
  registration `github-zooz-cli-releases` with `Storage Blob Data Contributor`
  on that account (trusts the app repo's `main` ref).
- **Signed server feed is LIVE** at
  `https://stzooztechautoresourcema.blob.core.windows.net/releases/mcp-server/`
  (`server.mjs` + `.sig` + `server-manifest.json`, currently v1.0.0).
- **CI:** MCP repo `release-server.yml` signs + publishes the feed on a tag;
  app repo `release-app.yml` builds/signs the app and mirrors the updater feed.
- **App code:** server self-update (`mcp_check_server_update` /
  `mcp_update_server`) with signature+hash verification; MCP tab shows the
  installed server version + an Update control; checked on open. 11 Rust unit
  tests pass (incl. real-signature accept / tampered reject).

## ⏳ What's left for you

1. **Merge both PRs:** `powerplatform-mcp-yossi#1` and `zooz-cli-profile-manager#1`.
2. **App shell updater — one first release to activate it:** bump `version` in
   `package.json` + `tauri.conf.json`, push to `main`, then run `release-app.yml`
   (Actions tab). It signs the app and writes `latest.json` to the Blob. Until
   this runs once, `checkForAppUpdate()` just no-ops (the endpoint 404s).
3. **Retire `build-all.yml`** (delete it or drop its `push` trigger) so it
   doesn't double-release alongside `release-app.yml`.
4. *(Optional)* `MCP_REPO_READ_TOKEN` on the app repo lets the app build pull
   the newest `server.mjs` to bundle. Low priority now — the bundled copy is
   only a first-run/offline fallback; the decoupled feed keeps it current.

## Publishing a new MCP server version (the common case)

In `powerplatform-mcp-yossi`: bump `version` in `package.json`, commit, then
`git tag vX.Y.Z && git push --tags`. CI signs `server.mjs` and updates the feed.
Every installed app then offers the update on next open and applies it after
verifying the signature — **no app rebuild, no reinstall.**

## Sanity check (server channel)

The feed is already reachable:
```
curl https://stzooztechautoresourcema.blob.core.windows.net/releases/mcp-server/server-manifest.json
# {"version":"1.0.0","sha256":"2241035c..."}
```
With the app installed, bump the MCP `package.json` to 1.0.1 and re-run the MCP
release → the MCP tab shows "Server update available: 1.0.0 → 1.0.1" → Update →
verified + applied. Restart Claude to use the new server.
