//! 仅保留当前播放档案。Windows 由当前用户的 DPAPI 保护，其他平台只使用进程内授权。
use super::{has_login_cookie, valid_scope};
use crate::settings::atomic_write_bytes;
use std::fs;
use std::path::Path;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

const FILE: &str = "active.dpapi";

fn transform(input: &mut [u8], protect: bool) -> Result<Vec<u8>, String> {
    let blob = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into().map_err(|_| "播放档案过大")?,
        pbData: input.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // 输入借用到调用结束。成功后系统分配输出缓冲区，复制后用 LocalFree 归还。
    unsafe {
        if protect {
            CryptProtectData(
                &blob,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &blob,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
        .map_err(|_| "当前系统用户无法访问播放授权")?;
        if output.pbData.is_null() {
            return Err("播放授权为空".into());
        }
        let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let result = bytes.to_vec();
        bytes.fill(0);
        let _ = LocalFree(HLOCAL(output.pbData.cast()));
        Ok(result)
    }
}

pub fn load(root: &Path) -> Option<(String, String)> {
    let mut encrypted = fs::read(root.join(FILE)).ok()?;
    let mut data = transform(&mut encrypted, false).ok()?;
    let record = serde_json::from_slice::<(String, String)>(&data);
    data.fill(0);
    let (scope, cookie) = record.ok()?;
    (valid_scope(&scope) && scope.starts_with("account-") && has_login_cookie(&cookie))
        .then_some((scope, cookie))
}

pub fn revoke(root: &Path) -> Result<(), String> {
    match fs::remove_file(root.join(FILE)) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("删除播放授权失败".into()),
    }
}

pub fn save(root: &Path, scope: &str, cookie: &str) -> Result<(), String> {
    if !scope.starts_with("account-") || !has_login_cookie(cookie) {
        return revoke(root);
    }
    let mut data = serde_json::to_vec(&(scope, cookie)).map_err(|e| e.to_string())?;
    let encrypted = transform(&mut data, true);
    data.fill(0);
    atomic_write_bytes(&root.join(FILE), &encrypted?)
}

#[test]
fn protected_profile_refresh_corruption_and_logout() {
    let root = std::env::temp_dir().join(format!("ypm-dpapi-{:016x}", rand::random::<u64>()));
    save(&root, "account-7", "MUSIC_U=fixture-one").unwrap();
    let bytes = fs::read(root.join(FILE)).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("fixture-one"));
    assert_eq!(load(&root).unwrap().0, "account-7");
    save(&root, "account-7", "MUSIC_U=fixture-two").unwrap();
    assert_eq!(load(&root).unwrap().1, "MUSIC_U=fixture-two");
    fs::write(root.join(FILE), b"invalid").unwrap();
    assert!(load(&root).is_none());
    save(&root, "guest", "").unwrap();
    assert!(!root.join(FILE).exists());
    fs::remove_dir(root).unwrap();
}
