# Client-side triggers

When a Dataverse model-driven form, a canvas app, or a custom web resource needs to fire a flow. These patterns sit *outside* the flow definition itself but determine whether the flow ends up reliably triggered.

## The big picture

There are three trigger surfaces:

| Surface | Trigger type | When to use |
|---|---|---|
| Dataverse model-driven form (JS) | `When an HTTP request is received` (Request trigger) | Form button, ribbon command, OnSave hook |
| Canvas app | `PowerApp (V2)` (manual trigger with `kind: "PowerAppV2"`) | Canvas app calls `PowerAutomate.Run(arg1, arg2)` |
| Power Pages / external | `When an HTTP request is received` with OAuth | External system calls a tenant-protected endpoint |

The patterns below are about wiring up the *caller* — the flow itself is just a Request-triggered or PowerApp-triggered flow created the normal way.

## Pattern: Get the flow URL from an environment variable (FetchXML)

The flow's HTTP trigger URL contains a SAS token and varies per environment. Hardcoding it in JS guarantees a broken deployment. Store it in an environment variable, look it up at runtime.

**Use FetchXML, not OData**, when querying environment variables from a Dataverse JS web resource. The OData navigation property name (`environmentvariabledefinition_environmentvariablevalue`) is case-sensitive and inconsistent across contexts. FetchXML is reliable.

```javascript
async function getFlowUrl(envVarSchemaName) {
  const fetchXml = `
    <fetch top="1">
      <entity name="environmentvariablevalue">
        <attribute name="value" />
        <link-entity name="environmentvariabledefinition"
                     from="environmentvariabledefinitionid"
                     to="environmentvariabledefinitionid"
                     link-type="inner">
          <filter>
            <condition attribute="schemaname" operator="eq" value="${envVarSchemaName}" />
          </filter>
        </link-entity>
      </entity>
    </fetch>`;

  const result = await Xrm.WebApi.retrieveMultipleRecords(
    "environmentvariablevalue",
    "?fetchXml=" + encodeURIComponent(fetchXml)
  );

  if (result.entities.length === 0) {
    throw new Error(`Environment variable ${envVarSchemaName} has no value set`);
  }
  return result.entities[0].value;
}
```

The flow's HTTP URL goes into the env var as the value. Set it once per environment after deploying the flow.

## Pattern: Deferred Trigger (form-bound actions)

Use case: clicking a button on a Dataverse form should save the form first, *then* trigger the flow with the saved data.

```javascript
async function onClickQuickSubmit(executionContext) {
  const formContext = executionContext.getFormContext();
  formContext.getAttribute("crX_pendingsubmit").setValue(true);
  await formContext.data.save();
  // OnPostSave handler reads the flag, calls the flow, clears the flag
}

async function onPostSave(executionContext) {
  const formContext = executionContext.getFormContext();
  if (!formContext.getAttribute("crX_pendingsubmit").getValue()) return;

  formContext.getAttribute("crX_pendingsubmit").setValue(false);
  // Save the cleared flag silently — but DON'T re-trigger ourselves
  formContext.data.entity.attributes.get("crX_pendingsubmit").setSubmitMode("always");

  const flowUrl = await getFlowUrl("crX_quickSubmitFlowUrl");
  const recordId = formContext.data.entity.getId().replace(/[{}]/g, "").toLowerCase();

  await fetch(flowUrl, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ recordId })
  });
}
```

Why deferred? Triggering the flow before the save completes means the flow sees stale data. The flag pattern guarantees the order: save → flow.

## Pattern: Change Detection ("Recall & Compare")

Use case: trigger the flow only if a specific field actually changed (and the user didn't undo the change in a confirmation dialog).

```javascript
const cache = new Map();

function onLoad(executionContext) {
  const formContext = executionContext.getFormContext();
  cache.set("originalStatus", formContext.getAttribute("statuscode").getValue());
}

async function onClickWorkflowAction(executionContext) {
  const formContext = executionContext.getFormContext();
  const newStatus = formContext.getAttribute("statuscode").getValue();
  if (newStatus === cache.get("originalStatus")) return; // no change, no flow

  const confirmed = await Xrm.Navigation.openConfirmDialog({
    text: "Trigger downstream workflow?", title: "Confirm"
  });
  if (!confirmed.confirmed) {
    formContext.getAttribute("statuscode").setValue(cache.get("originalStatus"));
    return;
  }

  // Now safe to trigger
  await triggerFlow(formContext.data.entity.getId());
}
```

The cache pattern works because Dataverse JS contexts are per-form-load. Closing and reopening the form refreshes the baseline.

## Pattern: Explicit Success Flag (cross-record operations)

Use case: a "swap two records" operation modifies record B from record A's form. The current record (A) doesn't change, so `OnPostSave` doesn't fire — but you still need to trigger a flow when B's update succeeds.

```javascript
async function swapAndNotify(recordAId, recordBId) {
  const flagKey = `swap_${recordAId.toLowerCase()}_${recordBId.toLowerCase()}`;
  localStorage.setItem(flagKey, "pending");

  try {
    await Xrm.WebApi.updateRecord("crX_widget", recordBId, { crX_owner: recordAId });
    localStorage.setItem(flagKey, "success");
    await triggerFlow({ swappedFrom: recordAId, swappedTo: recordBId });
  } catch (err) {
    localStorage.setItem(flagKey, "failed");
    Xrm.Navigation.openErrorDialog({ message: err.message });
  } finally {
    setTimeout(() => localStorage.removeItem(flagKey), 5000);
  }
}
```

**Always normalize GUIDs** before using them as keys: `.toLowerCase()` and strip braces. Casing varies between Dataverse contexts (`{GUID}` vs `guid` vs `GUID`).

## Don't

- **Don't `formContext.data.save()` after a WebAPI update** expecting `OnPostSave` to fire — if the form isn't dirty (which it isn't, after a WebAPI update from a popup), `save()` is a no-op. Use the localStorage pattern above instead, OR call `setSubmitMode("always")` on at least one attribute to force-dirty.

- **Don't query environment variables with OData from JS** — see the FetchXML pattern at the top. OData looks like it works in dev, then mysteriously stops working in another environment because of nav property casing.

- **Don't trigger the flow synchronously and block the UI** — `await fetch(flowUrl, { method: "POST" })` is fine, but the response often takes seconds. Show a spinner and a clear status message.

- **Don't log secrets to the browser console**. Log the flow URL only after stripping the SAS token query string (`url.split('?')[0]`).

- **Don't forget to log everything else** — the flag state at each step, the flow URL resolution, the response status, and any errors. When the flow doesn't fire, console output is the only thing you have.

## Console-friendly debug helper

Drop this into any web resource that calls flows. Pays for itself the first time something goes wrong:

```javascript
function logFlow(stage, data) {
  console.log(`[FlowTrigger] ${stage}`, data);
}

// Usage:
logFlow("env-var-lookup", { schema: "crX_quickSubmitFlowUrl" });
logFlow("flow-url-resolved", { url: flowUrl.split("?")[0] });
logFlow("flow-call-start", { recordId });
logFlow("flow-call-response", { status: response.status, ok: response.ok });
```
