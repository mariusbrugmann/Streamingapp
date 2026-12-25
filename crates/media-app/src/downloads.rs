//! Files for the user, in their Downloads folder.

use std::{fs, fs::File, io::ErrorKind, io::Write, path::Path};

use crate::api::{AppError, ErrorCode};

const MOST_COPIES: u32 = 999;

/// Returns the name the file got. Never replaces another file.
pub fn save(
    folder: Option<&Path>,
    name: &str,
    extension: &str,
    text: &str,
) -> Result<String, AppError> {
    let failed = || {
        let message = "The file could not be saved in your Downloads folder.";
        AppError::new(ErrorCode::Storage, message)
    };
    let folder = folder.ok_or_else(failed)?;
    let name = file_name(name);
    for copy in 1..=MOST_COPIES {
        let name = match copy {
            1 => format!("{name}.{extension}"),
            _ => format!("{name} ({copy}).{extension}"),
        };
        let path = folder.join(&name);
        let mut file = match File::create_new(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(failed()),
        };
        if file.write_all(text.as_bytes()).is_err() {
            drop(file);
            // Half a file would only confuse.
            let _ = fs::remove_file(&path);
            return Err(failed());
        }
        return Ok(name);
    }
    Err(failed())
}

/// Windows refuses some characters, and some names whatever follows their first dot.
fn file_name(name: &str) -> String {
    let refused = |c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c);
    let name = name.replace(refused, "_");
    let name = name.trim_matches(' ').trim_end_matches(['.', ' ']);
    if name.is_empty() {
        return "Profile".to_owned();
    }
    let first = name.split('.').next().unwrap_or_default();
    let first = first.trim_end().to_uppercase();
    let is_device = matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|port| {
            let number = first.strip_prefix(port).unwrap_or_default();
            let mut number = number.chars();
            let is_number = |c| matches!(c, '0'..='9' | '¹' | '²' | '³');
            number.next().is_some_and(is_number) && number.next().is_none()
        });
    if is_device {
        return format!("_{name}");
    }
    name.to_owned()
}
