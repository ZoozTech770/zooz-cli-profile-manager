# PAC add-env + Verify + Re-auth — Design

**Date:** 2026-07-13
**Status:** Approved for planning

## Problem

The "Add PAC Account" button runs a bare `pac auth create` (`commands.rs:226`). Two
consequences:

1. **No environment chosen.** A pac auth profile targets a Dataverse environment, but
   the bare command lets pac pick a default. The user can't say which environment the
   profile should bind to.
2. **No friendly name.** The profile gets pac's auto-generated name
   (e.g. `PowerPagesDeveloper-112723-155114`), which is what shows on the card.

Separately, neither CLI has a way to:

3. **Verify** a profile is still usable (tokens expire, and the UI has no way to tell).
4. **Re-authenticate** an expired profile without dropping to a terminal.

## Scope

One combined change covering three on-demand features for both CLIs:

- **Add PAC (pick-env flow)** — replace the bare login with login → pick environment → name.
- **Verify** — per-card button + a "Verify all" header button. Manual only; no startup
  auto-check (explicitly out of scope).
- **Re-auth** — per-card button.

Out of scope: automatic health checks on startup or on a timer.

## Relevant `pac` / `az` commands (verified against pac 2.9.3)

| Need | Command |
|------|---------|
| Create + browser login | `pac auth create [--tenant <t>]` (creates and activates a profile) |
| List accessible environments | `pac org list` (table output, no JSON flag — parse like `pac auth list`) |
| Bind env + name an existing profile | `pac auth update --index <N> --environment <url> --name <name>` |
| pac token check (network) | `pac auth select --index <N>` → `pac org who` → restore |
| az token check (network) | `az account get-access-token --tenant <tenantId> --output none` |
| az re-auth | `az login --tenant <tenantId> --allow-no-subscriptions` (existing `login` command) |
| pac re-auth | `pac auth create --environment <url>` (browser) |

`az account get-access-token` is keyed on **`--tenant`, not `--subscription`**: az refresh
tokens are per-tenant, and tenant-only profiles (the app logs in with
`--allow-no-subscriptions`) have no subscription id to pass.

## Architecture

Tauri app: Rust backend (`src-tauri/src/commands.rs`) exposes `#[tauri::command]`s that
shell out to `az`/`pac`; vanilla-JS frontend (`src/main.js`, `src/index.html`) invokes them
and renders account cards. This change adds backend commands and frontend handlers, following
the existing patterns (`run_pac`/`run_az` helpers, regex parsing, the `tenant-dialog` modal,
the per-card `⋮` dropdown menu).

## Feature 1 — Add PAC (pick-env flow)

### Backend (`commands.rs`)

New commands, registered in `lib.rs`:

- `pac_list_environments() -> Result<Vec<PacEnv>, String>`
  - Runs `pac org list`, regex-parses each row into `PacEnv { name, url }`.
  - `PacEnv`: `#[derive(Serialize)]`, `#[serde(rename_all = "camelCase")]`, fields
    `name: String`, `url: String`.
- `pac_update_profile(index: String, environment: String, name: String) -> Result<(), String>`
  - Runs `pac auth update --index <index> --environment <environment> --name <name>`.

`pac_login` is unchanged and reused for step 1.

### Frontend (`main.js`, `index.html`)

- The "Add PAC Account" button calls a new `addPacFlow()` instead of `doLoginPac()`.
- `addPacFlow()`:
  1. `showOverlay('Opening PAC login… (check browser)')`; `invoke('pac_login', { tenant: null })`.
  2. `showOverlay('Loading environments…')`; `envs = invoke('pac_list_environments')`.
  3. `accts = invoke('pac_list_accounts')`; `activeIndex = accts.find(a => a.isActive).index`
     (the profile just created is the active one).
  4. Show new `pac-env-dialog` modal (mirrors `tenant-dialog` markup/CSS):
     - `<select>` populated from `envs` (label `name` — value `url`).
     - **Name** `<input>` pre-filled from the selected env's `name`, editable, `maxlength=30`.
       Changing the dropdown updates the name field only if the user hasn't edited it.
     - Buttons: **Cancel** / **Save**.
  5. On Save: `invoke('pac_update_profile', { index: activeIndex, environment: selectedUrl, name })`
     → `refreshAccounts()` → `setStatus('PAC profile added')`.
- The tenant-scoped path (`showTenantLogin('pac')` → `doTenantLogin`) keeps working; after a
  tenant login it can route into the same env-pick dialog. (Keep the existing bare tenant path
  if wiring both is more than trivial — the env-pick dialog on the default "Add PAC" button is
  the required deliverable.)

## Feature 2 — Verify (manual)

### Backend (`commands.rs`)

- `az_verify_account(tenant_id: String) -> Result<bool, String>`
  - Runs `az account get-access-token --tenant <tenant_id> --output none`.
  - `Ok(true)` if the process exits 0; `Ok(false)` if it exits non-zero (expired / needs
    re-auth). `Err` only for failures to launch the CLI (not found, etc.). This keeps
    "expired" distinct from "something broke".
- `pac_verify_account(index: String) -> Result<bool, String>`
  1. Read the current active index from `pac auth list` (the `*` row).
  2. `pac auth select --index <index>`.
  3. `pac org who` → `Ok(true)` on exit 0, `Ok(false)` otherwise.
  4. **Always** restore: `pac auth select --index <original>` in a step that runs whether or
     not step 3 succeeded (Rust: compute the result, restore, then return). If restore itself
     fails, return `Err`.

### Frontend

- Add a **Verify** item to each card's `⋮` dropdown (both `renderAzAccounts` and
  `renderPacAccounts`). On click: call the matching verify command; set a small badge on the
  card — `✓ valid` (green) or `✗ expired` (red) — and `setStatus`.
- Add a **Verify all** button to the header.
  - az: dedup accounts by `tenantId`, fire `az_verify_account` in parallel (`Promise.all`),
    map results back to every card sharing that tenant.
  - pac: loop sequentially over indexes (each mutates + restores the active profile).
  - Show progress in the status line; badge each card as results arrive.
- Verify results live in an in-memory map so re-renders keep the badge until the next refresh:
  keyed by `tenantId` for az cards (a tenant verdict badges every card sharing it) and by
  profile `index` for pac cards. `refreshAccounts()` clears the map.

## Feature 3 — Re-auth

### Backend (`commands.rs`)

- az: reuse the existing `login(tenant)` command with the card's `tenantId`.
- `pac_reauth(environment_url: String) -> Result<(), String>`
  - Runs `pac auth create --environment <environment_url>` (opens the browser).
  - **Known risk:** pac's `auth create` takes no `--index`, so this may create a *new*
    profile rather than refresh in place. Mitigation after re-auth: refresh the list and, if
    two profiles share the same `user` + `environmentUrl`, delete the stale non-active one via
    `pac auth delete --index`. `// ponytail:` dedup by user+url; revisit if pac already dedups
    on tenant+env.

### Frontend

- Add a **Re-authenticate** item to each card's `⋮` dropdown.
  - az: `showOverlay` → `invoke('login', { tenant: acc.tenantId })` → `refreshAccounts()`.
  - pac: `showOverlay` → `invoke('pac_reauth', { environmentUrl: acc.environmentUrl })` →
    `refreshAccounts()`.

## Error handling

- Every command returns `Result<_, String>`; the frontend wraps each `invoke` in try/catch and
  reports via `setStatus`, matching the current code.
- Verify commands return `Ok(bool)` for the token verdict and reserve `Err` for genuine
  execution failures, so an expired token never surfaces as an error dialog.
- `pac_verify_account` restores the previously active profile on every path.

## Testing

The non-trivial logic is the table parsers. Add Rust unit tests (same file / `#[cfg(test)]`,
no framework) that feed captured sample output and assert the parsed structs:

- `pac org list` sample → `Vec<PacEnv>` (name + url extracted correctly, including multi-word
  environment display names).
- Active-index detection from `pac auth list` sample (the `*` row).

Frontend flows are verified manually in the running app (add a profile, verify a good and an
expired profile, re-auth).

## Known risks (accepted)

1. **pac re-auth duplication** — mitigated by the user+url dedup step above.
2. **pac verify mutates the active profile** during the select → who → restore cycle. If the
   app is killed mid-check, the active pac selection could be left changed. Accepted and
   documented.
3. **Table parsing is format-dependent** — `pac org list` / `pac auth list` output is parsed by
   regex, so a future pac version could change columns. Same risk the app already accepts for
   `pac_list_accounts`.
