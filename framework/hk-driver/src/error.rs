//! What can go wrong in the driver.

use std::fmt;

use hk_core::__driver::StepError;
use hk_core::MalformedDecision;

#[derive(Debug)]
pub enum DriverError {
    /// SQLite failed. Nothing was committed; the call may be repeated.
    Storage(rusqlite::Error),
    /// The kernel broke a rule of the framework. Nothing was committed.
    Kernel(KernelError),
    /// Kernel data did not encode, or stored data no longer decodes: after a change of
    /// the kernel it needs a migration (D15).
    Data(String),
    /// The shell's wiring is incomplete: a machine, collection or executor is not
    /// registered, or stored data names one that is not.
    Wiring(String),
}

/// An error of the kernel. The step that met it is not committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KernelError {
    /// `ignore()` or `reject()` with effects, or `no_change()` without effects.
    Malformed(MalformedDecision),
    /// `created` or `evolve` refused the recorded change.
    InconsistentLog,
    /// A routed event or a timer firing was rejected, but nobody waits for the answer
    /// (D45, item 4).
    RejectedWithoutSender,
    /// A query looks up by a column its collection does not list (D58, item 5).
    UnlistedColumn(&'static str),
    /// The kernel panicked, for example by asking for a fact `needs` did not declare.
    Panicked(String),
}

impl From<rusqlite::Error> for DriverError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Storage(error)
    }
}

impl From<KernelError> for DriverError {
    fn from(error: KernelError) -> Self {
        Self::Kernel(error)
    }
}

impl From<StepError> for KernelError {
    fn from(error: StepError) -> Self {
        match error {
            StepError::Malformed(malformed) => Self::Malformed(malformed),
            StepError::InconsistentLog => Self::InconsistentLog,
        }
    }
}

impl DriverError {
    pub(crate) fn data(what: &str, error: impl fmt::Display) -> Self {
        Self::Data(format!("{what}: {error}"))
    }
}

impl fmt::Display for DriverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(f, "storage failed: {error}"),
            Self::Kernel(error) => write!(f, "kernel error: {error}"),
            Self::Data(error) => write!(f, "kernel data: {error}"),
            Self::Wiring(error) => write!(f, "wiring: {error}"),
        }
    }
}

impl fmt::Display for KernelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(MalformedDecision::EffectsAfterSelfLoop) => {
                f.write_str("malformed decision: effects after ignore() or reject()")
            }
            Self::Malformed(MalformedDecision::NoChangeWithoutEffects) => {
                f.write_str("malformed decision: no_change() without effects")
            }
            Self::InconsistentLog => f.write_str("inconsistent log: the recorded change does not fit the state"),
            Self::RejectedWithoutSender => f.write_str("an event nobody waits for was rejected"),
            Self::UnlistedColumn(column) => write!(f, "a query looks up by the unlisted column {column:?}"),
            Self::Panicked(message) => write!(f, "the kernel panicked: {message}"),
        }
    }
}

impl std::error::Error for DriverError {}
impl std::error::Error for KernelError {}
