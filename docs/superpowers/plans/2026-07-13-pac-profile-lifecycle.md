# PAC add-env + Verify + Re-auth Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let users add a PAC profile bound to a chosen environment with a friendly name, and verify / re-authenticate any az or pac profile on demand from the card UI.

**Architecture:** Tauri app — Rust backend (`src-tauri/src/commands.rs`) shells out to `az`/`pac` via `run_az`/`run_pac` and exposes `#[tauri::command]`s registered in `lib.rs`; vanilla-JS frontend (`src/main.js`, `src/index.html`) `invoke`s them and renders account cards. This change adds backend commands (all pure-parseable logic factored into testable functions) and frontend handlers that follow the existing `tenant-dialog` modal and per-card `⋮` dropdown patterns.

**Tech Stack:** Rust (regex, serde), Tauri v2, vanilla JS/HTML/CSS. Backend logic tested with `cargo test`; frontend flows verified by running the app.

## Global Constraints

- **Tauri arg casing:** Rust `snake_case` command params map to JS `camelCase` keys (e.g. `set_default_account(subscription_id)` ← `invoke('set_default_account', { subscriptionId })`). Every new `invoke` must use camelCase keys.
- **Windows console suppression:** every `Command` that shells out must keep the existing `CREATE_NO_WINDOW` (`0x08000000`) creation-flag guard — reuse `run_az`/`run_pac` rather than spawning directly where possible.
- **pac profile name limit:** `--name` max 30 characters (enforce `maxlength=30` in the UI).
- **az tokens are per-tenant:** verify/re-auth az by `--tenant <tenantId>`, never `--subscription` (tenant-only profiles have no subscription id; the app logs in with `--allow-no-subscriptions`).
- **Verify verdict vs error:** verify commands return `Ok(bool)` for the token verdict and reserve `Err` for genuine execution failures (CLI missing, restore failed) — an expired token must never surface as an error.
- Run all `cargo` commands from `src-tauri/`. Frontend has no JS test harness — its tasks are verified by running the app.

---

## Real CLI output format (captured live 2026-07-13, values sanitized) — reference for parsers

`pac org list` (note: **no `[index]` column**, active `*` first, **Display Name before URL** and may contain spaces / `(default)` / non-ASCII):

```
Connected as user@example.com
Active Display Name                      Environment ID                       Environment URL                           Unique Name
       Crm Test                          11111111-1111-1111-1111-111111111111 https://example-test.crm4.dynamics.com/   unq111
*      Contoso Prod (default)            22222222-2222-2222-2222-222222222222 https://example-prod.crm4.dynamics.com/    unq222
       סביבה בעברית                       33333333-3333-3333-3333-333333333333 https://example-heb.crm4.dynamics.com/     unq333
```

`pac auth list` (**has `[index]` column**, active `*` in 2nd column):

```
Index Active Kind      Name               User                                 Cloud  Type            Environment                       Environment Url
[1]          UNIVERSAL                    user1@example.com                    Public OperatingSystem Env-A                             https://a.crm4.dynamics.com/
[11]  *      UNIVERSAL zooz-active        user2@example.com                    Public User            Contoso Prod (default)            https://prod.crm4.dynamics.com/
```

---

## Task 1: Backend — `pac_list_environments` + parser

**Files:**
- Modify: `src-tauri/src/commands.rs` (add struct, parser, command, test module)
- Modify: `src-tauri/src/lib.rs:5-8` (import) and `:22-48` (register)

**Interfaces:**
- Produces: `pub fn pac_list_environments() -> Result<Vec<PacEnv>, String>`; `pub struct PacEnv { name: String, url: String }` (serialized camelCase → JS `{ name, url }`); pure `fn parse_pac_environments(output: &str) -> Vec<PacEnv>`.

- [ ] **Step 1: Write the failing test**

Add at the end of `src-tauri/src/commands.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    const ORG_LIST_SAMPLE: &str = "Connected as user@example.com
Active Display Name                      Environment ID                       Environment URL                           Unique Name
       Crm Test                          11111111-1111-1111-1111-111111111111 https://example-test.crm4.dynamics.com/   unq111
*      ZOOZ-TECH (default)               22222222-2222-2222-2222-222222222222 https://example-prod.crm4.dynamics.com/    unq222
       סביבה בעברית            33333333-3333-3333-3333-333333333333 https://example-heb.crm4.dynamics.com/     unq333
";

    #[test]
    fn parses_pac_environments() {
        let envs = parse_pac_environments(ORG_LIST_SAMPLE);
        assert_eq!(envs.len(), 3, "header + connected line must be skipped");
        assert_eq!(envs[0].name, "Crm Test");
        assert_eq!(envs[0].url, "https://example-test.crm4.dynamics.com/");
        // active row: trailing " (default)" stripped from the suggested name
        assert_eq!(envs[1].name, "ZOOZ-TECH");
        assert_eq!(envs[1].url, "https://example-prod.crm4.dynamics.com/");
        // non-ASCII display names survive
        assert_eq!(envs[2].name, "סביבה בעברית");
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test parses_pac_environments`
Expected: FAIL — `cannot find function parse_pac_environments` / `cannot find type PacEnv`.

- [ ] **Step 3: Write minimal implementation**

Add near the other PAC code in `src-tauri/src/commands.rs` (after `PacAccount`):

```rust
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PacEnv {
    pub name: String,
    pub url: String,
}

fn parse_pac_environments(output: &str) -> Vec<PacEnv> {
    // Columns: Active(*)  Display Name  Environment ID(GUID)  Environment URL  Unique Name
    // Display Name may contain spaces / "(default)" / non-ASCII, so match non-greedy up to the GUID.
    let re = Regex::new(
        r"(?m)^(\*?)\s+(.+?)\s+[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\s+(https?://\S+)\s+\S+\s*$",
    )
    .unwrap();

    re.captures_iter(output)
        .map(|cap| {
            let name = cap[2]
                .trim()
                .trim_end_matches(" (default)")
                .to_string();
            PacEnv { name, url: cap[3].to_string() }
        })
        .collect()
}

#[tauri::command]
pub fn pac_list_environments() -> Result<Vec<PacEnv>, String> {
    let output = run_pac(&["org", "list"])?;
    Ok(parse_pac_environments(&output))
}
```

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test parses_pac_environments`
Expected: PASS.

- [ ] **Step 5: Register the command**

In `src-tauri/src/lib.rs`, add `pac_list_environments` to the `use commands::{...}` block (line 5-8) and to `tauri::generate_handler![...]` (after `pac_list_accounts`, line 31).

- [ ] **Step 6: Build**

Run: `cargo build`
Expected: compiles clean.

- [ ] **Step 7: Commit**

```bash
rtk git add src-tauri/src/commands.rs src-tauri/src/lib.rs
rtk git commit -m "feat(pac): list environments via pac org list"
```

---

## Task 2: Backend — factor `pac_list_accounts` parser + active-index test

**Files:**
- Modify: `src-tauri/src/commands.rs:193-217` (extract pure parser) and the test module

**Interfaces:**
- Produces: `fn parse_pac_accounts(output: &str) -> Vec<PacAccount>`. `pac_list_accounts()` keeps its signature and calls it. Frontend derives the active index via `accounts.find(a => a.isActive).index` — this task guarantees `is_active` is set correctly.

- [ ] **Step 1: Write the failing test**

Add to the `tests` module in `src-tauri/src/commands.rs`:

```rust
    const AUTH_LIST_SAMPLE: &str = "Index Active Kind      Name               User                                 Cloud  Type            Environment                       Environment Url
[1]          UNIVERSAL                    yossim@example.com                   Public OperatingSystem Env-A                             https://a.crm4.dynamics.com/
[11]  *      UNIVERSAL zooz-active        assafs@example.com                   Public User            ZOOZ-TECH (default)               https://prod.crm4.dynamics.com/
";

    #[test]
    fn parses_pac_accounts_and_finds_active() {
        let accts = parse_pac_accounts(AUTH_LIST_SAMPLE);
        assert_eq!(accts.len(), 2);
        let active = accts.iter().find(|a| a.is_active).expect("one active profile");
        assert_eq!(active.index, "11");
        assert_eq!(active.user, "assafs@example.com");
        assert_eq!(active.environment_url, "https://prod.crm4.dynamics.com/");
    }
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test parses_pac_accounts_and_finds_active`
Expected: FAIL — `cannot find function parse_pac_accounts`.

- [ ] **Step 3: Refactor to a pure parser**

Replace the body of `pac_list_accounts` (`commands.rs:193-217`) so the regex/loop moves into `parse_pac_accounts`:

```rust
fn parse_pac_accounts(output: &str) -> Vec<PacAccount> {
    let re = Regex::new(r"(?m)^\[(\d+)\]\s+(\*?)\s+(\S+)\s+(.*?)\s+(\S+@\S+)\s+(\S+)\s+(\S+)\s+(.*?)\s+(https?://\S+)\s*$").unwrap();

    let mut accounts = Vec::new();
    for cap in re.captures_iter(output) {
        accounts.push(PacAccount {
            index: cap[1].to_string(),
            is_active: &cap[2] == "*",
            kind: cap[3].to_string(),
            name: cap[4].trim().to_string(),
            user: cap[5].to_string(),
            cloud: cap[6].to_string(),
            env_type: cap[7].to_string(),
            environment: cap[8].trim().to_string(),
            environment_url: cap[9].to_string(),
        });
    }
    accounts
}

#[tauri::command]
pub fn pac_list_accounts() -> Result<Vec<PacAccount>, String> {
    let output = run_pac(&["auth", "list"])?;
    Ok(parse_pac_accounts(&output))
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test`
Expected: PASS (both parser tests).

- [ ] **Step 5: Commit**

```bash
rtk git add src-tauri/src/commands.rs
rtk git commit -m "refactor(pac): extract testable parse_pac_accounts"
```

---

## Task 3: Backend — `pac_update_profile`

**Files:**
- Modify: `src-tauri/src/commands.rs` (add command), `src-tauri/src/lib.rs` (register)

**Interfaces:**
- Produces: `pub fn pac_update_profile(index: String, environment: String, name: String) -> Result<(), String>` → JS `invoke('pac_update_profile', { index, environment, name })`.

- [ ] **Step 1: Add the command**

In `src-tauri/src/commands.rs`, after `pac_login`:

```rust
#[tauri::command]
pub fn pac_update_profile(index: String, environment: String, name: String) -> Result<(), String> {
    run_pac(&["auth", "update", "--index", &index, "--environment", &environment, "--name", &name])?;
    Ok(())
}
```

- [ ] **Step 2: Register**

In `src-tauri/src/lib.rs`, add `pac_update_profile` to the `use` block and `generate_handler!`.

- [ ] **Step 3: Build**

Run: `cargo build`
Expected: compiles clean.

- [ ] **Step 4: Commit**

```bash
rtk git add src-tauri/src/commands.rs src-tauri/src/lib.rs
rtk git commit -m "feat(pac): update profile env + name (pac auth update)"
```

---

## Task 4: Backend — verify commands (az + pac)

**Files:**
- Modify: `src-tauri/src/commands.rs` (add `spawn_cli`, `run_az_ok`, `run_pac_ok`, two verify commands), `src-tauri/src/lib.rs` (register)

**Interfaces:**
- Consumes: `parse_pac_accounts` (Task 2), `run_pac` (existing).
- Produces:
  - `pub fn az_verify_account(tenant_id: String) -> Result<bool, String>` → JS `invoke('az_verify_account', { tenantId })`.
  - `pub fn pac_verify_account(index: String) -> Result<bool, String>` → JS `invoke('pac_verify_account', { index })`.

- [ ] **Step 1: Add a status-returning spawn helper**

In `src-tauri/src/commands.rs`, after `run_pac` (around line 97). This does not touch the existing `run_az`/`run_pac` (they predate it and stay as-is to limit blast radius):

```rust
// ponytail: run_az/run_pac keep their own spawn copy; only the new *_ok helpers share this.
fn spawn_cli(program: &str, args: &[&str], not_found_msg: &str) -> Result<std::process::Output, String> {
    let mut cmd = Command::new(program);
    cmd.args(args);

    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            not_found_msg.to_string()
        } else {
            format!("Failed to run command: {}", e)
        }
    })
}

fn run_az_ok(args: &[&str]) -> Result<bool, String> {
    let out = spawn_cli(AZ_COMMAND, args, "Azure CLI is not installed.")?;
    Ok(out.status.success())
}

fn run_pac_ok(args: &[&str]) -> Result<bool, String> {
    let out = spawn_cli(PAC_COMMAND, args, "Power Platform CLI is not installed.")?;
    Ok(out.status.success())
}
```

- [ ] **Step 2: Add the az verify command**

Exit 0 = token valid; non-zero = expired / needs re-auth. Works for tenant-only (no-subscription) profiles:

```rust
#[tauri::command]
pub fn az_verify_account(tenant_id: String) -> Result<bool, String> {
    run_az_ok(&["account", "get-access-token", "--tenant", &tenant_id, "--output", "none"])
}
```

- [ ] **Step 3: Add the pac verify command (select → who → always restore)**

```rust
#[tauri::command]
pub fn pac_verify_account(index: String) -> Result<bool, String> {
    let accounts = parse_pac_accounts(&run_pac(&["auth", "list"])?);
    let original = accounts.iter().find(|a| a.is_active).map(|a| a.index.clone());

    // Make the target profile active, then hit Dataverse to validate its token.
    run_pac(&["auth", "select", "--index", &index])?;
    let verdict = run_pac_ok(&["org", "who"]);

    // Always restore the previously active profile, even if the check failed.
    if let Some(orig) = &original {
        run_pac(&["auth", "select", "--index", orig])
            .map_err(|e| format!("token checked, but failed to restore active profile: {}", e))?;
    }

    verdict
}
```

- [ ] **Step 4: Register both commands**

In `src-tauri/src/lib.rs`, add `az_verify_account` and `pac_verify_account` to the `use` block and `generate_handler!`.

- [ ] **Step 5: Build**

Run: `cargo build`
Expected: compiles clean.

- [ ] **Step 6: Manual smoke check (no JS harness)**

Run: `cargo test` (existing parser tests still pass). Full behavior is verified in Task 7 by clicking Verify in the running app on a known-good and a known-expired profile.

- [ ] **Step 7: Commit**

```bash
rtk git add src-tauri/src/commands.rs src-tauri/src/lib.rs
rtk git commit -m "feat: verify az (by tenant) and pac (select/who/restore) tokens"
```

---

## Task 5: Backend — `pac_reauth` + duplicate cleanup

**Files:**
- Modify: `src-tauri/src/commands.rs` (add `find_stale_duplicate`, `pac_reauth`, test), `src-tauri/src/lib.rs` (register)

**Interfaces:**
- Consumes: `parse_pac_accounts` (Task 2), `run_pac` (existing).
- Produces: `pub fn pac_reauth(environment_url: String) -> Result<(), String>` → JS `invoke('pac_reauth', { environmentUrl })`; pure `fn find_stale_duplicate(accounts: &[PacAccount], user: &str, environment_url: &str) -> Option<String>`.

- [ ] **Step 1: Write the failing test**

Add to the `tests` module in `src-tauri/src/commands.rs`:

```rust
    fn mk_acct(index: &str, is_active: bool, user: &str, url: &str) -> PacAccount {
        PacAccount {
            index: index.into(), is_active, kind: "UNIVERSAL".into(), name: String::new(),
            user: user.into(), cloud: "Public".into(), env_type: "User".into(),
            environment: "Env".into(), environment_url: url.into(),
        }
    }

    #[test]
    fn finds_stale_duplicate_of_reauthed_profile() {
        let accts = vec![
            mk_acct("3", false, "a@x.com", "https://prod.crm4.dynamics.com/"),   // stale dup
            mk_acct("12", true, "a@x.com", "https://prod.crm4.dynamics.com/"),   // fresh, active
            mk_acct("5", false, "b@y.com", "https://other.crm4.dynamics.com/"),  // unrelated
        ];
        assert_eq!(
            find_stale_duplicate(&accts, "a@x.com", "https://prod.crm4.dynamics.com/"),
            Some("3".to_string())
        );
    }

    #[test]
    fn no_stale_duplicate_when_only_active_matches() {
        let accts = vec![mk_acct("12", true, "a@x.com", "https://prod.crm4.dynamics.com/")];
        assert_eq!(find_stale_duplicate(&accts, "a@x.com", "https://prod.crm4.dynamics.com/"), None);
    }
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test stale_duplicate`
Expected: FAIL — `cannot find function find_stale_duplicate`.

- [ ] **Step 3: Implement**

In `src-tauri/src/commands.rs`, after `pac_update_profile`:

```rust
// pac auth create takes no --index, so re-auth may add a NEW profile rather than refresh in
// place. After re-auth the fresh profile is active; a same user+url non-active profile is the
// stale one to remove.
// ponytail: matches on exact user + environment_url; revisit if pac normalizes URLs differently.
fn find_stale_duplicate(accounts: &[PacAccount], user: &str, environment_url: &str) -> Option<String> {
    accounts
        .iter()
        .find(|a| !a.is_active && a.user == user && a.environment_url == environment_url)
        .map(|a| a.index.clone())
}

#[tauri::command]
pub fn pac_reauth(environment_url: String) -> Result<(), String> {
    run_pac(&["auth", "create", "--environment", &environment_url])?;

    let accounts = parse_pac_accounts(&run_pac(&["auth", "list"])?);
    if let Some(active) = accounts.iter().find(|a| a.is_active) {
        if let Some(stale) = find_stale_duplicate(&accounts, &active.user, &active.environment_url) {
            let _ = run_pac(&["auth", "delete", "--index", &stale]);
        }
    }
    Ok(())
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test`
Expected: PASS (all parser + dedup tests).

- [ ] **Step 5: Register**

In `src-tauri/src/lib.rs`, add `pac_reauth` to the `use` block and `generate_handler!`.

- [ ] **Step 6: Build**

Run: `cargo build`
Expected: compiles clean.

- [ ] **Step 7: Commit**

```bash
rtk git add src-tauri/src/commands.rs src-tauri/src/lib.rs
rtk git commit -m "feat(pac): re-auth profile with stale-duplicate cleanup"
```

---

## Task 6: Frontend — Add PAC pick-env flow + dialog

**Files:**
- Modify: `src/index.html:59-62` (button wiring) and `:379` (add dialog after `tenant-dialog`)
- Modify: `src/main.js` (replace `doLoginPac` usage with `addPacFlow`; add dialog helpers)

**Interfaces:**
- Consumes: `pac_login` (existing), `pac_list_environments` (Task 1), `pac_list_accounts` (Task 2), `pac_update_profile` (Task 3). Existing helpers: `invoke`, `showOverlay`, `hideOverlay`, `setStatus`, `refreshAccounts`, `$`, `escapeHtml`.

- [ ] **Step 1: Add the dialog markup**

In `src/index.html`, immediately after the `tenant-dialog` block (after line 379):

```html
    <div id="pac-env-dialog" class="dialog-overlay" style="display:none">
      <div class="dialog">
        <h3>Choose environment</h3>
        <select id="pac-env-select" onchange="onPacEnvChange()">
          <option value="" disabled selected>-- Select environment --</option>
        </select>
        <input type="text" id="pac-env-name" placeholder="Profile name" maxlength="30">
        <div class="dialog-actions">
          <button class="btn-secondary" onclick="hidePacEnvDialog()">Cancel</button>
          <button class="btn-primary" id="pac-env-save" onclick="savePacEnv()" disabled>Save</button>
        </div>
      </div>
    </div>
```

- [ ] **Step 2: Point the "Add PAC Account" button at the new flow**

In `src/index.html:59`, change `onclick="doLoginPac()"` to `onclick="addPacFlow()"`.

- [ ] **Step 3: Add the flow + dialog helpers in `src/main.js`**

Add near the other PAC actions (after `doLoginPac`, around line 919). Module-level state `pacNewIndex` and a "name edited" flag:

```javascript
let pacNewIndex = null;
let pacNameEdited = false;

async function addPacFlow() {
  showOverlay('Opening PAC login... (check browser)');
  try {
    await invoke('pac_login', { tenant: null });
    showOverlay('Loading environments...');
    const envs = await invoke('pac_list_environments');
    const accts = await invoke('pac_list_accounts');
    const active = accts.find(a => a.isActive);
    if (!active) throw 'Could not find the newly created profile';
    pacNewIndex = active.index;

    const sel = $('pac-env-select');
    sel.innerHTML = '<option value="" disabled selected>-- Select environment --</option>' +
      envs.map(e => `<option value="${escapeHtml(e.url)}" data-name="${escapeHtml(e.name)}">${escapeHtml(e.name)}</option>`).join('');
    $('pac-env-name').value = '';
    pacNameEdited = false;
    $('pac-env-save').disabled = true;
    $('pac-env-name').oninput = () => { pacNameEdited = true; };

    hideOverlay();
    $('pac-env-dialog').style.display = 'flex';
  } catch (e) {
    setStatus('Add PAC failed: ' + e);
    hideOverlay();
  }
}

function onPacEnvChange() {
  const sel = $('pac-env-select');
  const opt = sel.options[sel.selectedIndex];
  $('pac-env-save').disabled = !sel.value;
  // Pre-fill the name from the env unless the user already typed one (30-char cap).
  if (!pacNameEdited && opt) $('pac-env-name').value = (opt.dataset.name || '').slice(0, 30);
}

function hidePacEnvDialog() {
  $('pac-env-dialog').style.display = 'none';
}

async function savePacEnv() {
  const environment = $('pac-env-select').value;
  const name = $('pac-env-name').value.trim();
  if (!environment) return;
  hidePacEnvDialog();
  showOverlay('Binding environment...');
  try {
    await invoke('pac_update_profile', { index: pacNewIndex, environment, name });
    await refreshAccounts();
    setStatus('PAC profile added');
  } catch (e) {
    setStatus('Failed to set environment: ' + e);
  } finally {
    hideOverlay();
  }
}
```

- [ ] **Step 4: (No extra exposure needed)**

`src/index.html:402` loads `main.js` as a plain `<script src="main.js">` (not a module), so top-level `function` declarations are already global and reachable from inline `onclick`. Just declare `addPacFlow`, `onPacEnvChange`, `hidePacEnvDialog`, `savePacEnv` as top-level functions like the existing `doLoginPac`/`hideTenantLogin`. No `window.x =` assignment required.

- [ ] **Step 5: Verify in the app**

Run the app (`npm run tauri dev` from repo root, or the project's usual dev command — check `package.json` / `build commend.md`). Click **Add PAC Account** → complete browser login → confirm the dialog lists environments (including any Hebrew-named ones), pre-fills the name on selection, Save is disabled until an env is picked. Save → confirm the new card shows the chosen environment and name.

- [ ] **Step 6: Commit**

```bash
rtk git add src/index.html src/main.js
rtk git commit -m "feat(pac): add-profile flow picks environment + names it"
```

---

## Task 7: Frontend — Verify (per-card + Verify all) with badges

**Files:**
- Modify: `src/index.html` (add a "Verify all" button in the toolbar near line 99; add "Verify" menu items — see steps)
- Modify: `src/main.js` (`renderAzAccounts` ~364-411, `renderPacAccounts` ~443-493, add verify handlers + badge map + CSS-class badge)

**Interfaces:**
- Consumes: `az_verify_account` (Task 4) → `{ tenantId }`; `pac_verify_account` (Task 4) → `{ index }`. Existing: `accounts` (module array), `currentMode`, `setStatus`, and `handleSearch()` (`main.js:224`) — the filter→sort→dispatch function that repaints the cards (this is what `refreshAccounts` itself calls to render).

- [ ] **Step 1: Add a verify-results store and badge helper in `src/main.js`**

Near the top module state:

```javascript
// key: az -> tenantId, pac -> profile index; value: 'valid' | 'expired'
const verifyResults = new Map();

function verifyBadge(key) {
  const v = verifyResults.get(key);
  if (!v) return '';
  return v === 'valid'
    ? '<span class="verify-badge ok">✓ valid</span>'
    : '<span class="verify-badge bad">✗ expired</span>';
}
```

- [ ] **Step 2: Clear results on refresh**

In `refreshAccounts` (`src/main.js:201`), add `verifyResults.clear();` right after `$('accounts-list').innerHTML = '';` (line 207) so stale badges don't linger after a refresh.

- [ ] **Step 3: Render the badge in both card renderers**

In `renderAzAccounts` (after the `card-status` block, ~line 368), insert the badge keyed by tenant:

```javascript
      ${verifyBadge(acc.tenantId)}
```

In `renderPacAccounts` (after its `card-status` block, ~line 447), keyed by index:

```javascript
      ${verifyBadge(acc.index)}
```

- [ ] **Step 4: Add a "Verify" menu item to each card's dropdown**

In `renderAzAccounts`, inside `#menu-az-${i}` (before the Remove item, ~line 405):

```javascript
            <button class="menu-item" onclick="verifyAz('${escapeJsString(acc.tenantId)}')">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"></polyline></svg>
              Verify
            </button>
```

In `renderPacAccounts`, inside `#menu-pac-${i}` (before Remove, ~line 486):

```javascript
            <button class="menu-item" onclick="verifyPac('${escapeJsString(acc.index)}')">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"></polyline></svg>
              Verify
            </button>
```

- [ ] **Step 5: Add the verify handlers**

In `src/main.js` (PAC/AZ actions area):

```javascript
async function verifyAz(tenantId) {
  setStatus('Verifying...');
  try {
    const ok = await invoke('az_verify_account', { tenantId });
    verifyResults.set(tenantId, ok ? 'valid' : 'expired');
    setStatus(ok ? 'Token valid' : 'Token expired — re-authenticate');
  } catch (e) {
    setStatus('Verify failed: ' + e);
  }
  handleSearch(); // repaint cards (same fn refreshAccounts uses)
}

async function verifyPac(index) {
  setStatus('Verifying...');
  try {
    const ok = await invoke('pac_verify_account', { index });
    verifyResults.set(index, ok ? 'valid' : 'expired');
    setStatus(ok ? 'Token valid' : 'Token expired — re-authenticate');
  } catch (e) {
    setStatus('Verify failed: ' + e);
  }
  handleSearch();
}
```

- [ ] **Step 6: Add "Verify all" button + handler**

In `src/index.html` toolbar (after the search box, ~line 103), add:

```html
          <button class="btn-secondary" onclick="verifyAll()">Verify all</button>
```

In `src/main.js`:

```javascript
async function verifyAll() {
  setStatus('Verifying all...');
  try {
    if (currentMode === 'az') {
      // Dedup by tenant — several subscription cards can share one tenant.
      const tenants = [...new Set(accounts.map(a => a.tenantId))];
      const verdicts = await Promise.all(
        tenants.map(t => invoke('az_verify_account', { tenantId: t }).then(ok => [t, ok]).catch(() => [t, false]))
      );
      verdicts.forEach(([t, ok]) => verifyResults.set(t, ok ? 'valid' : 'expired'));
    } else {
      // pac must run sequentially — each check mutates + restores the active profile.
      for (const a of accounts) {
        try {
          const ok = await invoke('pac_verify_account', { index: a.index });
          verifyResults.set(a.index, ok ? 'valid' : 'expired');
        } catch { verifyResults.set(a.index, 'expired'); }
      }
    }
    setStatus('Verify all complete');
  } catch (e) {
    setStatus('Verify all failed: ' + e);
  }
  handleSearch();
}
```

- [ ] **Step 7: Add badge CSS**

In `src/styles.css` (the app's only stylesheet, linked at `index.html:7`; it already styles `.card-status`), add:

```css
.verify-badge { font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 10px; margin-left: 8px; }
.verify-badge.ok { background: rgba(34,197,94,.15); color: #16a34a; }
.verify-badge.bad { background: rgba(239,68,68,.15); color: #dc2626; }
```

- [ ] **Step 8: Verify in the app**

Run the app. On an az profile, click **Verify** → expect ✓ valid. On a pac profile → ✓ valid, and confirm the active pac profile is unchanged afterward (check the ACTIVE card is still the same). Click **Verify all** in each tab. If you have an expired profile, confirm it shows ✗ expired without an error dialog.

- [ ] **Step 9: Commit**

```bash
rtk git add src/index.html src/main.js src/*.css
rtk git commit -m "feat: verify profiles on demand with valid/expired badges"
```

---

## Task 8: Frontend — Re-auth menu items

**Files:**
- Modify: `src/main.js` (`renderAzAccounts`/`renderPacAccounts` menus + handlers)

**Interfaces:**
- Consumes: `login` (existing) → `{ tenant }`; `pac_reauth` (Task 5) → `{ environmentUrl }`.

- [ ] **Step 1: Add a "Re-authenticate" menu item to each card**

In `renderAzAccounts`, inside `#menu-az-${i}` (after Verify, before Remove):

```javascript
            <button class="menu-item" onclick="reauthAz('${escapeJsString(acc.tenantId)}')">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"></polyline><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"></path></svg>
              Re-authenticate
            </button>
```

In `renderPacAccounts`, inside `#menu-pac-${i}` (after Verify, before Remove):

```javascript
            <button class="menu-item" onclick="reauthPac('${escapeJsString(acc.environmentUrl)}')">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"></polyline><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"></path></svg>
              Re-authenticate
            </button>
```

- [ ] **Step 2: Add the handlers**

```javascript
async function reauthAz(tenant) {
  showOverlay('Re-authenticating... (check browser)');
  try {
    await invoke('login', { tenant });
    await refreshAccounts();
    setStatus('Re-authenticated');
  } catch (e) {
    setStatus('Re-auth failed: ' + e);
  } finally {
    hideOverlay();
  }
}

async function reauthPac(environmentUrl) {
  showOverlay('Re-authenticating... (check browser)');
  try {
    await invoke('pac_reauth', { environmentUrl });
    await refreshAccounts();
    setStatus('Re-authenticated');
  } catch (e) {
    setStatus('Re-auth failed: ' + e);
  } finally {
    hideOverlay();
  }
}
```

- [ ] **Step 3: Verify in the app**

Run the app. On an az card, **Re-authenticate** → browser login → card refreshes, no duplicate. On a pac card, **Re-authenticate** → browser login → card refreshes; confirm no duplicate profile for the same user+environment remains (the dedup in Task 5 should remove a stale one).

- [ ] **Step 4: Commit**

```bash
rtk git add src/main.js
rtk git commit -m "feat: re-authenticate az and pac profiles from the card menu"
```

---

## Task 9: Docs — USER_GUIDE.md

**Files:**
- Modify: `USER_GUIDE.md:80-85` (actions table + notes)

**Interfaces:** none.

- [ ] **Step 1: Update the "Add PAC Account" row and add Verify / Re-auth**

In `USER_GUIDE.md`, replace the `Add PAC Account` table row (line 82) and add two rows:

```markdown
| **Add PAC Account** | Runs `pac auth create` (browser sign-in), then lets you pick which **environment** the profile targets and give it a **name**. |
| **Verify** (card menu / **Verify all**) | Checks whether a profile's token is still valid. az is checked per tenant; pac briefly switches the active profile to test it, then restores it. A ✓/✗ badge appears on the card. |
| **Re-authenticate** (card menu) | Opens a fresh browser sign-in for an expired profile (az re-logs the tenant; pac re-runs `pac auth create` for the same environment). |
```

- [ ] **Step 2: Commit**

```bash
rtk git add USER_GUIDE.md
rtk git commit -m "docs: document PAC add-env, Verify, and Re-authenticate"
```

---

## Notes for the implementer

- **Frontend function exposure:** `main.js` loads as a plain `<script>` (`index.html:402`), so top-level `function` declarations are automatically global and callable from inline `onclick`. Declare new handlers as top-level functions — no `window.x =` needed.
- **Re-render function:** `handleSearch()` (`main.js:224`) is the filter→sort→dispatch repaint used everywhere (including by `refreshAccounts`). All verify/re-auth handlers call it to refresh badges/cards.
- **No JS tests exist** — frontend correctness is confirmed by the in-app verification steps. Backend logic (parsers + dedup) is covered by `cargo test`.
- **Known risks** (from the spec): pac re-auth may create a duplicate (mitigated by `find_stale_duplicate`); pac verify briefly changes the active profile (restored in a guaranteed step); table parsing is format-dependent (regexes were written against live 2026-07-13 output).
