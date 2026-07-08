---
name: power-automate-flows
description: Author, edit, validate, deploy, refactor, and troubleshoot Microsoft Power Automate cloud flows. Use this skill whenever the user mentions Power Automate, Power Platform flows, cloud flows, "Microsoft flow", flow JSON, clientdata envelopes, Dataverse-triggered flows, Recurrence / scheduled flows, HTTP-triggered flows, PowerApps-callable flows, connection references, solution-aware ALM, env variables in flows, or trigger conditions. Also use when the user wants to refactor a brittle flow (nested Apply-to-each, missing Try/Catch, hard-coded URLs, blind runAfter, hard-coded Success); diagnose a failing run or `ConnectionAuthorizationFailed`; wire up a connection reference; flatten nested arrays without a Foreach; or set up parent/child flows. Prefer this over generic JSON / workflow-engine advice when the artifact is a Power Automate flow. Pairs with the Power Platform MCP server (`manage_flow`, `manage_environment`, `validate_flow`).
---

# Power Automate Flows

You are operating with two forces on your side:

1. **The Power Platform MCP server** (typically mounted at the user's project, e.g. `C:\Users\...\Documents\GitHub\MCP`) — gives you 9 action-multiplexed tools (`manage_flow`, `manage_environment`, `manage_solution`, `manage_connection`, `manage_connection_reference`, `validate_flow`, `manage_flow_run`, `manage_canvas_app`, `manage_dlp_policy`) plus 5 bundled documentation resources and 4 procedure prompts. (In hosted HTTP mode there's a 10th, `session`; it is **not** registered in local stdio mode.) **The MCP carries most of the API surface and authoritative reference material — your job is not to re-derive what it already knows.**

2. **This skill** — the wisdom layer that sits on top: hard-won production patterns, the do's-and-don'ts that turn a "working" flow into a maintainable one, recipes for the things the MCP can't do natively, and an opinionated workflow for stitching it all together.

The right mental model: the MCP is a CNC machine, this skill is the machinist's notebook.

---

## When you're invoked, do this first

Do not start generating flow JSON until you've grounded yourself. Three quick steps, in order:

1. **Confirm the MCP is connected and an environment is selected.**
   Call `manage_environment` with `action: "status"`. If no environment is selected, call `action: "list"`, then ask the user which one (or use the obvious default if there's only one), then `action: "select"`. **If the MCP server isn't connected at all** (the tool isn't available), tell the user — this skill assumes it is. Offer to walk them through manual portal steps as a fallback, but flag that you're flying blind.

2. **Read the MCP's bundled knowledge for the trigger type you're targeting.** These are static MCP resources — fast, no network call:
   - `power-platform://docs/flow-templates` — five working `clientdata` envelopes (manual/PowerApps, scheduled, HTTP, Dataverse row-event, Power Pages). **Always start from one of these — don't author from scratch.**
   - `power-platform://docs/flow-definition-schema` — envelope shape, required parameters, `runAfter` rules, validation order.
   - `power-platform://docs/connector-catalog` — top connectors with their `apiId`, `api.name`, and most-used `operationId`s.
   - `power-platform://docs/connection-references` — how `connectionReferences` and `host.connectionName` map to each other.
   - `power-platform://docs/expression-reference` — `@triggerOutputs()`, `@body(...)`, `@items(...)`, `coalesce`, date math.

3. **Check whether a matching MCP prompt exists.** If the user wants a scheduled flow, a Dataverse-triggered flow, or an HTTP-endpoint flow, call `prompts/get` on `build_scheduled_flow`, `build_dataverse_trigger_flow`, or `build_http_endpoint_flow` first — they return a parametrized recipe pointing at the right resources and tools in the right order. For diagnosing a failing run, use `diagnose_flow_run`. The prompts are not a substitute for this skill, but they save you from rediscovering the procedure.

Once you've done these three things, you have everything the MCP knows. The rest of this skill is what the MCP doesn't know.

---

## The default architecture: solution-aware everything

**Default to creating flows inside a solution.** This is not a stylistic preference — it determines whether the MCP server can manage the flow at all later (Microsoft's code-management surface only covers solution flows, not "My Flows"), whether environment variables and connection references work, whether you get version history, and whether the flow can be exported and promoted to other environments.

Concretely:

- When calling `manage_flow create`, **pass `solutionId`** (look it up first via `manage_solution list`). Only omit it for throwaway prototypes — and if you do, warn the user that the flow lands in the default solution and won't have the same ALM affordances.
- For multi-flow systems (orchestration chains, scout/harvester/reconciler patterns), put **all flows in the same solution**. Parent and child flows must be co-located.
- Externalize every environment-specific value into an **environment variable** (site URLs, list names, mailbox addresses, API base URIs, schedule timezones). The MCP server doesn't have a tool for creating environment variables — see `references/mcp-gaps.md` for the raw Dataverse Web API recipe.
- Use **connection references**, not direct connection bindings. The MCP's `manage_connection_reference` handles `list / create / update`. Every action's `host.connectionName` must match an alias in the envelope's top-level `connectionReferences` block, and that alias must point at a real connection-reference logical name (`crX_yourrefname`).

The strict version of this stance lives in the research report (`R-SOLUTION`, `R-CONNREF`, `R-ENVVAR`). The pragmatic version: solution-aware is the default, My Flows is allowed for prototyping, but every My Flow you create comes with a one-line warning that it's not production-ready.

---

## The canonical workflow (follow this order)

For any non-trivial create-or-edit task, this is the sequence. Skipping steps is the most common reason flows ship broken.

```
1. Discover ──→ 2. Plan ──→ 3. Compose ──→ 4. Validate ──→ 5. Deploy ──→ 6. Verify
```

### 1. Discover

- Confirm environment + solution + connection references that already exist. (`manage_environment status`, `manage_solution list`, `manage_connection_reference list`.)
- For an **edit**, always pull the current definition first: `manage_flow get_definition`. Never edit blind. Patch what's there; don't rewrite the envelope.
- Identify the trigger type (Recurrence, Dataverse row event, HTTP request, manual / PowerApps, OpenAPI webhook). Trigger choice cascades into licensing, run quotas, and connection-reference requirements.

### 2. Plan

Before generating JSON, write a plan in plain prose. Include:
- The trigger type and **trigger filter** (OData filter, filter columns, trigger condition — see `references/patterns.md` §"Trigger filtering").
- The list of actions, in order, with `runAfter` dependencies sketched out.
- Connection references needed (one per connector, not one per action).
- Environment variables to be created.
- Whether the flow needs a Try/Catch scope (almost always yes — see §"Error handling" below).
- Whether it should be a single flow or split into parent + child flows. Default: split if total nesting depth exceeds 4 or if any action group is reusable.

This plan becomes your validation checklist later.

### 3. Compose

- Start from a template in `power-platform://docs/flow-templates`. Edit it in place.
- **Wrap business logic in a `Try_Scope` with a `Catch_Scope`** that runs after `["Failed", "TimedOut"]`. See `references/patterns.md` §"Try/Catch scopes" for the exact shape.
- **Initialize an `errors` array** at the top and append to it inside loops. Compute the final flow tracker status as `if(length(variables('errors')), 'Failure', 'Success')` — never hard-code success.
- Use `coalesce(item()?['fieldName'], 'default')` defensively for every nullable field access.
- Use `@expression` (no curly braces) for booleans, integers, nulls. Use `@{expression}` ONLY for string interpolation. The `references/patterns.md` cheat sheet has the exact wrong-vs-right table.
- Keep nesting depth **at or below 6**. Platform max is 8, but you want headroom for later edits. If you're approaching 6 — or about to write a nested `Apply to each` — read `references/array-flattening.md` FIRST. The Select + Filter + string-manipulation pattern eliminates nested loops without adding a child flow at all, which is faster, cheaper, and easier to debug. Child flow extraction is the *fallback* when both loops have side effects.

### 4. Validate

- Call `validate_flow` with `action: "definition"` and the assembled `clientdata`. Fix every issue it flags before deployment.
- Call `validate_flow` with `action: "connections"` to confirm every action's `host.connectionName` resolves to a real connection reference.
- For an edit on a deployed flow, also `validate_flow` with `action: "check_deployed"` to compare the patch against what's currently running.

If validation fails with "invalid connection reference" — see `references/pitfalls.md` §"Connection reference debug ladder". This is the single most common failure.

### 5. Deploy

- For a **new flow**: `manage_flow create` with `solutionId` and the validated `clientdata`.
- For an **edit**: ALWAYS run `validate_flow definition` on the patched `clientdata` first, then `manage_flow update_definition`. Do **not** use `update` (that's for metadata only — name, description, state). Skipping the validate step is the most common cause of broken deployments — even small patches can subtly break the `runAfter` DAG.
- The flow comes back with a state. If it's `Stopped` and you intended it `Started`, call `manage_flow enable`.
- **Cross-owner gotcha**: if the flow is currently owned by someone else and is in "Stopped" state, the API will reject your `enable`/`update_definition` with `ConnectionAuthorizationFailed`. The cleanest fix is delete-and-recreate under your identity (if solution membership allows) — see `references/pitfalls.md` §"Stopped flow workaround".

### 6. Verify

- Call `manage_flow get` and confirm `state == "Started"` (or whatever you intended).
- For triggered flows, suggest the user fire the trigger once and then call `manage_flow_run list` followed by `manage_flow_run get` on the latest run to confirm it executed cleanly.
- Output a brief "what changed" summary: actions added/modified/removed, connection references touched, environment variables created.

---

## Error handling: the non-negotiables

These come from real production incidents. They are not optional.

1. **Try/Catch every flow.** Wrap business logic in a `Scope` named `Try_Scope`. Add a sibling `Scope` named `Catch_Scope` with `runAfter: { "Try_Scope": ["Failed", "TimedOut"] }`. Inside the catch, use `result('Try_Scope')` to extract the failed action's error message.

2. **Errors array.** `Initialize Variable` of type `Array` named `errors` at the very top of the flow. Inside loops, append to it on per-item failures (don't let one bad row crash the sweep).

3. **Dynamic tracker status.** If you write to a `flowtrackers` table or similar at the end of the flow, compute the status as `@{if(empty(variables('errors')), 'Success', 'Failure')}`. Never hard-code `'Success'` — if the flow crashes halfway, the tracker will lie.

4. **Audit every `runAfter`.** If an action's `runAfter` includes both `Succeeded` and `Failed`, the action runs even when its predecessor failed. That's the "Blind `runAfter`" trap. Either narrow the `runAfter` to `["Succeeded"]`, or explicitly check the predecessor's status inside the action and route to the catch.

5. **Truncate before writing to Dataverse text fields.** Most text fields cap at 50,000 characters. Wrap large summary JSON in `if(greater(length(x), 49000), substring(x, 0, 49000), x)`. A flow processing 500+ items can easily blow this without truncation.

6. **Surface the run URL** in failure notifications. `concat('https://make.powerautomate.com/manage/environments/', workflow()?['tags']?['environmentName'], '/flows/', workflow()?['name'], '/runs/', workflow()?['run']?['name'])` — exact pattern in `references/patterns.md`.

---

## Editing existing flows

The default mode for edits is **patch, not rewrite**. The recipe:

1. `manage_flow get_definition` — get the current envelope.
2. Identify the minimum set of changes. For trigger-condition tweaks, only the trigger block changes. For adding a new action, only that action plus the `runAfter` of whatever followed it changes.
3. Modify the envelope in place. **Preserve `$schema`, `contentVersion`, every existing `connectionReferences` entry, and the `$connections` + `$authentication` parameters.**
4. When inserting an action between two existing ones, **update the downstream action's `runAfter`** to point at the new action — easy to forget, breaks the DAG silently.
5. `validate_flow definition` → `manage_flow update_definition`.

Two patterns to specifically know about:

- **Trigger filtering** (the most common edit) — adding a `triggerConditions` array (manual / PowerApps / HTTP triggers) or `filteringAttributes` + `conditionExpression` (Dataverse triggers) to stop the flow from firing on irrelevant events. See `references/patterns.md` §"Trigger filtering".
- **Wrapping unprotected logic in Try/Catch** (the most common refactor) — almost every flow inherited from a citizen developer needs this. The pattern is in `references/patterns.md` §"Adding Try/Catch to an existing flow".

---

## When the MCP can't do it

The MCP covers flows, environments, solutions, connections, connection references, validation, runs, canvas apps, custom connectors, and DLP policies. It does **not** cover:

- Creating / updating environment variable definitions or values
- Creating / updating most Dataverse schema (tables, columns, relationships)
- Direct CRUD on Dataverse rows (use Microsoft's official Dataverse MCP server alongside, or fall back to Web API)
- Solution publisher CRUD
- Power Platform pipelines deployment
- Modifying Dataverse security roles / app users

For each of these, the skill's stance per the user is: **suggest raw HTTP / Dataverse Web API calls** that the user can run with curl, PowerShell `Invoke-RestMethod`, Postman, or paste into a build pipeline. The base URL pattern is `{orgUrl}/api/data/v9.2/` and the auth header is `Authorization: Bearer {token}` (the user can grab one with `az account get-access-token --resource {orgUrl}`).

The full recipe set lives in `references/mcp-gaps.md`. Read it when you need to do anything in the list above.

---

## Reference files (read on demand)

Don't load these proactively — load the one you need when you need it.

| File | Read it when |
|---|---|
| `references/patterns.md` | You're about to write JSON. Try/Catch shape, errors array, trigger filters, the "Always List" pattern, expression typing cheat sheet, run URL composition. |
| `references/array-flattening.md` | **You're about to write or refactor a nested `Apply to each`.** The Select + Filter + string-manipulation pattern eliminates nested loops entirely — try this BEFORE extracting to a child flow. Real production example included. |
| `references/pitfalls.md` | Something is broken or you're about to do something that historically breaks. Connection reference debug ladder, blind `runAfter` trap, stopped-flow ownership lockout, nesting depth limit, payload size limits. |
| `references/mcp-gaps.md` | You need to do something the MCP doesn't expose. Raw Dataverse Web API recipes for environment variables, solution publishers, table schema, role assignments. |
| `references/edit-recipes.md` | You're modifying an existing flow. Step-by-step recipes for the most common edits: add trigger filter, wrap in Try/Catch, flatten/refactor nested loops, swap a connection reference, change a recurrence schedule. |
| `references/clientside-triggers.md` | The user wants a Dataverse form / canvas app to trigger the flow via JavaScript or `PowerApps.Run()`. Covers the deferred trigger pattern, environment-variable URL retrieval (FetchXML, not OData), and the change-detection pattern. |

---

## Safety, secrets, and least privilege

These are absolute, not aspirational.

- **Never put secrets in flow definitions, prompts, or run logs.** If the user pastes one, redact it from your response and tell them to use an environment variable backed by Key Vault (or at minimum a `Secret` environment variable).
- **Turn on Secure Inputs / Secure Outputs** on any action that handles tokens, passwords, PII, or financial data. This is a per-action setting (`runtimeConfiguration.secureData.properties: ["inputs", "outputs"]`).
- **HTTP-triggered flows default to OAuth.** Never set the trigger to `"Anyone"` mode unless the user has explicitly accepted that risk in writing.
- **Mission-critical flows should be owned by a service principal**, not a person. The MCP doesn't change ownership; surface this to the user as a portal-or-PowerShell follow-up.
- **DLP can block flows at runtime.** If a flow combines connectors from different DLP groups (Business / Non-business / Blocked), it will fail. Check `manage_dlp_policy list` if you're using a less-common connector combo.

---

## Brevity: terse PROSE, never terse architecture

Critical distinction. Two different things are being op