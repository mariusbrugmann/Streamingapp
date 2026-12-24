//! Encrypts with Windows DPAPI, tied to the signed-in Windows user.

use std::{ptr, slice};

use windows::Win32::{
    Foundation::{HLOCAL, LocalFree},
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};

use crate::registry::{SecretBox, SecretError};

pub struct DpapiSecretBox;

impl SecretBox for DpapiSecretBox {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, SecretError> {
        convert(plain, |input, output| {
            // SAFETY: both blobs are valid for the whole call.
            unsafe {
                CryptProtectData(
                    input,
                    None,
                    None,
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    output,
                )
            }
        })
    }

    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, SecretError> {
        convert(sealed, |input, output| {
            // SAFETY: both blobs are valid for the whole call.
            unsafe {
                CryptUnprotectData(
                    input,
                    None,
                    None,
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    output,
                )
            }
        })
    }
}

fn convert(
    data: &[u8],
    call: impl FnOnce(*const CRYPT_INTEGER_BLOB, *mut CRYPT_INTEGER_BLOB) -> windows::core::Result<()>,
) -> Result<Vec<u8>, SecretError> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).map_err(|_| SecretError)?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    call(&input, &mut output).map_err(|_| SecretError)?;
    // SAFETY: on success Windows returns a buffer of this length, which we must free.
    unsafe {
        let result = slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_hides() {
        let sealed = DpapiSecretBox.seal(b"SECRET").unwrap();
        assert!(!sealed.windows(6).any(|part| part == b"SECRET"));
        assert_eq!(DpapiSecretBox.open(&sealed).unwrap(), b"SECRET");
        assert_eq!(DpapiSecretBox.open(b"nonsense"), Err(SecretError));
    }
}
