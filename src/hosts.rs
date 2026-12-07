use crate::backend::Result;
use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    net::Ipv4Addr,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
    },
    path::{Path, PathBuf},
    ptr,
};
use windows_sys::Win32::{
    Storage::FileSystem::{ReplaceFileW, FILE_SHARE_DELETE, FILE_SHARE_READ},
    System::SystemInformation::GetSystemDirectoryW,
};

const MARKER: &str = "# telegram-web-fix";
const END: &str = "# end telegram-web-fix";
pub fn domains() -> impl Iterator<Item = &'static str> {
    include_str!("../lists/telegram-hosts-domains.txt")
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
}
pub fn path() -> io::Result<PathBuf> {
    let mut buf = [0u16; 32768];
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return Err(io::Error::last_os_error());
    }
    Ok(PathBuf::from(OsString::from_wide(&buf[..n])).join("drivers/etc/hosts"))
}
pub fn backup_dir(path: &Path) -> PathBuf {
    path.with_file_name("telegram-web-fix-backup")
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Hosts {
    pub marked: bool,
    pub ip: Option<Ipv4Addr>,
}
impl Hosts {
    pub fn read() -> Result<Self> {
        let bytes = match fs::read(path().map_err(|e| e.to_string())?) {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("Не удалось прочитать hosts: {e}")),
        };
        Ok(split_block(&bytes)?.0)
    }
}

// Keep unrelated lines byte-for-byte, including ANSI comments and the UTF-8 BOM.
fn split_block(input: &[u8]) -> Result<(Hosts, Vec<u8>)> {
    if input.contains(&0) {
        return Err("Не поддерживается кодировка hosts с нулевыми байтами.".into());
    }
    let mut keep = Vec::with_capacity(input.len());
    let mut state = Hosts::default();
    let mut inside = false;
    let body = if let Some(body) = input.strip_prefix(b"\xef\xbb\xbf") {
        keep.extend_from_slice(b"\xef\xbb\xbf");
        body
    } else {
        input
    };
    for raw in body.split_inclusive(|b| *b == b'\n') {
        let line = std::str::from_utf8(raw).unwrap_or("").trim();
        if [MARKER, "# zapret-telegram-web-fix"]
            .iter()
            .any(|m| line.eq_ignore_ascii_case(m))
        {
            inside = true;
            state.marked = true;
            continue;
        }
        if inside {
            if line == END {
                inside = false;
                continue;
            }
            let mut fields = line.split_whitespace();
            if let (Some(address), Some(domain), None) =
                (fields.next(), fields.next(), fields.next())
            {
                let ip = address.parse::<Ipv4Addr>().ok();
                if (address == "::1" || ip.is_some())
                    && domains().any(|d| d.eq_ignore_ascii_case(domain))
                {
                    if domain.eq_ignore_ascii_case("web.telegram.org") && ip.is_some() {
                        state.ip = ip;
                    }
                    continue;
                }
            }
        }
        inside = false;
        keep.extend_from_slice(raw);
    }
    Ok((state, keep))
}

pub fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

fn replace(path: &Path, bytes: &[u8], exists: bool) -> io::Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    if !exists {
        temp.persist_noclobber(path)?;
        return Ok(());
    }
    let replacement = temp.into_temp_path();
    let wide = |p: &Path| {
        p.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    let original_permissions = fs::metadata(path)?.permissions();
    if original_permissions.readonly() {
        let mut writable = original_permissions.clone();
        writable.set_readonly(false);
        fs::set_permissions(path, writable)?;
    }
    // ReplaceFile carries forward the original Windows ACL.
    let ok = unsafe {
        ReplaceFileW(
            wide(path).as_ptr(),
            wide(&replacement).as_ptr(),
            ptr::null(),
            0,
            ptr::null(),
            ptr::null(),
        )
    };
    let result = if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    };
    if original_permissions.readonly() {
        fs::set_permissions(path, original_permissions)?;
    }
    result
}

pub fn edit(path: &Path, ip: Option<Ipv4Addr>) -> Result<()> {
    let backups = backup_dir(path);
    fs::create_dir_all(&backups).map_err(|e| e.to_string())?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(backups.join("write.lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let mut file = match OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .open(path)
    {
        Ok(f) => Some(f),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    let mut before = Vec::new();
    if let Some(f) = &mut file {
        f.read_to_end(&mut before).map_err(|e| e.to_string())?;
    }
    let (_, mut after) = split_block(&before)?;
    if let Some(ip) = ip {
        let offset = if after.starts_with(b"\xef\xbb\xbf") {
            3
        } else {
            0
        };
        let unrelated = after.split_off(offset);
        after.extend_from_slice(b"# telegram-web-fix\r\n");
        for address in [ip.to_string(), "::1".into()] {
            for name in domains() {
                after.extend_from_slice(format!("{address} {name}\r\n").as_bytes());
            }
        }
        after.extend_from_slice(END.as_bytes());
        after.extend_from_slice(b"\r\n");
        after.extend_from_slice(&unrelated);
    }
    if before == after {
        return Ok(());
    }
    let first = backups.join("hosts.backup");
    if !first.try_exists().map_err(|e| e.to_string())? {
        save(&first, &before).map_err(|e| format!("Резервная копия: {e}"))?;
    }
    save(&backups.join("hosts-last.backup"), &before)
        .map_err(|e| format!("Резервная копия: {e}"))?;
    replace(path, &after, file.is_some()).map_err(|e| format!("Запись hosts: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn apply_replace_remove_and_preserve_backups() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts");
        let original = b"\xef\xbb\xbf1.2.3.4 t.me\r\n# \x98";
        fs::write(&path, original).unwrap();
        for ip in ["192.0.2.1", "192.0.2.2"] {
            let ip = ip.parse().unwrap();
            edit(&path, Some(ip)).unwrap();
            assert_eq!(
                split_block(&fs::read(&path).unwrap()).unwrap().0.ip,
                Some(ip)
            );
        }
        edit(&path, None).unwrap();
        edit(&path, None).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(
            fs::read(backup_dir(&path).join("hosts.backup")).unwrap(),
            original
        );
        assert!(
            split_block(&fs::read(backup_dir(&path).join("hosts-last.backup")).unwrap())
                .unwrap()
                .0
                .marked
        );
    }
    #[test]
    fn can_edit_missing_and_readonly_hosts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts");
        edit(&path, None).unwrap();
        assert!(!path.exists());
        edit(&path, Some(Ipv4Addr::new(192, 0, 2, 1))).unwrap();
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&path, perms).unwrap();
        edit(&path, None).unwrap();
        assert!(fs::read(&path).unwrap().is_empty());
        let mut perms = fs::metadata(&path).unwrap().permissions();
        assert!(perms.readonly());
        perms.set_readonly(false);
        fs::set_permissions(path, perms).unwrap();
    }

    #[test]
    fn removes_legacy_block_only() {
        let (state,keep)=split_block(b"# zapret-telegram-web-fix\n1.2.3.4 WEB.TELEGRAM.ORG\n::1 t.me\n1.2.3.4 unrelated.test\n").unwrap();
        assert_eq!(state.ip, Some(Ipv4Addr::new(1, 2, 3, 4)));
        assert_eq!(keep, b"1.2.3.4 unrelated.test\n");
    }
}
