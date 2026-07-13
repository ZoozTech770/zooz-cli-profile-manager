// Changelog data — newest version first.
// On each release: bump the version in package.json, src-tauri/tauri.conf.json, and
// src-tauri/Cargo.toml, then add an entry here. Keep `version` matching those (no leading "v").
// Group notes under added / fixed / changed; omit any group that's empty.
const CHANGELOG = [
  {
    version: '1.4.2',
    date: '2026-07-13',
    fixed: [
      'MCP panel no longer reports Claude Desktop as installed when only a leftover config folder exists — it detects the actual Desktop app install, and Claude Code separately.',
      'Corrected MCP buttons/labels that still said "Claude Desktop" and pointed the manual-install path at the wrong product.',
    ],
  },
  {
    version: '1.4.1',
    date: '2026-07-13',
    fixed: [
      'CLI detection now finds tools installed under your user profile (e.g. the Power Platform CLI in ~/.dotnet/tools) instead of only those on the system PATH — fixes "Power Platform CLI: Not installed" when pac is actually installed. Same real-path resolution applied to Azure CLI and the Node.js check.',
      'The MCP server now registers into Claude Code (~/.claude.json) as well as Claude Desktop, so it pairs with the installed skill — previously it only wrote the Claude Desktop config.',
      'Claude config locations are detected via CLAUDE_CONFIG_DIR (including the skills folder) instead of assuming ~/.claude, and the MCP panel now shows per-product registration status.',
    ],
  },
  {
    version: '1.4.0',
    date: '2026-07-13',
    added: [
      'Add a Power Platform profile bound to a specific environment you pick, with a custom name.',
      'Verify any Azure or Power Platform profile to check its sign-in is still valid (per-card and "Verify all").',
      'Re-authenticate an expired profile without leaving the app.',
      'This "What\'s New" view so you can see what changed in each version.',
    ],
  },
  {
    version: '1.3.0',
    date: '2026-07-08',
    added: [
      'Skills tab — install the Power Automate skill into Claude Code with one click.',
    ],
    fixed: [
      'Profile cards no longer overflow horizontally in list view.',
    ],
  },
  {
    version: '1.2.1',
    date: '2026-06-29',
    fixed: [
      'Footer now shows the real installed app version (was hardcoded).',
    ],
  },
  {
    version: '1.2.0',
    date: '2026-06-29',
    added: [
      'MCP Server tab — bundled Power Platform MCP server with an in-app updater.',
    ],
    changed: [
      'Streamlined the release and auto-update pipeline.',
    ],
  },
  {
    version: '1.0.0',
    date: '2026-06-17',
    added: [
      'Initial release — manage Azure CLI and Power Platform CLI profiles: view, switch, add, and remove sign-ins.',
    ],
  },
];
