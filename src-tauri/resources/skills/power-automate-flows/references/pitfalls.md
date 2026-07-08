# Pitfalls

The traps that consume hours of debugging time. Each entry: the symptom, the cause, the fix.

## Quick lookup

| Symptom | Look at |
|---|---|
| "Invalid connection reference" in the designer | §"Connection reference debug ladder" |
| Flow continues after a failure with corrupt data | §"The blind runAfter trap" |
| `ConnectionAuthorizationFailed` when enabling a flow | §"Stopped flow ownership lockout" |
| Flow saves fine but errors at runtime with "exceeded nesting" | §"Nesting depth limit" |
| Tracker says Success but the flow obviously failed | §"Hard-coded success status" |
| Dataverse text field write fails on long flows | §"Payload size limits" |
| Boolean comparison silently always false | §"Stringified booleans" — see also `patterns.md` typing cheat sheet |
| Graph API returns 404 for a file you know exists | §"Path normalization" |
| `Apply to each` over a possibly-null array crashes | §"Null in ForEach" |
| Scheduled flow runs at unexpected time after DST | §"Missing time zone" |

---

## Connection reference debug ladder

The single most common deployment failure. When you see "invalid connection reference" or "Connection not found" in the designer:

1. **Confirm the alias matches.** Every action's `host.connectionName` must match a key in the envelope's top-level `connectionReferences` block. Case-sensitive. A typo like `shared_office365users_1` vs `shared_office365users` will fail silently in JSON edits and only show up when the designer loads.

2. **Confirm the `api.name` matches the connector.** The `api.name` inside each `connectionReferences` entry is the Microsoft connector identifier (`shared_commondataserviceforapps`, `shared_office365`, `shared_sharepointonline`). It's not the display name. Check `power-platform://docs/connector-catalog` for the correct values.

3. **Confirm the `connectionReferenceLogicalName` exists.** The `connection.connectionReferenceLogicalName` value (`crX_yourrefname`) must point at a real connection reference in the target solution. Run `manage_connection_reference list` and verify it's there. If not, `manage_connection_reference create` first.

4. **Confirm the underlying connection is live.** A connection reference points at a connection. If the connection has been deleted or its credential expired, the reference becomes invalid. `manage_connection list` and check `statuses[0].status == "Connected"`.

5. **Re-validate.** `validate_flow connections` — it will tell you which alias is failing.

---

## The blind runAfter trap

**Symptom:** A flow's later actions execute and write garbage data, but the run shows as "Succeeded."

**Cause:** An action with `runAfter: { "X": ["Succeeded", "Failed"] }` runs even when X failed. If you don't explicitly inspect X's status inside the action, the failure is silently swallowed.

**Fix:** Either narrow the `runAfter` to `["Succeeded"]` only (and let the failure propagate out of the scope, where Catch handles it), OR keep both states but check explicitly:

```json
"Action_after": {
  "runAfter": { "X": ["Succeeded", "Failed"] },
  "type": "Compose",
  "inputs": "@if(equals(result('X')[0]?['status'], 'Succeeded'), outputs('X'), 'fallback')"
}
```

**Audit checklist:** before any `update_definition`, grep the envelope for `"Failed"` — every occurrence should either be inside a Catch scope's `runAfter`, or paired with explicit error handling.

---

## Stopped flow ownership lockout

**Symptom:** `manage_flow enable` or `manage_flow update_definition` returns `ConnectionAuthorizationFailed` on a flow you didn't create.

**Cause:** Power Automate blocks API modifications to flows in "Stopped/Draft" state when the caller doesn't own the connection — even if the connection reference is shared. This is a documented platform restriction.

**Fixes, in order of preference:**

1. **Have the original owner enable the flow once via the portal.** A single click flips the state and your subsequent API calls work.

2. **Take ownership** via `manage_flow` action `update` with `ownerId` set to your user GUID. Requires you to be a co-owner already, OR to have admin scope.

3. **Delete and recreate** under your identity. Only viable if the flow lives in a solution you can write to. Lossy — drops run history.

4. **Rotate the connection reference** to one you own. The flow then becomes operable by you. Doesn't require deletion but requires the new connection to have the same connector consent as the old one.

---

## Nesting depth limit

**Symptom:** Flow saves and validates, but at runtime fails with "Action 'X' exceeded the maximum allowed nesting depth of 8."

**Cause:** Power Automate hard-caps nesting at 8 levels: Scope → Foreach → If → Switch case → Foreach → ... = 8 deep. Designer doesn't always count it correctly.

**Fix:** Refactor into a child flow. The recipe:

1. Identify the deepest nested chunk that's a coherent unit of work.
2. Create a new solution-aware child flow with `triggers: { "manual": { "type": "Request", "kind": "Button", "inputs": { "schema": { ... explicit input schema ... } } } }` and a `Response` action at the end with the explicit output schema.
3. In the parent, replace the deep chunk with a single "Run a Child Flow" action.
4. The child counts as 1 level in the parent's nesting, no matter how deep it goes internally.

Treat **6 as your soft ceiling**. By the time you hit 7, you're already too late to refactor cleanly.

---

## Hard-coded success status

**Symptom:** Your flow tracker table shows `status: 'Success'` for runs that obviously failed.

**Cause:** Someone wrote the tracker insert with `"item/your_status": "Success"` instead of computing it dynamically.

**Fix:** Always compute from the `errors` array:

```
"item/your_status": "@{if(empty(variables('errors')), 'Success', 'Failure')}"
```

And the tracker insert action's `runAfter` must include `["Succeeded", "Failed", "TimedOut"]` so it runs even when the Try fails. Otherwise the failure case never writes the tracker at all.

---

## Payload size limits

**Symptom:** A flow that worked for small batches fails with "The body of the request is too large" when processing larger volumes.

**Causes and fixes:**

| Limit | Where it bites | Fix |
|---|---|---|
| Dataverse text field: 50,000 chars | Writing summary JSON / error logs to a tracker column | `if(greater(length(x), 49000), substring(x, 0, 49000), x)` |
| Dataverse `Memo` field: 1,048,576 chars | Same, but rare to hit | Same truncation pattern with a higher threshold |
| HTTP action request body: ~100 MB | Calling external APIs with large attachments | Stream from blob storage instead of inlining base64 |
| Workflow expression result: 104,857,600 chars | `outputs()` of a list-rows action returning thousands of rows | `$top` to page; aggregate into a dedicated table instead of holding in memory |
| Run history per action: ~33 MB | Inputs/outputs view truncates and may fail to write | Set `runtimeConfiguration.staticResult` on test runs; use Compose with `length()` to log size only |

When in doubt: don't dump full `result()` arrays into a single text field. A flow processing 500+ items can easily generate 80K+ chars of diagnostic JSON.

---

## Stringified booleans

**Symptom:** `if(equals(triggerBody()?['active'], true), ...)` always returns the false branch even when the field is true.

**Cause:** The field came in via `@{...}` interpolation somewhere upstream. `true` got stringified to `"True"` (capital T, the .NET ToString of a bool). Now `equals("True", true)` is false.

**Fix:** Find the upstream Compose / Parse JSON / variable assignment and remove the curly braces. Use `@expression` (no braces) for boolean passthrough. For the affected comparison as a workaround: `equals(toLower(string(triggerBody()?['active'])), 'true')`.

This pairs with the typing cheat sheet in `patterns.md`. Read it before authoring any Compose action that handles booleans.

---

## Path normalization (Graph / SharePoint)

**Symptom:** A Graph drive-by-path call returns 404 for a file you can see in SharePoint.

**Causes and fixes:**

1. **Path encoding mismatch.** Graph returns `%20` for spaces in URLs but your stored field has literal spaces. Apply `decodeUriComponent()` before comparing or measuring `length()`.

2. **Wrong base.** SharePoint stores three different path forms:
   - Full URL: `https://tenant.sharepoint.com/sites/Site/Shared Documents/folder/file.docx`
   - Server-relative: `/sites/Site/Shared Documents/folder/file.docx`
   - Bare filename: `report.docx`

   Normalize to drive-relative (the part after the library root) before calling Graph:
   - Full URL → strip the drive's `webUrl` prefix
   - Server-relative → strip the server-relative library path
   - Bare filename → prepend `/`

3. **Don't `encodeUriComponent()` the whole path.** It encodes `/` to `%2F` and breaks segments. Power Automate's HTTP action handles non-ASCII (Hebrew, Cyrillic, etc.) correctly without manual encoding.

4. **Don't filter Graph list items by `UniqueId` in `$filter`.** Graph doesn't support `UniqueId` in OData. Use the drive-by-path endpoint: `GET /drives/{driveId}/root:{relativePath}?$expand=listItem($expand=fields(...))`.

---

## Null in ForEach

**Symptom:** `Apply to each` action fails with "The expression 'null' is not valid for the property 'foreach'."

**Cause:** The `foreach` expression resolved to literal `null` because the upstream property was missing (vs `[]` which means "empty array").

**Fix:** Wrap in `coalesce`:

```
"foreach": "@coalesce(outputs('List_rows')?['body/value'], createArray())"
```

Now a missing `body/value` becomes `[]` and the loop runs 0 iterations cleanly.

---

## Missing time zone

**Symptom:** Scheduled flow that should run at 4 AM local starts running at 1 AM (winter) or 2 AM (summer).

**Cause:** No `timeZone` on the Recurrence trigger; defaults to UTC. The local time you intended drifts as the user's offset changes through DST.

**Fix:** Always set `recurrence.timeZone` to a Windows time-zone name (`"Israel Standard Time"`, `"Pacific Standard Time"`, `"GMT Standard Time"` for UK, `"Central European Standard Time"`). Pair with `schedule.hours` + `schedule.minutes` to pin to a wall-clock time:

```json
"recurrence": {
  "frequency": "Day",
  "interval": 1,
  "schedule": { "hours": ["4"], "minutes": [0] },
  "timeZone": "Israel Standard Time"
}
```

Without `schedule`, the run drifts on interval arithmetic from the original `startTime` — over months it can drift hours.

---

## Stagger scheduled flows

Not a bug, but a frequent cause of platform throttling: running 4 cleanup flows simultaneously at 02:00 hammers Dataverse and SharePoint APIs. The fix is mechanical:

| Time | Flow |
|---|---|
| Every 15 min | Harvester |
| Every 20 min | Reconciler |
| Every 25 min | Stager |
| 02:00 AM | Cleanup expired |
| 03:00 AM | Cleanup staged |
| 04:00 AM | Cleanup temp |
| 05:00 AM | Health check |

The exact times don't matter — what matters is that no two flows fire on the same minute.
