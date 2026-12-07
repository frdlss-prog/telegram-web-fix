pub use crate::hosts::Hosts;
use crate::{hosts, network};
use std::{
    env, io, mem,
    net::Ipv4Addr,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr,
    sync::mpsc::Sender,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, WAIT_OBJECT_0},
    System::{
        Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
        Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE},
    },
    UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
};

pub type Result<T> = std::result::Result<T, String>;

pub fn data_root() -> Result<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(|v| PathBuf::from(v).join("TelegramWebFix"))
        .ok_or("Не найдена папка локальных данных пользователя.".into())
}
#[link(name = "dnsapi")]
extern "system" {
    fn DnsFlushResolverCache() -> i32;
}

pub fn hosts_helper(ip: Option<Ipv4Addr>) -> Result<()> {
    let path = hosts::path().map_err(|e| e.to_string())?;
    hosts::edit(&path, ip)?;
    if unsafe { DnsFlushResolverCache() } == 0 {
        return Err("Записи hosts обновлены, но Windows не очистила кэш DNS.".into());
    }
    Ok(())
}

pub fn elevate(ip: Option<Ipv4Addr>) -> Result<()> {
    let exe: Vec<_> = env::current_exe()
        .map_err(|e| e.to_string())?
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let args = ip.map_or_else(|| "--remove".into(), |ip| format!("--apply {ip}"));
    let args = crate::wide(&args);
    let verb = crate::wide("runas");
    unsafe {
        let com = CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let mut info: SHELLEXECUTEINFOW = mem::zeroed();
        info.cbSize = mem::size_of_val(&info) as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        info.lpVerb = verb.as_ptr();
        info.lpFile = exe.as_ptr();
        info.lpParameters = args.as_ptr();
        let launched = ShellExecuteExW(&mut info);
        let error = io::Error::last_os_error();
        if com >= 0 {
            CoUninitialize();
        }
        if launched == 0 {
            if error.raw_os_error() == Some(1223) {
                return Err("Пользователь отменил запрос прав администратора.".into());
            }
            return Err(format!(
                "Не удалось запросить права администратора: {error}"
            ));
        }
        let mut code = 1;
        let ok = WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0
            && GetExitCodeProcess(info.hProcess, &mut code) != 0
            && code == 0;
        CloseHandle(info.hProcess);
        if !ok {
            return Err("Windows не завершила изменение hosts или очистку DNS.".into());
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Restore,
    Check(Ipv4Addr),
    Disable,
    Update,
    ResetList,
}
pub enum Event {
    Step(&'static str),
    Log(String),
    SearchProgress { checked: usize, total: usize },
    Done(Result<Option<Ipv4Addr>>),
}

// Cancellation and the transition to writing hosts must be mutually exclusive.
#[derive(Default)]
pub struct SearchControl(std::sync::atomic::AtomicU8);

impl SearchControl {
    const SEARCHING: u8 = 0;
    const CANCELLED: u8 = 1;
    const APPLYING: u8 = 2;

    pub fn searching(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire) == Self::SEARCHING
    }

    pub fn cancelled(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire) == Self::CANCELLED
    }

    pub fn cancel(&self) -> bool {
        self.transition(Self::CANCELLED)
    }

    fn begin_apply(&self) -> bool {
        self.transition(Self::APPLYING)
    }

    fn transition(&self, next: u8) -> bool {
        use std::sync::atomic::Ordering;
        self.0
            .compare_exchange(Self::SEARCHING, next, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_restore_does_not_apply_or_save_an_ip() {
        let root = tempfile::tempdir().unwrap();
        let search = std::sync::Arc::new(SearchControl::default());
        assert!(search.cancel());
        assert!(!search.begin_apply());
        let (tx, _) = std::sync::mpsc::channel();
        assert_eq!(perform(root.path(), Action::Restore, &tx, search), Ok(None));
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);

        let search = SearchControl::default();
        assert!(search.begin_apply());
        assert!(!search.cancel());
    }
}

pub fn perform(
    root: &Path,
    action: Action,
    tx: &Sender<Event>,
    search: std::sync::Arc<SearchControl>,
) -> Result<Option<Ipv4Addr>> {
    match action {
        Action::Disable => {
            let _ = tx.send(Event::Log(
                "Запрашиваем права для удаления записей hosts…".into(),
            ));
            elevate(None)?;
            if Hosts::read()?.marked {
                return Err("В hosts остался блок Telegram Web Fix.".into());
            }
        }
        Action::Update => {
            let _ = tx.send(Event::Log("Загружаем диапазоны Telegram по HTTPS.".into()));
            network::update(root)?;
        }
        Action::ResetList => network::reset(root)?,
        Action::Check(ip) => {
            let _ = tx.send(Event::Log(format!("Проверяем TCP и TLS для {ip}.")));
            network::check(ip)?;
            return Ok(Some(ip));
        }
        Action::Restore => {
            if search.cancelled() {
                return Ok(None);
            }
            let result = network::find(root, tx, search.clone());
            if !search.begin_apply() {
                return Ok(None);
            }
            let ip = result?;
            let _ = tx.send(Event::Log(format!("TLS подтверждён для {ip}.")));
            hosts::save(&root.join("telegram-web-ip.cfg"), ip.to_string().as_bytes())
                .map_err(|e| format!("Не удалось сохранить IP: {e}"))?;
            let _ = tx.send(Event::Step("Применяем настройки hosts…"));
            elevate(Some(ip))?;
            if Hosts::read()?.ip != Some(ip) {
                return Err("Не удалось подтвердить запись IP в hosts.".into());
            }
            return Ok(Some(ip));
        }
    }
    Ok(None)
}
