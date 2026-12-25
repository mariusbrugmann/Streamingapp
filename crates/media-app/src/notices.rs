//! The licences of everything the app contains. The installer puts them next to the app.

use std::{fs, path::Path};

use crate::api::{AppError, ErrorCode, Notice, Reply};

pub(crate) fn read(file: &Path) -> Result<Reply, AppError> {
    let missing = "The licences could not be read. They are also on the project's page.";
    let items: Option<Vec<Notice>> = fs::read(file)
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok());
    let items = items.ok_or_else(|| AppError::new(ErrorCode::NotFound, missing))?;
    Ok(Reply::Notices { items })
}
