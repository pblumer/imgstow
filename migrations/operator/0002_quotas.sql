-- Quotas of a tenant's provided storage (ADR 0066); NULL: unlimited.
ALTER TABLE tenants ADD COLUMN quota_storage_bytes BIGINT CHECK (quota_storage_bytes >= 0);
ALTER TABLE tenants ADD COLUMN quota_requests_per_day BIGINT CHECK (quota_requests_per_day >= 0);
