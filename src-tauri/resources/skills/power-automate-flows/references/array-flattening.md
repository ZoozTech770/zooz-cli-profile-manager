# Array flattening — eliminate nested Apply-to-each entirely

The single most important refactoring move in Power Automate. Before reaching for "extract to a child flow," try this — it removes the nested loop without adding a new flow at all.

## The principle

A nested `Apply to each` (Foreach inside a Foreach) is almost always a sign that you're processing a parent→child array structure imperatively. Power Automate has three array-processing actions that operate **declaratively** — no loop, no per-item state, no concurrency hazards:

- **`Select`** (data operations) — projects each item in an array into a new shape.
- **`Filter array`** / `Query` — keeps only items matching a condition.
- **`Compose` + `join()` / `split()` / `concat()`** — string-level flattening when shape doesn't fit Select.

These run as a single action regardless of array length. A million-row Select is one action call; a million-row Foreach is a million action calls.

## Pattern: flatten parent → child arrays into a single flat array

The classic case: you have `[{vendorId, paymentLines: [{...}, {...}]}, ...]` and you want `[{vendorId, ...lineFields}, ...]`. The naive solution is two Foreach loops. The right solution is Select + string manipulation + Compose.

The recipe (real production example, slightly adapted):

```json
{
  "Compose_Parse_Input": {
    "runAfter": {},
    "type": "Compose",
    "inputs": "@json(triggerBody()?['text'])"
  },
  "Compose_Get_Vendors": {
    "runAfter": { "Compose_Parse_Input": ["Succeeded"] },
    "type": "Compose",
    "inputs": "@outputs('Compose_Parse_Input')?['body']?['data']?['structured_output']?['vendors_payments']"
  },
  "Select_Enrich_Lines": {
    "runAfter": { "Compose_Get_Vendors": ["Succeeded"] },
    "type": "Select",
    "inputs": {
      "from": "@outputs('Compose_Get_Vendors')",
      "select": "@if(greater(length(coalesce(item()?['payment_lines'],json('[]'))),0),replace(replace(replace(string(item()?['payment_lines']),'}',concat(',\"Vendor_ID\":\"',item()?['vendor_id'],'\"}')),']',''),'[',''),'')"
    }
  },
  "Filter_NonEmpty": {
    "runAfter": { "Select_Enrich_Lines": ["Succeeded"] },
    "type": "Query",
    "inputs": {
      "from": "@body('Select_Enrich_Lines')",
      "where": "@not(equals(item(),''))"
    }
  },
  "Compose_Flatten": {
    "runAfter": { "Filter_NonEmpty": ["Succeeded"] },
    "type": "Compose",
    "inputs": "@json(concat('[',join(body('Filter_NonEmpty'),','),']'))"
  },
  "Select_Extract_Fields": {
    "runAfter": { "Compose_Flatten": ["Succeeded"] },
    "type": "Select",
    "inputs": {
      "from": "@outputs('Compose_Flatten')",
      "select": {
        "Vendor ID": "@item()?['Vendor_ID']",
        "DocumentNo": "@item()?['DocumentNo']",
        "FC": "@item()?['FC']"
      }
    }
  }
}
```

What each step does:

| Step | What | Why |
|---|---|---|
| `Compose_Parse_Input` | `@json(triggerBody()?['text'])` — parse raw JSON | Get a navigable object instead of a string |
| `Compose_Get_Vendors` | Extract the parent array | Have an array of `{vendor_id, payment_lines: [...]}` to feed Select |
| `Select_Enrich_Lines` | **Per parent**, stringify the `payment_lines` array, then use `replace()` to inject the parent's `Vendor_ID` into every child object before the closing `}`. Strip the outer `[` and `]` so each becomes a comma-separated chunk of objects. | This is where the magic happens — Select projects in parallel, and string manipulation lets us inject parent context into each child without a nested Foreach. |
| `Filter_NonEmpty` | `Query` (Filter array) drops parents whose `payment_lines` was empty (and thus produced an empty string). | Otherwise the next concat would have `,,` artifacts. |
| `Compose_Flatten` | `@json(concat('[', join(..., ','), ']'))` | Glue the per-parent comma-separated chunks into one big array, then re-parse as JSON. |
| `Select_Extract_Fields` | Project to just the fields the downstream needs. | Keeps the shape clean and reduces payload size. |

The whole thing runs as 6 actions regardless of input size — no loop. A naive double-Foreach version would run as `parents × avg(children)` actions.

## When to use which technique

| Situation | Use |
|---|---|
| Project / reshape every item in an array | `Select` |
| Keep only items matching a predicate | `Filter array` (action `Query` in JSON) |
| Combine an array of strings into one | `join(arr, sep)` inside Compose |
| Split a string back into an array | `split(str, sep)` inside Compose |
| Inject parent context into children before flattening | `Select` + `replace()` (string manipulation), then `Compose` + `concat('[',join(...),']')` (the pattern above) |
| Need exactly one Foreach but the inner loop is independent of outer | Outer Foreach with concurrency, inner replaced by `Select` |
| Per-iteration side effect (Create/Update Dataverse row) | Single `Apply to each` is fine — these can't be batched into Select |

## Refactoring decision tree

When you see a nested `Foreach` and want to eliminate it:

1. **Are both loops side-effect-free (just transforming data)?**
   → Replace both with `Select` + `Filter array`. Done.

2. **Is the outer loop side-effect-free but the inner loop has Create/Update/Delete actions?**
   → Replace the outer with `Select` to flatten parent context into the children, then a single `Foreach` over the flat array does the side effects.

3. **Both loops have side effects?**
   → Now consider extracting the inner loop into a child flow. That's the fallback — and it's still better than nesting, but it adds a flow to maintain.

The "extract to child flow" recipe in `edit-recipes.md` is for case 3 only. For cases 1 and 2, flattening is faster, cheaper, and easier to debug because everything is in one flow.

## Common gotchas

- **Strings in Select must be valid JSON when parsed back.** If the child object has unescaped quotes or curly braces in its values, the `replace()` injection will produce invalid JSON. Test with `@json(...)` first to see if it parses.
- **`Filter array` in JSON is `"type": "Query"`**, not `"Filter"`. Easy to look up the wrong type and silently fail.
- **`@item()` inside Select refers to the current array element**, not to the outer Foreach context. If you're inside a Select, you cannot reference an outer Foreach's `@items('OuterLoop')`.
- **`Select` is an `inputs.select` object that can be either a string (whole-item projection) or an object (field-by-field).** The string form is what enables the string-manipulation trick.
- **Don't try this pattern when the children have heavily nested or variable shapes.** The string injection only works when the children are flat. For deeply nested children, fall back to the child-flow extraction.
