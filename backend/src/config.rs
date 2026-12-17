//! Typed, validated configuration from environment variables (12-factor).

use std::{env, net::SocketAddr, str::FromStr};

use anyhow::{Context, bail};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Environment {
    Development,
    Test,
    Production,
}

impl FromStr for Environment {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "development" | "dev" => Environment::Development,
            "test" => Environment::Test,
            "production" | "prod" => Environment::Production,
            other => bail!("unknown APP_ENV `{other}` (expected development|test|production)"),
        })
    }
}

impl Environment {
    pub fn as_str(self) -> &'static str {
        match self {
            Environment::Development => "development",
            Environment::Test => "test",
            Environment::Production => "production",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    Pretty,
    Json,
}

#[derive(Clone)]
pub struct Config {
    pub environment: Environment,
    pub bind_addr: SocketAddr,
    /// Runtime connection (role `crm_app`, subject to RLS).
    pub database_url: String,
    pub database_max_connections: u32,
    /// Owner connection used only to apply migrations (`crm-api migrate`).
    pub migration_database_url: Option<String>,
    pub cors_allowed_origins: Vec<String>,
    pub log_format: LogFormat,
    pub request_timeout_secs: u64,
    pub max_body_bytes: usize,
}

// Hand-written so connection strings (which contain passwords) never reach logs.
impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("environment", &self.environment)
            .field("bind_addr", &self.bind_addr)
            .field("database_url", &"<redacted>")
            .field("database_max_connections", &self.database_max_connections)
            .field("migration_database_url", &self.migration_database_url.as_ref().map(|_| "<redacted>"))
            .field("cors_allowed_origins", &self.cors_allowed_origins)
            .field("log_format", &self.log_format)
            .finish()
    }
}

fn var(name: &str) -> Option<String> {
    env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn parse<T: FromStr>(name: &str, default: T) -> anyhow::Result<T>
where
    T::Err: std::fmt::Display,
{
    match var(name) {
        Some(v) => v.parse().map_err(|e| anyhow::anyhow!("invalid {name}: {e}")),
        None => Ok(default),
    }
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let environment: Environment = parse("APP_ENV", Environment::Development)?;
        let database_url = var("DATABASE_URL").context("DATABASE_URL is required")?;
        let log_format = match var("LOG_FORMAT").as_deref() {
            Some("json") => LogFormat::Json,
            Some("pretty") | None if environment != Environment::Production => LogFormat::Pretty,
            _ => LogFormat::Json,
        };
        let cors_allowed_origins = var("CORS_ALLOWED_ORIGINS")
            .map(|v| v.split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect())
            .unwrap_or_else(|| vec!["http://localhost:3000".to_owned()]);

        let cfg = Config {
            environment,
            bind_addr: parse("BIND_ADDR", SocketAddr::from(([0, 0, 0, 0], 8080)))?,
            database_url,
            database_max_connections: parse("DATABASE_MAX_CONNECTIONS", 20u32)?,
            migration_database_url: var("MIGRATION_DATABASE_URL"),
            cors_allowed_origins,
            log_format,
            request_timeout_secs: parse("REQUEST_TIMEOUT_SECS", 30u64)?,
            max_body_bytes: parse("MAX_BODY_BYTES", 2 * 1024 * 1024usize)?,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    fn validate(&self) -> anyhow::Result<()> {
        if self.environment == Environment::Production {
            if self.cors_allowed_origins.iter().any(|o| o == "*" || o.starts_with("http://")) {
                bail!("CORS_ALLOWED_ORIGINS must list explicit https origins in production");
            }
            if self.database_url.contains("crm_owner") {
                bail!("the API must not run with the migration/owner role in production (it bypasses RLS)");
            }
        }
        if self.database_max_connections == 0 {
            bail!("DATABASE_MAX_CONNECTIONS must be > 0");
        }
        Ok(())
    }
}
