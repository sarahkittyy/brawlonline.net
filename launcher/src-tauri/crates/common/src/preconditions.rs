//! Checks that end a call with an error when they fail.
// Based on tiny-invariant
// https://github.com/alexreardon/tiny-invariant/blob/619da0f9119558cd57aeff1ba5d022cad74f9bc7/src/tiny-invariant.ts

use std::fmt;

/// The `Error` a failed check throws: its message is the check's (empty when none was given).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreconditionError {
    pub message: String,
}

impl fmt::Display for PreconditionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PreconditionError {}

impl From<PreconditionError> for ppo_ipc::IpcError {
    fn from(err: PreconditionError) -> Self {
        ppo_ipc::IpcError::new(err.message)
    }
}

pub struct Preconditions;

impl Preconditions {
    /// `Preconditions.checkExists(value, message)`: the value, or the error when it is null/undefined.
    pub fn check_exists<T>(value: Option<T>, message: impl Into<String>) -> Result<T, PreconditionError> {
        match value {
            Some(value) => Ok(value),
            None => Err(PreconditionError { message: message.into() }),
        }
    }

    /// `Preconditions.checkState(condition, message)`.
    pub fn check_state(condition: bool, message: impl Into<String>) -> Result<(), PreconditionError> {
        if condition {
            return Ok(());
        }
        // The required condition was not satisfied
        Err(PreconditionError { message: message.into() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_check_is_an_error_with_the_message() {
        assert_eq!(Preconditions::check_exists(Some(3), "x"), Ok(3));
        assert_eq!(
            Preconditions::check_exists(None::<i32>, "\"mainWindow\" is not defined").unwrap_err().to_string(),
            "\"mainWindow\" is not defined"
        );
        assert_eq!(Preconditions::check_state(true, "x"), Ok(()));
        let err = Preconditions::check_state(false, "Dolphin is already open. Close it first.").unwrap_err();
        assert_eq!(ppo_ipc::IpcError::from(err).js_string(), "Error: Dolphin is already open. Close it first.");
        // `new Error(undefined)`: no message.
        assert_eq!(ppo_ipc::IpcError::from(Preconditions::check_state(false, "").unwrap_err()).js_string(), "Error");
    }
}
