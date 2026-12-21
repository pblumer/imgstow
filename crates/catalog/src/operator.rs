//! The operator database of the cloud profile (ADR 0064): the registry of
//! tenants. Each tenant has a PostgreSQL database and a role of its own; the
//! role alone may connect to the database and owns everything in it. The
//! registry knows where a tenant's catalog lives, never what is in it.

use crate::postgres::{options, safe};
use imgstow_application::s3::Secret;
use imgstow_application::{AppError, AppResult};
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use std::time::Duration;

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations/operator");

/// State of a tenant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TenantStatus {
    /// Database and role are being made (or making them failed halfway).
    Creating,
    Active,
    /// Refused: requests get no answer from it, its data is kept.
    Disabled,
}

impl TenantStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Creating => "creating",
            Self::Active => "active",
            Self::Disabled => "disabled",
        }
    }

    fn parse(value: &str) -> AppResult<Self> {
        match value {
            "creating" => Ok(Self::Creating),
            "active" => Ok(Self::Active),
            "disabled" => Ok(Self::Disabled),
            other => Err(AppError::Internal(format!("unknown tenant status {other:?}"))),
        }
    }
}

/// A tenant in the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tenant {
    pub id: String,
    pub slug: String,
    pub host: String,
    pub database: String,
    pub role: String,
    pub status: TenantStatus,
    /// RFC 3339.
    pub created_at: String,
    /// Bytes the tenant may keep in its provided storage; `None`: unlimited.
    pub quota_storage_bytes: Option<u64>,
    /// Requests per day (UTC) to its provided storage; `None`: unlimited.
    pub quota_requests_per_day: Option<u64>,
}

/// A new tenant and the password of its role. The password is shown here
/// once; the caller keeps it where the server finds it.
pub struct CreatedTenant {
    pub tenant: Tenant,
    pub password: Secret,
}

/// Checks a tenant's short name: 2 to 31 characters, lower-case letters,
/// digits and hyphens, starting with a letter, not ending with a hyphen.
pub fn check_slug(slug: &str) -> AppResult<()> {
    let bytes = slug.as_bytes();
    let valid = (2..=31).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes[bytes.len() - 1] != b'-'
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-');
    if valid {
        Ok(())
    } else {
        Err(AppError::InvalidInput(format!(
            "{slug:?} is not a valid tenant name: 2 to 31 lower-case letters, digits and hyphens, starting with a letter"
        )))
    }
}

/// Normalizes a host name as browsers send it in `Host`: lower case, labels
/// of letters, digits and hyphens, optionally `:port`.
pub fn normalize_host(host: &str) -> AppResult<String> {
    let host = host.trim().to_ascii_lowercase();
    let (name, port) = match host.rsplit_once(':') {
        Some((name, port)) => (name, Some(port)),
        None => (host.as_str(), None),
    };
    let label_ok = |l: &str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    let name_ok = name.len() <= 253 && name.contains('.') && name.split('.').all(label_ok);
    let port_ok = port.is_none_or(|p| p.parse::<u16>().is_ok_and(|n| n > 0));
    if name_ok && port_ok {
        Ok(host)
    } else {
        Err(AppError::InvalidInput(format!(
            "{host:?} is not a host name like photos.example (optionally with :port)"
        )))
    }
}

/// The operator database.
#[derive(Clone)]
pub struct Operator {
    pool: PgPool,
    /// The operator's connection, as a template for the tenants' connections.
    options: PgConnectOptions,
}

impl Operator {
    /// Connects to the operator database and brings its schema up to date.
    /// The role needs `CREATEDB` and `CREATEROLE` to make tenants.
    pub async fn connect(url: &str) -> AppResult<Self> {
        let options = options(url)?.application_name("imgstow-operator");
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .acquire_timeout(Duration::from_secs(30))
            .connect_with(options.clone())
            .await
            .map_err(|e| AppError::Internal(format!("cannot connect to the operator database: {}", safe(&e))))?;
        MIGRATOR
            .run(&pool)
            .await
            .map_err(|e| AppError::Internal(format!("operator database migration failed: {e}")))?;
        Ok(Self { pool, options })
    }

    /// The connection of a tenant: the operator's server, with the tenant's
    /// role, password and database.
    pub fn tenant_options(&self, tenant: &Tenant, password: &Secret) -> PgConnectOptions {
        self.options
            .clone()
            .application_name("imgstow")
            .username(&tenant.role)
            .password(password.expose())
            .database(&tenant.database)
    }

    pub async fn list(&self) -> AppResult<Vec<Tenant>> {
        let rows: Vec<TenantRow> = sqlx::query_as(SELECT)
            .fetch_all(&self.pool)
            .await
            .map_err(crate::postgres::db_error)?;
        rows.into_iter().map(TenantRow::into_tenant).collect()
    }

    pub async fn find(&self, slug: &str) -> AppResult<Tenant> {
        self.list()
            .await?
            .into_iter()
            .find(|t| t.slug == slug)
            .ok_or_else(|| AppError::NotFound(format!("tenant {slug}")))
    }

    /// Creates a tenant: a role with a new random password that may log in and
    /// nothing else, and a database owned by it that no other role may connect
    /// to (sorted by bytes, as the catalog needs). The catalog's schema is made
    /// when the tenant's catalog is first opened.
    pub async fn create(&self, slug: &str, host: &str) -> AppResult<CreatedTenant> {
        check_slug(slug)?;
        let host = normalize_host(host)?;
        let name = format!("imgstow_t_{}", slug.replace('-', "_"));
        let id = imgstow_domain::LibraryId::new().to_string();
        let inserted = sqlx::query(
            "INSERT INTO tenants (id, slug, host, database_name, role_name, status) VALUES ($1, $2, $3, $4, $4, 'creating')",
        )
        .bind(&id)
        .bind(slug)
        .bind(&host)
        .bind(&name)
        .execute(&self.pool)
        .await;
        if let Err(err) = inserted {
            return Err(match err {
                sqlx::Error::Database(db) if db.is_unique_violation() => {
                    AppError::Conflict(format!("a tenant named {slug} or at {host} exists already"))
                }
                other => crate::postgres::db_error(other),
            });
        }
        let password = Secret::new(random_password());
        if let Err(err) = self.make_database(&name, &password).await {
            // Nothing half-made is left: the next attempt starts clean.
            if let Err(cleanup) = self.drop_database(&name).await {
                tracing::error!(database = %name, error = %cleanup, "cannot remove a half-made tenant database");
            }
            let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
                .bind(&id)
                .execute(&self.pool)
                .await;
            return Err(err);
        }
        // Still `creating`: the host serves it only after `activate`, once
        // everything else of the tenant is in place.
        Ok(CreatedTenant {
            tenant: self.find(slug).await?,
            password,
        })
    }

    async fn make_database(&self, name: &str, password: &Secret) -> AppResult<()> {
        let mut conn = self.pool.acquire().await.map_err(crate::postgres::db_error)?;
        // It takes the tenant's role for a moment: never back into the pool,
        // whatever fails.
        conn.close_on_drop();
        // `name` is checked (`imgstow_t_` and a valid slug) and the password
        // is hex; identifiers and passwords cannot be bound in these
        // statements.
        let statements = [
            format!(
                "CREATE ROLE {name} LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD '{}'",
                password.expose()
            ),
            // Since PostgreSQL 16 a role with CREATEROLE may hand a database
            // only to roles it may become.
            format!("GRANT {name} TO CURRENT_USER WITH INHERIT FALSE, SET TRUE"),
            format!(
                "CREATE DATABASE {name} OWNER {name} TEMPLATE template0 ENCODING 'UTF8' LC_COLLATE 'C' LC_CTYPE 'C'"
            ),
            // Only the owner can take back what PUBLIC got at creation
            // (CONNECT, TEMPORARY); without INHERIT the operator must become
            // it, or the REVOKE silently does nothing.
            format!("SET ROLE {name}"),
            format!("REVOKE ALL ON DATABASE {name} FROM PUBLIC"),
            "RESET ROLE".to_owned(),
            format!("REVOKE {name} FROM CURRENT_USER"),
        ];
        for sql in statements {
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .execute(&mut *conn)
                .await
                .map_err(|e| match e {
                    sqlx::Error::Database(db) => {
                        AppError::Internal(format!("creating the tenant's database failed: {}", db.message()))
                    }
                    other => crate::postgres::db_error(other),
                })?;
        }
        Ok(())
    }

    /// Drops a tenant's database and role. Only the owner may drop a
    /// database, so the operator becomes the tenant's role for it (it may
    /// grant itself that role: it created it); the connection is closed
    /// afterwards, never returned to the pool.
    async fn drop_database(&self, name: &str) -> AppResult<()> {
        let mut conn = self.pool.acquire().await.map_err(crate::postgres::db_error)?;
        conn.close_on_drop();
        let role_exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = $1)")
            .bind(name)
            .fetch_one(&mut *conn)
            .await
            .map_err(crate::postgres::db_error)?;
        let mut statements = Vec::new();
        if role_exists {
            statements.extend([
                format!("GRANT {name} TO CURRENT_USER WITH INHERIT FALSE, SET TRUE"),
                format!("SET ROLE {name}"),
                format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"),
                "RESET ROLE".to_owned(),
                format!("REVOKE {name} FROM CURRENT_USER"),
                format!("DROP ROLE {name}"),
            ]);
        }
        for sql in statements {
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .execute(&mut *conn)
                .await
                .map_err(|e| match e {
                    sqlx::Error::Database(db) => {
                        AppError::Internal(format!("removing the tenant's database failed: {}", db.message()))
                    }
                    other => crate::postgres::db_error(other),
                })?;
        }
        Ok(())
    }

    /// Makes a tenant that is being created active: it is served from now on.
    pub async fn activate(&self, slug: &str) -> AppResult<Tenant> {
        let done = sqlx::query("UPDATE tenants SET status = 'active' WHERE slug = $1 AND status = 'creating'")
            .bind(slug)
            .execute(&self.pool)
            .await
            .map_err(crate::postgres::db_error)?;
        if done.rows_affected() == 0 {
            return Err(AppError::Conflict(format!("tenant {slug} is not being created")));
        }
        self.find(slug).await
    }

    /// Removes what a creation left behind when it did not finish (an error
    /// or a crash): the database, the role and the entry. Only for a tenant
    /// that is still `creating`, which was never served.
    pub async fn discard(&self, slug: &str) -> AppResult<()> {
        let tenant = self.find(slug).await?;
        if tenant.status != TenantStatus::Creating {
            return Err(AppError::Conflict(format!(
                "tenant {slug} is {}; only a tenant whose creation did not finish can be discarded",
                tenant.status.as_str()
            )));
        }
        self.drop_database(&tenant.database).await?;
        sqlx::query("DELETE FROM tenants WHERE slug = $1 AND status = 'creating'")
            .bind(slug)
            .execute(&self.pool)
            .await
            .map_err(crate::postgres::db_error)?;
        Ok(())
    }

    /// Enables or disables a tenant. A disabled tenant's data is kept.
    pub async fn set_status(&self, slug: &str, status: TenantStatus) -> AppResult<Tenant> {
        let tenant = self.find(slug).await?;
        if tenant.status == TenantStatus::Creating {
            return Err(AppError::Conflict(format!("tenant {slug} is still being created")));
        }
        sqlx::query("UPDATE tenants SET status = $2 WHERE slug = $1")
            .bind(slug)
            .bind(status.as_str())
            .execute(&self.pool)
            .await
            .map_err(crate::postgres::db_error)?;
        self.find(slug).await
    }

    /// Sets a tenant's quotas (ADR 0066); `None` leaves a quota as it is,
    /// `Some(None)` removes it.
    pub async fn set_quota(
        &self,
        slug: &str,
        storage_bytes: Option<Option<u64>>,
        requests_per_day: Option<Option<u64>>,
    ) -> AppResult<Tenant> {
        let tenant = self.find(slug).await?;
        let storage = storage_bytes.unwrap_or(tenant.quota_storage_bytes);
        let requests = requests_per_day.unwrap_or(tenant.quota_requests_per_day);
        let as_i64 = |v: Option<u64>| -> AppResult<Option<i64>> {
            v.map(|n| i64::try_from(n).map_err(|_| AppError::InvalidInput("the quota is too large".into())))
                .transpose()
        };
        sqlx::query("UPDATE tenants SET quota_storage_bytes = $2, quota_requests_per_day = $3 WHERE slug = $1")
            .bind(slug)
            .bind(as_i64(storage)?)
            .bind(as_i64(requests)?)
            .execute(&self.pool)
            .await
            .map_err(crate::postgres::db_error)?;
        self.find(slug).await
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }
}

const SELECT: &str = "SELECT id, slug, host, database_name, role_name, status,
        quota_storage_bytes, quota_requests_per_day,
        to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at
    FROM tenants ORDER BY slug";

#[derive(sqlx::FromRow)]
struct TenantRow {
    id: String,
    slug: String,
    host: String,
    database_name: String,
    role_name: String,
    status: String,
    created_at: String,
    quota_storage_bytes: Option<i64>,
    quota_requests_per_day: Option<i64>,
}

impl TenantRow {
    fn into_tenant(self) -> AppResult<Tenant> {
        Ok(Tenant {
            status: TenantStatus::parse(&self.status)?,
            id: self.id,
            slug: self.slug,
            host: self.host,
            database: self.database_name,
            role: self.role_name,
            created_at: self.created_at,
            quota_storage_bytes: self.quota_storage_bytes.and_then(|n| u64::try_from(n).ok()),
            quota_requests_per_day: self.quota_requests_per_day.and_then(|n| u64::try_from(n).ok()),
        })
    }
}

/// 256 random bits as hex.
fn random_password() -> String {
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    hex::encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::{check_slug, normalize_host};

    #[test]
    fn tenant_names_and_hosts_are_checked() {
        for good in ["anna", "familie-muster", "a1"] {
            assert!(check_slug(good).is_ok(), "{good}");
        }
        for bad in [
            "a",
            "Anna",
            "1anna",
            "anna-",
            "an_na",
            "an na",
            "",
            "x".repeat(32).as_str(),
        ] {
            assert!(check_slug(bad).is_err(), "{bad}");
        }
        assert_eq!(normalize_host(" Anna.Photos.Example ").unwrap(), "anna.photos.example");
        assert_eq!(normalize_host("anna.localhost:8443").unwrap(), "anna.localhost:8443");
        for bad in [
            "localhost",
            "anna..example",
            "-a.example",
            "a.example:0",
            "a.example:x",
            "a b.example",
            "a.example/x",
        ] {
            assert!(normalize_host(bad).is_err(), "{bad}");
        }
    }

    /// A registry written before quotas (schema 0001) is migrated forward
    /// when the operator connects: its tenants stay, unlimited.
    #[tokio::test]
    async fn a_registry_before_quotas_is_migrated_forward() {
        let Some(url) = super::testing::operator_url().await else {
            return;
        };
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await
            .unwrap();
        let mut first = sqlx::migrate::Migrator {
            migrations: std::borrow::Cow::Owned(super::MIGRATOR.migrations[..1].to_vec()),
            ..sqlx::migrate::Migrator::DEFAULT
        };
        first.set_ignore_missing(true);
        first.run(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO tenants (id, slug, host, database_name, role_name, status)
             VALUES ('t1', 'anna', 'anna.photos.example', 'imgstow_t_anna', 'imgstow_t_anna', 'disabled')",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;

        let operator = super::Operator::connect(&url).await.unwrap();
        let anna = operator.find("anna").await.unwrap();
        assert_eq!(anna.host, "anna.photos.example");
        assert_eq!(anna.status, super::TenantStatus::Disabled);
        assert_eq!((anna.quota_storage_bytes, anna.quota_requests_per_day), (None, None));
        let anna = operator.set_quota("anna", Some(Some(5_000_000)), None).await.unwrap();
        assert_eq!(anna.quota_storage_bytes, Some(5_000_000));
        // Connecting again applies nothing twice.
        operator.close().await;
        let operator = super::Operator::connect(&url).await.unwrap();
        assert_eq!(operator.list().await.unwrap().len(), 1);
        operator.close().await;
    }
}

/// Helpers for tests against a PostgreSQL test server.
pub mod testing {
    /// A new operator database owned by a new role that may create databases
    /// and roles and nothing else (as in production, not a superuser), on the
    /// test server of [`crate::postgres::testing::ENV`]; `None` without one.
    pub async fn operator_url() -> Option<String> {
        let server = crate::postgres::testing::server()?;
        let admin = crate::postgres::options(&server).expect("the test server's connection string");
        let mut bytes = [0u8; 8];
        rand::fill(&mut bytes);
        let name = format!("imgstow_operator_{}", hex::encode(bytes));
        let password = super::random_password();
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect_with(admin)
            .await
            .expect("connect to the test server");
        for sql in [
            format!("CREATE ROLE {name} LOGIN CREATEDB CREATEROLE PASSWORD '{password}'"),
            format!("CREATE DATABASE {name} OWNER {name}"),
        ] {
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .execute(&pool)
                .await
                .expect("create the operator role and database");
        }
        pool.close().await;
        let mut url = url::Url::parse(&server).expect("the test server's URL");
        url.set_username(&name).expect("a user name");
        url.set_password(Some(&password)).expect("a password");
        url.set_path(&format!("/{name}"));
        Some(url.to_string())
    }
}
