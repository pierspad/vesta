//! Optional admission budgets for concurrent local Whisper jobs.
use std::sync::LazyLock;
use tokio::sync::{Semaphore, SemaphorePermit};
use tokio_util::sync::CancellationToken;

struct Budget {
    mib: u32,
    slots: Semaphore,
}

impl Budget {
    fn new(mib: u32) -> Self {
        let mib = mib.min(Semaphore::MAX_PERMITS.min(u32::MAX as usize) as u32);
        Self {
            mib,
            slots: Semaphore::new(mib as usize),
        }
    }
    fn from_env(key: &str) -> Self {
        Self::new(
            std::env::var(key)
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0),
        )
    }
    async fn reserve(
        &self,
        bytes: u64,
        cancel: &CancellationToken,
    ) -> anyhow::Result<Option<SemaphorePermit<'_>>> {
        if self.mib == 0 || bytes == 0 {
            return Ok(None);
        }
        let weight = bytes.div_ceil(1024 * 1024).min(self.mib.into()) as u32;
        tokio::select! {
            biased;
            _ = cancel.cancelled() => anyhow::bail!("Memory wait cancelled"),
            permit = self.slots.acquire_many(weight) => Ok(Some(permit?)),
        }
    }
}

#[must_use]
pub struct Reservation {
    _ram: Option<SemaphorePermit<'static>>,
    _vram: Option<SemaphorePermit<'static>>,
}

/// Hold through the blocking job. Oversized requests run alone in that budget.
/// Estimates account for model bytes, decoded audio and a workspace allowance.
pub async fn reserve_whisper(
    model_bytes: u64,
    audio_bytes: u64,
    gpu: bool,
    cancel: &CancellationToken,
) -> anyhow::Result<Reservation> {
    static RAM: LazyLock<Budget> = LazyLock::new(|| Budget::from_env("VESTA_RAM_MIB"));
    static VRAM: LazyLock<Budget> = LazyLock::new(|| Budget::from_env("VESTA_VRAM_MIB"));
    let working = model_bytes.saturating_add(256 * 1024 * 1024);
    // Always acquire in the same order, before inference thread slots.
    let vram = VRAM.reserve(if gpu { working } else { 0 }, cancel).await?;
    let ram = RAM
        .reserve(working.saturating_add(audio_bytes), cancel)
        .await?;
    Ok(Reservation {
        _ram: ram,
        _vram: vram,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn weighted_reservations_release_on_cancel_and_drop() {
        let budget = Budget::new(3);
        let token = CancellationToken::new();
        let held = budget.reserve(1_048_577, &token).await.unwrap();
        assert_eq!(budget.slots.available_permits(), 1);
        let wait = budget.reserve(u64::MAX, &token);
        tokio::pin!(wait);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(10), &mut wait)
                .await
                .is_err()
        );
        token.cancel();
        assert!(wait.await.is_err());
        drop(held);
        let token = CancellationToken::new();
        let _full = budget.reserve(u64::MAX, &token).await.unwrap();
        assert_eq!(budget.slots.available_permits(), 0);
        assert!(Budget::new(0).reserve(100, &token).await.unwrap().is_none());
    }
}
