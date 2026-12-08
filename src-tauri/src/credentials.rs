//! Current-user Windows DPAPI storage for the Groq key.

use std::path::PathBuf;

#[repr(C)]
struct DATA_BLOB {
    cb_data: u32,
    pb_data: *mut u8,
}

#[link(name = "crypt32")]
extern "system" {
    fn CryptProtectData(
        p_data_in: *const DATA_BLOB,
        sz_data_descr: *const u16,
        p_optional_entropy: *const DATA_BLOB,
        pv_reserved: *mut std::ffi::c_void,
        p_prompt_struct: *mut std::ffi::c_void,
        dw_flags: u32,
        p_data_out: *mut DATA_BLOB,
    ) -> i32;

    fn CryptUnprotectData(
        p_data_in: *const DATA_BLOB,
        ppsz_data_descr: *mut *mut u16,
        p_optional_entropy: *const DATA_BLOB,
        pv_reserved: *mut std::ffi::c_void,
        p_prompt_struct: *mut std::ffi::c_void,
        dw_flags: u32,
        p_data_out: *mut DATA_BLOB,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(h_mem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
}

const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x01;

fn dpapi_encrypt(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let in_blob = DATA_BLOB {
        cb_data: plaintext.len() as u32,
        pb_data: plaintext.as_ptr() as *mut u8,
    };
    let mut out_blob = DATA_BLOB {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ret = unsafe {
        CryptProtectData(
            &in_blob,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ret == 0 {
        return Err("CryptProtectData failed".into());
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize) };
    let vec = slice.to_vec();
    unsafe {
        LocalFree(out_blob.pb_data as *mut _);
    }
    Ok(vec)
}

fn dpapi_decrypt(ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    let in_blob = DATA_BLOB {
        cb_data: ciphertext.len() as u32,
        pb_data: ciphertext.as_ptr() as *mut u8,
    };
    let mut out_blob = DATA_BLOB {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ret = unsafe {
        CryptUnprotectData(
            &in_blob,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ret == 0 {
        return Err("CryptUnprotectData failed".into());
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize) };
    let vec = slice.to_vec();
    unsafe {
        LocalFree(out_blob.pb_data as *mut _);
    }
    Ok(vec)
}

fn encrypted_fallback_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("APPDATA"))?;
    let dir = PathBuf::from(appdata).join("Spitit");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join("api_key.enc"))
}

fn legacy_plain_key_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("APPDATA"))?;
    let path = PathBuf::from(appdata).join("Spitit").join("groq.key");
    if path.exists() {
        Some(path)
    } else {
        None
    }
}

fn read_encrypted(path: &std::path::Path) -> Result<Option<String>, String> {
    use std::io::ErrorKind;
    match std::fs::read(path) {
        Ok(bytes) => String::from_utf8(dpapi_decrypt(&bytes)?)
            .map(Some).map_err(|_| "Saved API key is invalid".into()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Could not read saved API key: {e}")),
    }
}

fn remove_if_present(path: &std::path::Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Could not remove saved API key: {e}")),
    }
}

pub fn save_api_key(api_key: &str) -> Result<(), String> {
    let path = encrypted_fallback_path().ok_or("Windows app data directory is unavailable")?;
    let key = api_key.trim();
    if key.is_empty() {
        // Do not let a stale plaintext file resurrect a deleted key.
        if let Some(legacy) = legacy_plain_key_path() {
            remove_if_present(&legacy)?;
        }
        return remove_if_present(&path);
    }
    let bytes = dpapi_encrypt(key.as_bytes())?;
    // Write to a temporary file in the same directory; replace only after the
    // entire protected blob was written successfully.
    let temp = path.with_extension("enc.tmp");
    std::fs::write(&temp, bytes).map_err(|e| format!("Could not write saved API key: {e}"))?;
    if let Err(e) = std::fs::rename(&temp, &path) {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("Could not replace saved API key: {e}"));
    }
    if let Some(legacy) = legacy_plain_key_path() {
        remove_if_present(&legacy)?;
    }
    Ok(())
}

pub fn get_api_key() -> Result<String, String> {
    let path = encrypted_fallback_path().ok_or("Windows app data directory is unavailable")?;
    if let Some(key) = read_encrypted(&path)? {
        if let Some(legacy) = legacy_plain_key_path() {
            let _ = remove_if_present(&legacy);
        }
        return Ok(key);
    }
    if let Some(legacy) = legacy_plain_key_path() {
        let key = std::fs::read_to_string(&legacy)
            .map_err(|e| format!("Could not read legacy key: {e}"))?.trim().to_owned();
        // Non-recursive, and remove the old file only after encrypted storage succeeds.
        save_api_key(&key)?;
        return Ok(key);
    }
    Ok(String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_round_trip() {
        let secret = b"test-only-value-not-an-api-key";
        let blob = dpapi_encrypt(secret).unwrap();
        assert_ne!(blob, secret);
        assert_eq!(dpapi_decrypt(&blob).unwrap(), secret);
        assert!(dpapi_decrypt(b"invalid blob").is_err());
    }
}
