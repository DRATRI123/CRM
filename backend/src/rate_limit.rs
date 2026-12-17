//! Fixed-window rate limiting, backed by Redis (shared across API instances)
//! with an in-process fallback for development and tests.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use redis::{AsyncCommands, aio::ConnectionManager};

use crate::error::AppError;

pub enum RateLimiter {
    Redis(ConnectionManager),
    Memory(Mutex<HashMap<String, (u32, Instant)>>),
}

impl RateLimiter {
    pub async fn connect(redis_url: Option<&str>) -> anyhow::Result<Self> {
        match redis_url {
            Some(url) => {
                let client = redis::Client::open(url)?;
                Ok(RateLimiter::Redis(ConnectionManager::new(client).await?))
            }
            None => Ok(Self::memory()),
        }
    }

    pub fn memory() -> Self {
        RateLimiter::Memory(Mutex::new(HashMap::new()))
    }

    /// Count one hit for `key`; fail with `429` once `limit` hits happened in the window.
    pub async fn hit(&self, key: &str, limit: u32, window: Duration) -> Result<(), AppError> {
        let count = match self {
            RateLimiter::Redis(conn) => {
                let mut conn = conn.clone();
                let k = format!("rl:{key}");
                let res: redis::RedisResult<u32> = async {
                    let n: u32 = conn.incr(&k, 1).await?;
                    if n == 1 {
                        let _: () = conn.expire(&k, window.as_secs().max(1) as i64).await?;
                    }
                    Ok(n)
                }
                .await;
                match res {
                    Ok(n) => n,
                    Err(e) => {
                        // Fail open: an unavailable Redis must not lock every user out.
                        tracing::error!(error = %e, "rate limiter unavailable; allowing request");
                        return Ok(());
                    }
                }
            }
            RateLimiter::Memory(map) => {
                let mut map = map.lock().expect("rate limiter mutex poisoned");
                let now = Instant::now();
                if map.len() > 50_000 {
                    map.retain(|_, (_, start)| now.duration_since(*start) < window);
                }
                let entry = map.entry(key.to_owned()).or_insert((0, now));
                if now.duration_since(entry.1) >= window {
                    *entry = (0, now);
                }
                entry.0 += 1;
                entry.0
            }
        };
        if count > limit { Err(AppError::RateLimited) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn memory_limiter_blocks_after_limit_and_resets() {
        let rl = RateLimiter::memory();
        let w = Duration::from_millis(50);
        for _ in 0..3 {
            rl.hit("k", 3, w).await.unwrap();
        }
        assert!(matches!(rl.hit("k", 3, w).await, Err(AppError::RateLimited)));
        rl.hit("other", 3, w).await.unwrap();
        tokio::time::sleep(Duration::from_millis(60)).await;
        rl.hit("k", 3, w).await.unwrap();
    }
}
