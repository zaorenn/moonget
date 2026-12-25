//! The cookies of an unfinished download, kept so that it can go on after a restart: only this user on this PC can open them.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};

fn turn(bytes: &[u8], close: bool) -> Option<Vec<u8>> {
    let inp = CRYPT_INTEGER_BLOB { cbData: u32::try_from(bytes.len()).ok()?, pbData: bytes.as_ptr().cast_mut() };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: both blobs are locals; what Windows gives is copied and freed once
    unsafe {
        let (none, zero, more) = (std::ptr::null(), std::ptr::null_mut(), std::ptr::null());
        let ok = if close { CryptProtectData(&inp, none, std::ptr::null(), more, std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out) } else { CryptUnprotectData(&inp, zero, std::ptr::null(), more, std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out) };
        if ok == 0 || out.pbData.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Some(v)
    }
}

pub fn seal(text: &str) -> Option<String> {
    turn(text.as_bytes(), true).map(|b| STANDARD.encode(b))
}
pub fn open(sealed: &str) -> Option<String> {
    String::from_utf8(turn(&STANDARD.decode(sealed).ok()?, false)?).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_is_sealed_opens_here_and_does_not_show() {
        let s = super::seal("session=geheim").unwrap();
        assert!(!s.contains("geheim"));
        assert_eq!(super::open(&s).as_deref(), Some("session=geheim"));
        assert_eq!(super::open("bm90aGluZw=="), None);
    }
}
