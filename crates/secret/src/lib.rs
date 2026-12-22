use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_empty() {
            "Secret(empty)"
        } else {
            "Secret(hidden)"
        })
    }
}

impl Serialize for Secret {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.0.is_empty() {
            return s.serialize_str("");
        }
        s.serialize_str(&protection::protect(&self.0).map_err(serde::ser::Error::custom)?)
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self(protection::unprotect(String::deserialize(d)?)))
    }
}

#[cfg(windows)]
mod protection {
    use std::{io, ptr, slice};

    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    const PREFIX: &str = "dpapi:";

    fn convert(data: &[u8], protect: bool) -> io::Result<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };
        unsafe {
            let (none, flags) = (ptr::null(), CRYPTPROTECT_UI_FORBIDDEN);
            let ok = if protect {
                CryptProtectData(&input, ptr::null(), none, ptr::null(), ptr::null(), flags, &mut output)
            } else {
                CryptUnprotectData(
                    &input,
                    ptr::null_mut(),
                    none,
                    ptr::null(),
                    ptr::null(),
                    flags,
                    &mut output,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            let result = slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(output.pbData.cast());
            Ok(result)
        }
    }

    pub fn protect(text: &str) -> io::Result<String> {
        Ok(format!("{PREFIX}{}", STANDARD.encode(convert(text.as_bytes(), true)?)))
    }

    pub fn unprotect(stored: String) -> String {
        let Some(encoded) = stored.strip_prefix(PREFIX) else {
            return stored;
        };
        STANDARD
            .decode(encoded)
            .ok()
            .and_then(|data| convert(&data, false).ok())
            .and_then(|data| String::from_utf8(data).ok())
            .unwrap_or_default()
    }
}

#[cfg(not(windows))]
mod protection {
    pub fn protect(text: &str) -> std::io::Result<String> {
        Ok(text.to_owned())
    }

    pub fn unprotect(stored: String) -> String {
        stored
    }
}
