# 0065 Provided storage and own buckets in the cloud profile

- Status: Accepted
- Date: 2026-12-21
- Requirements: DEP-04 (provided object storage or customers' own buckets), STO-02 (S3), IAM-01.6 (tenant scoping, also at the storage)
- Builds on: ADR 0047 (S3 roots and endpoint policy), ADR 0048 (managed S3 storage), ADR 0064 (tenants)

## Context

The cloud profile must offer each tenant object storage run by the operator ("provided storage"). It must also let a tenant bring buckets of its own ("bring your own storage", BYOS). The owner decided to use the repository's S3 test server as the provided storage for the test and Compose setups.

A tenant's media must not be reachable by another tenant. That has to hold at the storage too, not only in imgstow's routes.

## Decision

**Provided storage is a prefix of the operator's bucket, with a key of the tenant's own.** The operator runs `imgstow-server tenant storage <slug>`. It takes the endpoint, bucket and prefix as options, and the key from `IMGSTOW_TENANT_S3_ACCESS_KEY_ID` and `IMGSTOW_TENANT_S3_SECRET_ACCESS_KEY` in the environment, never from the command line.

The provider's access policy must limit that key to the tenant's prefix:
- the key reaches only objects below the prefix;
- it lists only within the prefix;
- it does not list buckets.

How the policy is written depends on the provider; with AWS it is an IAM policy on the prefix. The setting lives in the tenant's folder (`provided-storage.json`, 0600) and takes effect when the tenant is next opened.

**A library takes its storage from it with one request.** `POST /libraries/{id}/provided-storage` (permission `Storage`) creates a managed S3 root (ADR 0048) below the tenant's prefix, in `<prefix>/<library id>/`, using the operator's key. The key is copied into the tenant's own credential store and is never returned. A second request for the same library is refused as overlapping. `GET /system` says whether storage is provided, and the web app then offers it with one button in the S3 dialog.

**The operator's endpoint is trusted, other endpoints are not.** The cloud host refuses for tenants:
- private networks;
- plain HTTP;
- link-local addresses, such as the cloud metadata service.

A tenant's own buckets are checked against this rule before any connection, and again at DNS resolution. The provided endpoint was chosen by the operator, so it is exempt. It may lie in the operator's private network, as the test server does. The exemption covers only that exact endpoint. Using it still needs a key the provider accepts, and a tenant only ever holds its own key, limited to its own prefix.

**The test server enforces prefixes as a provider would.** `TestServer::start_with_keys` registers further keys, each limited to a prefix, and refuses everything else with `AccessDenied`. That covers objects outside the prefix, listings outside it, bucket operations and copies.

## Alternatives considered

- **One key for every tenant, separated only by imgstow's prefixes.** One bug in building a prefix would expose every tenant's media. A key per tenant moves the limit to the provider.
- **Creating the keys from imgstow.** There is no portable S3 API for creating access keys and policies. Every provider differs, and the operator's provider account would need administrative rights inside imgstow. The operator creates keys with the provider's own tools.
- **A bucket per tenant.** This is possible with the same command, by giving another bucket. It needs more administration at many providers, and a prefix with a limited key isolates just as well.

## Consequences

- `apps/server/tests/cloud.rs` and `crates/storage-s3/tests/prefix_keys.rs` show the following:
  - two tenants share one provided bucket;
  - imports land below each tenant's own prefix;
  - one tenant's key cannot list another's prefix;
  - own buckets on private, link-local or plain-HTTP endpoints are refused.
- The operator must set the provider's policy correctly. imgstow cannot check that the key reaches nothing else. The handbook gives the policy to set.
- Quotas on bytes and requests per tenant follow in M6 step 5b.
