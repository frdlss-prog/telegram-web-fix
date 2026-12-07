#![windows_subsystem = "windows"]

mod backend;
mod hosts;
mod network;
mod view;

use backend::{Action, Event, Hosts, SearchControl};
use eframe::egui;
use std::{
    collections::VecDeque,
    env,
    net::Ipv4Addr,
    path::PathBuf,
    sync::{mpsc, Arc},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE},
    System::Threading::CreateMutexW,
    UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK},
};

struct Verification {
    ip: Ipv4Addr,
    restored: bool,
}

struct Job {
    action: Action,
    events: mpsc::Receiver<Event>,
    search: Arc<SearchControl>,
}

struct App {
    logo: egui::TextureHandle,
    root: PathBuf,
    hosts: Hosts,
    read_error: Option<String>,
    verified: Option<Verification>,
    failed: Option<Ipv4Addr>,
    job: Option<Job>,
    search_progress: Option<(usize, usize)>,
    step: &'static str,
    notice: Option<String>,
    settings: bool,
    confirm_reset: bool,
    show_log: bool,
    expand_journal_on_start: bool,
    journal_window_extra: f32,
    log: VecDeque<(String, egui::Color32)>,
}

impl App {
    fn new(root: PathBuf, logo: egui::TextureHandle) -> Self {
        let show_log = std::fs::read(root.join("show-log")).is_ok_and(|value| value == b"1");
        let mut app = Self {
            logo,
            root,
            hosts: Hosts::default(),
            read_error: None,
            verified: None,
            failed: None,
            job: None,
            search_progress: None,
            step: "",
            notice: None,
            settings: false,
            confirm_reset: false,
            show_log,
            expand_journal_on_start: show_log,
            journal_window_extra: 0.,
            log: VecDeque::new(),
        };
        app.refresh();
        app
    }

    fn set_log_visible(&mut self, visible: bool, ctx: &egui::Context) {
        match hosts::save(
            &self.root.join("show-log"),
            if visible { b"1" } else { b"0" },
        ) {
            Ok(()) => {
                self.show_log = visible;
                self.resize_for_journal(ctx);
            }
            Err(e) => self.notice = Some(format!("Не удалось сохранить настройку: {e}")),
        }
    }

    fn resize_for_journal(&mut self, ctx: &egui::Context) {
        let (size, monitor, maximized) = ctx.input(|i| {
            let vp = i.viewport();
            (
                vp.inner_rect.map(|r| r.size()),
                vp.monitor_size,
                vp.maximized == Some(true),
            )
        });
        let Some(size) = size else { return };
        if maximized {
            return;
        }
        let new_height = if self.show_log {
            let max_height = monitor.map_or(f32::INFINITY, |m| m.y - 100.);
            let height = (size.y + 150.).min(max_height).max(size.y);
            self.journal_window_extra = height - size.y;
            height
        } else {
            (size.y - std::mem::take(&mut self.journal_window_extra)).max(450.)
        };
        if (new_height - size.y).abs() >= 1. {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                size.x, new_height,
            )));
        }
    }

    fn log(&mut self, text: impl Into<String>, color: egui::Color32) {
        if self.log.len() >= 100 {
            self.log.pop_front();
        }
        self.log.push_back((text.into(), color));
    }

    fn refresh(&mut self) {
        match Hosts::read() {
            Ok(hosts) => {
                if hosts != self.hosts {
                    self.verified = None;
                    self.failed = None;
                }
                self.hosts = hosts;
                self.read_error = None;
            }
            Err(error) => {
                self.read_error = Some(error);
                self.verified = None;
            }
        }
    }

    fn start(&mut self, action: Action, ctx: &egui::Context) {
        if self.job.is_some() {
            return;
        }
        self.notice = None;
        self.search_progress = None;
        self.settings = false;
        self.step = match action {
            Action::Check(_) => "Проверяем соединение…",
            Action::Restore => "Подбираем рабочий IP…",
            Action::Disable => "Отключаем фикс…",
            Action::Update => "Обновляем список IP…",
            Action::ResetList => "Удаляем загруженный список IP…",
        };
        self.log(self.step, view::MUTED);
        let root = self.root.clone();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        let search = Arc::new(SearchControl::default());
        let worker_search = search.clone();
        std::thread::spawn(move || {
            let result = backend::perform(&root, action, &tx, worker_search);
            let _ = tx.send(Event::Done(result));
            ctx.request_repaint();
        });
        self.job = Some(Job {
            action,
            events: rx,
            search,
        });
    }

    fn can_cancel_search(&self) -> bool {
        self.job
            .as_ref()
            .is_some_and(|job| job.action == Action::Restore && job.search.searching())
    }

    fn cancel_search(&mut self) {
        if self
            .job
            .as_ref()
            .is_some_and(|job| job.action == Action::Restore && job.search.cancel())
        {
            self.step = "Отменяем поиск…";
            self.search_progress = None;
        }
    }

    fn poll(&mut self) {
        while let Some(job) = &self.job {
            let action = job.action;
            let result = match job.events.try_recv() {
                Ok(Event::Step(step)) => {
                    if !job.search.cancelled() {
                        self.step = step;
                    }
                    self.log(step, view::MUTED);
                    continue;
                }
                Ok(Event::SearchProgress { checked, total }) => {
                    if !job.search.cancelled() {
                        self.search_progress = Some((checked, total));
                    }
                    continue;
                }
                Ok(Event::Log(text)) => {
                    self.log(text, view::MUTED);
                    continue;
                }
                Ok(Event::Done(result)) => result,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => Err("Операция прервана.".into()),
            };
            self.job = None;
            self.refresh();
            match result {
                Ok(Some(ip)) if self.hosts.ip == Some(ip) => {
                    self.verified = Some(Verification {
                        ip,
                        restored: action == Action::Restore,
                    });
                    self.failed = None;
                    self.log(format!("Соединение подтверждено: {ip}."), view::GREEN);
                }
                Ok(Some(_)) => {
                    self.log("Записи hosts изменились во время проверки.", view::AMBER);
                    self.notice =
                        Some("Записи hosts изменились. Проверьте текущее соединение.".into())
                }
                Ok(None) if action == Action::Update => {
                    self.log("Список адресов обновлён.", view::GREEN);
                    self.notice = Some("Список адресов обновлён.".into())
                }
                Ok(None) if action == Action::ResetList => {
                    let text = "Загруженный список удалён. Используются встроенные адреса.";
                    self.log(text, view::GREEN);
                    self.notice = Some(text.into());
                }
                Ok(None) if action == Action::Restore => self.log("Поиск IP отменён.", view::MUTED),
                Ok(None) => self.log("Фикс отключён. DNS-кэш очищен.", view::GREEN),
                Err(e) => {
                    self.log(&e, view::AMBER);
                    if let Action::Check(ip) = action {
                        self.failed = Some(ip);
                        self.verified = None;
                    }
                    self.notice = Some(e);
                }
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if self.expand_journal_on_start && ctx.input(|i| i.viewport().inner_rect.is_some()) {
            self.expand_journal_on_start = false;
            self.resize_for_journal(ctx);
        }
        self.poll();
        if ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::WindowFocused(true)))
        }) {
            self.refresh();
        }
        if self.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(150));
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.notice = Some("Дождитесь завершения операции перед выходом.".into());
            }
        }
        view::screen(self, ctx);
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn message(text: &str) {
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide(text).as_ptr(),
            wide("Telegram Web Fix").as_ptr(),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

struct Instance(HANDLE);
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn launch() -> backend::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd] if cmd == "--remove" => return backend::hosts_helper(None),
        [cmd, ip] if cmd == "--apply" => {
            return backend::hosts_helper(Some(ip.parse().map_err(|_| "Некорректный IPv4")?))
        }
        [cmd] if cmd == "disable-silent" => return backend::elevate(None),
        [cmd] if cmd == "enable-silent" => {
            let exe = env::current_exe().map_err(|e| e.to_string())?;
            let ip = [
                backend::data_root()?.join("telegram-web-ip.cfg"),
                exe.with_file_name("telegram-web-ip.cfg"),
            ]
            .iter()
            .find_map(|p| std::fs::read_to_string(p).ok()?.trim().parse().ok())
            .ok_or("Сначала найдите рабочий IP в приложении.")?;
            network::check(ip)?;
            return backend::elevate(Some(ip));
        }
        [] => {}
        _ => return Err("Неизвестный параметр запуска".into()),
    }
    let root = backend::data_root()?;
    let mutex = unsafe {
        CreateMutexW(
            std::ptr::null(),
            0,
            wide("Local\\TelegramWebFix.Gui").as_ptr(),
        )
    };
    if mutex.is_null() {
        return Err("Не удалось открыть приложение.".into());
    }
    let _instance = Instance(mutex);
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Err("Telegram Web Fix уже открыт.".into());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([900., 590.])
            .with_min_inner_size([660., 450.])
            .with_icon(view::app_icon()),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "Telegram Web Fix",
        options,
        Box::new(move |cc| {
            view::setup(&cc.egui_ctx);
            let icon = view::app_icon();
            let pixels = egui::ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            );
            let logo =
                cc.egui_ctx
                    .load_texture("Telegram Web Fix", pixels, egui::TextureOptions::LINEAR);
            Ok(Box::new(App::new(root, logo)))
        }),
    )
    .map_err(|e| e.to_string())
}

fn main() {
    if let Err(e) = launch() {
        message(&e);
        std::process::exit(1);
    }
}
