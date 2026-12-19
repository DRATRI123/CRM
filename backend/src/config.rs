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
    pub auth: AuthConfig,
    /// Redis for rate limiting / jobs. Optional outside production (in-memory fallback).
    pub redis_url: Option<String>,
    /// SMTP URL, e.g. `smtps://user:pass@smtp.example.com`. Without it, mail is written to the log (dev only).
    pub smtp_url: Option<String>,
    pub mail_from: String,
    /// Public URL of the web app, used in links sent by email.
    pub public_web_url: String,
    /// How many reverse proxies of ours sit in front of the API (0: none, `X-Forwarded-For` is ignored).
    /// The client address is the entry that many places from the right: those entries are written by
    /// our proxies, anything further left comes from the client and can be forged.
    pub trusted_proxy_hops: usize,
    /// Intelligence service (forecasting, AI). Optional: features that need it report it as unavailable.
    pub intelligence: Option<IntelligenceConfig>,
    /// Where uploaded files are kept.
    pub storage: StorageConfig,
    /// Largest accepted upload, in bytes.
    pub max_upload_bytes: usize,
    /// Allow webhooks to private, loopback and link-local addresses (off in
    /// production unless `WEBHOOKS_ALLOW_PRIVATE_NETWORKS=true`).
    pub webhooks_allow_private: bool,
    /// Provider API bases (overridable for testing against a local double).
    pub twilio_api_base: String,
    pub whatsapp_api_base: String,
    /// Anthropic API base, used to check an AI key before it is saved.
    pub anthropic_api_base: String,
    /// Bearer token for `/metrics` (`METRICS_TOKEN`, >= 24 chars). Unset:
    /// open in development, not served in production.
    pub metrics_token: Option<String>,
    /// "Sign in with Google" (OpenID Connect). Off unless `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET` are set.
    pub google: Option<GoogleConfig>,
    /// Redirect and endpoint URLs for Google sign-in, also used when the
    /// client ID and secret are saved in the app.
    pub google_urls: GoogleUrls,
}

#[derive(Debug, Clone)]
pub struct GoogleUrls {
    pub redirect_url: String,
    pub auth_url: String,
    pub token_url: String,
}

impl GoogleUrls {
    fn from_env(environment: Environment) -> anyhow::Result<Self> {
        let urls = GoogleUrls {
            redirect_url: var("GOOGLE_REDIRECT_URL")
                .unwrap_or_else(|| "http://localhost:8080/api/v1/auth/google/callback".into()),
            auth_url: var("GOOGLE_AUTH_URL").unwrap_or_else(|| "https://accounts.google.com/o/oauth2/v2/auth".into()),
            token_url: var("GOOGLE_TOKEN_URL").unwrap_or_else(|| "https://oauth2.googleapis.com/token".into()),
        };
        // In production the redirect must be https only once Google sign-in is used;
        // the endpoints always.
        for (name, url) in [("GOOGLE_AUTH_URL", &urls.auth_url), ("GOOGLE_TOKEN_URL", &urls.token_url)] {
            if environment == Environment::Production && !url.starts_with("https://") {
                bail!("{name} must be an https URL");
            }
        }
        Ok(urls)
    }

    /// Credentials plus these URLs.
    pub fn with(&self, client_id: String, client_secret: String) -> GoogleConfig {
        GoogleConfig {
            client_id,
            client_secret,
            redirect_url: self.redirect_url.clone(),
            auth_url: self.auth_url.clone(),
            token_url: self.token_url.clone(),
        }
    }
}

#[derive(Clone)]
pub struct GoogleConfig {
    pub client_id: String,
    pub client_secret: String,
    /// Where Google sends the browser back; must match the OAuth client's "Authorized redirect URI".
    pub redirect_url: String,
    /// Endpoints (overridable for testing against a local double).
    pub auth_url: String,
    pub token_url: String,
}

impl std::fmt::Debug for GoogleConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleConfig")
            .field("client_id", &self.client_id)
            .field("client_secret", &"<redacted>")
            .field("redirect_url", &self.redirect_url)
            .finish()
    }
}

impl GoogleConfig {
    fn from_env(environment: Environment) -> anyhow::Result<Option<Self>> {
        let (client_id, client_secret) = match (var("GOOGLE_CLIENT_ID"), var("GOOGLE_CLIENT_SECRET")) {
            (None, None) => return Ok(None),
            (Some(id), Some(secret)) => (id.trim().to_owned(), secret.trim().to_owned()),
            _ => bail!("set both GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET, or neither"),
        };
        let cfg = GoogleConfig {
            client_id,
            client_secret,
            redirect_url: var("GOOGLE_REDIRECT_URL")
                .unwrap_or_else(|| "http://localhost:8080/api/v1/auth/google/callback".into()),
            auth_url: var("GOOGLE_AUTH_URL").unwrap_or_else(|| "https://accounts.google.com/o/oauth2/v2/auth".into()),
            token_url: var("GOOGLE_TOKEN_URL").unwrap_or_else(|| "https://oauth2.googleapis.com/token".into()),
        };
        for (name, url) in [
            ("GOOGLE_REDIRECT_URL", &cfg.redirect_url),
            ("GOOGLE_AUTH_URL", &cfg.auth_url),
            ("GOOGLE_TOKEN_URL", &cfg.token_url),
        ] {
            let ok = if environment == Environment::Production {
                url.starts_with("https://")
            } else {
                url.starts_with("https://") || url.starts_with("http://")
            };
            if !ok {
                bail!(
                    "{name} must be an {} URL",
                    if environment == Environment::Production { "https" } else { "http(s)" }
                );
            }
        }
        Ok(Some(cfg))
    }
}

#[derive(Clone)]
pub enum StorageConfig {
    /// A local directory (single server, development).
    Fs { dir: std::path::PathBuf },
    /// An S3-compatible bucket.
    S3 { endpoint: String, bucket: String, region: String, access_key_id: String, secret_access_key: String },
}

impl std::fmt::Debug for StorageConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StorageConfig::Fs { dir } => write!(f, "Fs({})", dir.display()),
            StorageConfig::S3 { endpoint, bucket, .. } => write!(f, "S3({endpoint}/{bucket})"),
        }
    }
}

impl StorageConfig {
    fn from_env(environment: Environment) -> anyhow::Result<Self> {
        match var("STORAGE_BACKEND").as_deref() {
            Some("s3") => {
                let need = |k: &str| var(k).with_context(|| format!("{k} is required with STORAGE_BACKEND=s3"));
                let endpoint = need("S3_ENDPOINT")?;
                if !(endpoint.starts_with("https://") || endpoint.starts_with("http://")) {
                    bail!("S3_ENDPOINT must be an http(s) URL");
                }
                if environment == Environment::Production && endpoint.starts_with("http://") {
                    bail!("S3_ENDPOINT must use https in production");
                }
                Ok(StorageConfig::S3 {
                    endpoint,
                    bucket: need("S3_BUCKET")?,
                    region: var("S3_REGION").unwrap_or_else(|| "us-east-1".into()),
                    access_key_id: need("S3_ACCESS_KEY_ID")?,
                    secret_access_key: need("S3_SECRET_ACCESS_KEY")?,
                })
            }
            Some("fs") | None => {
                let dir = match var("STORAGE_DIR") {
                    Some(d) => std::path::PathBuf::from(d),
                    None if environment == Environment::Production => {
                        bail!("set STORAGE_BACKEND=s3 (or STORAGE_BACKEND=fs with STORAGE_DIR) in production")
                    }
                    None => std::path::PathBuf::from("./data/files"),
                };
                Ok(StorageConfig::Fs { dir })
            }
            Some(other) => bail!("STORAGE_BACKEND must be s3 or fs, not {other}"),
        }
    }
}

#[derive(Clone)]
pub struct IntelligenceConfig {
    /// Base URL, e.g. `http://intelligence:8000`.
    pub url: String,
    /// Shared HMAC secret (`INTELLIGENCE_INTERNAL_SECRET`, same value as the service's).
    pub secret: Vec<u8>,
}

#[derive(Clone)]
pub struct AuthConfig {
    /// HMAC key for access JWTs (>= 32 bytes).
    pub jwt_secret: Vec<u8>,
    /// AES-256 key for sensitive columns (TOTP secrets, later salaries/API keys).
    pub data_key: [u8; 32],
    pub data_key_id: String,
    /// Retired keys still accepted for decryption until `crm-api rotate-keys`
    /// has re-encrypted everything (`DATA_ENCRYPTION_PREVIOUS_KEYS`).
    pub previous_keys: Vec<(String, [u8; 32])>,
    pub access_ttl_secs: i64,
    pub session_ttl_days: i64,
    pub allow_signup: bool,
    pub max_failed_logins: i32,
    pub lockout_minutes: i64,
    /// Mark the refresh cookie `Secure` (always true in production).
    pub secure_cookies: bool,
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
            .field("redis_url", &self.redis_url.as_ref().map(|_| "<redacted>"))
            .field("smtp_url", &self.smtp_url.as_ref().map(|_| "<redacted>"))
            .field("public_web_url", &self.public_web_url)
            .field("allow_signup", &self.auth.allow_signup)
            .field("intelligence_url", &self.intelligence.as_ref().map(|i| i.url.as_str()))
            .field("storage", &self.storage)
            .field("metrics_token", &self.metrics_token.as_ref().map(|_| "<redacted>"))
            .field("google", &self.google)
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
            auth: AuthConfig::from_env(environment)?,
            redis_url: var("REDIS_URL"),
            smtp_url: var("SMTP_URL"),
            mail_from: var("MAIL_FROM").unwrap_or_else(|| "Ledger <no-reply@localhost>".into()),
            public_web_url: var("PUBLIC_WEB_URL").unwrap_or_else(|| "http://localhost:3000".into()),
            trusted_proxy_hops: if parse("TRUST_PROXY", false)? { parse("TRUSTED_PROXY_HOPS", 1usize)? } else { 0 },
            intelligence: match (var("INTELLIGENCE_URL"), var("INTELLIGENCE_INTERNAL_SECRET")) {
                (None, _) => None,
                (Some(_), None) => bail!("INTELLIGENCE_INTERNAL_SECRET is required with INTELLIGENCE_URL"),
                (Some(url), Some(secret)) => {
                    if secret.len() < 32 {
                        bail!("INTELLIGENCE_INTERNAL_SECRET must be at least 32 characters");
                    }
                    if !(url.starts_with("http://") || url.starts_with("https://")) {
                        bail!("INTELLIGENCE_URL must be an http(s) URL");
                    }
                    Some(IntelligenceConfig { url: url.trim_end_matches('/').to_owned(), secret: secret.into_bytes() })
                }
            },
            storage: StorageConfig::from_env(environment)?,
            max_upload_bytes: parse("MAX_UPLOAD_BYTES", 25 * 1024 * 1024usize)?,
            webhooks_allow_private: parse("WEBHOOKS_ALLOW_PRIVATE_NETWORKS", environment != Environment::Production)?,
            twilio_api_base: var("TWILIO_API_BASE")
                .unwrap_or_else(|| "https://api.twilio.com".into())
                .trim_end_matches('/')
                .to_owned(),
            whatsapp_api_base: var("WHATSAPP_API_BASE")
                .unwrap_or_else(|| "https://graph.facebook.com/v21.0".into())
                .trim_end_matches('/')
                .to_owned(),
            anthropic_api_base: var("ANTHROPIC_API_BASE")
                .unwrap_or_else(|| "https://api.anthropic.com".into())
                .trim_end_matches('/')
                .to_owned(),
            metrics_token: match var("METRICS_TOKEN") {
                Some(t) if t.len() < 24 => bail!("METRICS_TOKEN must be at least 24 characters"),
                t => t,
            },
            google: GoogleConfig::from_env(environment)?,
            google_urls: GoogleUrls::from_env(environment)?,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    fn validate(&self) -> anyhow::Result<()> {
        if self.environment == Environment::Production {
            if self.cors_allowed_origins.iter().any(|o| o == "*" || o.starts_with("http://")) {
                bail!("CORS_ALLOWED_ORIGINS must list explicit https origins in production");
            }
            if self.redis_url.is_none() {
                bail!("REDIS_URL is required in production (rate limiting must be shared across instances)");
            }
            if self.smtp_url.is_none() {
                bail!("SMTP_URL is required in production (password-reset mail)");
            }
            if !self.twilio_api_base.starts_with("https://") || !self.whatsapp_api_base.starts_with("https://") {
                bail!("TWILIO_API_BASE and WHATSAPP_API_BASE must use https in production");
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

fn check_key_id(id: &str) -> anyhow::Result<()> {
    if id.is_empty() || id.len() > 32 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        bail!("encryption key ids are 1-32 letters, digits, '_' or '-' (got `{id}`)");
    }
    Ok(())
}

/// `id:base64,id:base64` → retired keys, in order.
pub fn parse_previous_keys(raw: &str) -> anyhow::Result<Vec<(String, [u8; 32])>> {
    use base64::Engine;
    let mut out: Vec<(String, [u8; 32])> = Vec::new();
    for item in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let (id, b64) = item.split_once(':').context("DATA_ENCRYPTION_PREVIOUS_KEYS entries are `id:base64key`")?;
        check_key_id(id)?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64.trim())
            .with_context(|| format!("previous key `{id}` must be base64"))?;
        let key: [u8; 32] =
            bytes.try_into().map_err(|_| anyhow::anyhow!("previous key `{id}` must decode to exactly 32 bytes"))?;
        if out.iter().any(|(i, _)| i == id) {
            bail!("previous key id `{id}` appears twice");
        }
        out.push((id.to_owned(), key));
    }
    Ok(out)
}

impl AuthConfig {
    /// Encrypt with the current key; store `data_key_id` next to the result.
    pub fn seal(&self, plaintext: &[u8]) -> Vec<u8> {
        crate::crypto::encrypt(&self.data_key, plaintext)
    }

    /// Decrypt a value encrypted with any configured key. The recorded key is
    /// tried first; AES-GCM authentication makes trying the others safe.
    pub fn open(&self, key_id: Option<&str>, blob: &[u8]) -> anyhow::Result<Vec<u8>> {
        let mut keys: Vec<(&str, &[u8; 32])> = std::iter::once((self.data_key_id.as_str(), &self.data_key))
            .chain(self.previous_keys.iter().map(|(i, k)| (i.as_str(), k)))
            .collect();
        if let Some(id) = key_id {
            keys.sort_by_key(|(i, _)| *i != id);
        }
        for (_, key) in keys {
            if let Ok(p) = crate::crypto::decrypt(key, blob) {
                return Ok(p);
            }
        }
        bail!("no configured encryption key opens this value (missing from DATA_ENCRYPTION_PREVIOUS_KEYS?)")
    }

    fn from_env(environment: Environment) -> anyhow::Result<Self> {
        use base64::Engine;
        let jwt_secret = var("JWT_SECRET").context("JWT_SECRET is required (>= 32 random bytes)")?.into_bytes();
        if jwt_secret.len() < 32 {
            bail!("JWT_SECRET must be at least 32 bytes");
        }
        let raw = var("DATA_ENCRYPTION_KEY").context("DATA_ENCRYPTION_KEY is required (base64 of 32 random bytes)")?;
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(raw.trim())
            .context("DATA_ENCRYPTION_KEY must be base64")?;
        let data_key: [u8; 32] =
            decoded.try_into().map_err(|_| anyhow::anyhow!("DATA_ENCRYPTION_KEY must decode to exactly 32 bytes"))?;
        let production = environment == Environment::Production;
        let data_key_id = var("DATA_ENCRYPTION_KEY_ID").unwrap_or_else(|| "k1".into());
        let previous_keys = parse_previous_keys(var("DATA_ENCRYPTION_PREVIOUS_KEYS").as_deref().unwrap_or(""))?;
        check_key_id(&data_key_id)?;
        if previous_keys.iter().any(|(id, k)| *id == data_key_id || *k == data_key) {
            bail!("DATA_ENCRYPTION_PREVIOUS_KEYS must not repeat the current key or its id");
        }
        Ok(Self {
            jwt_secret,
            data_key,
            data_key_id,
            previous_keys,
            access_ttl_secs: parse("ACCESS_TOKEN_TTL_SECS", 900i64)?,
            session_ttl_days: parse("SESSION_TTL_DAYS", 30i64)?,
            allow_signup: parse("ALLOW_SIGNUP", true)?,
            max_failed_logins: parse("MAX_FAILED_LOGINS", 5i32)?,
            lockout_minutes: parse("LOCKOUT_MINUTES", 15i64)?,
            secure_cookies: production || parse("SECURE_COOKIES", false)?,
        })
    }
}
