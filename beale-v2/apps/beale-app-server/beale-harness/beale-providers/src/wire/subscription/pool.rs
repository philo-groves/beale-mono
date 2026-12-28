//! Host-memory transport reuse. Independent requests never inherit conversation state.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::{
    ops::{Deref, DerefMut},
    sync::Mutex,
};
use tokio::{
    sync::{Semaphore, SemaphorePermit},
    time::Instant,
};

const MAX_IDLE: usize = 128;
const MAX_IDLE_BYTES: usize = 64 * 1024 * 1024;
const IDLE_TTL: Duration = Duration::from_secs(90);
const UPGRADE_SPACING: Duration = Duration::from_millis(250);

struct Idle {
    key: [u8; 32],
    returned: Instant,
    bytes: usize,
    connection: OpenAiConnection,
}
impl Idle {
    fn current(&self) -> bool {
        self.returned.elapsed() < IDLE_TTL
            || self
                .connection
                .sse_until
                .is_some_and(|until| until > Instant::now())
    }
}
pub(in crate::wire) struct Pool {
    idle: Mutex<Vec<Idle>>,
    upgrades: Semaphore,
    next_upgrade: tokio::sync::Mutex<Instant>,
    upgrades_started: AtomicU64,
    sockets_reused: AtomicU64,
}
impl Default for Pool {
    fn default() -> Self {
        Self {
            idle: Mutex::new(Vec::new()),
            upgrades: Semaphore::new(2),
            next_upgrade: tokio::sync::Mutex::new(Instant::now()),
            upgrades_started: AtomicU64::new(0),
            sockets_reused: AtomicU64::new(0),
        }
    }
}
impl Pool {
    pub fn lease(&self, key: [u8; 32]) -> Lease<'_> {
        let connection = self
            .idle
            .lock()
            .ok()
            .and_then(|mut idle| {
                idle.retain(Idle::current);
                idle.iter()
                    .rposition(|item| item.key == key)
                    .map(|i| idle.remove(i).connection)
            })
            .unwrap_or_default();
        if connection.socket.is_some() {
            self.sockets_reused.fetch_add(1, Ordering::Relaxed);
        }
        Lease {
            pool: self,
            key,
            connection,
        }
    }

    pub async fn upgrade(&self) -> Result<SemaphorePermit<'_>> {
        let permit = self
            .upgrades
            .acquire()
            .await
            .context("Subscription upgrade queue unavailable")?;
        let start = {
            let mut next = self.next_upgrade.lock().await;
            let start = (*next).max(Instant::now());
            *next = start + UPGRADE_SPACING;
            start
        };
        tokio::time::sleep_until(start).await;
        self.upgrades_started.fetch_add(1, Ordering::Relaxed);
        Ok(permit)
    }

    #[cfg(test)]
    pub fn counts(&self) -> (u64, u64) {
        (
            self.upgrades_started.load(Ordering::Relaxed),
            self.sockets_reused.load(Ordering::Relaxed),
        )
    }
}

pub(in crate::wire) struct Lease<'a> {
    pool: &'a Pool,
    key: [u8; 32],
    connection: OpenAiConnection,
}
impl Deref for Lease<'_> {
    type Target = OpenAiConnection;
    fn deref(&self) -> &Self::Target {
        &self.connection
    }
}
impl DerefMut for Lease<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.connection
    }
}
impl Drop for Lease<'_> {
    fn drop(&mut self) {
        if self.connection.socket.is_none() && self.connection.sse_until.is_none() {
            return;
        }
        let bytes = serde_json::to_vec(&self.connection.known_input)
            .map_or(MAX_IDLE_BYTES + 1, |v| v.len())
            .saturating_add(
                serde_json::to_vec(&self.connection.known_tools)
                    .map_or(MAX_IDLE_BYTES + 1, |v| v.len()),
            );
        if bytes > MAX_IDLE_BYTES {
            return;
        }
        let Ok(mut idle) = self.pool.idle.lock() else {
            return;
        };
        idle.retain(Idle::current);
        let mut used: usize = idle.iter().map(|item| item.bytes).sum();
        while !idle.is_empty()
            && (idle.len() >= MAX_IDLE || used.saturating_add(bytes) > MAX_IDLE_BYTES)
        {
            used = used.saturating_sub(idle.remove(0).bytes);
        }
        idle.push(Idle {
            key: self.key,
            returned: Instant::now(),
            bytes,
            connection: std::mem::take(&mut self.connection),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test(start_paused = true)]
    async fn idle_connections_are_bounded_partitioned_and_expire() {
        let pool = Pool::default();
        for i in 0..200 {
            let mut key = [0; 32];
            key[..8].copy_from_slice(&(i as u64).to_le_bytes());
            let mut lease = pool.lease(key);
            lease.sse_until = Some(Instant::now() + Duration::from_secs(1));
        }
        assert_eq!(pool.idle.lock().unwrap().len(), MAX_IDLE);
        assert!(pool.lease([255; 32]).sse_until.is_none());
        let mut key = [0; 32];
        key[..8].copy_from_slice(&199u64.to_le_bytes());
        assert!(pool.lease(key).sse_until.is_some());
        tokio::time::advance(IDLE_TTL + Duration::from_secs(1)).await;
        assert!(pool.lease(key).sse_until.is_none());
        assert!(pool.idle.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn fresh_upgrades_are_paced_and_cancellation_releases_capacity() {
        let pool = std::sync::Arc::new(Pool::default());
        let first = pool.upgrade().await.unwrap();
        let copy = pool.clone();
        let second = tokio::spawn(async move {
            let _permit = copy.upgrade().await.unwrap();
            Instant::now()
        });
        tokio::task::yield_now().await;
        assert!(!second.is_finished());
        second.abort();
        let _ = second.await;
        drop(first);
        let _permit = pool.upgrade().await.unwrap();
        assert_eq!(pool.upgrades.available_permits(), 1);
    }
}
