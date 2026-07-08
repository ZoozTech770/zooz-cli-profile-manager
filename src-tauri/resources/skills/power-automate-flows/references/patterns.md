# Patterns

Concrete code patterns for things you do over and over when authoring flows. Copy-and-adapt, don't re-derive.

## Try/Catch scopes

The non-negotiable wrapper for any flow with side effects.

```json
{
  "actions": {
    "Initialize_errors": {
      "runAfter": {},
      "type": "InitializeVariable",
      "inputs": { "variables": [{ "name": "errors", "type": "Array", "value": [] }] }
    },
    "Try_Scope": {
      "runAfter": { "Initialize_errors": ["Succeeded"] },
      "type": "Scope",
      "actions": {
        "Your_Business_Logic_Here": {
          "runAfter": {},
          "type": "..."
        }
      }
    },
    "Catch_Scope": {
      "runAfter": { "Try_Scope": ["Failed", "TimedOut"] },
      "type": "Scope",
      "actions": {
        "Append_to_errors": {
          "runAfter": {},
          "type": "AppendToArrayVariable",
          "inputs": {
            "name": "errors",
            "value": {
              "scope": "Try_Scope",
              "error": "@{result('Try_Scope')}",
              "runUrl": "@{concat('https://make.powerautomate.com/manage/environments/', workflow()?['tags']?['environmentName'], '/flows/', workflow()?['name'], '/runs/', workflow()?['run']?['name'])}"
            }
          }
        }
      }
    },
    "Finalize_tracker": {
      "runAfter": { "Try_Scope": ["Succeeded", "Failed", "TimedOut"], "Catch_Scope": ["Succeeded", "Skipped"] },
      "type": "OpenApiConnection",
      "inputs": {
        "host": { "connectionName": "shared_commondataserviceforapps", "operationId": "CreateRecord", "apiId": "/providers/Microsoft.PowerApps/apis/shared_commondataserviceforapps" },
        "parameters": {
          "entityName": "your_flowtrackers",
          "item/your_status": "@{if(empty(variables('errors')), 'Success', 'Failure')}",
          "item/your_summary": "@{string(variables('errors'))}",
          "item/your_runid": "@{workflow()?['run']?['name']}"
        },
        "authentication": "@parameters('$authentication')"
      }
    }
  }
}
```

Why each piece:
- `Initialize_errors` first so the `errors` array is in scope for both Try and Catch.
- `Try_Scope` is a `Scope` action — it groups everything but runs as a unit.
- `Catch_Scope.runAfter` includes both `Failed` AND `TimedOut`. Forgetting `TimedOut` means timeout failures silently skip the catch.
- `Finalize_tracker.runAfter` covers all four terminal states. The catch's `Skipped` is intentional — when the try succeeds, the catch is skipped, and you still want the tracker.
- The status expression: `if(empty(variables('errors')), 'Success', 'Failure')`. This is the correct check — `length(variables('errors'))` returns 0 (falsy in JS but **truthy in Power Automate expressions**), so use `empty()`.

## Expression typing cheat sheet

The single biggest source of silent bugs.

| Data type | ✅ Use | ❌ Wrong | Why wrong matters |
|---|---|---|---|
| Boolean | `"@outputs('A')?['flag']"` | `"@{outputs('A')?['flag']}"` | Curly braces force string interpolation — `true` becomes `"True"` (string). `equals(field, true)` then returns false forever. |
| Integer | `"@outputs('A')?['count']"` | `"@{outputs('A')?['count']}"` | `123` becomes `"123"`. Numeric comparisons fail; sums concatenate. |
| Null | `"@null"` | `"@{null}"` | `null` becomes `""` (empty string). `if(equals(x, null), ...)` never fires. |
| String concatenation | `"Hello @{name}"` | `"@concat('Hello ', name)"` | Both work, but `@{...}` is idiomatic for templated strings. |
| Object/array passthrough | `"@triggerBody()"` | `"@{triggerBody()}"` | Curly braces stringify the whole object. |

Rule of thumb: **`@{...}` only when you want a string. For everything else, `@expr`.**

## Null-safe field access

Three patterns, in order of preference:

```
@coalesce(item()?['fieldName'], 'default_value')          # safest — never crashes
@if(empty(item()?['fieldName']), 'default', item()?['fieldName'])   # when you need a different default by type
@items('Loop')?['nested']?['child']                       # ?[] traverses safely; missing keys return null instead of crashing
```

For arrays:

```
@coalesce(item()?['children'], createArray())             # makes ForEach iterate 0 times instead of crashing
```

**Never pass raw `null` to a `Foreach` input.** `[]` (empty array) gracefully skips. `null` crashes.

## Trigger filtering

The most underused performance-and-correctness lever. Choose based on trigger type:

### Manual / PowerApps / HTTP triggers

Use `triggerConditions` — an array of expressions evaluated before the flow starts. The flow doesn't even appear in run history if these return false.

```json
"triggers": {
  "manual": {
    "type": "Request",
    "kind": "PowerAppV2",
    "inputs": { "schema": { "type": "object", "properties": { "id": { "type": "string" } } } },
    "conditions": [
      { "expression": "@startsWith(triggerBody()?['id'], 'INV-')" }
    ]
  }
}
```

### Dataverse row events

Use `filteringAttributes` (only fire on specific column changes) and `subscriptionRequest.filterExpression` (OData filter):

```json
"triggers": {
  "When_a_row_is_modified": {
    "type": "OpenApiConnectionWebhook",
    "inputs": {
      "host": {
        "connectionName": "shared_commondataserviceforapps",
        "operationId": "SubscribeWebhookTrigger",
        "apiId": "/providers/Microsoft.PowerApps/apis/shared_commondataserviceforapps"
      },
      "parameters": {
        "subscriptionRequest/message": 3,
        "subscriptionRequest/entityname": "account",
        "subscriptionRequest/scope": 4,
        "subscriptionRequest/filteringattributes": "statuscode,creditlimit",
        "subscriptionRequest/filterexpression": "statuscode eq 1 and creditlimit gt 10000"
      }
    }
  }
}
```

`filteringAttributes` and `filterExpression` work together — the trigger only fires when one of the listed columns changes AND the filter expression matches. Without these, you get a run for every modify, which gets expensive fast.

### Recurrence triggers

There's no filter — the schedule IS the filter. But pin the time zone explicitly:

```json
"triggers": {
  "Recurrence": {
    "type": "Recurrence",
    "recurrence": {
      "frequency": "Day",
      "interval": 1,
      "schedule": { "hours": ["4"], "minutes": [0] },
      "timeZone": "Israel Standard Time"
    }
  }
}
```

Without `timeZone`, the flow runs in UTC and drifts after DST shifts. Without the `schedule` block, it runs on interval arithmetic from the `startTime` and drifts further.

## The "Always List" pattern (variable-free ID resolution in loops)

The problem: inside `Apply to each` you need to look up or create a record and use its ID downstream. `Set Variable` doesn't work safely with concurrency > 1 because variables are flow-scoped, not iteration-scoped.

The fix: query → conditionally create → query again → use `first()` to extract.

```json
"For_each_input": {
  "type": "Foreach",
  "foreach": "@triggerBody()?['items']",
  "actions": {
    "List_existing": {
      "runAfter": {},
      "type": "OpenApiConnection",
      "inputs": {
        "parameters": {
          "entityName": "contacts",
          "$filter": "emailaddress1 eq '@{items('For_each_input')?['email']}'",
          "$top": 1
        }
      }
    },
    "If_missing": {
      "runAfter": { "List_existing": ["Succeeded"] },
      "type": "If",
      "expression": { "equals": ["@length(outputs('List_existing')?['body/value'])", 0] },
      "actions": {
        "Create_contact": {
          "type": "OpenApiConnection",
          "inputs": {
            "parameters": { "entityName": "contacts", "item/emailaddress1": "@items('For_each_input')?['email']" }
          }
        }
      }
    },
    "List_again": {
      "runAfter": { "If_missing": ["Succeeded"] },
      "type": "OpenApiConnection",
      "inputs": {
        "parameters": {
          "entityName": "contacts",
          "$filter": "emailaddress1 eq '@{items('For_each_input')?['email']}'",
          "$top": 1
        }
      }
    },
    "Compose_id": {
      "runAfter": { "List_again": ["Succeeded"] },
      "type": "Compose",
      "inputs": "@first(outputs('List_again')?['body/value'])?['contactid']"
    }
  }
}
```

The cost is one extra query per iteration. The benefit is that the pattern is concurrency-safe and stateless — you can crank up `runtimeConfiguration.concurrency.repetitions` without race conditions.

## Switch over nested If

If you have 3+ branches, use `Switch`:

```json
"Switch_on_status": {
  "type": "Switch",
  "expression": "@triggerBody()?['status']",
  "cases": {
    "Submitted": { "case": "Submitted", "actions": { ... } },
    "Approved":  { "case": "Approved",  "actions": { ... } },
    "Rejected":  { "case": "Rejected",  "actions": { ... } }
  },
  "default": { "actions": { ... } }
}
```

Beyond ~3 branches, nested `If` becomes unreadable and hard to extend. `Switch` is also faster to render in the designer.

## Run URL composition (for notifications)

The single most useful expression for a Catch scope. Drop this into a Teams message or email so anyone can click straight to the failed run:

```
@{concat(
  'https://make.powerautomate.com/manage/environments/',
  workflow()?['tags']?['environmentName'],
  '/flows/',
  workflow()?['name'],
  '/runs/',
  workflow()?['run']?['name']
)}
```

`workflow()?['name']` is the flow's GUID, not its display name. `workflow()?['tags']?['xrmInstanceName']` gives the Dataverse org name when present.

## Reading an environment variable from inside a flow

There is **no `environment(...)` expression function in Power Automate.** Don't invent one. The correct pattern is a `List Rows` against `environmentvariablevalues`, joined to `environmentvariabledefinitions` to fall back to the default value when no per-environment override is set.

```json
"List_envvar_value": {
  "runAfter": {},
  "type": "OpenApiConnection",
  "inputs": {
    "host": {
      "connectionName": "shared_commondataserviceforapps",
      "operationId": "ListRecords",
      "apiId": "/providers/Microsoft.PowerApps/apis/shared_commondataserviceforapps"
    },
    "parameters": {
      "entityName": "environmentvariablevalues",
      "$filter": "environmentvariabledefinitionid/schemaname eq 'crX_yourEnvVarSchema'",
      "$expand": "environmentvariabledefinitionid($select=defaultvalue,type)",
      "$top": 1
    },
    "authentication": "@parameters('$authentication')"
  }
},
"Co