use crate::{
    backend::{Event, Result, SearchControl},
    hosts,
};
use native_tls::TlsConnector;
use reqwest::blocking::Client;
use serde::Deserialize;
use std::{
    collections::{HashSet, VecDeque},
    fs,
    io::Read,
    net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs},
    path::Path,
    sync::{
        mpsc::{self, RecvTimeoutError, Sender},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

const WEB: [&str; 4] = [
    "web.telegram.org",
    "kws2.web.telegram.org",
    "telegram.me",
    "t.me",
];
const BUNDLED: &str = include_str!("../lists/telegram-ip-candidates.txt");
const CIDR: &str = include_str!("../lists/telegram-cidr-official.txt");
const OFFICIAL: &str = "https://core.telegram.org/resources/cidr.txt";
const DOH: [&str; 2] = [
    "https://cloudflare-dns.com/dns-query",
    "https://dns.google/resolve",
];
const SECONDS: Duration = Duration::from_secs(4);
const CACHE_FILE: &str = "telegram-cidr.txt";
const RESET_MARKER: &str = "use-bundled-addresses";
static CACHE_WRITE: Mutex<()> = Mutex::new(());

pub fn has_download(root: &Path) -> bool {
    root.join(CACHE_FILE).is_file()
}

pub fn needs_initial_download(root: &Path) -> bool {
    !has_download(root) && !root.join(RESET_MARKER).is_file()
}

pub fn reset(root: &Path) -> Result<()> {
    let _guard = CACHE_WRITE.lock().unwrap();
    hosts::save(&root.join(RESET_MARKER), b"1")
        .map_err(|e| format!("Не удалось сохранить выбор встроенного списка: {e}"))?;
    match fs::remove_file(root.join(CACHE_FILE)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Не удалось удалить список IP: {e}")),
    }
}

fn client(timeout: Duration) -> Result<Client> {
    Client::builder()
        .https_only(true)
        .timeout(timeout)
        .build()
        .map_err(|e| e.to_string())
}

#[derive(Deserialize)]
struct Answer {
    #[serde(rename = "type")]
    kind: u16,
    data: String,
}
#[derive(Deserialize)]
struct Records {
    #[serde(default, rename = "Answer")]
    answers: Vec<Answer>,
}

fn doh(client: &Client, name: &str) -> Vec<Ipv4Addr> {
    for url in DOH {
        let response = client
            .get(url)
            .header("Accept", "application/dns-json")
            .query(&[("name", name), ("type", "A")])
            .send();
        if let Ok(records) = response.and_then(|r| r.error_for_status()?.json::<Records>()) {
            let ips: Vec<_> = records
                .answers
                .into_iter()
                .filter(|a| a.kind == 1)
                .filter_map(|a| a.data.parse().ok())
                .collect();
            if !ips.is_empty() {
                return ips;
            }
        }
    }
    Vec::new()
}

fn dns_candidates() -> Vec<Ipv4Addr> {
    let client = client(Duration::from_secs(2)).ok();
    thread::scope(|scope| {
        let workers: Vec<_> = WEB
            .iter()
            .map(|name| {
                scope.spawn(|| {
                    let mut ips = Vec::new();
                    if let Ok(addrs) = (*name, 443).to_socket_addrs() {
                        ips.extend(addrs.filter_map(|a| match a {
                            SocketAddr::V4(a) => Some(*a.ip()),
                            _ => None,
                        }));
                    }
                    if let Some(client) = &client {
                        ips.extend(doh(client, name));
                    }
                    ips
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap_or_default())
            .collect()
    })
}

fn handshake(
    tls: &TlsConnector,
    ip: Ipv4Addr,
    timeout: Duration,
    search: Option<&SearchControl>,
) -> Result<()> {
    for (n, name) in WEB.iter().enumerate() {
        if search.is_some_and(|control| !control.searching()) {
            return Err("Поиск отменён.".into());
        }
        let socket = match TcpStream::connect_timeout(&(ip, 443).into(), timeout) {
            Ok(s) => s,
            // Same policy as the original scanner: a later unreachable alias can be skipped.
            Err(_) if n > 0 => continue,
            Err(e) => return Err(format!("{name}: {e}")),
        };
        socket
            .set_read_timeout(Some(Duration::from_secs(8)))
            .map_err(|e| e.to_string())?;
        socket
            .set_write_timeout(Some(SECONDS))
            .map_err(|e| e.to_string())?;
        tls.connect(name, socket)
            .map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}
pub fn check(ip: Ipv4Addr) -> Result<()> {
    handshake(
        &TlsConnector::new().map_err(|e| e.to_string())?,
        ip,
        SECONDS,
        None,
    )
}

fn blocks(text: &str) -> Vec<(u32, u32)> {
    text.lines()
        .filter_map(|s| {
            let (addr, prefix) = s.trim().split_once('/')?;
            let ip = u32::from(addr.parse::<Ipv4Addr>().ok()?);
            let prefix = prefix.parse::<u32>().ok()?;
            if !(8..=32).contains(&prefix) {
                return None;
            }
            let size = 1u32 << (32 - prefix);
            Some((ip & !(size - 1), size))
        })
        .collect()
}

fn sample(ranges: &[(u32, u32)]) -> Vec<Ipv4Addr> {
    let mut result = Vec::new();
    for &(base, size) in ranges {
        let fixed = [
            1, 2, 5, 10, 15, 20, 30, 40, 50, 60, 70, 80, 90, 100, 120, 150, 200, 250, 300, 400,
            500, 600, 700, 800, 900, 1000, 1500, 2000, 2500, 3000,
        ];
        let step = (size / 40).max(1) as usize;
        if size <= 2 {
            result.extend((0..size).map(|i| Ipv4Addr::from(base + i)));
            continue;
        }
        for i in fixed
            .into_iter()
            .chain([size - 2])
            .chain((0..size - 1).step_by(step))
        {
            if i > 0 && i < size - 1 {
                result.push(Ipv4Addr::from(base + i));
            }
        }
    }
    result.sort_unstable();
    result.dedup();
    result
}

fn download_ranges(client: &Client, url: &str) -> Option<String> {
    let response = client.get(url).send().ok()?.error_for_status().ok()?;
    let mut text = String::new();
    response.take(65537).read_to_string(&mut text).ok()?;
    let ranges = blocks(&text);
    (text.len() <= 65536 && !ranges.is_empty() && ranges.len() <= 256).then_some(text)
}
fn fetch_ranges(search: Option<&SearchControl>) -> Result<String> {
    let client = client(Duration::from_secs(8))?;
    let active = || search.is_none_or(|control| !control.cancelled());
    let mut text = download_ranges(&client, OFFICIAL);
    if text.is_none() && active() {
        for ip in doh(&client, "core.telegram.org").into_iter().take(2) {
            if !active() {
                break;
            }
            let client = Client::builder()
                .https_only(true)
                .no_proxy()
                .resolve("core.telegram.org", (ip, 443).into())
                .timeout(Duration::from_secs(8))
                .build()
                .map_err(|e| e.to_string())?;
            text = download_ranges(&client, OFFICIAL);
            if text.is_some() {
                break;
            }
        }
    }
    for mirror in [
        "https://raw.githubusercontent.com/fernvenue/telegram-cidr-list/master/CIDR.txt",
        "https://gitlab.com/fernvenue/telegram-cidr-list/-/raw/master/CIDR.txt",
        "https://cdn.jsdelivr.net/gh/fernvenue/telegram-cidr-list@master/CIDR.txt",
    ] {
        if text.is_some() || !active() {
            break;
        }
        text = download_ranges(&client, mirror);
    }
    text.ok_or("Источники недоступны. Для поиска сохранён прежний список адресов.".into())
}

pub fn update(root: &Path) -> Result<()> {
    let text = fetch_ranges(None)?;
    let _guard = CACHE_WRITE.lock().unwrap();
    save_ranges(root, &text)
}

fn save_ranges(root: &Path, text: &str) -> Result<()> {
    hosts::save(&root.join(CACHE_FILE), text.as_bytes()).map_err(|e| e.to_string())
}

fn read_ip(path: &Path) -> Option<Ipv4Addr> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

enum SearchMessage {
    Probed(Ipv4Addr, bool),
    Resolved(Vec<Ipv4Addr>),
    Downloaded(Result<String>, Result<bool>),
}

fn enqueue(
    queue: &mut VecDeque<(Ipv4Addr, Duration)>,
    seen: &mut HashSet<Ipv4Addr>,
    ranges: &[(u32, u32)],
    ips: impl IntoIterator<Item = Ipv4Addr>,
    timeout: Duration,
) {
    for ip in ips {
        let address = u32::from(ip);
        if ranges
            .iter()
            .any(|&(base, size)| address & !(size - 1) == base)
            && seen.insert(ip)
        {
            queue.push_back((ip, timeout));
        }
    }
}

pub fn find(root: &Path, tx: &Sender<Event>, search: Arc<SearchControl>) -> Result<Ipv4Addr> {
    let cache = fs::read_to_string(root.join(CACHE_FILE)).unwrap_or_default();
    let cached_ranges = blocks(&cache);
    let mut ranges = blocks(CIDR);
    ranges.extend_from_slice(&cached_ranges);
    let tls = TlsConnector::new().map_err(|e| e.to_string())?;
    let saved = read_ip(&root.join("telegram-web-ip.cfg")).or_else(|| {
        let exe = std::env::current_exe().ok()?;
        read_ip(&exe.parent()?.join("telegram-web-ip.cfg"))
    });
    let preferred = Ipv4Addr::new(149, 154, 167, 220);
    let mut queue = VecDeque::new();
    let mut seen = HashSet::new();
    enqueue(
        &mut queue,
        &mut seen,
        &ranges,
        saved.into_iter().chain([preferred]),
        SECONDS,
    );
    let probe_timeout = Duration::from_secs(1);
    enqueue(
        &mut queue,
        &mut seen,
        &ranges,
        BUNDLED.lines().filter_map(|s| s.trim().parse().ok()),
        probe_timeout,
    );
    enqueue(
        &mut queue,
        &mut seen,
        &ranges,
        sample(&cached_ranges),
        probe_timeout,
    );

    let (results, messages) = mpsc::channel();
    let (probes, jobs) = mpsc::channel();
    let jobs = Arc::new(Mutex::new(jobs));
    let workers = std::env::var("TG_SCAN_PARALLEL")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(16)
        .clamp(1, 32);
    for _ in 0..workers {
        let (jobs, results, tls, search) =
            (jobs.clone(), results.clone(), tls.clone(), search.clone());
        thread::spawn(move || loop {
            let Ok((ip, timeout)) = jobs.lock().unwrap().recv() else {
                break;
            };
            if !search.searching() {
                break;
            }
            let ok = handshake(&tls, ip, timeout, Some(&search)).is_ok();
            if results.send(SearchMessage::Probed(ip, ok)).is_err() {
                break;
            }
        });
    }
    drop(jobs);
    let mut resolving = true;
    let dns_deadline = std::time::Instant::now() + Duration::from_secs(10);
    let dns_results = results.clone();
    thread::spawn(move || {
        let _ = dns_results.send(SearchMessage::Resolved(dns_candidates()));
    });

    let mut downloading = needs_initial_download(root);
    if downloading {
        let _ = tx.send(Event::Log(
            "Загружаем список IP параллельно с поиском.".into(),
        ));
        let search = search.clone();
        let results = results.clone();
        let root = root.to_owned();
        thread::spawn(move || {
            let result = fetch_ranges(Some(&search));
            let saved = if let Ok(text) = &result {
                let _guard = CACHE_WRITE.lock().unwrap();
                if !search.cancelled() && needs_initial_download(&root) {
                    save_ranges(&root, text).map(|()| true)
                } else {
                    Ok(false)
                }
            } else {
                Ok(false)
            };
            let _ = results.send(SearchMessage::Downloaded(result, saved));
        });
    }
    drop(results);

    let _ = tx.send(Event::Step("Проверяем адреса Telegram…"));
    let mut checked = 0;
    let mut in_flight = 0;
    let mut resolved = Vec::new();
    let mut waiting = false;
    let mut last_progress = None;
    while search.searching() {
        while in_flight < workers {
            let Some(probe) = queue.pop_front() else {
                break;
            };
            probes
                .send(probe)
                .map_err(|_| "Проверка адресов прервана.")?;
            in_flight += 1;
        }
        if last_progress != Some((checked, seen.len())) {
            last_progress = Some((checked, seen.len()));
            let _ = tx.send(Event::SearchProgress {
                checked,
                total: seen.len(),
            });
        }

        if resolving && std::time::Instant::now() >= dns_deadline {
            resolving = false;
        }
        if in_flight == 0 {
            if !resolving && !downloading {
                break;
            }
            if !waiting {
                let _ = tx.send(Event::Step("Ждём дополнительные IP…"));
                waiting = true;
            }
        } else if waiting {
            let _ = tx.send(Event::Step("Проверяем адреса Telegram…"));
            waiting = false;
        }

        let message = match messages.recv_timeout(Duration::from_millis(100)) {
            Ok(message) => message,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if !search.searching() {
            break;
        }
        match message {
            SearchMessage::Probed(ip, ok) => {
                checked += 1;
                in_flight -= 1;
                if ok {
                    let _ = tx.send(Event::SearchProgress {
                        checked,
                        total: seen.len(),
                    });
                    return Ok(ip);
                }
            }
            SearchMessage::Resolved(ips) => {
                resolving = false;
                resolved = ips;
                let mut priority = VecDeque::new();
                enqueue(
                    &mut priority,
                    &mut seen,
                    &ranges,
                    resolved.iter().copied(),
                    probe_timeout,
                );
                priority.append(&mut queue);
                queue = priority;
            }
            SearchMessage::Downloaded(result, saved) => {
                downloading = false;
                match result {
                    Ok(text) => {
                        let downloaded = blocks(&text);
                        ranges.extend_from_slice(&downloaded);
                        enqueue(
                            &mut queue,
                            &mut seen,
                            &ranges,
                            resolved.iter().copied().chain(sample(&downloaded)),
                            probe_timeout,
                        );
                        match saved {
                            Ok(true) => {
                                let _ = tx.send(Event::Log(
                                    "Список адресов обновлён автоматически.".into(),
                                ));
                            }
                            Err(e) => {
                                let _ = tx
                                    .send(Event::Log(format!("Не удалось сохранить список: {e}")));
                            }
                            Ok(false) => {}
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Event::Log(e));
                    }
                }
            }
        }
    }
    Err("Рабочий IP не найден. Проверьте сеть или обновите список IP в настройках.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reset_removes_only_the_download() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(needs_initial_download(root));
        fs::write(root.join(CACHE_FILE), CIDR).unwrap();
        let saved = root.join("telegram-web-ip.cfg");
        fs::write(&saved, "149.154.167.220").unwrap();
        assert!(has_download(root));
        assert!(!needs_initial_download(root));
        reset(root).unwrap();
        reset(root).unwrap();
        assert!(!has_download(root));
        assert!(!needs_initial_download(root));
        assert_eq!(read_ip(&saved), Some(Ipv4Addr::new(149, 154, 167, 220)));
    }
    #[test]
    #[ignore = "requires a live connection to the Telegram network"]
    fn live_update_search_and_tls_without_applying_hosts() {
        let dir = tempfile::tempdir().unwrap();
        update(dir.path()).unwrap();
        assert!(
            !blocks(&fs::read_to_string(dir.path().join("telegram-cidr.txt")).unwrap()).is_empty()
        );
        let (tx, _) = std::sync::mpsc::channel();
        let ip = find(dir.path(), &tx, Arc::default()).unwrap();
        println!("Telegram TLS: {ip}");
        check(ip).unwrap();
        let clean = tempfile::tempdir().unwrap();
        let (tx, events) = mpsc::channel();
        let search = Arc::new(SearchControl::default());
        let ip = find(clean.path(), &tx, search.clone()).unwrap();
        search.cancel();
        assert!(events
            .try_iter()
            .any(|e| matches!(e, Event::SearchProgress { checked, .. } if checked > 0)));
        println!("Clean-profile parallel search: {ip}");
    }
    #[test]
    fn samples_real_bundled_ranges_and_handles_small_blocks() {
        let addr = Ipv4Addr::new(192, 0, 2, 7);
        assert_eq!(sample(&blocks("192.0.2.7/32")), vec![addr]);
        assert_eq!(sample(&blocks("192.0.2.7/31")).len(), 2);
        assert!(blocks("::1/128\n1.2.3.4/0\n<html>").is_empty());
        assert!(sample(&blocks(CIDR)).len() > 400);
    }
}
