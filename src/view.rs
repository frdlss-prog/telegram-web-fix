use crate::{backend::Action, App};
use eframe::egui::{self, *};
use std::{env, fs, path::PathBuf};

const WHITE: Color32 = Color32::from_rgb(244, 244, 244);
pub(crate) const MUTED: Color32 = Color32::from_rgb(167, 167, 171);
const LINE: Color32 = Color32::from_gray(49);
const BLUE: Color32 = Color32::from_rgb(9, 111, 226);
pub(crate) const GREEN: Color32 = Color32::from_rgb(35, 198, 104);
pub(crate) const AMBER: Color32 = Color32::from_rgb(235, 181, 84);

pub fn setup(ctx: &Context) {
    ctx.set_visuals(Visuals::dark());
    let mut fonts = FontDefinitions::default();
    let dir = PathBuf::from(env::var_os("SystemRoot").unwrap_or_default()).join("Fonts");
    for (name, filename, family) in [
        ("Segoe UI", "segoeui.ttf", FontFamily::Proportional),
        ("Consolas", "consola.ttf", FontFamily::Monospace),
        (
            "Segoe Semibold",
            "seguisb.ttf",
            FontFamily::Name("heading".into()),
        ),
        (
            "Segoe Icons",
            "segmdl2.ttf",
            FontFamily::Name("icons".into()),
        ),
    ] {
        let fallback = fonts.families[&FontFamily::Proportional].clone();
        let family_fonts = fonts.families.entry(family).or_insert(fallback);
        if let Ok(bytes) = fs::read(dir.join(filename)) {
            fonts
                .font_data
                .insert(name.into(), FontData::from_owned(bytes).into());
            family_fonts.insert(0, name.into());
        }
    }
    ctx.set_fonts(fonts);
    // White Invertocat from https://brand.github.com/foundations/logo
    let logo = image::load_from_memory_with_format(
        include_bytes!("../assets/github-mark-white.png"),
        image::ImageFormat::Png,
    )
    .expect("bundled GitHub logo")
    .into_rgba8();
    let pixels =
        ColorImage::from_rgba_unmultiplied([logo.width() as usize, logo.height() as usize], &logo);
    let texture = ctx.load_texture("GitHub", pixels, TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(Id::new("github-mark"), texture));
}

pub fn app_icon() -> IconData {
    let image = image::load_from_memory_with_format(
        include_bytes!("../assets/telegram-web-fix.ico"),
        image::ImageFormat::Ico,
    )
    .expect("bundled application icon")
    .into_rgba8();
    IconData {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    }
}

struct Layout {
    origin: Pos2,
    scale: f32,
}
impl Layout {
    fn pos(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.scale
    }
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(self.pos(x, y), vec2(w, h) * self.scale)
    }
    fn text(
        &self,
        ui: &Ui,
        x: f32,
        y: f32,
        align: Align2,
        text: &str,
        size: f32,
        bold: bool,
        color: Color32,
    ) {
        let family = if bold {
            FontFamily::Name("heading".into())
        } else {
            FontFamily::Proportional
        };
        ui.painter().text(
            self.pos(x, y),
            align,
            text,
            FontId::new(size * self.scale, family),
            color,
        );
    }
    fn icon(&self, ui: &Ui, x: f32, y: f32, text: &str, size: f32) {
        ui.painter().text(
            self.pos(x, y),
            Align2::CENTER_CENTER,
            text,
            FontId::new(size * self.scale, FontFamily::Name("icons".into())),
            MUTED,
        );
    }
    fn button(&self, ui: &mut Ui, rect: Rect, glyph: &str, label: &str, primary: bool) -> bool {
        let mut job = egui::text::LayoutJob::default();
        for (text, family, size) in [
            (
                glyph,
                FontFamily::Name("icons".into()),
                if primary { 22. } else { 17. },
            ),
            ("  ", FontFamily::Proportional, 15.),
            (
                label,
                FontFamily::Proportional,
                if primary { 22. } else { 16. },
            ),
        ] {
            job.append(
                text,
                0.,
                TextFormat {
                    font_id: FontId::new(size * self.scale, family),
                    color: WHITE,
                    ..Default::default()
                },
            );
        }
        let button = Button::new(job).corner_radius((14. * self.scale) as u8);
        let button = if primary {
            button
                .fill(BLUE)
                .stroke(Stroke::new(1.3f32, Color32::from_rgb(48, 151, 248)))
        } else {
            button.frame(false)
        };
        ui.put(rect, button)
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
    }
}

pub fn screen(app: &mut App, ctx: &Context) {
    CentralPanel::default()
        .frame(Frame::NONE.fill(Color32::from_gray(5)))
        .show(ctx, |ui| {
            let area = ui.max_rect();
            let s = (area.width() / 1000.).min(area.height() / 646.).min(1.45);
            let extra = if app.show_log {
                (area.height() / s - 646.).clamp(0., 164.)
            } else {
                0.
            };
            let height = 646. + extra;
            let room = extra / 164.;
            let l = Layout {
                origin: area.center() - vec2(500., height / 2.) * s,
                scale: s,
            };
            let (logo_y, title_y, subtitle_y, card_shift) = if app.show_log {
                (
                    20. + 28. * room,
                    162. + 43. * room,
                    205. + 52. * room,
                    -68. * (1. - room),
                )
            } else {
                (48., 205., 257., 0.)
            };
            let journal = l.rect(68., 482. + 97. * room, 864., 92. + 63. * room);
            let tile = l.rect(439., logo_y, 122., 118.);
            ui.painter().rect(
                tile,
                24,
                Color32::from_gray(17),
                Stroke::new(1.4f32, LINE),
                StrokeKind::Inside,
            );
            let plane = tile.shrink(16. * s);
            ui.painter().image(
                app.logo.id(),
                plane,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                WHITE,
            );
            l.text(
                ui,
                500.,
                title_y,
                Align2::CENTER_CENTER,
                "Telegram Web Fix",
                50.,
                true,
                WHITE,
            );
            l.text(
                ui,
                500.,
                subtitle_y,
                Align2::CENTER_CENTER,
                "Утилита для восстановления доступа к Telegram Web",
                23.,
                false,
                MUTED,
            );

            let busy = app.job.is_some();
            let can_cancel = app.can_cancel_search();
            let search_detail = app
                .search_progress
                .filter(|_| can_cancel)
                .map(|(checked, total)| format!("Проверено адресов: {checked} из {total}"));
            let verification = app
                .verified
                .as_ref()
                .filter(|result| Some(result.ip) == app.hosts.ip);
            let failed = app.failed.is_some() && app.failed == app.hosts.ip;
            let (status_title, detail, dot) = if let Some(err) = &app.read_error {
                ("Не удалось прочитать hosts", err.as_str(), AMBER)
            } else if busy {
                (
                    app.step,
                    search_detail
                        .as_deref()
                        .unwrap_or("Операция может занять несколько минут."),
                    BLUE,
                )
            } else if failed {
                (
                    "Соединение недоступно",
                    "Подберём другой IP и повторим проверку.",
                    AMBER,
                )
            } else if let Some(result) = verification {
                if result.restored {
                    (
                        "Доступ восстановлен",
                        "Telegram Web должен открываться без ограничений",
                        GREEN,
                    )
                } else {
                    (
                        "Соединение подтверждено",
                        "Текущий IP прошёл проверку TLS.",
                        GREEN,
                    )
                }
            } else if app.hosts.ip.is_some() {
                ("Фикс включён", "Проверьте соединение с текущим IP.", GREEN)
            } else if app.hosts.marked {
                (
                    "Требуется настройка",
                    "Подберём IP и обновим записи в hosts.",
                    AMBER,
                )
            } else {
                (
                    "Готово к настройке",
                    "Подберём IP и проверим соединение с Telegram Web",
                    MUTED,
                )
            };
            let card_layout = Layout {
                origin: l.pos(0., card_shift),
                scale: s,
            };
            let card = card_layout.rect(68., 311., 864., 138.);
            {
                let l = &card_layout;
                ui.painter().rect(
                    card,
                    16,
                    Color32::from_gray(9),
                    Stroke::new(1.3f32, LINE),
                    StrokeKind::Inside,
                );
                if busy {
                    ui.put(l.rect(103., 356., 20., 20.), Spinner::new().color(BLUE));
                } else {
                    ui.painter().circle_filled(l.pos(116., 370.), 8. * s, dot);
                }
                let mut title = egui::text::LayoutJob::simple(
                    status_title.into(),
                    FontId::new(25. * s, FontFamily::Name("heading".into())),
                    WHITE,
                    475. * s,
                );
                title.wrap.max_rows = 1;
                let title = ui.painter().layout_job(title);
                let title_position = l.pos(150., 367.) - vec2(0., title.size().y / 2.);
                ui.painter().galley(title_position, title, WHITE);
                let summary = ui.painter().layout(
                    detail.into(),
                    FontId::proportional(17. * s),
                    MUTED,
                    475. * s,
                );
                ui.painter().galley(l.pos(150., 389.), summary, MUTED);
                ui.painter().line_segment(
                    [l.pos(654., 330.), l.pos(654., 430.)],
                    Stroke::new(1.0f32, LINE),
                );
                l.icon(ui, 709., 350., "\u{eda2}", 24.);
                l.icon(ui, 709., 405., "\u{ea18}", 27.);
                l.text(
                    ui,
                    747.,
                    335.,
                    Align2::LEFT_CENTER,
                    "Рабочий IP",
                    15.,
                    false,
                    MUTED,
                );
                let ip = app
                    .hosts
                    .ip
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "Не выбран".into());
                l.text(ui, 747., 357., Align2::LEFT_CENTER, &ip, 19., true, WHITE);
                l.text(
                    ui,
                    747.,
                    392.,
                    Align2::LEFT_CENTER,
                    "TLS-проверка",
                    15.,
                    false,
                    MUTED,
                );
                l.text(
                    ui,
                    747.,
                    414.,
                    Align2::LEFT_CENTER,
                    if failed {
                        "Ошибка"
                    } else if verification.is_some() {
                        "Успешно"
                    } else {
                        "Не проверено"
                    },
                    19.,
                    true,
                    WHITE,
                );
            }

            let check_ip = app.hosts.ip.filter(|_| !failed);
            let label = if can_cancel {
                "Отменить поиск"
            } else if app.read_error.is_some() {
                "Повторить"
            } else if busy {
                "Выполняется…"
            } else if check_ip.is_some() {
                "Проверить соединение"
            } else {
                "Восстановить доступ"
            };
            let button_center_y = if app.show_log {
                (card.bottom() + journal.top()) / 2.
            } else {
                l.pos(0., 521.5).y
            };
            let button =
                Rect::from_center_size(pos2(area.center().x, button_center_y), vec2(426., 65.) * s);
            ui.add_enabled_ui(!busy || can_cancel, |ui| {
                let glyph = if can_cancel { "\u{e711}" } else { "\u{e72c}" };
                if l.button(ui, button, glyph, label, true) {
                    if can_cancel {
                        app.cancel_search();
                    } else if app.read_error.is_some() {
                        app.refresh();
                    } else {
                        app.start(check_ip.map_or(Action::Restore, Action::Check), ctx);
                    }
                }
            });
            ui.add_enabled_ui(!busy, |ui| {
                let footer_y = (area.bottom() - l.origin.y) / s - 37.;
                l.icon(ui, 49., footer_y, "\u{e946}", 22.);
                l.text(
                    ui,
                    78.,
                    footer_y,
                    Align2::LEFT_CENTER,
                    "Резервная копия hosts создаётся автоматически",
                    15.,
                    false,
                    MUTED,
                );
                if app.hosts.marked
                    && app.read_error.is_none()
                    && l.button(
                        ui,
                        l.rect(670., footer_y - 19., 145., 38.),
                        "\u{e7e8}",
                        "Отключить",
                        false,
                    )
                {
                    app.start(Action::Disable, ctx);
                }
                if l.button(
                    ui,
                    l.rect(831., footer_y - 19., 147., 38.),
                    "\u{e713}",
                    "Настройки",
                    false,
                ) {
                    app.settings = true;
                }
            });
            if app.show_log {
                ui.painter().rect(
                    journal,
                    14,
                    Color32::from_gray(13),
                    Stroke::new(1.0_f32, LINE),
                    StrokeKind::Inside,
                );
                let content = journal.shrink(10. * s);
                ui.scope_builder(UiBuilder::new().max_rect(content), |ui| {
                    ui.set_clip_rect(content.intersect(ui.clip_rect()));
                    ui.label(heading("Журнал операций", (18. * s).max(12.)));
                    ui.add_space(3. * s);
                    ScrollArea::vertical()
                        .id_salt("activity")
                        .auto_shrink([false, true])
                        .min_scrolled_height(0.)
                        .max_height(ui.available_height())
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            if app.log.is_empty() {
                                ui.label(
                                    RichText::new("Записи появятся после запуска операции.")
                                        .color(MUTED),
                                );
                            }
                            for (line, color) in &app.log {
                                ui.label(
                                    RichText::new(line)
                                        .monospace()
                                        .size((16. * s).max(11.))
                                        .color(*color),
                                );
                            }
                        });
                });
            }
        });
    if app.settings {
        settings(app, ctx);
    }
    if app.confirm_reset {
        let dialog = Modal::new(Id::new("reset-list")).frame(surface(20)).show(ctx, |ui| {
            ui.set_width(350.);
            ui.label(heading("Удалить загруженный список?", 22.));
            ui.add_space(8.);
            ui.label(RichText::new("Поиск вернётся к встроенным адресам. Текущий IP и записи hosts сохранятся.").color(MUTED));
            ui.add_space(16.);
            ui.horizontal(|ui| {
                if ui.add(dialog_button("Отмена", WHITE)).clicked() { app.confirm_reset = false; }
                if ui.add(dialog_button("Удалить список", DANGER)).clicked() {
                    app.confirm_reset = false;
                    app.start(Action::ResetList, ctx);
                }
            });
        });
        if dialog.should_close() {
            app.confirm_reset = false;
        }
    }
    if let Some(text) = app.notice.clone() {
        let dialog = Modal::new(Id::new("notice"))
            .frame(surface(20))
            .show(ctx, |ui| {
                ui.set_max_width(380.);
                ui.label(text);
                ui.add_space(8.);
                ui.button("Понятно").clicked()
            });
        if dialog.inner || dialog.should_close() {
            app.notice = None;
        }
    }
}

const DANGER: Color32 = Color32::from_rgb(250, 145, 145);

fn surface(margin: i8) -> Frame {
    Frame::NONE
        .fill(Color32::from_gray(13))
        .stroke(Stroke::new(1.0f32, LINE))
        .corner_radius(14)
        .inner_margin(margin)
}

fn heading(text: &str, size: f32) -> RichText {
    RichText::new(text)
        .family(FontFamily::Name("heading".into()))
        .size(size)
        .color(WHITE)
}

fn dialog_button(text: &str, color: Color32) -> Button<'_> {
    dialog_button_style(Button::new(RichText::new(text).size(14.).color(color)))
}

fn dialog_button_style(button: Button<'_>) -> Button<'_> {
    button
        .fill(Color32::from_gray(24))
        .stroke(Stroke::new(1.0f32, LINE))
        .corner_radius(7)
        .min_size(vec2(90., 32.))
}

fn settings(app: &mut App, ctx: &Context) {
    let dialog = Modal::new(Id::new("settings"))
        .frame(surface(22))
        .show(ctx, |ui| {
            ui.set_width(400.);
            ui.label(heading("Настройки", 25.));
            ui.add_space(14.);
            surface(14).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(heading("Интерфейс", 16.));
                ui.add_space(5.);
                let mut visible = app.show_log;
                if ui
                    .checkbox(
                        &mut visible,
                        RichText::new("Показывать журнал операций").color(WHITE),
                    )
                    .changed()
                {
                    app.set_log_visible(visible, ctx);
                }
                ui.label(
                    RichText::new("Ход проверки и результаты под основной кнопкой.").color(MUTED),
                );
            });
            ui.add_space(10.);
            surface(14).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(heading("Список IP", 16.));
                let downloaded = crate::network::has_download(&app.root);
                ui.label(
                    RichText::new(if downloaded {
                        "Загруженные диапазоны доступны."
                    } else {
                        "Используются встроенные диапазоны."
                    })
                    .color(MUTED),
                );
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    if ui.add(dialog_button("Обновить список", WHITE)).clicked() {
                        app.start(Action::Update, ctx);
                    }
                    if ui
                        .add_enabled(downloaded, dialog_button("Удалить список", DANGER))
                        .clicked()
                    {
                        app.settings = false;
                        app.confirm_reset = true;
                    }
                });
            });
            ui.add_space(10.);
            surface(14).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(heading("Резервная копия hosts", 16.));
                let backup = crate::hosts::path()
                    .ok()
                    .map(|p| crate::hosts::backup_dir(&p).join("hosts.backup"))
                    .filter(|p| p.is_file())
                    .or_else(|| {
                        std::env::current_exe()
                            .ok()?
                            .parent()
                            .map(|p| p.join("backup/hosts.backup"))
                            .filter(|p| p.is_file())
                    });
                match backup {
                    Some(path) => {
                        ui.add(
                            Label::new(RichText::new(path.display().to_string()).color(MUTED))
                                .wrap(),
                        );
                    }
                    None => {
                        ui.label(RichText::new("Будет создана при включении.").color(MUTED));
                    }
                }
            });
            ui.add_space(14.);
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.add(dialog_button("Готово", WHITE)).clicked() {
                    app.settings = false;
                }
                ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                    let label = "Поставить звезду на GitHub";
                    let logo =
                        ctx.data(|data| data.get_temp::<TextureHandle>(Id::new("github-mark")));
                    let button = if let Some(logo) = logo {
                        let size = vec2(16., 16. * logo.aspect_ratio().recip());
                        dialog_button_style(Button::image_and_text(
                            (logo.id(), size),
                            RichText::new(label).size(14.).color(WHITE),
                        ))
                    } else {
                        dialog_button(label, WHITE)
                    };
                    if ui
                        .add(button)
                        .on_hover_text("Поддержать проект на GitHub")
                        .clicked()
                    {
                        ctx.open_url(OpenUrl::new_tab(
                            "https://github.com/frdlss-prog/telegram-web-fix",
                        ));
                    }
                });
            });
        });
    if dialog.should_close() {
        app.settings = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_search_shows_progress_and_cancel() {
        let ctx = Context::default();
        setup(&ctx);
        let logo = ctx.load_texture(
            "test",
            ColorImage::new([1, 1], WHITE),
            TextureOptions::LINEAR,
        );
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_owned(), logo);
        app.read_error = None;
        app.step = "Проверяем адреса Telegram…";
        app.search_progress = Some((7, 42));
        let (_tx, events) = std::sync::mpsc::channel();
        app.job = Some(crate::Job {
            action: Action::Restore,
            events,
            search: std::sync::Arc::default(),
        });
        let output = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 590.))),
                ..Default::default()
            },
            |ctx| screen(&mut app, ctx),
        );
        for expected in ["Проверено адресов: 7 из 42", "Отменить поиск"]
        {
            assert!(output.shapes.iter().any(|entry| {
                matches!(&entry.shape, Shape::Text(text) if text.galley.text().contains(expected))
            }));
        }
        app.cancel_search();
        assert!(!app.can_cancel_search());
        assert_eq!(app.step, "Отменяем поиск…");
    }

    #[test]
    fn verification_headline_matches_the_completed_action() {
        let ctx = Context::default();
        setup(&ctx);
        let logo = ctx.load_texture(
            "test",
            ColorImage::new([1, 1], WHITE),
            TextureOptions::LINEAR,
        );
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_owned(), logo);
        let ip = std::net::Ipv4Addr::new(192, 0, 2, 1);
        app.read_error = None;
        app.hosts = crate::hosts::Hosts {
            marked: true,
            ip: Some(ip),
        };
        for (restored, headline) in [
            (false, "Соединение подтверждено"),
            (true, "Доступ восстановлен"),
        ] {
            app.verified = Some(crate::Verification { ip, restored });
            let output = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 590.))),
                    ..Default::default()
                },
                |ctx| screen(&mut app, ctx),
            );
            assert!(output.shapes.iter().any(|entry| {
                matches!(&entry.shape, Shape::Text(text) if text.galley.text() == headline)
            }));
        }
    }

    #[test]
    fn full_journal_keeps_the_button_centered_and_clear_of_the_footer() {
        let ctx = Context::default();
        setup(&ctx);
        let logo = ctx.load_texture(
            "test",
            ColorImage::new([1, 1], WHITE),
            TextureOptions::LINEAR,
        );
        let mut app = App::new(PathBuf::new(), logo);
        app.show_log = true;
        app.read_error = None;
        app.hosts = crate::hosts::Hosts {
            marked: true,
            ip: Some(std::net::Ipv4Addr::new(192, 0, 2, 1)),
        };
        app.log
            .extend((0..30).map(|i| (format!("Проверка соединения {i}"), MUTED)));

        for size in [vec2(900., 740.), vec2(900., 590.), vec2(660., 450.)] {
            let bounds = Rect::from_min_size(Pos2::ZERO, size);
            let output = ctx.run(
                RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ctx| {
                    screen(&mut app, ctx);
                },
            );
            let rects: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Rect(rect) => Some(rect),
                    _ => None,
                })
                .collect();
            assert!(output.shapes.iter().any(|entry| {
                matches!(&entry.shape, Shape::Circle(circle) if circle.fill == GREEN)
            }));
            let status = rects
                .iter()
                .find(|r| r.fill == Color32::from_gray(9))
                .unwrap()
                .rect;
            let journal = rects
                .iter()
                .find(|r| r.fill == Color32::from_gray(13))
                .unwrap()
                .rect;
            let button = rects.iter().find(|r| r.fill == BLUE).unwrap().rect;
            assert!((button.center().x - bounds.center().x).abs() < 1.);
            assert!(
                ((button.top() - status.bottom()) - (journal.top() - button.bottom())).abs() < 1.
            );
            let scale = (size.x / 1000.).min(size.y / 646.);
            let footer_top = bounds.bottom() - 56. * scale;
            assert!(footer_top - journal.bottom() >= 15. * scale);
        }
    }
}
