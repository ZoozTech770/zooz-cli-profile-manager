# Zooz CLI Profile Manager — User Guide

A desktop app for managing your **Azure CLI** (`az`) and **Power Platform CLI** (`pac`)
sign-in profiles from one place — see who you're logged in as, switch the active
account, sign in/out, and copy IDs without touching the terminal.

> The app is a friendly front-end for the CLIs you already have installed. It does
> **not** ship its own copy of `az` or `pac` — it runs the ones on your machine.

---

## 1. Prerequisites

| Tool | Needed for | Required? |
|------|------------|-----------|
| **Azure CLI** (`az`) | The *Azure CLI* tab | Optional* |
| **Power Platform CLI** (`pac`) | The *Power Platform* tab | Optional* |

\* You need at least one of them. If only one is installed, the app automatically
opens on that tab.

If a CLI is missing, open **Settings** (see §9) for one-click-copy install commands and
official download links, then restart the app.

---

## 2. First launch

1. Start **Zooz CLI Profile Manager**.
2. On startup the app detects `az` and `pac` and loads every profile you're already
   signed into.
3. If you've never signed in, you'll see an empty list — use **Quick Actions** (§5) to
   sign in.

---

## 3. The interface at a glance

```
┌────────────┬─────────────────────────────────────────────┐
│  Sidebar   │  Header:  view title • theme • Refresh        │
│            ├─────────────────────────────────────────────┤
│ • Profiles │  [ Azure CLI ] [ Power Platform ]   ← tabs    │
│ • Tenants  │  Search • Filter • Sort • List/Gallery        │
│ • Settings │                                               │
│            │  ┌─ profile card ─┐  ┌─ profile card ─┐       │
│ Quick      │  │ status / user  │  │ ...            │       │
│ Actions    │  └────────────────┘  └────────────────┘       │
│            ├─────────────────────────────────────────────┤
│ Version    │  Total Profiles • Tenants • Subscriptions     │
└────────────┴─────────────────────────────────────────────┘
```

- **Sidebar** — navigate between the three views (Profiles, Tenants, Settings) and use
  Quick Actions to sign in.
- **Header** — current view title, the light/dark theme toggle, and a **Refresh** button.
- **Profiles view** — the main screen, with tabs, a toolbar, profile cards, and a stats
  footer.

---

## 4. Switching between Azure CLI and Power Platform

At the top of the **Profiles** view there are two tabs:

- **Azure CLI** — your `az` subscriptions/accounts.
- **Power Platform** — your `pac` authentication profiles.

Click a tab to switch. If the matching CLI isn't installed, the app tells you and shows
an empty list.

---

## 5. Adding an account (signing in)

Use the **Quick Actions** panel in the sidebar:

| Button | What it does |
|--------|--------------|
| **Add Azure CLI** | Runs an interactive `az login`. Your browser opens — complete sign-in there. |
| **Azure CLI (Tenant)** | Opens a dialog to sign in to a **specific tenant** (enter a tenant ID or a domain like `contoso.onmicrosoft.com`). |
| **Add PAC Account** | Runs `pac auth create` (browser sign-in), then lets you pick which **environment** the profile targets and give it a **name**. |
| **Verify** (card menu / **Verify all**) | Checks whether a profile's token is still valid. az is checked per tenant; pac briefly switches the active profile to test it, then restores it. A ✓/✗ badge appears on the card. |
| **Re-authenticate** (card menu) | Opens a fresh browser sign-in for an expired profile (az re-logs the tenant; pac re-runs `pac auth create` for the same environment). |

While a login is in progress you'll see a "Logging in… (check your browser)" overlay.
After it succeeds the list refreshes automatically.

**Tenant login dialog:** type the tenant ID/domain and click **Login**, or **Cancel** to
back out. (The same dialog is used for tenant-specific Power Platform sign-in.)

---

## 6. Working with a profile card

Each card shows the account's status and key details. Values are organized into columns
(User, Tenant, Subscription, Subscription ID for Azure; Profile, Environment, User for
Power Platform).

- **Status badge** — `ACTIVE` (the currently selected/default profile), `ENABLED`, or
  `DISABLED`.
- **Set Active** — appears on every non-active card. Click it to make that profile the
  default (`az`) / active (`pac`) one. The list re-sorts with the active profile first.
- **Copy a value** — click any value (user, tenant, subscription, ID) to copy it to the
  clipboard. A "Copied!" toast confirms.
- **⋮ (More options) menu:**
  - **Details** — opens a panel with the full set of fields. Every row is click-to-copy.
    For Power Platform profiles the panel also has an **Open Environment URL** link that
    opens the environment in your system browser.
  - **Remove** —
    - *Azure CLI:* signs the user out (`az logout`) after a confirmation prompt.
    - *Power Platform:* deletes that `pac` profile after a confirmation prompt.

---

## 7. Finding a profile (search, filter, sort)

The toolbar above the cards:

- **Search box** — type to filter as you go.
- **Filter dropdown** — restrict the search to *All Fields*, *User*, *Account Name*, or
  *Tenant Name*.
- **Sort by** — *Name*, *User*, or *Tenant*.
- **A-Z / Z-A** button — toggle sort direction.

The active/default profile always stays pinned at the top, regardless of sort order.

---

## 8. List vs. Gallery view

Use the two view buttons on the right of the toolbar:

- **List view** — compact rows, all columns visible.
- **Gallery view** — larger cards in a grid; great for a quick visual scan.

---

## 9. Settings

Open **Settings** from the sidebar. It has two cards:

- **CLI Installation Status** — shows whether **Azure CLI** and **Power Platform CLI** are
  *Installed* or *Not Found*, plus the detected version of each.
- **CLI Installation Guide** — copy-ready install commands and official download links:
  - *Azure CLI:* `winget` command, an MSI-via-PowerShell command, and a direct MSI link.
  - *Power Platform CLI:* the `dotnet tool` install command and a standalone MSI link.

  Click **Copy** on any command to put it on the clipboard, then run it in PowerShell.
  The links open in your **default system browser**. After installing, restart the app so
  it re-detects the CLI.

---

## 10. Other controls

- **Refresh** (header) — re-reads your profiles from the CLIs. Use it after signing in or
  out elsewhere (e.g. from a terminal).
- **Theme toggle** (header) — switch between **Light** and **Dark**. Your choice is
  remembered between sessions.
- **Tenants view** (sidebar) — a de-duplicated list of every tenant/environment you've
  signed into, with the number of profiles under each.
- **Stats footer** — quick totals for the current tab: **Total Profiles**, **Tenants**,
  and **Subscriptions**.
- **Esc** — closes the open dialog (tenant login or details panel).

---

## 11. Troubleshooting

| Problem | What to do |
|---------|------------|
| **"… CLI not installed"** when switching tabs | Install the CLI from **Settings → CLI Installation Guide**, then restart the app. |
| **Login window never opens** | Sign-in uses your default browser. Make sure a browser is set as default and isn't blocked. You can also run `az login` / `pac auth create` directly in a terminal, then hit **Refresh**. |
| **A profile is missing after signing in elsewhere** | Click **Refresh** in the header. |
| **Install-guide / environment links don't open** | They open in your system browser via the app's backend. If nothing happens, copy the URL and open it manually. |
| **Versions look stale in Settings** | The CLI version is detected at startup — restart the app after updating a CLI. |
| **macOS: "app is damaged and can't be opened"** | The app isn't Apple-notarized, so macOS quarantines the download. Clear it once after installing: `xattr -dr com.apple.quarantine "/Applications/Zooz CLI Profile Manager.app"`. Auto-updates after that don't re-quarantine. |

---

*Zooz CLI Profile Manager v1.1.0*
