//! Progress and cancellation state for one attachment transfer.
//!
//! The worker thread records bytes through [`AttachmentTransfer::record`]; the
//! UI reads [`AttachmentTransfer::phase`] on a timer. A transfer ends by being
//! removed from `NativeAppState`, so the only states are the live ones.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

const UNKNOWN_TOTAL: u64 = u64::MAX;

#[derive(Debug)]
struct Shared {
    received: AtomicU64,
    total: AtomicU64,
    started: AtomicBool,
    cancel: AtomicBool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TransferPhase {
    /// Request sent, nothing reported yet.
    Starting,
    Downloading {
        received: u64,
        total: Option<u64>,
    },
    /// Cancel requested; the worker stops at its next chunk.
    Cancelling,
}

#[derive(Clone, Debug)]
pub(crate) struct AttachmentTransfer {
    pub(crate) message_id: String,
    pub(crate) attachment_id: String,
    shared: Arc<Shared>,
}

impl AttachmentTransfer {
    pub(crate) fn new(message_id: &str, attachment_id: &str) -> Self {
        Self {
            message_id: message_id.to_string(),
            attachment_id: attachment_id.to_string(),
            shared: Arc::new(Shared {
                received: AtomicU64::new(0),
                total: AtomicU64::new(UNKNOWN_TOTAL),
                started: AtomicBool::new(false),
                cancel: AtomicBool::new(false),
            }),
        }
    }

    /// Record progress. A zero or missing total is treated as unknown.
    pub(crate) fn record(&self, received: u64, total: Option<u64>) {
        self.shared.received.store(received, Ordering::Relaxed);
        self.shared.total.store(
            total.filter(|t| *t > 0).unwrap_or(UNKNOWN_TOTAL),
            Ordering::Relaxed,
        );
        self.shared.started.store(true, Ordering::Relaxed);
    }

    pub(crate) fn request_cancel(&self) {
        self.shared.cancel.store(true, Ordering::Relaxed);
    }

    pub(crate) fn cancel_flag(&self) -> &AtomicBool {
        &self.shared.cancel
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.shared.cancel.load(Ordering::Relaxed)
    }

    pub(crate) fn same_transfer(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.shared, &other.shared)
    }

    pub(crate) fn phase(&self) -> TransferPhase {
        if self.is_cancelled() {
            return TransferPhase::Cancelling;
        }
        if !self.shared.started.load(Ordering::Relaxed) {
            return TransferPhase::Starting;
        }
        let total = self.shared.total.load(Ordering::Relaxed);
        TransferPhase::Downloading {
            received: self.shared.received.load(Ordering::Relaxed),
            total: (total != UNKNOWN_TOTAL).then_some(total),
        }
    }
}

impl TransferPhase {
    /// Completed fraction in `0.0..=1.0`; `None` when the total is unknown.
    pub(crate) fn fraction(&self) -> Option<f32> {
        match self {
            Self::Downloading {
                received,
                total: Some(total),
            } => Some((*received as f64 / *total as f64).clamp(0.0, 1.0) as f32),
            _ => None,
        }
    }

    pub(crate) fn label(&self, size_label: impl Fn(i64) -> String) -> String {
        let bytes = |n: u64| size_label(i64::try_from(n).unwrap_or(i64::MAX));
        match self {
            Self::Starting => "Starting...".to_string(),
            Self::Cancelling => "Cancelling...".to_string(),
            Self::Downloading {
                received,
                total: Some(total),
            } => format!(
                "{} of {} ({}%)",
                bytes(*received),
                bytes(*total),
                (self.fraction().unwrap_or(0.0) * 100.0).round() as u32
            ),
            Self::Downloading {
                received,
                total: None,
            } => bytes(*received),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(n: i64) -> String {
        format!("{n}B")
    }

    #[test]
    fn starts_then_reports_progress() {
        let transfer = AttachmentTransfer::new("m", "a");
        assert_eq!(transfer.phase(), TransferPhase::Starting);
        transfer.record(0, Some(200));
        assert_eq!(transfer.phase().fraction(), Some(0.0));
        transfer.record(50, Some(200));
        assert_eq!(
            transfer.phase(),
            TransferPhase::Downloading {
                received: 50,
                total: Some(200)
            }
        );
        assert_eq!(transfer.phase().fraction(), Some(0.25));
        assert_eq!(transfer.phase().label(label), "50B of 200B (25%)");
    }

    #[test]
    fn unknown_or_zero_total_has_no_fraction() {
        let transfer = AttachmentTransfer::new("m", "a");
        transfer.record(10, None);
        assert_eq!(transfer.phase().fraction(), None);
        assert_eq!(transfer.phase().label(label), "10B");
        transfer.record(10, Some(0));
        assert_eq!(transfer.phase().fraction(), None);
    }

    #[test]
    fn fraction_never_exceeds_one() {
        let transfer = AttachmentTransfer::new("m", "a");
        transfer.record(300, Some(200));
        assert_eq!(transfer.phase().fraction(), Some(1.0));
    }

    #[test]
    fn cancel_wins_over_progress_and_is_shared_between_clones() {
        let transfer = AttachmentTransfer::new("m", "a");
        let worker = transfer.clone();
        transfer.record(5, Some(10));
        assert!(!worker.is_cancelled());
        transfer.request_cancel();
        assert!(worker.is_cancelled());
        assert!(worker.cancel_flag().load(Ordering::Relaxed));
        worker.record(6, Some(10));
        assert_eq!(transfer.phase(), TransferPhase::Cancelling);
        assert_eq!(transfer.phase().fraction(), None);
        assert_eq!(transfer.phase().label(label), "Cancelling...");
    }

    #[test]
    fn identity_is_per_transfer() {
        let a = AttachmentTransfer::new("m", "a");
        let b = AttachmentTransfer::new("m", "a");
        assert!(a.same_transfer(&a.clone()));
        assert!(!a.same_transfer(&b));
    }
}
