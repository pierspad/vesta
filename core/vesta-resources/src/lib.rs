//! Shared admission control and short-lived model reuse within a Vesta process.
pub mod memory;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{Semaphore, SemaphorePermit};
use tokio_util::sync::CancellationToken;

fn limit(cores: usize, setting: Option<&str>) -> usize {
    setting
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(cores)
        .clamp(1, cores.max(1))
}

/// Maximum simultaneous jobs per pool. Set VESTA_MAX_JOBS before process startup.
pub fn capacity() -> usize {
    static LIMIT: LazyLock<usize> = LazyLock::new(|| {
        limit(
            std::thread::available_parallelism().map_or(1, usize::from),
            std::env::var("VESTA_MAX_JOBS").ok().as_deref(),
        )
    });
    *LIMIT
}

/// Independent pools prevent a streaming decoder from starving its own consumer.
#[derive(Clone, Copy)]
pub enum Pool {
    Inference,
    Media,
}

impl Pool {
    /// Reserve slots until the returned guard is dropped, including on failure.
    pub async fn acquire(
        self,
        weight: usize,
        cancel: Option<&CancellationToken>,
    ) -> anyhow::Result<SemaphorePermit<'static>> {
        static CPU: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(capacity()));
        static MEDIA: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(capacity()));
        let pool = match self {
            Self::Inference => &CPU,
            Self::Media => &MEDIA,
        };
        let wait = pool.acquire_many(weight.clamp(1, capacity()) as u32);
        if let Some(cancel) = cancel {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => anyhow::bail!("Resource wait cancelled"),
                permit = wait => Ok(permit?),
            }
        } else {
            Ok(wait.await?)
        }
    }
}

// Do not retain an idle model when Linux reports less than 5% available
// memory (bounded to 512 MiB). Unknown counters preserve normal TTL expiry.
#[cfg(any(target_os = "linux", test))]
fn low_memory(meminfo: &str) -> bool {
    let kib = |key: &str| {
        meminfo.lines().find_map(|line| {
            let mut fields = line.strip_prefix(key)?.split_whitespace();
            let value = fields.next()?.parse::<u64>().ok()?;
            (fields.next()? == "kB").then_some(value)
        })
    };
    matches!((kib("MemTotal:"), kib("MemAvailable:")),
        (Some(total), Some(available)) if available < (total / 20).min(512 * 1024))
}

fn memory_pressure() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/meminfo").is_ok_and(|s| low_memory(&s))
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

struct Entry<K, T> {
    key: K,
    value: Arc<T>,
    touched: Instant,
}

/// One model per cache. Initialization runs on the calling blocking thread.
/// A single reaper per populated cache releases idle memory even without further calls.
pub struct ModelCache<K, T> {
    entry: Mutex<Option<Entry<K, T>>>,
    ttl: Duration,
}

impl<K: Eq + Send + 'static, T: Send + Sync + 'static> ModelCache<K, T> {
    pub const fn new(ttl: Duration) -> Self {
        Self {
            entry: Mutex::new(None),
            ttl,
        }
    }

    /// Serialize cache misses. Exclusive models may only be reused after the last client exits.
    pub fn load<E>(
        &'static self,
        key: K,
        exclusive: bool,
        load: impl FnOnce() -> Result<T, E>,
    ) -> Result<Arc<T>, E> {
        if self.ttl.is_zero() {
            return load().map(Arc::new);
        }
        let mut slot = self.entry.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = slot.as_mut()
            && entry.key == key
            && (!exclusive || Arc::strong_count(&entry.value) == 1)
        {
            entry.touched = Instant::now();
            return Ok(entry.value.clone());
        }
        let value = Arc::new(load()?);
        if slot.is_none()
            && std::thread::Builder::new()
                .name("model-expiry".into())
                .spawn(move || self.expire())
                .is_err()
        {
            return Ok(value);
        }
        *slot = Some(Entry {
            key,
            value: value.clone(),
            touched: Instant::now(),
        });
        Ok(value)
    }

    fn expire(&self) {
        let mut wait = self.ttl;
        loop {
            let interval = if cfg!(target_os = "linux") {
                wait.min(Duration::from_secs(5))
            } else {
                wait
            };
            std::thread::sleep(interval);
            let pressure = memory_pressure();
            let mut slot = self.entry.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = slot.as_mut() else { return };
            if Arc::strong_count(&entry.value) > 1 {
                entry.touched = Instant::now();
            } else if pressure {
                slot.take();
                return;
            }
            wait = self.ttl.saturating_sub(entry.touched.elapsed());
            if wait.is_zero() {
                slot.take();
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn memory_pressure_requires_valid_counters() {
        assert!(low_memory("MemTotal: 4000000 kB\nMemAvailable: 100000 kB"));
        assert!(!low_memory("MemTotal: 4000000 kB\nMemAvailable: 300000 kB"));
        assert!(!low_memory(
            "MemTotal: 64000000 kB\nMemAvailable: 550000 kB"
        ));
        assert!(!low_memory("MemTotal: 4000000 kB\nMemFree: 1 kB"));
        assert!(!low_memory("MemTotal: 4000000 kB\nMemAvailable: 5 MB"));
    }
    #[test]
    fn bounded_settings() {
        for (setting, want) in [
            (None, 4),
            (Some("0"), 4),
            (Some("invalid"), 4),
            (Some("2"), 2),
            (Some("10"), 4),
        ] {
            assert_eq!(limit(4, setting), want);
        }
    }
    #[tokio::test]
    async fn cancellation_releases_waiters_and_media_is_independent() {
        let guard = Pool::Inference.acquire(usize::MAX, None).await.unwrap();
        let token = CancellationToken::new();
        let waiting = Pool::Inference.acquire(1, Some(&token));
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(Duration::from_millis(10), &mut waiting)
                .await
                .is_err()
        );
        let _media = Pool::Media.acquire(1, None).await.unwrap();
        token.cancel();
        assert!(waiting.await.is_err());
        drop(guard);
        let _again = Pool::Inference.acquire(capacity(), None).await.unwrap();
    }
    #[test]
    fn cache_reuses_replaces_and_expires() {
        static CACHE: ModelCache<u8, u8> = ModelCache::new(Duration::from_millis(25));
        let a = CACHE.load(1, false, || Ok::<_, ()>(1)).unwrap();
        let b = CACHE.load(1, false, || Err(())).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert!(CACHE.load(1, true, || Err(())).is_err());
        assert!(CACHE.load(2, false, || Err(())).is_err());
        let next = CACHE.load(2, false, || Ok::<_, ()>(2)).unwrap();
        let weak = Arc::downgrade(&next);
        drop(next);
        for _ in 0..100 {
            if weak.upgrade().is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("idle cache was not released");
    }
}
