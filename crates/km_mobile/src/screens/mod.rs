//! The app's screens outside the editor: splash, the four tabs, the New project sheet and Export.
//! Each file adds its screen as a method on `MobileApp`.
pub mod actions;
pub mod export;
pub mod gallery;
mod projects;
mod settings;
pub mod sheet;
mod templates;

use crate::ui::{self, Icon, TOUCH};
use crate::{MobileApp, Screen, Tab, VERSION, unix_now};
use egui::{Align2, Color32, Rect, RichText, Sense, Stroke, pos2, vec2};
use km_engine::theme::{self, BRAND, BRAND_TEXT, MUTED, TEXT, TEXT2};
use crate::ui::{LINE, PANEL};

/// Page padding of the app screens.
pub const PAD: i8 = 20;

impl MobileApp {
    /// Splash: the K, the name, the version, a loading line and the three stripes of the desktop wipe.
    pub(crate) fn intro(&mut self, ui: &mut egui::Ui, area: Rect, now: f64) {
        // its own clock, stepped at most 1/30 s a frame: the first frames on a phone can take a
        // second (GPU start-up) and must not use up the animation before anything is on screen
        self.intro_t += ui.ctx().input(|i| i.stable_dt).min(1.0 / 30.0) as f64;
        let age = self.intro_t;
        let p = ui.painter().with_clip_rect(area);
        p.rect_filled(area, 0.0, crate::ui::DEEP);
        // stripes slide in from the left, one after another
        for (k, c) in [Color32::from_rgb(0x0E, 0x2A, 0x99), BRAND, Color32::from_rgb(0x7C, 0x9B, 0xFF)].into_iter().enumerate() {
            let s = theme::expo_out(((age - 0.05 * k as f64) / 0.6) as f32);
            let y = area.min.y + area.height() * 0.7 + k as f32 * 56.0;
            let dx = (1.0 - s) * -area.width() * 1.4;
            let skew = area.width() * 0.25;
            p.add(egui::Shape::convex_polygon(
                vec![pos2(area.min.x - 80.0 + dx, y + skew), pos2(area.max.x + 80.0 + dx, y - skew), pos2(area.max.x + 80.0 + dx, y - skew + 46.0), pos2(area.min.x - 80.0 + dx, y + skew + 46.0)],
                c,
                Stroke::NONE,
            ));
        }
        let pop = theme::expo_out(((age - 0.1) / 0.5) as f32);
        let c = pos2(area.center().x, area.min.y + area.height() * 0.38);
        ui::logo_tile(&p, Rect::from_center_size(c, vec2(84.0, 84.0) * pop.max(0.01)));
        let a = crate::ease_out((age - 0.35) / 0.35);
        p.text(c + vec2(0.0, 76.0 + (1.0 - a) * 8.0), Align2::CENTER_CENTER, "Khaos Motion", theme::medium(32.0), TEXT.gamma_multiply(a));
        p.text(c + vec2(0.0, 110.0), Align2::CENTER_CENTER, format!("v{VERSION} · open source"), theme::mono(12.0), MUTED.gamma_multiply(a));
        let bar = Rect::from_center_size(c + vec2(0.0, 156.0), vec2(area.width() - 192.0, 3.0));
        p.rect_filled(bar, 2.0, crate::ui::RAISED);
        p.rect_filled(bar.with_max_x(bar.min.x + bar.width() * theme::expo_out((age / 1.3) as f32)), 2.0, BRAND);
        p.text(bar.center() + vec2(0.0, 18.0), Align2::CENTER_CENTER, "Loading effects", theme::body(13.0), TEXT2.gamma_multiply(a));
        ui.ctx().request_repaint();
        if age > 1.35 {
            self.go(Screen::Tabs(Tab::Home), now);
        }
    }

    /// Bottom bar: Home, Projects, Templates, Settings.
    pub(crate) fn nav(&mut self, ui: &mut egui::Ui, rect: Rect, tab: Tab, now: f64) {
        let p = ui.painter();
        p.rect_filled(rect.expand2(vec2(0.0, 40.0)).with_min_y(rect.min.y), 0.0, PANEL);
        p.hline(rect.x_range(), rect.min.y, Stroke::new(1.0, LINE));
        let tabs = [(Tab::Home, Icon::Home, "Home"), (Tab::Projects, Icon::Projects, "Projects"), (Tab::Templates, Icon::Templates, "Templates"), (Tab::Settings, Icon::Settings, "Settings")];
        let col_w = rect.width().min(560.0);
        let x0 = rect.center().x - col_w / 2.0;
        let w = col_w / tabs.len() as f32;
        // a pill slides under the picked tab (spring), and a tapped icon gives a little bounce
        let cur = tabs.iter().position(|(t, _, _)| *t == tab).unwrap_or(0);
        let px = crate::motion::spring(ui.ctx(), egui::Id::unique("nav_pill"), x0 + (cur as f32 + 0.5) * w, crate::motion::POP);
        ui.painter().rect_filled(Rect::from_center_size(pos2(px, rect.min.y + 24.0), vec2(56.0, 30.0)), 15.0, crate::ui::SELECTED);
        for (k, (t, ic, label)) in tabs.iter().enumerate() {
            let cell = Rect::from_min_size(pos2(x0 + k as f32 * w, rect.min.y), vec2(w, rect.height()));
            let resp = ui.interact(cell, ui.scope_id().with(("nav", k)), Sense::click());
            let on = *t == tab;
            let c = if on { BRAND_TEXT } else { MUTED };
            let bid = egui::Id::unique(("nav_bounce", k));
            if resp.clicked() {
                crate::motion::kick(ui.ctx(), bid, 0.7, 0.0);
            }
            let b = crate::motion::spring(ui.ctx(), bid, 1.0, crate::motion::POP);
            let p = ui.painter();
            ui::icon(p, Rect::from_center_size(pos2(cell.center().x, cell.min.y + 24.0), vec2(24.0, 24.0) * b), *ic, c);
            p.text(pos2(cell.center().x, cell.min.y + 48.0), Align2::CENTER_CENTER, *label, theme::body(12.0), c);
            if resp.clicked() && !on {
                self.go(Screen::Tabs(*t), now);
            }
        }
    }

    /// Title row of a tab: big title on the left, an optional text button on the right.
    pub(crate) fn title_row(ui: &mut egui::Ui, title: &str, action: Option<&str>) -> bool {
        let mut clicked = false;
        ui.horizontal(|ui| {
            ui.set_height(TOUCH);
            ui.label(RichText::new(title).font(theme::medium(28.0)).color(TEXT));
            if let Some(a) = action {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    clicked = ui.add(egui::Label::new(RichText::new(a).font(theme::body(15.0)).color(BRAND_TEXT)).sense(Sense::click())).clicked();
                });
            }
        });
        clicked
    }

    pub(crate) fn home(&mut self, ui: &mut egui::Ui, now: f64) {
        let age = self.enter_age(now);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin { left: PAD, right: PAD, top: 16, bottom: 24 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 18.0;
                let w = ui.available_width();
                // header: K, name, search
                ui.horizontal(|ui| {
                    ui.set_height(TOUCH);
                    let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                    ui::logo_tile(ui.painter(), r);
                    ui.label(RichText::new("Khaos Motion").font(theme::medium(18.0)).color(TEXT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui::icon_button(ui, Icon::Search, TEXT2).clicked() {
                            self.go(Screen::Tabs(Tab::Projects), now);
                        }
                    });
                });
                if let crate::update::State::New(u) = &self.update
                    && ui::update_card(ui, w, u)
                {
                    crate::gallery::open_url(ui.ctx(), crate::update::APK);
                }
                ui.label(RichText::new("Start a comp, or keep editing").font(theme::medium(26.0)).color(TEXT));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    if ui::button(ui, "New project", true, vec2(w, 56.0), Some(Icon::Plus)).clicked() {
                        self.open_sheet(now, 0);
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let bw = (w - 10.0) / 2.0;
                        if ui::button(ui, "Open .kmo", false, vec2(bw, 48.0), Some(Icon::Folder)).clicked() {
                            self.toast("Opening files from the phone comes with media support (M3)", now);
                        }
                        if ui::button(ui, "Import media", false, vec2(bw, 48.0), Some(Icon::Image)).clicked() {
                            self.open_gallery(gallery::Target::NewProject, now);
                        }
                    });
                });
                if ui::donate_card(ui, w) {
                    crate::gallery::open_url(ui.ctx(), km_core::DONATE_URL);
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Recent").font(theme::medium(17.0)).color(TEXT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Label::new(RichText::new("See all").font(theme::body(14.0)).color(BRAND_TEXT)).sense(Sense::click())).clicked() {
                            self.go(Screen::Tabs(Tab::Projects), now);
                        }
                    });
                });
                // the four last edited, two per row
                let mut order: Vec<usize> = (0..self.projects.len()).collect();
                order.sort_by_key(|i| std::cmp::Reverse(self.edited.get(&self.projects[*i].id).copied().unwrap_or(0)));
                let tw = (w - 12.0) / 2.0;
                let th = tw * 0.75;
                let mut open = None;
                let mut hold = None;
                let stamp = unix_now();
                for pair in order.chunks(2).take(2) {
                    for &i in pair {
                        self.ensure_cover(i);
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        for &i in pair {
                            let pr = &self.projects[i];
                            let (rect, resp) = ui.allocate_exact_size(vec2(tw, th + 46.0), Sense::click());
                            let (y, a) = ui::card_motion(ui, resp.id, i, age);
                            let press = crate::motion::press(ui.ctx(), resp.id, resp.is_pointer_button_down_on());
                            let r = theme::scaled(rect.translate(vec2(0.0, y)), press);
                            let mut p = ui.painter().with_clip_rect(ui.clip_rect());
                            p.set_opacity(a);
                            ui::thumb_cover(&p, Rect::from_min_size(r.min, vec2(r.width(), th)), pr, self.covers.get(&pr.id), true);
                            ui::text_fit(&p, pos2(r.min.x, r.min.y + th + 16.0), &pr.name, theme::body(15.0), TEXT, r.width());
                            let when = self.edited.get(&pr.id).map(|s| crate::ago_label(*s, stamp)).unwrap_or_default();
                            p.text(pos2(r.min.x, r.min.y + th + 36.0), Align2::LEFT_CENTER, format!("Edited {}", when.to_lowercase()), theme::body(12.0), TEXT2);
                            if resp.long_touched() || resp.secondary_clicked() {
                                hold = Some(i);
                            } else if resp.clicked() {
                                open = Some(i);
                            }
                        }
                    });
                }
                if self.projects.is_empty() {
                    ui.label(RichText::new("Nothing here yet: New project starts one").font(theme::body(14.0)).color(MUTED));
                }
                if let Some(i) = hold {
                    self.open_actions(i, now);
                } else if let Some(i) = open {
                    self.open_project(i, now);
                }
            });
        });
    }
}
