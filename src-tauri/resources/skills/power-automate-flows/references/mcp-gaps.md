# MCP gaps — raw HTTP recipes

The Power Platform MCP server covers flows, environments, solutions, connections, connection references, validation, runs, canvas apps, custom connectors, and DLP policies. For everything else, fall through to the Dataverse Web API directly.

## How to authenticate (one-time setup)

The user grabs an access token with Azure CLI (the same auth path the MCP itself uses):

```powershell
$orgUrl = "https://yourorg.crm.dynamics.com"
$token = az account get-access-token --resource $orgUrl --query accessToken -o tsv
```

Then every request:

```
GET {orgUrl}/api/data/v9.2/{resource}
Authorization: Bearer {token}
Accept: application/json
OData-MaxVersion: 4.0
OData-Version: 4.0
Prefer: odata.include-annotations="*"
```

For mutations, also: `Content-Type: application/json`.

The MCP can give you the orgUrl: call `manage_environment status` and read `environment.orgUrl`.

---

## Environment variables

The MCP doesn't expose tools for environment variable definitions or values. These are Dataverse rows in `environmentvariabledefinitions` and `environmentvariablevalues` tables.

### List all environment variable definitions in a solution

```
GET {orgUrl}/api/data/v9.2/environmentvariabledefinitions?$filter=solutionid/uniquename eq 'YourSolution'&$expand=environmentvariabledefinition_environmentvariablevalue($select=value)
```

### Create a new environment variable definition

```
POST {orgUrl}/api/data/v9.2/environmentvariabledefinitions
Content-Type: application/json

{
  "schemaname": "crX_yourEnvVarSchema",
  "displayname": "Site URL",
  "type": 100000000,
  "defaultvalue": "https://example.com",
  "SolutionUniqueName": "YourSolution"
}
```

`type` values: `100000000` = String, `100000001` = Number, `100000002` = Boolean, `100000003` = JSON, `100000004` = Data Source, `100000005` = Secret.

### Set a per-environment value (overrides the default)

```
POST {orgUrl}/api/data/v9.2/environmentvariablevalues
Content-Type: application/json

{
  "schemaname": "crX_yourEnvVarSchema",
  "value": "https://prod.example.com",
  "EnvironmentVariableDefinitionId@odata.bind": "/environmentvariabledefinitions({definition-guid})"
}
```

### Read an environment variable from inside a flow

The flow uses Dataverse "List Rows" against `environmentvariablevalues`, joined to `environmentvariabledefinitions`:

```
operationId: ListRecords
entityName: environmentvariablevalues
$filter: environmentvariabledefinitionid/schemaname eq 'crX_yourEnvVarSchema'
$expand: environmentvariabledefinitionid($select=defaultvalue,type)
$top: 1
```

Then in a Compose: `@coalesce(first(outputs('List_envvar_value')?['body/value'])?['value'], first(outputs('List_envvar_value')?['body/value'])?['environmentvariabledefinitionid']?['defaultvalue'])` — falls back to the default if no per-environment override exists.

**Use `FetchXML`, not OData, when looking up by schema name from JavaScript / Dataverse webresources** — OData navigation property casing is inconsistent across contexts. From inside a flow's "List Rows" action OData is fine.

---

## Solution publishers

Required when creating a brand-new solution. The MCP doesn't expose publisher CRUD.

### List publishers

```
GET {orgUrl}/api/data/v9.2/publishers?$select=uniquename,friendlyname,customizationprefix
```

### Create a publisher (one-time per partner / project)

```
POST {orgUrl}/api/data/v9.2/publishers
Content-Type: application/json

{
  "uniquename": "yourpublisher",
  "friendlyname": "Your Publisher",
  "customizationprefix": "crX",
  "customizationoptionvalueprefix": 12345
}
```

The `customizationprefix` becomes the `crX_` prefix on every component (envvar schema names, connection ref logical names, custom table names). Pick something short and project-specific.

---

## Dataverse table CRUD

The MCP intentionally doesn't ship generic Dataverse data tools — Microsoft has an official Dataverse MCP server for that (`https://github.com/microsoft/PowerApps-Tooling`). If the user can install it, prefer that. Otherwise:

### List rows with filter

```
GET {orgUrl}/api/data/v9.2/{entitysetname}?$filter={odata-filter}&$select={cols}&$top=100
```

Entity set names are the plural form (`accounts`, `contacts`, `cr72c_invoices`). The OData metadata at `{orgUrl}/api/data/v9.2/$metadata` lists them all.

### Create

```
POST {orgUrl}/api/data/v9.2/{entitysetname}
Prefer: return=representation

{ "name": "Acme", "creditlimit": 50000 }
```

`Prefer: return=representation` makes the response include the created row.

### Update

```
PATCH {orgUrl}/api/data/v9.2/{entitysetname}({guid})
If-Match: *

{ "creditlimit": 75000 }
```

`If-Match: *` means "update only if exists." Without it, PATCH will upsert.

### Delete

```
DELETE {orgUrl}/api/data/v9.2/{entitysetname}({guid})
```

### Bind a lookup field

```json
{
  "name": "Contoso Subsidiary",
  "parentaccountid@odata.bind": "/accounts({parent-guid})"
}
```

The `@odata.bind` suffix on the navigation property name is how you set lookups in Dataverse Web API.

---

## Table schema (creating columns / tables)

Heavy lifting — usually you do this in the maker portal, not the API. But for scripted setup:

### Create a custom column

```
POST {orgUrl}/api/data/v9.2/EntityDefinitions(LogicalName='account')/Attributes
Content-Type: application/json

{
  "@odata.type": "Microsoft.Dynamics.CRM.StringAttributeMetadata",
  "LogicalName": "crX_externalref",
  "SchemaName": "crX_ExternalRef",
  "DisplayName": { "LocalizedLabels": [{ "Label": "External Reference", "LanguageCode": 1033 }] },
  "MaxLength": 100,
  "RequiredLevel": { "Value": "None" }
}
```

Add to a solution after creation:

```
POST {orgUrl}/api/data/v9.2/AddSolutionComponent
Content-Type: application/json

{
  "ComponentId": "{column-metadata-id}",
  "ComponentType": 2,
  "SolutionUniqueName": "YourSolution",
  "AddRequiredComponents": false
}
```

`ComponentType: 2` = attribute. Other common values: 1 = entity, 9 = optionset, 29 = workflow (a flow), 60 = system form, 65 = web resource.

For relationships, optionsets, and complex types — refer the user to the Dataverse Web API docs at `https://learn.microsoft.com/power-apps/developer/data-platform/webapi/create-update-entity-definitions-using-web-api`.

---

## App users (service principal as Dataverse user)

To let a service principal call Dataverse, register it as an "Application User" in the environment:

```
POST {orgUrl}/api/data/v9.2/systemusers
Content-Type: application/json

{
  "applicationid": "{app-registration-client-id}",
  "businessunitid@odata.bind": "/businessunits({root-bu-guid})"
}
```

Then assign a security role:

```
POST {orgUrl}/api/data/v9.2/systemusers({user-guid})/systemuserroles_association/$ref
Content-Type: application/json

{ "@odata.id": "{orgUrl}/api/data/v9.2/roles({role-guid})" }
```

The root business unit GUID is in `manage_environment status` output (or `GET /businessunits?$filter=parentbusinessunitid eq null`).

---

## Power Platform pipelines deployment

Pipelines deployment is portal-driven (`https://make.powerautomate.com` → Solutions → Pipelines). The MCP can `manage_solution export` and `manage_solution import` between environments directly, which is often enough — but pipelines add approval gates, environment variable mapping, and connection-reference rebinding for free.

If the user needs scripted CI/CD instead, recommend:
- **Power Platform CLI** (`pac`): `pac solution export`, `pac solution unpack`, `pac solution pack`, `pac solution import`. The unpacked YAML format is git-friendly.
- **Azure DevOps Power Platform Build Tools** (extension on the marketplace): publishes pre-built tasks for the same pac commands.
- **GitHub Actions for Power Platform**: same building blocks as DevOps.

---

## Security roles

The MCP doesn't expose security role CRUD. Common operations:

### List roles in an environment

```
GET {orgUrl}/api/data/v9.2/roles?$filter=businessunitid/parentbusinessunitid eq null&$select=name,roleid
```

(Filter to root BU only, otherwise you get a copy per BU.)

### Assign a role to a user

```
POST {orgUrl}/api/data/v9.2/systemusers({user-guid})/systemuserroles_association/$ref

{ "@odata.id": "{orgUrl}/api/data/v9.2/roles({role-guid})" }
```

### Custom roles with table-level privileges

The schema is heavy — `roleprivileges` joining `roles` to `privileges`. Defer to the maker portal unless the user is scripting environment provisioning end-to-end.

---

## When to push back to the portal instead

For things the MCP doesn't cover AND that are touchy / one-time / heavily audited, point the user at the portal click-path rather than handing them raw HTTP. Examples:

- **Activating a flow you don't own** → portal: `make.powerautomate.com` → My flows → filter by owner → ask owner to turn on.
- **Setting up a new managed environment** → admin center: `admin.powerplatform.microsoft.com` → Environments → New → check "Managed".
- **Granting Power Platform admin role** → Entra portal: `entra.microsoft.com` → Roles & admins → Power Platform Administrator.
- **Configuring a custom connector OAuth flow** → portal: Custom connectors → create from blank → security tab. The OAuth secret would have to live somewhere; the portal handles that for you.

The pattern: **scriptable + repeated → API. One-time + audited → portal.**
