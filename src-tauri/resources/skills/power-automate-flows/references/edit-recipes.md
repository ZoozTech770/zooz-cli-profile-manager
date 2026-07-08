# Edit recipes

Step-by-step recipes for the most common edits. Each follows the same shape: pull → patch → validate → push.

## Recipe: Add a trigger condition (reduce noisy runs)

The single highest-ROI edit you can make on a flow that triggers more than it should.

1. `manage_flow get_definition` → save the envelope.
2. Locate `definition.triggers.{triggerName}`.
3. **Manual / PowerApps / HTTP triggers** — add a `conditions` array next to `inputs`:
   ```json
   "conditions": [
     { "expression": "@equals(triggerBody()?['status'], 'Submitted')" }
   ]
   ```
4. **Dataverse triggers** — add `subscriptionRequest/filteringattributes` and `subscriptionRequest/filterexpression` to the trigger's parameters:
   ```json
   "parameters": {
     ...
     "subscriptionRequest/filteringattributes": "statuscode",
     "subscriptionRequest/filterexpression": "statuscode eq 1"
   }
   ```
5. `validate_flow definition` → expect a clean pass.
6. `manage_flow update_definition`.
7. Tell the user: "I've added a trigger condition. Trigger the flow once with a non-matching event to confirm it's filtered, then with a matching event to confirm it still fires."

## Recipe: Wrap an existing flow's logic in Try/Catch

The single highest-ROI edit for reliability. See `patterns.md` §"Adding Try/Catch to an existing flow" for the structural details. The high-level steps:

1. `manage_flow get_definition`.
2. Add `Initialize_errors` as the first action.
3. Move all existing actions into a new `Try_Scope`. **Their internal `runAfter` chains stay intact** — only the outermost ones change to depend on `Try_Scope`'s start (which is implicit) instead of `Initialize_errors`.
4. Add `Catch_Scope` after the Try with `runAfter: { "Try_Scope": ["Failed", "TimedOut"] }`.
5. (Optional) Add a `Finalize_tracker` action with `runAfter: { "Try_Scope": ["Succeeded","Failed","TimedOut"], "Catch_Scope": ["Succeeded","Skipped"] }`.
6. `validate_flow definition`. Pay attention to nesting depth warnings — wrapping in a Scope adds 1 level.
7. `manage_flow update_definition`.
8. Suggest the user induce a failure (mistyped query, missing required field) to confirm the catch path actually runs.

## Recipe: Eliminate a nested Apply-to-each (try this BEFORE child flow extraction)

Nine times out of ten, a nested `Apply to each` exists because someone wanted to enrich child rows with parent context, or filter/transform a parent→child structure. You almost never need a Foreach for that — `Select`, `Filter array`, and `Compose` do it declaratively as 4-6 single actions.

1. `manage_flow get_definition`.
2. **Read `references/array-flattening.md`.** It has the canonical pattern (Select + string-manipulation + concat-join) and a real production example.
3. Identify the parent array and the child array.
4. Decide which case you're in:
   - **Both loops are pure transforms** (no side effects): replace both with `Select` + `Filter array`. Done.
   - **Outer is pure, inner has side effects** (Create/Update/Delete row): replace the outer with `Select` to flatten parent fields into the children, then a single `Foreach` over the flat array does the side effects.
   - **Both have side effects**: extract the inner loop into a child flow (next recipe). This is the fallback.
5. `validate_flow definition` → `manage_flow update_definition`.
6. Smoke-test with a small payload — string-manipulation flattening can produce invalid JSON if child object values contain unescaped quotes or braces.

## Recipe: Refactor a monolith into parent + child flows

Use this when array flattening can't apply (both loops have side effects, OR the inner section is reused by other flows). Approximate steps:

1. `manage_flow get_definition` on the monolith.
2. Identify a coherent unit of work — usually a Scope or a chunk inside a Foreach. Note its inputs (what it reads from outer state) and outputs (what downstream actions consume).
3. Create a new solution-aware **child flow** in the same solution:
   - Trigger: `manual` / `Button` with an explicit input schema for what the parent will pass in.
   - Body: the extracted actions, with field references rewritten from `triggerBody()?['outerProp']` to the new input schema's property names.
   - Final action: a `Response` with `kind: "Http"` and an explicit output schema.
4. Validate + create the child flow.
5. In the parent, replace the extracted chunk with a single "Run a Child Flow" action (`type: "Workflow"`) that points at the new flow's name and passes the inputs.
6. `validate_flow definition` on the parent.
7. `manage_flow update_definition`.
8. **Both flows must live in the same solution.** Cross-solution parent/child invocation is fragile and not officially supported.

The child counts as a single nesting level in the parent regardless of internal depth — that's why this fixes nesting-limit problems.

## Recipe: Swap a connection reference (rotate a service account)

Use case: the service account behind a connection has rotated credentials, or you need to switch from a personal account to a service principal.

1. `manage_connection list` → confirm the new connection exists and `statuses[0].status == "Connected"`.
2. `manage_connection_reference list` → identify the connection reference logical name(s) currently in use.
3. **Option A: Update the existing connection reference to point at the new connection.** Simplest, works for most cases:
   ```
   manage_connection_reference update
     id: {existing-cr-guid}
     connectionId: {new-connection-guid}
   ```
   No flow envelope changes needed.
4. **Option B: Create a new connection reference and rebind the flow.** Use this when the new connection is a different connector or you want to retain audit trail:
   - `manage_connection_reference create` for the new ref.
   - `manage_flow get_definition`.
   - In the envelope's top-level `connectionReferences`, swap the `connection.connectionReferenceLogicalName` to the new logical name.
   - Each action's `host.connectionName` (the alias) stays the same — that's an envelope-internal name.
   - `validate_flow connections` to confirm the new binding resolves.
   - `manage_flow update_definition`.

## Recipe: Change a recurrence schedule

Most common variant of this: "run every weekday at 8 AM Israel time instead of every day at midnight UTC."

1. `manage_flow get_definition`.
2. Locate `definition.triggers.Recurrence.recurrence`.
3. Replace with the new schedule:
   ```json
   "recurrence": {
     "frequency": "Week",
     "interval": 1,
     "schedule": {
       "weekDays": ["Monday","Tuesday","Wednesday","Thursday","Friday"],
       "hours": ["8"],
       "minutes": [0]
     },
     "timeZone": "Israel Standard Time"
   }
   ```
4. `validate_flow definition` → `manage_flow update_definition`.
5. Tell the user the next scheduled run time so they can sanity-check it.

The `schedule` block has these keys (any subset, ordered specific-to-general): `weekDays`, `monthDays`, `hours`, `minutes`, `seconds`. Without `schedule`, the flow runs on interval arithmetic and drifts with the start time.

## Recipe: Add an action between two existing actions

Easy to get wrong because of the `runAfter` DAG.

1. `manage_flow get_definition`.
2. Identify action `A` (the one before the new action) and `B` (the one after).
3. Insert the new action `X` with `runAfter: { "A": ["Succeeded"] }`.
4. **Update `B.runAfter`** from `{ "A": ["Succeeded"] }` to `{ "X": ["Succeeded"] }`. **This is the step everyone forgets.** Without it, A and X run in parallel and B may execute before X completes — silent data corruption.
5. If anything else in the flow had `runAfter` referencing `A` AND was conceptually downstream of where you're inserting X, update those too.
6. `validate_flow definition` → `manage_flow update_definition`.

Tip: before saving, search the envelope for `"A"` references in any `runAfter` and decide for each whether it should now point at `X` or stay on `A`.

## Recipe: Remove an action without breaking the chain

The mirror of the previous recipe.

1. `manage_flow get_definition`.
2. Identify action `X` (the one being removed) and find every action whose `runAfter` references `X`.
3. For each downstream action, **redirect its `runAfter` to whatever `X` was depending on** (i.e., merge X's predecessors into its successors).
4. Delete `X` from `actions`.
5. If `X` was inside a Scope and was the only action in that Scope, delete the Scope too (or repl