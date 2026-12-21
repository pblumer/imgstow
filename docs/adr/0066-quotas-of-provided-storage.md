# 0066 Quotas of the provided storage

- Status: Accepted
- Date: 2026-12-21
- Requirements: DEP-04 (cloud profile), STO-03 (measured usage), IAM-01.6 (per-tenant quotas)
- Builds on: ADR 0050 (measured usage), ADR 0064 (tenants), ADR 0065 (provided storage)

## Context

The operator pays for the provided storage. The specification asks for quotas per tenant and for usage measured in bytes and requests. A tenant that fills the storage or floods it with requests must not burden the operator or the other tenants without limit.

## Decision

**Two quotas per tenant, kept in the operator registry:**
- bytes stored below the tenant's prefix;
- requests per day (UTC) to the provided storage.

`imgstow-server tenant quota <slug> --storage-mb N --requests-per-day N` sets them. The value `none` removes a limit. `tenant list` shows them. A served tenant picks up changes with the next reading of the registry, within 15 seconds, without being reopened.

**Enforced where the storage is used.** The S3 provider of each tenant carries the tenant's quota. Before every request to the provided storage it counts the request and refuses once the day's requests are used up. Before every upload it checks the size against the free bytes.

Refusals are `quota_exceeded` errors (HTTP 507) with a plain reason. An import or transfer reports them per medium, as it does other errors. Cleaning up an unfinished multipart upload is never refused. The tenant's own buckets are not counted, because their cost is the tenant's.

**Bytes are measured at the provider.** The tenant's prefix is listed when the tenant opens and every hour after that. Successful uploads are added in between. Deletes only show at the next measurement, so the count errs on the high side, and a nearly full tenant is refused early rather than late. Until the first measurement, no upload is refused for size. The measuring requests are the operator's and count toward no quota.

**Tenants see their usage.** `GET /system` returns `provided_quota` with:
- the limits;
- the stored bytes;
- today's requests.

The settings show them under "Storage of this service".

## Alternatives considered

- **Bytes from the catalog.** The catalog does not see objects it has not cataloged, such as an interrupted upload or files from before a restore, but the provider bills for them. The listing is what the operator pays for.
- **Counting deletes at once.** That would need the size of every deleted object, at the cost of one more request per delete. The hourly measurement corrects the count.
- **Quotas in the tenant's own database.** The tenant's administrators could change them there. The registry belongs to the operator.

## Consequences

- `quotas_limit_the_provided_storage` (`apps/server/tests/cloud.rs`) shows the following:
  - existing objects are measured;
  - a full prefix refuses every medium of an import;
  - more room applies at once;
  - used-up requests refuse with 507.
- Request counts live in memory. A restart of the cloud host starts the day's count again. The limit protects against floods within a day; it is not a billing record.
- Several cloud hosts in front of one provided storage would each count their own requests. Until that is needed, one host serves a tenant.
