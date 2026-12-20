//! Phone (sender) and PC (receiver) sessions.
mod receiver;
mod sender;

pub use receiver::{ControlHandle, ReceiverEvent, ReceiverServer};
pub use sender::{ConnState, PendingSession, SenderSession, SenderStats, SenderSupervisor, SessionError};

/// QUIC application close codes.
pub const CLOSE_REJECTED: u32 = 1;
pub const CLOSE_PROTOCOL: u32 = 2;
/// Pairing not decided in time, or superseded by a newer attempt: the phone may retry.
pub const CLOSE_PAIRING_ENDED: u32 = 3;
pub const CLOSE_SHUTDOWN: u32 = 0;

/// Microseconds on a monotonic clock local to this process.
pub(crate) fn mono_us() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as u64
}
