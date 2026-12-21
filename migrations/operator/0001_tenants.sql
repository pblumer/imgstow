-- The operator database of the cloud profile (ADR 0064): the tenant registry.
-- It holds no data of a tenant, only where its catalog lives.
CREATE TABLE tenants (
    id TEXT PRIMARY KEY,
    -- Short name, [a-z][a-z0-9-]{1,30}; names the database, the role and the
    -- tenant's folder.
    slug TEXT NOT NULL UNIQUE,
    -- The host name the tenant is reached at, as browsers send it in `Host`.
    host TEXT NOT NULL UNIQUE,
    database_name TEXT NOT NULL UNIQUE,
    role_name TEXT NOT NULL UNIQUE,
    -- creating: database and role being made; active; disabled: refused.
    status TEXT NOT NULL CHECK (status IN ('creating', 'active', 'disabled')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
