const { invoke } = window.__TAURI__.core;

// --- State ---
let accounts = [];
let currentMode = 'az'; // 'az' or 'pac'
let currentView = 'profiles'; // 'profiles', 'tenants', 'settings'
let currentLayout = 'list'; // 'list' or 'gallery'
let sortDirection = 'asc';
let currentTheme = localStorage.getItem('theme') || 'light';
let azInstalled = false;
let pacInstalled = false;
let cliVersions = { az: 'Not installed', pac: 'Not installed' };
window.accountDataMap = {}; // Maps ID to account object

// key: az -> tenantId, pac -> profile index; value: 'valid' | 'expired'
const verifyResults = new Map();

function verifyBadge(key) {
  const v = verifyResults.get(key);
  if (!v) return '';
  return v === 'valid'
    ? '<span class="verify-badge ok">✓ valid</span>'
    : '<span class="verify-badge bad">✗ expired</span>';
}

// --- Helpers ---
function $(id) { return document.getElementById(id); }


function showOverlay(msg) {
  $('overlay-msg').textContent = msg;
  $('overlay').style.display = 'flex';
}

function hideOverlay() {
  $('overlay').style.display = 'none';
}

function setStatus(msg) {
  const toast = $('toast');
  toast.textContent = msg;
  toast.classList.add('show');
  setTimeout(() => toast.classList.remove('show'), 3000);
}

function truncateId(id) {
  if (!id) return '';
  if (id.length <= 13) return id;
  return id.slice(0, 8) + '...' + id.slice(-4);
}

async function copyToClipboard(text, event) {
  try {
    await navigator.clipboard.writeText(text);
    setStatus('Copied!');
  } catch {
    setStatus('Copy failed');
  }
}

// --- Menu Logic ---
function toggleMenu(menuId, event) {
  event.stopPropagation();
  const menu = $(menuId);
  const isVisible = menu.style.display === 'flex';
  
  // Close all menus and reset z-indexes
  document.querySelectorAll('.dropdown-menu').forEach(m => m.style.display = 'none');
  document.querySelectorAll('.account-card').forEach(c => c.style.zIndex = '1');
  
  if (!isVisible) {
    menu.style.display = 'flex';
    const card = menu.closest('.account-card');
    if (card) {
      card.style.zIndex = '51';
    }
  }
}

document.addEventListener('click', () => {
  document.querySelectorAll('.dropdown-menu').forEach(m => m.style.display = 'none');
  document.querySelectorAll('.account-card').forEach(c => c.style.zIndex = '1');
});

// --- Navigation ---
function switchView(view) {
  currentView = view;

  // Update sidebar active states
  document.querySelectorAll('.nav-item').forEach(el => el.classList.remove('active'));
  $(`nav-${view}`).classList.add('active');

  // Show correct view section
  document.querySelectorAll('.view-section').forEach(el => el.style.display = 'none');
  $(`view-${view}`).style.display = 'flex';

  // Update title
  const titles = {
    'profiles': 'CLI Profiles',
    'tenants': 'Tenants',
    'settings': 'Settings',
    'mcp': 'MCP Server',
    'skills': 'Skills',
    'changelog': "What's New"
  };
  $('view-title').textContent = titles[view];

  if (view === 'tenants') {
    renderTenantsView();
  } else if (view === 'settings') {
    renderSettingsView();
  } else if (view === 'mcp') {
    mcpRefresh();
  } else if (view === 'skills') {
    skillsRefresh();
  } else if (view === 'changelog') {
    renderChangelog();
  }
}

function switchLayout(layout) {
  currentLayout = layout;
  
  // Update toggle buttons
  $('toggle-list').classList.toggle('active', layout === 'list');
  $('toggle-gallery').classList.toggle('active', layout === 'gallery');
  
  // Update list class
  const list = $('accounts-list');
  if (layout === 'gallery') {
    list.classList.add('gallery-view');
  } else {
    list.classList.remove('gallery-view');
  }
}

function toggleSortDir() {
  sortDirection = sortDirection === 'asc' ? 'desc' : 'asc';
  $('sort-dir-btn').textContent = sortDirection === 'asc' ? 'A-Z' : 'Z-A';
  handleSearch();
}

function setTheme(theme) {
  currentTheme = theme;
  localStorage.setItem('theme', theme);
  if (theme === 'dark') {
    document.documentElement.setAttribute('data-theme', 'dark');
    $('theme-dark').classList.add('active');
    $('theme-light').classList.remove('active');
  } else {
    document.documentElement.removeAttribute('data-theme');
    $('theme-light').classList.add('active');
    $('theme-dark').classList.remove('active');
  }
}

// --- Mode Switching ---
async function setMode(mode) {
  currentMode = mode;
  document.querySelectorAll('.tab').forEach(t => t.classList.remove('active'));
  $(`tab-${mode}`).classList.add('active');

  if (mode === 'pac' && !pacInstalled) {
    $('accounts-list').innerHTML = '';
    $('no-accounts').style.display = 'flex';
    setStatus('Power Platform CLI not installed.');
    updateStats(0, 0, 0);
    return;
  }
  if (mode === 'az' && !azInstalled) {
    $('accounts-list').innerHTML = '';
    $('no-accounts').style.display = 'flex';
    setStatus('Azure CLI not installed.');
    updateStats(0, 0, 0);
    return;
  }

  await refreshAccounts();
}

// --- Initialize ---
async function initialize() {
  try {
    const cli = await invoke('check_cli');
    cliVersions.az = cli.version;
    azInstalled = true;
  } catch (e) {
    azInstalled = false;
  }

  try {
    const pac = await invoke('pac_check_cli');
    cliVersions.pac = pac.version;
    pacInstalled = true;
  } catch (e) {
    pacInstalled = false;
  }

  renderSettingsView();
  setTheme(currentTheme);

  if (!azInstalled && pacInstalled) {
    currentMode = 'pac';
    $(`tab-az`).classList.remove('active');
    $(`tab-pac`).classList.add('active');
  }

  await refreshAccounts();

  renderAppVersion();  // show the real installed app version in the footer
  checkForAppUpdate(); // fire-and-forget self-update check
}

// --- Accounts ---
async function refreshAccounts() {
  if (currentMode === 'az' && !azInstalled) return;
  if (currentMode === 'pac' && !pacInstalled) return;

  $('loading').style.display = 'block';
  $('no-accounts').style.display = 'none';
  $('accounts-list').innerHTML = '';
  verifyResults.clear();

  try {
    if (currentMode === 'az') {
      accounts = await invoke('list_accounts');
    } else {
      accounts = await invoke('pac_list_accounts');
    }
    handleSearch(); // Render and apply filters
  } catch (e) {
    setStatus('Error: ' + e);
    updateStats(0, 0, 0);
  } finally {
    $('loading').style.display = 'none';
  }
}

function handleSearch() {
  const term = ($('search-input').value || '').toLowerCase();
  const filterBy = $('filter-select').value;
  const sortBy = $('sort-select').value;

  let filtered = accounts.filter(acc => {
    if (!term) return true;
    
    let aName = (acc.name || '').toLowerCase();
    let aUser = currentMode === 'az' ? (acc.user.name || '').toLowerCase() : (acc.user || '').toLowerCase();
    
    let aTen = '';
    if (currentMode === 'az') {
      const parts = (acc.user.name || '').split('@');
      aTen = (parts.length > 1 ? parts[1] : acc.user.name || '').toLowerCase();
    } else {
      aTen = (acc.environment || '').toLowerCase();
    }
    
    if (filterBy === 'name') return aName.includes(term);
    if (filterBy === 'user') return aUser.includes(term);
    if (filterBy === 'tenant') return aTen.includes(term);
    
    // all fields
    const searchStr = `${aName} ${aUser} ${aTen}`;
    return searchStr.includes(term);
  });

  filtered.sort((a, b) => {
    // Active/Default always first
    const aActive = currentMode === 'az' ? a.isDefault : a.isActive;
    const bActive = currentMode === 'az' ? b.isDefault : b.isActive;
    if (aActive && !bActive) return -1;
    if (!aActive && bActive) return 1;

    let aVal = '';
    let bVal = '';

    if (sortBy === 'name') {
      aVal = (a.name || '').toLowerCase();
      bVal = (b.name || '').toLowerCase();
    } else if (sortBy === 'user') {
      aVal = currentMode === 'az' ? (a.user.name || '').toLowerCase() : (a.user || '').toLowerCase();
      bVal = currentMode === 'az' ? (b.user.name || '').toLowerCase() : (b.user || '').toLowerCase();
    } else if (sortBy === 'tenant') {
      if (currentMode === 'az') {
        const aParts = (a.user.name || '').split('@');
        aVal = (aParts.length > 1 ? aParts[1] : a.user.name || '').toLowerCase();
        const bParts = (b.user.name || '').split('@');
        bVal = (bParts.length > 1 ? bParts[1] : b.user.name || '').toLowerCase();
      } else {
        aVal = (a.environment || '').toLowerCase();
        bVal = (b.environment || '').toLowerCase();
      }
    }
    
    const cmp = aVal.localeCompare(bVal);
    return sortDirection === 'asc' ? cmp : -cmp;
  });

  // Populate data map for popups
  window.accountDataMap = {};
  accounts.forEach(acc => {
    if (currentMode === 'az') {
      window.accountDataMap[acc.id] = acc;
    } else {
      window.accountDataMap[acc.index] = acc;
    }
  });

  if (currentMode === 'az') {
    renderAzAccounts(filtered);
  } else {
    renderPacAccounts(filtered);
  }

  // Calculate stats
  calculateStats(accounts);
}

function getAvatarData(str, index) {
  const colors = ['bg-blue', 'bg-purple', 'bg-teal'];
  const colorClass = colors[index % colors.length];
  const letter = (str || '?').charAt(0).toUpperCase();
  return { colorClass, letter };
}

function calculateStats(allAccounts) {
  let total = allAccounts.length;
  let tenants = new Set();
  let subs = new Set();

  allAccounts.forEach(acc => {
    if (currentMode === 'az') {
      tenants.add(acc.tenantId);
      subs.add(acc.id);
    } else {
      tenants.add(acc.environment);
      subs.add(acc.environmentUrl);
    }
  });

  updateStats(total, tenants.size, subs.size);
}

function updateStats(profiles, tenants, subs) {
  $('stat-profiles').textContent = profiles;
  $('stat-tenants').textContent = tenants;
  $('stat-subs').textContent = subs;
}

function renderAzAccounts(filteredAccounts) {
  const list = $('accounts-list');
  list.innerHTML = '';

  if (filteredAccounts.length === 0) {
    $('no-accounts').style.display = 'flex';
    return;
  }

  filteredAccounts.forEach((acc, i) => {
    const emailParts = acc.user.name.split('@');
    const domain = emailParts.length > 1 ? emailParts[1] : acc.user.name;
    const domainName = domain.split('.')[0];

    const isActive = acc.isDefault;
    const isEnabled = acc.state === 'Enabled';

    let borderClass = isActive ? 'active' : (isEnabled ? 'enabled' : '');
    if (borderClass === 'enabled') {
      borderClass += ` color-${(i % 3) + 1}`;
    }

    const { colorClass, letter } = getAvatarData(domainName, i);
    const statusText = isActive ? 'ACTIVE' : (isEnabled ? 'ENABLED' : 'DISABLED');
    const statusClass = isActive ? 'active' : (isEnabled ? 'enabled' : '');

    const card = document.createElement('div');
    card.className = `account-card ${borderClass}`;

    card.innerHTML = `
      <div class="card-status ${statusClass}">
        <span class="dot"></span>
        ${statusText}
      </div>
      ${verifyBadge(acc.tenantId)}
      <div class="card-avatar ${colorClass}">${letter}</div>
      <div class="card-name">${escapeHtml(domainName)}</div>
      
      <div class="card-col col-user">
        <div class="card-col-label">User</div>
        <div class="card-col-value copyable" onclick="copyToClipboard('${escapeJsString(acc.user.name)}', event)">${escapeHtml(acc.user.name)}</div>
      </div>
      
      <div class="card-col col-tenant">
        <div class="card-col-label">Tenant</div>
        <div class="card-col-value copyable" onclick="copyToClipboard('${escapeJsString(acc.tenantId)}', event)">${escapeHtml(domain)}</div>
      </div>

      <div class="card-col col-subscription">
        <div class="card-col-label">Subscription</div>
        <div class="card-col-value copyable" onclick="copyToClipboard('${escapeJsString(acc.name)}', event)">${escapeHtml(acc.name)}</div>
      </div>

      <div class="card-col col-subscription-id">
        <div class="card-col-label">Subscription ID</div>
        <div class="card-col-value copyable" onclick="copyToClipboard('${escapeJsString(acc.id)}', event)">${truncateId(acc.id)}</div>
      </div>

      <div class="card-actions">
        ${!isActive ? `<button class="btn-set-active" onclick="setDefaultAz('${escapeJsString(acc.id)}')"><span class="btn-text">Set Active</span><svg class="btn-icon-svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"></polyline></svg></button>` : ''}
        
        <div class="dropdown-container">
          <button class="btn-icon btn-icon-dots" onclick="toggleMenu('menu-az-${i}', event)" title="More options">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="1"></circle><circle cx="12" cy="5" r="1"></circle><circle cx="12" cy="19" r="1"></circle></svg>
          </button>
          
          <div id="menu-az-${i}" class="dropdown-menu" style="display:none;">
            <button class="menu-item" onclick="showDetailsAz('${escapeJsString(acc.id)}')">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"></circle><line x1="12" y1="16" x2="12" y2="12"></line><line x1="12" y1="8" x2="12.01" y2="8"></line></svg>
              Details
            </button>
            <button class="menu-item" onclick="verifyAz('${escapeJsString(acc.tenantId)}')">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"></polyline></svg>
              Verify
            </button>
            <button class="menu-item" onclick="reauthAz('${escapeJsString(acc.tenantId)}')">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"></polyline><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"></path></svg>
              Re-authenticate
            </button>
            <button class="menu-item text-danger" onclick="doLogoutAz('${escapeHtml(acc.user.name)}')">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"></polyline><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"></path><line x1="10" y1="11" x2="10" y2="17"></line><line x1="14" y1="11" x2="14" y2="17"></line></svg>
              Remove
            </button>
          </div>
        </div>
      </div>
    `;

    list.appendChild(card);
  });
}

function renderPacAccounts(filteredAccounts) {
  const list = $('accounts-list');
  list.innerHTML = '';

  if (filteredAccounts.length === 0) {
    $('no-accounts').style.display = 'flex';
    return;
  }

  filteredAccounts.forEach((acc, i) => {
    const isActive = acc.isActive;

    let borderClass = isActive ? 'active' : 'enabled';
    if (borderClass === 'enabled') {
      borderClass += ` color-${(i % 3) + 1}`;
    }

    const nameToUse = acc.name || 'Profile ' + acc.index;
    const { colorClass, letter } = getAvatarData(nameToUse, i);
    const statusText = isActive ? 'ACTIVE' : 'ENABLED';
    const statusClass = isActive ? 'active' : 'enabled';

    const card = document.createElement('div');
    card.className = `account-card ${borderClass}`;

    card.innerHTML = `
      <div class="card-status ${statusClass}">
        <span class="dot"></span>
        ${statusText}
      </div>
      ${verifyBadge(acc.index)}
      <div class="card-avatar ${colorClass}">${letter}</div>
      <div class="card-name">${escapeHtml(nameToUse)}</div>
      
      <div class="card-col col-user">
        <div class="card-col-label">User</div>
        <div class="card-col-value copyable" onclick="copyToClipboard('${escapeJsString(acc.user)}', event)">${escapeHtml(acc.user)}</div>
      </div>
      
      <div class="card-col col-environment">
        <div class="card-col-label">Environment</div>
        <div class="card-col-value copyable" onclick="copyToClipboard('${escapeJsString(acc.environment)}', event)">${escapeHtml(acc.environment)}</div>
      </div>

      <div class="card-col col-env-type">
        <div class="card-col-label">Env Type</div>
        <div class="card-col-value">${escapeHtml(acc.envType || 'N/A')}</div>
      </div>

      <div class="card-col col-url">
        <div class="card-col-label">URL</div>
        <div class="card-col-value">
          <a href="#" onclick="openUrl('${escapeJsString(acc.environmentUrl)}'); return false;" style="color:var(--accent-blue);text-decoration:none;">Open Env</a>
        </div>
      </div>

      <div class="card-actions">
        ${!isActive ? `<button class="btn-set-active" onclick="setDefaultPac('${escapeJsString(acc.index)}')"><span class="btn-text">Set Active</span><svg class="btn-icon-svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"></polyline></svg></button>` : ''}
        
        <div class="dropdown-container">
          <button class="btn-icon btn-icon-dots" onclick="toggleMenu('menu-pac-${i}', event)" title="More options">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="1"></circle><circle cx="12" cy="5" r="1"></circle><circle cx="12" cy="19" r="1"></circle></svg>
          </button>
          
          <div id="menu-pac-${i}" class="dropdown-menu" style="display:none;">
            <button class="menu-item" onclick="showDetailsPac('${escapeJsString(acc.index)}')">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"></circle><line x1="12" y1="16" x2="12" y2="12"></line><line x1="12" y1="8" x2="12.01" y2="8"></line></svg>
              Details
            </button>
            <button class="menu-item" onclick="verifyPac('${escapeJsString(acc.index)}')">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"></polyline></svg>
              Verify
            </button>
            <button class="menu-item" onclick="reauthPac('${escapeJsString(acc.environmentUrl)}')">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"></polyline><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"></path></svg>
              Re-authenticate
            </button>
            <button class="menu-item text-danger" onclick="doLogoutPac('${acc.index}', '${escapeJsString(acc.user)}')">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"></polyline><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"></path><line x1="10" y1="11" x2="10" y2="17"></line><line x1="14" y1="11" x2="14" y2="17"></line></svg>
              Remove
            </button>
          </div>
        </div>
      </div>
    `;

    list.appendChild(card);
  });
}

function renderTenantsView() {
  const list = $('tenants-list');
  list.innerHTML = '';

  let tenantsMap = new Map();
  accounts.forEach(acc => {
    let tid, name;
    if (currentMode === 'az') {
      tid = acc.tenantId;
      name = acc.user.name.split('@')[1] || acc.user.name;
    } else {
      tid = acc.environment;
      name = acc.environment;
    }
    if (!tenantsMap.has(tid)) {
      tenantsMap.set(tid, { id: tid, name: name, count: 1 });
    } else {
      tenantsMap.get(tid).count++;
    }
  });

  if (tenantsMap.size === 0) {
    list.innerHTML = '<p class="text-dim">No tenants found.</p>';
    return;
  }

  const sorted = Array.from(tenantsMap.values()).sort((a, b) => a.name.localeCompare(b.name));

  sorted.forEach(t => {
    const el = document.createElement('div');
    el.className = 'account-card';
    el.innerHTML = `
      <div class="card-avatar bg-blue">${t.name.charAt(0).toUpperCase()}</div>
      <div class="card-col">
        <div class="card-col-label">Tenant Domain/Env</div>
        <div class="card-col-value copyable" onclick="copyToClipboard('${escapeJsString(t.name)}', event)">${escapeHtml(t.name)}</div>
      </div>
      <div class="card-col">
        <div class="card-col-label">Tenant ID</div>
        <div class="card-col-value copyable" onclick="copyToClipboard('${escapeJsString(t.id)}', event)">${escapeHtml(t.id)}</div>
      </div>
      <div class="card-col">
        <div class="card-col-label">Profiles</div>
        <div class="card-col-value">${t.count} profiles</div>
      </div>
    `;
    list.appendChild(el);
  });
}

function renderSettingsView() {
  const list = $('cli-status-list');
  if (!list) return;
  list.innerHTML = `
    <div class="cli-status-item">
      <div>
        <strong>Azure CLI</strong>
        <div class="text-dim text-sm">${azInstalled ? 'Installed' : 'Not Found'}</div>
      </div>
      <div>${cliVersions.az}</div>
    </div>
    <div class="cli-status-item">
      <div>
        <strong>Power Platform CLI</strong>
        <div class="text-dim text-sm">${pacInstalled ? 'Installed' : 'Not Found'}</div>
      </div>
      <div>${cliVersions.pac}</div>
    </div>
  `;
}

// --- MCP Server ---
async function mcpRefresh() {
  try {
    const status = await invoke('mcp_status');
    renderMcpStatus(status);
  } catch (e) {
    setStatus('MCP status error: ' + e);
  }

  // Load the copy-paste snippet + config path.
  try {
    const snip = await invoke('mcp_get_config_snippet');
    $('mcp-config-path').textContent = snip.config_path;
    $('mcp-config-snippet').textContent = snip.snippet;
  } catch (e) {
    $('mcp-config-snippet').textContent = '// Could not build snippet: ' + e;
  }

  // Check the signed feed for a newer server (non-blocking).
  mcpCheckServerUpdate();
}

async function mcpCheckServerUpdate() {
  const statusEl = $('mcp-update-status');
  const btn = $('mcp-update-btn');
  if (btn) btn.style.display = 'none';
  if (statusEl) statusEl.textContent = 'Checking for a newer server…';
  try {
    const info = await invoke('mcp_check_server_update');
    if (statusEl) statusEl.textContent = info.message;
    if (btn) btn.style.display = info.update_available ? '' : 'none';
  } catch (e) {
    if (statusEl) statusEl.textContent = 'Could not check the update feed: ' + e;
  }
}

async function mcpUpdateServer() {
  showOverlay('Downloading and verifying the server update…');
  try {
    const result = await invoke('mcp_update_server');
    setStatus('Server updated (' + result + '). Fully restart Claude to use it.');
    await mcpRefresh();
  } catch (e) {
    // Signature/hash failures land here — the download was rejected, nothing installed.
    setStatus('Update rejected: ' + e);
  } finally {
    hideOverlay();
  }
}

function mcpBadge(ok) {
  return ok
    ? '<span class="badge badge-ok">Yes</span>'
    : '<span class="badge badge-warn">No</span>';
}

function renderMcpStatus(status) {
  const node = status.node;
  const nodeReady = node.installed && node.meets_minimum;

  // Show the Node install guide only when it's missing or too old.
  $('mcp-node-guide').style.display = nodeReady ? 'none' : 'block';

  let nodeLabel;
  if (!node.installed) {
    nodeLabel = mcpBadge(false) + ' Not installed';
  } else if (!node.meets_minimum) {
    nodeLabel = mcpBadge(false) + ` Found ${escapeHtml(node.version)} (needs v18+)`;
  } else {
    nodeLabel = mcpBadge(true) + ` ${escapeHtml(node.version)}`;
  }

  $('mcp-status-list').innerHTML = `
    <div class="cli-status-item">
      <div>
        <strong>Node.js runtime</strong>
        <div class="text-dim text-sm">Required to run the server</div>
      </div>
      <div>${nodeLabel}</div>
    </div>
    <div class="cli-status-item">
      <div>
        <strong>Server bundled with this app</strong>
        <div class="text-dim text-sm">${escapeHtml(status.server_path || 'Not yet copied')}</div>
      </div>
      <div>${mcpBadge(status.server_present)}</div>
    </div>
    <div class="cli-status-item">
      <div>
        <strong>Installed server version</strong>
        <div class="text-dim text-sm">The server.mjs Claude will run</div>
      </div>
      <div>v${escapeHtml(status.server_version || '?')}</div>
    </div>
    ${(status.targets || []).map(t => `
    <div class="cli-status-item">
      <div>
        <strong>Registered in ${escapeHtml(t.label)}</strong>
        <div class="text-dim text-sm">${t.present ? escapeHtml(t.path) : 'Not detected on this machine'} — appears only after a full restart</div>
      </div>
      <div>${mcpBadge(t.registered)}</div>
    </div>`).join('')}
  `;
}

async function mcpAddToClaude() {
  showOverlay('Adding server to Claude...');
  try {
    const where = await invoke('mcp_register');
    setStatus('Added to: ' + where + '. Fully quit and reopen Claude to see it.');
    await mcpRefresh();
  } catch (e) {
    setStatus('Failed to add: ' + e);
  } finally {
    hideOverlay();
  }
}

async function mcpRemoveFromClaude() {
  if (!confirm('Remove the Power Platform server from your Claude config(s)?')) return;
  showOverlay('Removing server from Claude...');
  try {
    const removed = await invoke('mcp_unregister');
    setStatus(removed ? 'Removed. Restart Claude to apply.' : 'It was not registered.');
    await mcpRefresh();
  } catch (e) {
    setStatus('Failed to remove: ' + e);
  } finally {
    hideOverlay();
  }
}

// --- Skills (Claude Code) ---
async function skillsRefresh() {
  try {
    const status = await invoke('skill_status');
    $('skill-root-path').textContent = status.skills_root;
    $('skill-install-btn').textContent = status.installed ? 'Reinstall / update' : 'Install skill';
    $('skill-status-list').innerHTML = `
      <div class="cli-status-item">
        <div>
          <strong>Installed for Claude Code</strong>
          <div class="text-dim text-sm">${escapeHtml(status.install_path)}</div>
        </div>
        <div>${mcpBadge(status.installed)}</div>
      </div>
    `;
  } catch (e) {
    setStatus('Skill status error: ' + e);
  }
}

async function skillInstall() {
  showOverlay('Installing skill…');
  try {
    await invoke('skill_install');
    setStatus('Skill installed. Start a new Claude Code session to use it.');
    await skillsRefresh();
  } catch (e) {
    setStatus('Failed to install: ' + e);
  } finally {
    hideOverlay();
  }
}

async function skillRemove() {
  if (!confirm('Remove the power-automate-flows skill from ~/.claude/skills?')) return;
  showOverlay('Removing skill…');
  try {
    const removed = await invoke('skill_uninstall');
    setStatus(removed ? 'Skill removed.' : 'It was not installed.');
    await skillsRefresh();
  } catch (e) {
    setStatus('Failed to remove: ' + e);
  } finally {
    hideOverlay();
  }
}

async function skillOpenFolder() {
  try {
    await invoke('skill_open_folder');
  } catch (e) {
    setStatus('Could not open the skills folder: ' + e);
  }
}

async function skillDownload() {
  showOverlay('Packaging the skill…');
  try {
    const out = await invoke('skill_export');
    setStatus('Downloaded ' + out);
  } catch (e) {
    setStatus('Download failed: ' + e);
  } finally {
    hideOverlay();
  }
}

function escapeHtml(text) {
  const div = document.createElement('div');
  div.textContent = text;
  return div.innerHTML;
}

function escapeJsString(str) {
  return (str || '').replace(/'/g, "\\\\'").replace(/"/g, '\\\\\\"');
}

// --- Actions AZ ---
async function setDefaultAz(subscriptionId) {
  showOverlay('Switching profile...');
  try {
    await invoke('set_default_account', { subscriptionId });
    await refreshAccounts();
    setStatus('Profile switched');
  } catch (e) {
    setStatus('Error: ' + e);
  } finally {
    hideOverlay();
  }
}

async function doLogoutAz(username) {
  if (!confirm(`Logout ${username}?`)) return;
  showOverlay('Logging out...');
  try {
    await invoke('logout', { username });
    await refreshAccounts();
    setStatus('Logged out ' + username);
  } catch (e) {
    setStatus('Logout failed: ' + e);
  } finally {
    hideOverlay();
  }
}

function showDetailsAz(accountId) {
  const acc = window.accountDataMap[accountId];
  if (!acc) return;

  const content = $('details-content');
  const getRow = (label, displayVal, copyVal) => {
    return `<tr>
      <td class="label">${label}</td>
      <td class="copyable" onclick="copyToClipboard('${escapeJsString(copyVal)}', event)" title="Click to copy">${displayVal}</td>
    </tr>`;
  };

  const userType = acc.user.userType || acc.user.user_type || 'N/A';
  const cloudName = acc.cloudName || 'AzureCloud';

  content.innerHTML = `
    <table class="details-table">
      ${getRow('Name', escapeHtml(acc.name), acc.name)}
      ${getRow('Subscription ID', escapeHtml(acc.id), acc.id)}
      ${getRow('Tenant ID', escapeHtml(acc.tenantId), acc.tenantId)}
      ${acc.homeTenantId ? getRow('Home Tenant ID', escapeHtml(acc.homeTenantId), acc.homeTenantId) : ''}
      ${getRow('User', escapeHtml(acc.user.name), acc.user.name)}
      ${getRow('User Type', escapeHtml(userType), userType)}
      ${getRow('State', escapeHtml(acc.state), acc.state)}
      ${getRow('Cloud', escapeHtml(cloudName), cloudName)}
      ${getRow('Is Default', acc.isDefault ? 'Yes' : 'No', acc.isDefault ? 'Yes' : 'No')}
    </table>
  `;
  $('details-panel').style.display = 'flex';
}

// --- Actions PAC ---
async function setDefaultPac(index) {
  showOverlay('Switching PAC profile...');
  try {
    await invoke('pac_set_default_account', { index });
    await refreshAccounts();
    setStatus('Profile switched');
  } catch (e) {
    setStatus('Error: ' + e);
  } finally {
    hideOverlay();
  }
}

async function doLogoutPac(index, user) {
  if (!confirm(`Delete PAC profile for ${user}?`)) return;
  showOverlay('Deleting PAC profile...');
  try {
    await invoke('pac_logout', { index });
    await refreshAccounts();
    setStatus('Deleted profile for ' + user);
  } catch (e) {
    setStatus('Logout failed: ' + e);
  } finally {
    hideOverlay();
  }
}

function showDetailsPac(accountId) {
  const acc = window.accountDataMap[accountId];
  if (!acc) return;

  const content = $('details-content');
  const getRow = (label, displayVal, copyVal) => {
    return `<tr>
      <td class="label">${label}</td>
      <td class="copyable" onclick="copyToClipboard('${escapeJsString(copyVal)}', event)" title="Click to copy">${displayVal}</td>
    </tr>`;
  };

  content.innerHTML = `
    <table class="details-table">
      ${getRow('Profile Name', escapeHtml(acc.name || 'N/A'), acc.name || '')}
      ${getRow('Environment', escapeHtml(acc.environment), acc.environment)}
      ${getRow('User', escapeHtml(acc.user), acc.user)}
      ${getRow('Env Type', escapeHtml(acc.envType || 'N/A'), acc.envType || '')}
      ${getRow('Active', acc.isActive ? 'Yes' : 'No', acc.isActive ? 'Yes' : 'No')}
    </table>
    <div style="margin-top: 12px;">
      <a href="#" onclick="openUrl('${escapeJsString(acc.environmentUrl)}'); return false;" style="color:var(--accent-blue); text-decoration:none;">Open Environment URL</a>
    </div>
  `;
  $('details-panel').style.display = 'flex';
}

let pendingTenantMode = 'az';

// --- Shared login ---
async function doLoginAz() {
  showOverlay('Logging in... (check your browser)');
  try {
    await invoke('login', { tenant: null });
    await refreshAccounts();
    setStatus('Login successful');
  } catch (e) {
    setStatus('Login failed: ' + e);
  } finally {
    hideOverlay();
  }
}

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

function showTenantLogin(mode = 'az') {
  pendingTenantMode = mode;
  $('tenant-dialog').style.display = 'flex';
  $('tenant-input').value = '';
  $('tenant-input').focus();
}

function hideTenantLogin() {
  $('tenant-dialog').style.display = 'none';
}

async function doTenantLogin() {
  const tenant = $('tenant-input').value.trim();
  if (!tenant) {
    setStatus('Please enter a tenant ID');
    return;
  }
  hideTenantLogin();
  showOverlay(`Logging in to ${tenant}...`);
  try {
    if (pendingTenantMode === 'pac') {
      await invoke('pac_login', { tenant });
    } else {
      await invoke('login', { tenant });
    }
    await refreshAccounts();
    setStatus('Login successful');
  } catch (e) {
    setStatus('Login failed: ' + e);
  } finally {
    hideOverlay();
  }
}

function hideDetails() {
  $('details-panel').style.display = 'none';
}

function copyCommand(btn, event) {
  const code = btn.parentElement.querySelector('code');
  if (code) copyToClipboard(code.textContent, event);
}

async function openUrl(url) {
  try {
    await invoke('open_url', { url });
  } catch (e) {
    console.error('Failed to open URL', e);
  }
}

// --- App version (footer) ---
// The footer used to hardcode "v1.1.0 / Up to date", so it lied after any
// update. Read the real version from the Tauri app API instead.
async function renderAppVersion() {
  const el = document.getElementById('app-version');
  if (!el) return;
  try {
    const app = window.__TAURI__ && window.__TAURI__.app;
    if (app && app.getVersion) {
      el.textContent = 'v' + (await app.getVersion());
    } else {
      el.textContent = '';
    }
  } catch (e) {
    console.error('getVersion failed:', e);
    el.textContent = '';
  }
}

function setAppUpdateStatus(html) {
  const el = document.getElementById('app-version-status');
  if (el) el.innerHTML = html;
}

// --- Changelog / What's New ---
async function getAppVersion() {
  try {
    const app = window.__TAURI__ && window.__TAURI__.app;
    if (app && app.getVersion) return await app.getVersion();
  } catch (e) { /* ignore — version badge just won't show */ }
  return null;
}

async function renderChangelog() {
  const list = $('changelog-list');
  if (!list) return;
  if (typeof CHANGELOG === 'undefined' || !Array.isArray(CHANGELOG) || CHANGELOG.length === 0) {
    list.innerHTML = '<p class="text-dim">No changelog available.</p>';
    return;
  }

  const current = await getAppVersion();
  const groups = [
    { key: 'added', label: 'Added' },
    { key: 'changed', label: 'Changed' },
    { key: 'fixed', label: 'Fixed' },
  ];

  list.innerHTML = CHANGELOG.map(entry => {
    const isCurrent = current && entry.version === current;
    const sections = groups.map(g => {
      const items = entry[g.key];
      if (!Array.isArray(items) || items.length === 0) return '';
      const lis = items.map(t => `<li>${escapeHtml(t)}</li>`).join('');
      return `<div class="changelog-group changelog-${g.key}"><div class="changelog-group-label">${g.label}</div><ul>${lis}</ul></div>`;
    }).join('');

    return `
      <div class="settings-card changelog-entry${isCurrent ? ' changelog-current' : ''}" style="margin-bottom: 16px;">
        <div class="changelog-head">
          <h4>v${escapeHtml(entry.version)}${isCurrent ? '<span class="changelog-badge">current</span>' : ''}</h4>
          <span class="changelog-date text-dim text-sm">${escapeHtml(entry.date || '')}</span>
        </div>
        ${sections || '<p class="text-dim text-sm">No notes.</p>'}
      </div>`;
  }).join('');
}

// --- App self-update (Tauri updater) ---
async function checkForAppUpdate() {
  try {
    const updater = window.__TAURI__ && window.__TAURI__.updater;
    const process = window.__TAURI__ && window.__TAURI__.process;
    if (!updater || !updater.check) {
      setAppUpdateStatus('<span class="dot"></span> Up to date');
      return; // updater plugin not available
    }

    const update = await updater.check();
    if (!update || !update.available) {
      setAppUpdateStatus('<span class="dot"></span> Up to date');
      return;
    }

    setAppUpdateStatus(`<span class="dot warn"></span> Updating to v${update.version}…`);
    setStatus(`Update ${update.version} available — downloading...`);
    await update.downloadAndInstall();
    setAppUpdateStatus('<span class="dot warn"></span> Restarting…');
    setStatus('Update installed — restarting...');
    if (process && process.relaunch) {
      await process.relaunch();
    }
  } catch (e) {
    // Never block startup on an update problem (offline, feed not configured, etc.)
    console.error('App update check failed:', e);
    setAppUpdateStatus('<span class="dot warn"></span> Update check unavailable');
  }
}

// --- Keyboard shortcuts ---
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    hideTenantLogin();
    hideDetails();
  }
});

// --- Start ---
window.addEventListener('DOMContentLoaded', initialize);
