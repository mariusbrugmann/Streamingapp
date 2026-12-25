//! Keeps work that waited for an addon from bringing back what was deleted meanwhile.

use std::sync::{Mutex, MutexGuard};

use crate::{
    api::{AppError, ErrorCode},
    lock,
};

/// Ends each time all data is deleted.
#[derive(Default)]
pub struct Era(Mutex<u64>);

impl Era {
    /// To be asked before waiting.
    pub fn now(&self) -> u64 {
        *lock(&self.0)
    }

    /// To be held while saving, after waiting. Refuses if all data was deleted since.
    pub fn hold(&self, since: u64) -> Result<MutexGuard<'_, u64>, AppError> {
        let now = lock(&self.0);
        if *now == since {
            return Ok(now);
        }
        let message = "All data was deleted in the meantime.";
        Err(AppError::new(ErrorCode::NotFound, message))
    }

    /// To be held while deleting.
    pub fn end(&self) -> MutexGuard<'_, u64> {
        let mut now = lock(&self.0);
        *now += 1;
        now
    }
}
