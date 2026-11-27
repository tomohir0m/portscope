use crate::scanner::{
    classify_service, format_rate, kill_process, mask_host, ScanSnapshot, ScannerHandle,
    SocketEntry, TelemetrySample,
};
use crate::store::{PersistedStore, RefreshInterval, VizMode};
use crate::theme::{
    action_btn, apply_fonts, apply_theme, catalog_row, paint_dot_field, rule, stamp, typo_switch,
    with_alpha, FontPreset, Palette,
};
use crate::visuals::{draw_exhibition_plate, generate_poster_svg};
use chrono::{DateTime, Local};
use egui::{
    Align, Align2, FontId, Key, Layout, Pos2, Rect, RichText, Rounding, ScrollArea, Sense, Stroke,
    TextEdit, Vec2, ViewportCommand,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Listen,
    Active,
    Watch,
    Traffic,
}

impl ActiveTab {
    fn label(&self) -> &'static str {
        match self {
            Self::Listen => "LISTEN",
            Self::Active => "ACTIVE",
            Self::Watch => "WATCH",
            Self::Traffic => "TRAFFIC",
        }
    }

    fn all() -> &'static [ActiveTab] {
        &[Self::Listen, Self::Active, Self::Watch, Self::Traffic]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProtoFilter {
    All,
    Tcp,
    Udp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StateFilter {
    All,
    Established,
    Wait,
}

#[derive(Debug, Clone)]
struct WatchEvent {
    at: DateTime<Local>,
    port: u16,
    label: String,
    is_up: bool,
    process: String,
}

pub struct PortscopeApp {
    store: PersistedStore,
    scanner: ScannerHandle,
    snapshot: ScanSnapshot,
    history: VecDeque<TelemetrySample>,

    tab: ActiveTab,
    settings_open: bool,
    selected_socket_id: Option<String>,

    // Filters & inputs
    search_query: String,
    proto_filter: ProtoFilter,
    state_filter: StateFilter,
    watch_add_input: String,

    // Watchlist state-change tracking
    watch_prev_up: HashMap<u16, bool>,
    watch_initialized: bool,
    watch_events: VecDeque<WatchEvent>,
    watch_banner: Option<(String, bool, Instant)>,

    // Safe 2-step Kill Process guard: (pid, armed_at)
    kill_armed: Option<(u32, Instant)>,

    // Live UI state
    app_start: Instant,
    hovered_telemetry: Option<String>,
    toast: Option<(String, Instant)>,
}

impl PortscopeApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let store = PersistedStore::load();
        apply_fonts(&cc.egui_ctx, store.settings.font_preset());
        apply_theme(&cc.egui_ctx, store.settings.theme_kind());

        let scanner = ScannerHandle::start(
            cc.egui_ctx.clone(),
            store.settings.refresh_interval.duration(),
        );

        Self {
            store,
            scanner,
            snapshot: ScanSnapshot::empty(),
            history: VecDeque::with_capacity(64),
            tab: ActiveTab::Listen,
            settings_open: false,
            selected_socket_id: None,
            search_query: String::new(),
            proto_filter: ProtoFilter::All,
            state_filter: StateFilter::All,
            watch_add_input: String::new(),
            watch_prev_up: HashMap::new(),
            watch_initialized: false,
            watch_events: VecDeque::with_capacity(40),
            watch_banner: None,
            kill_armed: None,
            app_start: Instant::now(),
            hovered_telemetry: None,
            toast: None,
        }
    }

    fn notify(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn copy_text(&mut self, ctx: &egui::Context, text: &str, label: &str) {
        let copied_native = arboard::Clipboard::new()
            .and_then(|mut cb| cb.set_text(text.to_string()))
            .is_ok();
        if !copied_native {
            ctx.copy_text(text.to_string());
        }
        self.notify(format!("COPIED  ·  {}", label));
    }

    fn poll_scanner(&mut self) {
        let mut latest = None;
        while let Ok(snap) = self.scanner.snap_rx.try_recv() {
            latest = Some(snap);
        }
        let Some(snap) = latest else {
            return;
        };

        let sample = TelemetrySample {
            timestamp: snap.captured_at,
            listening_count: snap.listening_count,
            established_count: snap.established_count,
            active_count: snap.active_count,
            udp_count: snap.udp_count,
            rx_kbs: snap.rx_kbs,
            tx_kbs: snap.tx_kbs,
        };
        if self.history.len() >= 60 {
            self.history.pop_front();
        }
        self.history.push_back(sample);

        // Evaluate watchlist UP/DOWN transitions
        let mut current_up_ports: HashMap<u16, String> = HashMap::new();
        for s in &snap.sockets {
            if s.is_listening() {
                current_up_ports
                    .entry(s.local_port)
                    .or_insert_with(|| s.process_name.clone());
            }
        }

        for entry in &self.store.watchlist {
            let is_up = current_up_ports.contains_key(&entry.port);
            let proc_name = current_up_ports
                .get(&entry.port)
                .cloned()
                .unwrap_or_else(|| "—".to_string());

            if self.watch_initialized {
                if let Some(&was_up) = self.watch_prev_up.get(&entry.port) {
                    if was_up != is_up {
                        let status = if is_up { "UP ●" } else { "DOWN ○" };
                        let msg = if is_up {
                            format!(
                                "WATCH :{} ({})  →  {}  [{}]",
                                entry.port, entry.label, status, proc_name
                            )
                        } else {
                            format!("WATCH :{} ({})  →  {}", entry.port, entry.label, status)
                        };
                        self.watch_banner = Some((msg, is_up, Instant::now()));
                        if self.watch_events.len() >= 30 {
                            self.watch_events.pop_back();
                        }
                        self.watch_events.push_front(WatchEvent {
                            at: snap.captured_at,
                            port: entry.port,
                            label: entry.label.clone(),
                            is_up,
                            process: proc_name,
                        });
                    }
                }
            }
            self.watch_prev_up.insert(entry.port, is_up);
        }
        self.watch_initialized = true;

        self.snapshot = snap;

        // Default selection on first load or if previous selection disappeared
        let selection_valid = self
            .selected_socket_id
            .as_deref()
            .is_some_and(|id| self.snapshot.sockets.iter().any(|s| s.id == id));
        if !selection_valid {
            self.selected_socket_id = self
                .snapshot
                .sockets
                .iter()
                .find(|s| s.is_listening() && (self.store.settings.show_ipv6 || !s.proto.is_ipv6()))
                .or_else(|| self.snapshot.sockets.first())
                .map(|s| s.id.clone());
            self.kill_armed = None;
        }
    }

    fn visible_stage_sockets(&self) -> Vec<&SocketEntry> {
        let show_v6 = self.store.settings.show_ipv6;
        let q = self.search_query.trim().to_lowercase();
        self.snapshot
            .sockets
            .iter()
            .filter(|s| show_v6 || !s.proto.is_ipv6())
            .filter(|s| matches_query(s, &q))
            .collect()
    }

    fn selected_socket(&self) -> Option<&SocketEntry> {
        let id = self.selected_socket_id.as_deref()?;
        self.snapshot.sockets.iter().find(|s| s.id == id)
    }

    fn select_socket(&mut self, id: String, auto_switch_tab: bool) {
        if self.selected_socket_id.as_deref() != Some(id.as_str()) {
            self.kill_armed = None;
        }
        if auto_switch_tab {
            if let Some(s) = self.snapshot.sockets.iter().find(|s| s.id == id) {
                if s.is_listening() {
                    self.tab = ActiveTab::Listen;
                } else {
                    self.tab = ActiveTab::Active;
                }
            }
        }
        self.selected_socket_id = Some(id);
    }

    fn watched_port_set(&self) -> HashSet<u16> {
        self.store.watchlist.iter().map(|w| w.port).collect()
    }

    fn watched_up_count(&self) -> usize {
        self.store
            .watchlist
            .iter()
            .filter(|w| {
                self.snapshot
                    .sockets
                    .iter()
                    .any(|s| s.is_listening() && s.local_port == w.port)
            })
            .count()
    }

    fn save_svg_poster(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("portscope-poster.svg")
            .add_filter("SVG Vector Poster", &["svg"])
            .save_file()
        else {
            return;
        };

        let visible = self.visible_stage_sockets();
        let history_vec: Vec<TelemetrySample> = self.history.iter().cloned().collect();
        let svg = generate_poster_svg(
            &self.snapshot,
            &visible,
            &history_vec,
            self.store.settings.viz_mode,
            self.store.settings.dark_mode,
            self.store.settings.privacy_mask,
            self.store.settings.font_preset().svg_stack(),
        );
        match std::fs::write(&path, svg) {
            Ok(_) => self.notify(format!("SAVED SVG  ·  {}", path.display())),
            Err(e) => self.notify(format!("ERROR  ·  {}", e)),
        }
    }

    fn export_json_snapshot(&mut self) {
        let report = serde_json::json!({
            "app": "PORTSCOPE // Monochrome Socket & Port Studio",
            "exported_at": Local::now().to_rfc3339(),
            "snapshot": self.snapshot,
            "watchlist": self.store.watchlist,
            "telemetry_history": self.history,
        });

        let Some(path) = rfd::FileDialog::new()
            .set_file_name("portscope-snapshot.json")
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };

        match serde_json::to_string_pretty(&report)
            .map_err(|e| e.to_string())
            .and_then(|s| std::fs::write(&path, s).map_err(|e| e.to_string()))
        {
            Ok(_) => self.notify(format!("EXPORTED JSON  ·  {}", path.display())),
            Err(e) => self.notify(format!("ERROR  ·  {}", e)),
        }
    }

    fn handle_borderless_resize(ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        let edge = 6.0_f32;
        if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
            let left = pos.x <= screen.min.x + edge;
            let right = pos.x >= screen.max.x - edge;
            let top = pos.y <= screen.min.y + edge;
            let bottom = pos.y >= screen.max.y - edge;

            let dir = match (left, right, top, bottom) {
                (true, _, true, _) => Some(egui::ResizeDirection::NorthWest),
                (_, true, true, _) => Some(egui::ResizeDirection::NorthEast),
                (true, _, _, true) => Some(egui::ResizeDirection::SouthWest),
                (_, true, _, true) => Some(egui::ResizeDirection::SouthEast),
                (true, _, _, _) => Some(egui::ResizeDirection::West),
                (_, true, _, _) => Some(egui::ResizeDirection::East),
                (_, _, true, _) => Some(egui::ResizeDirection::North),
                (_, _, _, true) => Some(egui::ResizeDirection::South),
                _ => None,
            };

            if let Some(d) = dir {
                let cursor = match d {
                    egui::ResizeDirection::North | egui::ResizeDirection::South => {
                        egui::CursorIcon::ResizeVertical
                    }
                    egui::ResizeDirection::East | egui::ResizeDirection::West => {
                        egui::CursorIcon::ResizeHorizontal
                    }
                    egui::ResizeDirection::NorthWest | egui::ResizeDirection::SouthEast => {
                        egui::CursorIcon::ResizeNwSe
                    }
                    egui::ResizeDirection::NorthEast | egui::ResizeDirection::SouthWest => {
                        egui::CursorIcon::ResizeNeSw
                    }
                };
                ctx.set_cursor_icon(cursor);
                if ctx.input(|i| i.pointer.primary_pressed()) {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
                }
            }
        }
    }
}

impl eframe::App for PortscopeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        Self::handle_borderless_resize(ctx);
        self.poll_scanner();

        // Keyboard shortcuts: Ctrl+, opens settings, Esc closes settings or disarms kill, R refreshes
        if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::Comma)) {
            self.settings_open = !self.settings_open;
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.settings_open {
                self.settings_open = false;
            } else if self.kill_armed.is_some() {
                self.kill_armed = None;
            }
        }
        if !self.settings_open
            && !ctx.wants_keyboard_input()
            && ctx.input(|i| i.key_pressed(Key::R) && !i.modifiers.any())
        {
            self.scanner.scan_now();
            self.notify("SCANNING SOCKETS…");
        }

        // Smooth 60fps-ready subtle animation heartbeat for Orbit pulses & Console cursor
        ctx.request_repaint_after(Duration::from_millis(60));

        if let Some((_, at)) = &self.toast {
            if at.elapsed() > Duration::from_secs(3) {
                self.toast = None;
            }
        }
        if let Some((_, _, at)) = &self.watch_banner {
            if at.elapsed() > Duration::from_secs(9) {
                self.watch_banner = None;
            }
        }
        if let Some((_, at)) = &self.kill_armed {
            if at.elapsed() > Duration::from_secs(4) {
                self.kill_armed = None;
            }
        }

        let p = self.store.settings.theme_kind().palette();
        let pulse = self.app_start.elapsed().as_secs_f32();
        self.hovered_telemetry = None;

        // 1. Borderless Integrated 48px Titlebar
        egui::TopBottomPanel::top("portscope_titlebar")
            .exact_height(48.0)
            .frame(
                egui::Frame::none()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.hairline))
                    .inner_margin(egui::Margin::symmetric(20.0, 0.0)),
            )
            .show(ctx, |ui| {
                self.render_titlebar(ui, ctx, &p);
            });

        // 2. Ultra-Slim 28px Telemetry Footer Rail
        egui::TopBottomPanel::bottom("portscope_status_rail")
            .exact_height(28.0)
            .frame(
                egui::Frame::none()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.hairline))
                    .inner_margin(egui::Margin::symmetric(20.0, 0.0)),
            )
            .show(ctx, |ui| {
                self.render_status_rail(ui, &p);
            });

        // 3. Asymmetric 58.5% / 41.5% Swiss Exhibition Split
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(p.canvas))
            .show(ctx, |ui| {
                let full_rect = ui.available_rect_before_wrap();
                let split_x = (full_rect.min.x + full_rect.width() * 0.585).round();

                let stage_rect =
                    Rect::from_min_max(full_rect.min, Pos2::new(split_x, full_rect.max.y));
                let inspector_rect = Rect::from_min_max(
                    Pos2::new(split_x + 1.0, full_rect.min.y),
                    full_rect.max,
                );

                paint_dot_field(ui.painter(), stage_rect, 26.0, &p);
                ui.painter()
                    .rect_filled(inspector_rect, Rounding::ZERO, p.surface);
                ui.painter().line_segment(
                    [
                        Pos2::new(split_x, full_rect.min.y),
                        Pos2::new(split_x, full_rect.max.y),
                    ],
                    Stroke::new(1.0_f32, p.hairline),
                );

                // Left Exhibition Stage
                let mut stage_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(stage_rect.shrink2(Vec2::new(30.0, 20.0)))
                        .layout(Layout::top_down(Align::LEFT)),
                );
                self.render_exhibition_stage(&mut stage_ui, &p, pulse);

                // Right Editorial Inspector
                let mut insp_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(inspector_rect.shrink2(Vec2::new(24.0, 18.0)))
                        .layout(Layout::top_down(Align::LEFT)),
                );
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(&mut insp_ui, |ui| {
                        self.render_inspector(ui, ctx, &p);
                    });

                // Crisp 1px outer frame around borderless window
                let screen = ctx.screen_rect();
                ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("window_outer_frame"),
                ))
                .rect_stroke(screen, Rounding::ZERO, Stroke::new(1.0_f32, p.hairline));
            });

        // 4. Settings Modal Overlay
        if self.settings_open {
            self.render_settings_modal(ctx, &p);
        }

        // 5. Minimal Floating Monochrome Toast Pill
        if let Some((msg, _)) = &self.toast {
            let screen = ctx.screen_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("toast_layer"),
            ));
            let font = FontId::monospace(10.5);
            let galley = painter.layout_no_wrap(msg.clone(), font.clone(), p.invert_fg);
            let box_rect = Rect::from_min_size(
                Pos2::new(24.0, screen.max.y - 66.0),
                Vec2::new(galley.size().x + 24.0, 28.0),
            );
            painter.rect_filled(box_rect, Rounding::same(2.0), p.invert_bg);
            painter.text(
                box_rect.center(),
                Align2::CENTER_CENTER,
                msg,
                font,
                p.invert_fg,
            );
        }
    }
}

impl PortscopeApp {
    fn render_titlebar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        let bar_rect = ui.max_rect();
        let drag_resp = ui.interact(bar_rect, ui.id().with("title_drag"), Sense::click_and_drag());
        if drag_resp.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if drag_resp.double_clicked() {
            let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
        }

        ui.horizontal_centered(|ui| {
            // Geometric PORTSCOPE brand mark (miniature radar/node reticle)
            let (mr, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            let mp = ui.painter_at(mr);
            mp.rect_stroke(mr, Rounding::ZERO, Stroke::new(1.0_f32, p.rule_strong));
            mp.circle_stroke(mr.center(), 4.8, Stroke::new(1.0_f32, p.ink_mid));
            mp.rect_filled(
                Rect::from_center_size(mr.center(), Vec2::splat(3.0)),
                Rounding::ZERO,
                p.ink,
            );

            ui.add_space(5.0);
            ui.label(
                RichText::new("P O R T S C O P E")
                    .monospace()
                    .size(12.0)
                    .strong()
                    .color(p.ink),
            );

            ui.add_space(26.0);

            // 4 Architectural Navigation Tabs
            let watch_up = self.watched_up_count();
            let watch_total = self.store.watchlist.len();

            for &tab in ActiveTab::all() {
                let active = self.tab == tab;
                let text = match tab {
                    ActiveTab::Listen => format!("{} {:02}", tab.label(), self.snapshot.listening_count),
                    ActiveTab::Active => format!("{} {:02}", tab.label(), self.snapshot.active_count),
                    ActiveTab::Watch => format!("{} {}/{}", tab.label(), watch_up, watch_total),
                    ActiveTab::Traffic => tab.label().to_string(),
                };
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(100.0, 46.0), Sense::click());
                if resp.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let tp = ui.painter_at(rect);
                tp.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    text,
                    FontId::monospace(10.0),
                    if active {
                        p.ink
                    } else if resp.hovered() {
                        p.ink_mid
                    } else {
                        p.ink_dim
                    },
                );
                if active {
                    tp.line_segment(
                        [
                            Pos2::new(rect.min.x + 12.0, rect.max.y - 1.0),
                            Pos2::new(rect.max.x - 12.0, rect.max.y - 1.0),
                        ],
                        Stroke::new(2.0_f32, p.ink),
                    );
                }
                if resp.clicked() {
                    self.tab = tab;
                }
            }

            // Right Controls: MASK + SETTINGS + Window Controls
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if window_ctrl_btn(ui, "×", true, p) {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                if window_ctrl_btn(ui, if is_max { "❐" } else { "□" }, false, p) {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                }
                if window_ctrl_btn(ui, "—", false, p) {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                }

                ui.add_space(10.0);
                let (sep, _) = ui.allocate_exact_size(Vec2::new(1.0, 16.0), Sense::hover());
                ui.painter().line_segment(
                    [sep.center_top(), sep.center_bottom()],
                    Stroke::new(1.0_f32, p.hairline),
                );
                ui.add_space(10.0);

                if typo_switch(ui, "SETTINGS", self.settings_open, p) {
                    self.settings_open = !self.settings_open;
                }
                ui.add_space(8.0);
                let masked = self.store.settings.privacy_mask;
                if typo_switch(ui, if masked { "MASK ●" } else { "MASK ○" }, masked, p) {
                    self.store.settings.privacy_mask = !masked;
                    self.store.save();
                    self.notify(if self.store.settings.privacy_mask {
                        "PRIVACY MASK  ·  ENABLED"
                    } else {
                        "PRIVACY MASK  ·  OFF"
                    });
                }
            });
        });
    }

    fn render_status_rail(&self, ui: &mut egui::Ui, p: &Palette) {
        ui.horizontal_centered(|ui| {
            let mode_lbl = self.store.settings.refresh_interval.status_label();
            ui.label(
                RichText::new(format!(
                    "{}  ·  LSN {:02}  ·  EST {:02}  ·  RX {}  ·  TX {}  ·  {}",
                    mode_lbl,
                    self.snapshot.listening_count,
                    self.snapshot.established_count,
                    format_rate(self.snapshot.rx_kbs),
                    format_rate(self.snapshot.tx_kbs),
                    self.store.settings.font_preset().label()
                ))
                .monospace()
                .size(9.5)
                .color(p.ink_dim),
            );

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(telem) = &self.hovered_telemetry {
                    ui.label(
                        RichText::new(telem)
                            .monospace()
                            .size(9.5)
                            .color(p.ink),
                    );
                } else {
                    ui.label(
                        RichText::new("CLICK NODE TO INSPECT  ·  R REFRESH  ·  CTRL+, SETTINGS")
                            .monospace()
                            .size(9.5)
                            .color(p.ink_dim),
                    );
                }
            });
        });
    }

    fn render_exhibition_stage(&mut self, ui: &mut egui::Ui, p: &Palette, pulse: f32) {
        // Watchlist state-change notification banner
        if let Some((msg, is_up, _)) = self.watch_banner.clone() {
            egui::Frame::none()
                .fill(if is_up { p.invert_bg } else { p.surface })
                .stroke(Stroke::new(
                    1.0_f32,
                    if is_up { p.invert_bg } else { p.rule_strong },
                ))
                .rounding(Rounding::same(2.0))
                .inner_margin(egui::Margin::symmetric(12.0, 6.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&msg)
                                .monospace()
                                .size(10.0)
                                .strong()
                                .color(if is_up { p.invert_fg } else { p.ink }),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let dismiss = ui.add(
                                egui::Label::new(
                                    RichText::new("×")
                                        .monospace()
                                        .size(11.0)
                                        .color(if is_up { p.invert_fg } else { p.ink_mid }),
                                )
                                .sense(Sense::click()),
                            );
                            if dismiss.clicked() {
                                self.watch_banner = None;
                            }
                        });
                    });
                });
            ui.add_space(10.0);
        }

        let masked = self.store.settings.privacy_mask;
        let (kicker, title, stamp_txt, stamp_inv) = if let Some(sel) = self.selected_socket() {
            let svc = if sel.service != "—" {
                format!(" · {}", sel.service)
            } else {
                String::new()
            };
            (
                format!(
                    "{}  ·  {}  ·  PID {}",
                    sel.proto.label(),
                    sel.process_name.to_uppercase(),
                    sel.pid
                ),
                format!(":{}{}", sel.local_port, svc),
                sel.state.clone(),
                sel.is_listening() || sel.is_established(),
            )
        } else {
            (
                format!(
                    "HOST  ·  {}",
                    self.snapshot.captured_at.format("%H:%M:%S")
                ),
                mask_host(&self.snapshot.host_name, masked),
                self.store.settings.refresh_interval.status_label().to_string(),
                self.store.settings.refresh_interval != RefreshInterval::Manual,
            )
        };

        // Top Exhibition Header + Export / Refresh Actions
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&kicker).monospace().size(9.5).color(p.ink_dim));
                    ui.add_space(6.0);
                    stamp(ui, &stamp_txt, stamp_inv, p);
                });
                ui.label(RichText::new(&title).size(21.0).strong().color(p.ink));
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_btn(ui, "JSON", false, p) {
                    self.export_json_snapshot();
                }
                if action_btn(ui, "SVG", false, p) {
                    self.save_svg_poster();
                }
                if action_btn(ui, "REFRESH", true, p) {
                    self.scanner.scan_now();
                    self.notify("SCANNING SOCKETS…");
                }
            });
        });

        ui.add_space(14.0);

        // Compute ideal gallery plate size leaving clean room for mode switches + telemetry strip
        let avail_w = ui.available_width();
        let avail_h = ui.available_height();
        let plate_h = (avail_h - 104.0).clamp(260.0, 560.0);
        let plate_size = Vec2::new(avail_w, plate_h);

        let visible = self.visible_stage_sockets();
        let history_vec: Vec<TelemetrySample> = self.history.iter().cloned().collect();
        let watched_set = self.watched_port_set();

        let interaction = draw_exhibition_plate(
            ui,
            &self.snapshot,
            &visible,
            &history_vec,
            &watched_set,
            self.selected_socket_id.as_deref(),
            self.store.settings.viz_mode,
            masked,
            pulse,
            plate_size,
            p,
        );

        self.hovered_telemetry = interaction.hovered_telemetry;
        if let Some(clicked_id) = interaction.clicked_socket_id {
            self.select_socket(clicked_id, true);
        }

        ui.add_space(12.0);

        // Mode switcher row (strictly clean typographic underline controls)
        ui.horizontal(|ui| {
            let cur_mode = self.store.settings.viz_mode;
            for &m in VizMode::all() {
                if typo_switch(ui, m.label(), cur_mode == m, p) {
                    self.store.settings.viz_mode = m;
                    self.store.save();
                }
                ui.add_space(8.0);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let v6 = self.store.settings.show_ipv6;
                if typo_switch(ui, if v6 { "IPV6 ●" } else { "IPV6 ○" }, v6, p) {
                    self.store.settings.show_ipv6 = !v6;
                    self.store.save();
                }
            });
        });

        ui.add_space(10.0);
        rule(ui, p);
        ui.add_space(10.0);

        // Bottom 4-column live telemetry metric strip
        let col_w = (avail_w / 4.0).floor();
        ui.horizontal(|ui| {
            metric_cell(ui, col_w, "LISTENING", &format!("{:02}", self.snapshot.listening_count), p);
            metric_cell(ui, col_w, "ESTABLISHED", &format!("{:02}", self.snapshot.established_count), p);
            metric_cell(ui, col_w, "RX RATE", &format_rate(self.snapshot.rx_kbs), p);
            metric_cell(ui, col_w, "TX RATE", &format_rate(self.snapshot.tx_kbs), p);
        });
    }

    fn render_inspector(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        match self.tab {
            ActiveTab::Listen => self.render_tab_listen(ui, ctx, p),
            ActiveTab::Active => self.render_tab_active(ui, ctx, p),
            ActiveTab::Watch => self.render_tab_watch(ui, ctx, p),
            ActiveTab::Traffic => self.render_tab_traffic(ui, p),
        }
    }

    fn render_tab_listen(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        let show_v6 = self.store.settings.show_ipv6;
        let q = self.search_query.trim().to_lowercase();

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("01 / LISTENING PORTS")
                    .monospace()
                    .size(10.0)
                    .color(p.ink_dim),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (lbl, pf) in [
                    ("UDP", ProtoFilter::Udp),
                    ("TCP", ProtoFilter::Tcp),
                    ("ALL", ProtoFilter::All),
                ] {
                    if typo_switch(ui, lbl, self.proto_filter == pf, p) {
                        self.proto_filter = pf;
                    }
                }
            });
        });
        ui.add_space(6.0);

        ui.add(
            TextEdit::singleline(&mut self.search_query)
                .font(FontId::monospace(10.5))
                .desired_width(ui.available_width())
                .hint_text("Filter port, process, PID, service…"),
        );
        ui.add_space(8.0);
        rule(ui, p);

        let rows: Vec<SocketEntry> = self
            .snapshot
            .sockets
            .iter()
            .filter(|s| s.is_listening())
            .filter(|s| show_v6 || !s.proto.is_ipv6())
            .filter(|s| match self.proto_filter {
                ProtoFilter::All => true,
                ProtoFilter::Tcp => !s.proto.is_udp(),
                ProtoFilter::Udp => s.proto.is_udp(),
            })
            .filter(|s| matches_query(s, &q))
            .cloned()
            .collect();

        let watched = self.watched_port_set();
        let mut clicked_id: Option<String> = None;

        ScrollArea::vertical()
            .id_salt("listen_list_scroll")
            .max_height(272.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if rows.is_empty() {
                    ui.add_space(16.0);
                    ui.label(
                        RichText::new("NO MATCHING LISTENING SOCKETS")
                            .monospace()
                            .size(10.5)
                            .color(p.ink_dim),
                    );
                } else {
                    for s in &rows {
                        let active = self.selected_socket_id.as_deref() == Some(s.id.as_str());
                        let svc_tag = if s.service != "—" {
                            format!("{} · {}", s.proto.label(), s.service)
                        } else {
                            s.proto.label().to_string()
                        };
                        let port_str = if watched.contains(&s.local_port) {
                            format!(":{} ●", s.local_port)
                        } else {
                            format!(":{}", s.local_port)
                        };
                        if socket_row(ui, &port_str, &s.process_name, &svc_tag, active, p) {
                            clicked_id = Some(s.id.clone());
                        }
                    }
                }
            });

        if let Some(id) = clicked_id {
            self.select_socket(id, false);
        }

        ui.add_space(16.0);
        self.render_socket_specification(ui, ctx, p, false);
    }

    fn render_tab_active(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        let show_v6 = self.store.settings.show_ipv6;
        let masked = self.store.settings.privacy_mask;
        let q = self.search_query.trim().to_lowercase();

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("01 / ACTIVE CONNECTIONS")
                    .monospace()
                    .size(10.0)
                    .color(p.ink_dim),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (lbl, sf) in [
                    ("WAIT", StateFilter::Wait),
                    ("ESTAB", StateFilter::Established),
                    ("ALL", StateFilter::All),
                ] {
                    if typo_switch(ui, lbl, self.state_filter == sf, p) {
                        self.state_filter = sf;
                    }
                }
            });
        });
        ui.add_space(6.0);

        ui.add(
            TextEdit::singleline(&mut self.search_query)
                .font(FontId::monospace(10.5))
                .desired_width(ui.available_width())
                .hint_text("Filter remote IP, port, state, process…"),
        );
        ui.add_space(8.0);
        rule(ui, p);

        let rows: Vec<SocketEntry> = self
            .snapshot
            .sockets
            .iter()
            .filter(|s| s.is_active())
            .filter(|s| show_v6 || !s.proto.is_ipv6())
            .filter(|s| match self.state_filter {
                StateFilter::All => true,
                StateFilter::Established => s.state == "ESTABLISHED",
                StateFilter::Wait => s.state.contains("WAIT"),
            })
            .filter(|s| matches_query(s, &q))
            .cloned()
            .collect();

        let mut clicked_id: Option<String> = None;

        ScrollArea::vertical()
            .id_salt("active_list_scroll")
            .max_height(272.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if rows.is_empty() {
                    ui.add_space(16.0);
                    ui.label(
                        RichText::new("NO MATCHING ACTIVE CONNECTIONS")
                            .monospace()
                            .size(10.5)
                            .color(p.ink_dim),
                    );
                } else {
                    for s in &rows {
                        let active = self.selected_socket_id.as_deref() == Some(s.id.as_str());
                        let left = format!(":{}", s.local_port);
                        let mid = format!("→ {}", s.remote_endpoint(masked));
                        let right = format!("{} · {}", s.process_name, short_state(&s.state));
                        if socket_row(ui, &left, &mid, &right, active, p) {
                            clicked_id = Some(s.id.clone());
                        }
                    }
                }
            });

        if let Some(id) = clicked_id {
            self.select_socket(id, false);
        }

        ui.add_space(16.0);
        self.render_socket_specification(ui, ctx, p, true);
    }

    fn render_socket_specification(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: &Palette,
        emphasize_remote: bool,
    ) {
        ui.label(
            RichText::new(if emphasize_remote {
                "02 / CONNECTION SPECIFICATION"
            } else {
                "02 / SOCKET SPECIFICATION"
            })
            .monospace()
            .size(10.0)
            .color(p.ink_dim),
        );
        ui.add_space(8.0);
        rule(ui, p);

        let Some(sel) = self.selected_socket().cloned() else {
            ui.add_space(12.0);
            ui.label(
                RichText::new("SELECT A SOCKET OR CLICK A NODE ON THE STAGE")
                    .monospace()
                    .size(10.0)
                    .color(p.ink_dim),
            );
            return;
        };

        let masked = self.store.settings.privacy_mask;
        let local_disp = sel.local_endpoint(masked);
        let remote_disp = sel.remote_endpoint(masked);
        let copy_local = sel.copyable_local();

        if catalog_row(ui, "LOCAL ADDR", &local_disp, true, p) {
            self.copy_text(ctx, &copy_local, &copy_local);
        }
        if emphasize_remote || !sel.is_listening() {
            if catalog_row(ui, "REMOTE ADDR", &remote_disp, true, p) {
                let raw_remote = sel.remote_endpoint(false);
                self.copy_text(ctx, &raw_remote, "REMOTE ENDPOINT");
            }
        }
        catalog_row(
            ui,
            "PROTO / STATE",
            &format!("{}  ·  {}", sel.proto.label(), sel.state),
            false,
            p,
        );
        catalog_row(ui, "SERVICE", &sel.service, false, p);
        catalog_row(
            ui,
            "PROCESS",
            &format!("{}  [PID {}]", sel.process_name, sel.pid),
            false,
            p,
        );
        catalog_row(
            ui,
            "RESOURCES",
            &format!("{:.1} MB  ·  {:.1}% CPU", sel.memory_mb, sel.cpu_percent),
            false,
            p,
        );
        let exe_disp = if sel.exe_path.is_empty() {
            "— (SYSTEM OR ELEVATED)".to_string()
        } else {
            sel.exe_path.clone()
        };
        if catalog_row(ui, "EXECUTABLE", &exe_disp, !sel.exe_path.is_empty(), p) {
            self.copy_text(ctx, &sel.exe_path, "PROCESS PATH");
        }

        ui.add_space(12.0);

        // Action row: Copy + Watch + Safe 2-Step Kill Process
        ui.horizontal_wrapped(|ui| {
            if emphasize_remote && !sel.is_listening() {
                if action_btn(ui, "COPY REMOTE", false, p) {
                    let raw_remote = sel.remote_endpoint(false);
                    self.copy_text(ctx, &raw_remote, "REMOTE ENDPOINT");
                }
            } else if action_btn(ui, "COPY ADDR", false, p) {
                self.copy_text(ctx, &copy_local, &copy_local);
            }

            if !sel.exe_path.is_empty() && action_btn(ui, "COPY PATH", false, p) {
                self.copy_text(ctx, &sel.exe_path, "PROCESS PATH");
            }

            let watched = self.store.is_watched(sel.local_port);
            let watch_lbl = if watched { "WATCHED ●" } else { "+ WATCH" };
            if action_btn(ui, watch_lbl, false, p) {
                if watched {
                    self.store.remove_watch(sel.local_port);
                    self.notify(format!("UNWATCHED  ·  :{}", sel.local_port));
                } else {
                    let lbl = if sel.service != "—" {
                        sel.service.clone()
                    } else {
                        sel.process_name.to_uppercase()
                    };
                    self.store.add_watch(sel.local_port, lbl);
                    self.notify(format!("WATCHING  ·  :{}", sel.local_port));
                }
            }

            // Safe 2-step KILL -> CONFIRM KILL guard
            let is_armed = self.kill_armed.is_some_and(|(pid, _)| pid == sel.pid);
            let kill_lbl = if is_armed { "CONFIRM KILL" } else { "KILL" };
            if action_btn(ui, kill_lbl, is_armed, p) {
                if is_armed {
                    self.kill_armed = None;
                    match kill_process(sel.pid) {
                        Ok(msg) => {
                            self.notify(msg);
                            self.scanner.scan_now();
                        }
                        Err(err) => self.notify(err),
                    }
                } else if sel.pid == 0 || sel.pid == 4 {
                    self.notify("PROTECTED SYSTEM PID");
                } else {
                    self.kill_armed = Some((sel.pid, Instant::now()));
                }
            }
        });
    }

    fn render_tab_watch(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context, p: &Palette) {
        ui.label(
            RichText::new("01 / PORT WATCHLIST")
                .monospace()
                .size(10.0)
                .color(p.ink_dim),
        );
        ui.add_space(8.0);

        // Add port input (accepts "3000" or "3000:NEXT")
        ui.horizontal(|ui| {
            let resp = ui.add(
                TextEdit::singleline(&mut self.watch_add_input)
                    .font(FontId::monospace(10.5))
                    .desired_width((ui.available_width() - 88.0).max(120.0))
                    .hint_text("Port or port:label (e.g. 6379:REDIS)"),
            );
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if action_btn(ui, "+ ADD", true, p) || enter {
                self.try_add_watch_input();
            }
        });

        ui.add_space(10.0);
        rule(ui, p);

        let watchlist = self.store.watchlist.clone();
        let mut to_remove: Option<u16> = None;
        let mut to_inspect: Option<String> = None;

        for entry in &watchlist {
            let live_sock = self
                .snapshot
                .sockets
                .iter()
                .find(|s| s.is_listening() && s.local_port == entry.port);
            let is_up = live_sock.is_some();

            egui::Frame::none()
                .inner_margin(egui::Margin::symmetric(0.0, 8.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(":{:<5}", entry.port))
                                .monospace()
                                .size(12.0)
                                .strong()
                                .color(p.ink),
                        );
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(
                                RichText::new(&entry.label)
                                    .size(12.0)
                                    .strong()
                                    .color(p.ink),
                            );
                            let sub = if let Some(s) = live_sock {
                                format!("{}  [PID {}]  ·  {}", s.process_name, s.pid, s.proto.label())
                            } else {
                                "NO LISTENER DETECTED".to_string()
                            };
                            ui.label(RichText::new(sub).monospace().size(9.5).color(p.ink_dim));
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if window_ctrl_btn(ui, "×", true, p) {
                                to_remove = Some(entry.port);
                            }
                            ui.add_space(4.0);
                            if let Some(s) = live_sock {
                                if typo_switch(ui, "INSPECT", false, p) {
                                    to_inspect = Some(s.id.clone());
                                }
                                ui.add_space(6.0);
                            }
                            stamp(ui, if is_up { "UP ●" } else { "DOWN ○" }, is_up, p);
                        });
                    });
                });
            rule(ui, p);
        }

        if let Some(port) = to_remove {
            self.store.remove_watch(port);
            self.watch_prev_up.remove(&port);
            self.notify(format!("REMOVED WATCH  ·  :{}", port));
        }
        if let Some(sid) = to_inspect {
            self.select_socket(sid, true);
        }

        ui.add_space(18.0);
        ui.label(
            RichText::new("02 / LIVE TRANSITION LOG")
                .monospace()
                .size(10.0)
                .color(p.ink_dim),
        );
        ui.add_space(8.0);
        rule(ui, p);

        if self.watch_events.is_empty() {
            ui.add_space(10.0);
            ui.label(
                RichText::new("MONITORING WATCHED PORTS — STATE CHANGES APPEAR HERE")
                    .monospace()
                    .size(9.5)
                    .color(p.ink_dim),
            );
        } else {
            for ev in self.watch_events.iter().take(12) {
                let status = if ev.is_up { "UP ●" } else { "DOWN ○" };
                let detail = if ev.is_up {
                    format!(":{} {}  →  {}  [{}]", ev.port, ev.label, status, ev.process)
                } else {
                    format!(":{} {}  →  {}", ev.port, ev.label, status)
                };
                catalog_row(ui, &ev.at.format("%H:%M:%S").to_string(), &detail, false, p);
            }
        }
    }

    fn try_add_watch_input(&mut self) {
        let raw = self.watch_add_input.trim().to_string();
        if raw.is_empty() {
            return;
        }
        let (port_part, label_part) = match raw.split_once(':') {
            Some((p_str, l_str)) => (p_str.trim(), Some(l_str.trim())),
            None => (raw.as_str(), None),
        };
        let Ok(port) = port_part.parse::<u16>() else {
            self.notify("INVALID PORT NUMBER (1–65535)");
            return;
        };
        if port == 0 {
            self.notify("INVALID PORT NUMBER (1–65535)");
            return;
        }
        let label = label_part
            .filter(|s| !s.is_empty())
            .map(|s| s.to_uppercase())
            .unwrap_or_else(|| {
                let svc = classify_service(port);
                if svc != "—" {
                    svc.to_string()
                } else {
                    format!("PORT {}", port)
                }
            });

        if self.store.add_watch(port, label) {
            self.watch_add_input.clear();
            self.notify(format!("WATCHING PORT  ·  :{}", port));
        } else {
            self.notify(format!("ALREADY WATCHING  ·  :{}", port));
        }
    }

    fn render_tab_traffic(&mut self, ui: &mut egui::Ui, p: &Palette) {
        ui.label(
            RichText::new("01 / INTERFACE TELEMETRY")
                .monospace()
                .size(10.0)
                .color(p.ink_dim),
        );
        ui.add_space(10.0);

        let max_rate = self
            .snapshot
            .interfaces
            .iter()
            .map(|i| i.rx_kbs + i.tx_kbs)
            .fold(0.0_f64, f64::max)
            .max(10.0);

        if self.snapshot.interfaces.is_empty() {
            ui.label(
                RichText::new("COLLECTING INTERFACE TELEMETRY…")
                    .monospace()
                    .size(10.0)
                    .color(p.ink_dim),
            );
        } else {
            for iface in self.snapshot.interfaces.iter().take(6) {
                let rate_sum = iface.rx_kbs + iface.tx_kbs;
                let ratio = (rate_sum / max_rate).clamp(0.0, 1.0) as f32;
                let detail = format!(
                    "RX {}  ·  TX {}  (Σ {:.0}/{:.0} MB)",
                    format_rate(iface.rx_kbs),
                    format_rate(iface.tx_kbs),
                    iface.total_rx_mb,
                    iface.total_tx_mb
                );
                minimal_bar(ui, &iface.name, ratio, &detail, p);
                ui.add_space(10.0);
            }
        }

        ui.add_space(10.0);
        rule(ui, p);
        ui.add_space(14.0);

        ui.label(
            RichText::new("02 / TOP PROCESSES BY SOCKETS")
                .monospace()
                .size(10.0)
                .color(p.ink_dim),
        );
        ui.add_space(10.0);

        let mut counts: HashMap<u32, (String, usize, usize, String)> = HashMap::new();
        for s in &self.snapshot.sockets {
            let entry = counts
                .entry(s.pid)
                .or_insert_with(|| (s.process_name.clone(), 0, 0, s.id.clone()));
            if s.is_listening() {
                entry.1 += 1;
            } else {
                entry.2 += 1;
            }
        }

        let mut ranked: Vec<(u32, String, usize, usize, String)> = counts
            .into_iter()
            .map(|(pid, (name, lsn, act, sid))| (pid, name, lsn, act, sid))
            .collect();
        ranked.sort_by(|a, b| (b.2 + b.3).cmp(&(a.2 + a.3)).then_with(|| a.0.cmp(&b.0)));

        let max_total = ranked
            .first()
            .map(|x| (x.2 + x.3).max(1))
            .unwrap_or(1) as f32;

        let mut jump_to: Option<(String, String)> = None;
        for (pid, name, lsn, act, primary_sid) in ranked.iter().take(10) {
            let total = lsn + act;
            let detail = format!("PID {}  ·  LSN {}  ·  ACT {}", pid, lsn, act);
            let clicked = clickable_bar(ui, name, total as f32 / max_total, &detail, p);
            if clicked {
                jump_to = Some((primary_sid.clone(), name.clone()));
            }
            ui.add_space(8.0);
        }

        if let Some((sid, pname)) = jump_to {
            self.search_query = pname;
            self.select_socket(sid, true);
        }
    }

    fn render_settings_modal(&mut self, ctx: &egui::Context, p: &Palette) {
        let screen = ctx.screen_rect();

        // Dimmed backdrop covering full viewport
        egui::Area::new(egui::Id::new("portscope_settings_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(rect, Rounding::ZERO, with_alpha(p.canvas, 200));
                if resp.clicked() {
                    self.settings_open = false;
                }
            });

        // Centered Architectural Modal (560px)
        let modal_w = 560.0_f32.min(screen.width() - 48.0);
        egui::Area::new(egui::Id::new("portscope_settings_modal"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.2_f32, p.rule_strong))
                    .rounding(Rounding::same(3.0))
                    .inner_margin(egui::Margin::same(28.0))
                    .show(ui, |ui| {
                        ui.set_width(modal_w);

                        // Header
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.label(
                                    RichText::new("PORTSCOPE // PREFERENCES")
                                        .monospace()
                                        .size(9.5)
                                        .color(p.ink_dim),
                                );
                                ui.label(
                                    RichText::new("Settings")
                                        .size(20.0)
                                        .strong()
                                        .color(p.ink),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if window_ctrl_btn(ui, "×", true, p) {
                                    self.settings_open = false;
                                }
                            });
                        });

                        ui.add_space(14.0);
                        rule(ui, p);
                        ui.add_space(16.0);

                        // 01 / APPEARANCE
                        ui.label(
                            RichText::new("01 / APPEARANCE")
                                .monospace()
                                .size(10.0)
                                .color(p.ink_dim),
                        );
                        ui.add_space(10.0);

                        setting_row(ui, "THEME", p, |ui| {
                            if action_btn(ui, "NOIR", self.store.settings.dark_mode, p) {
                                self.store.settings.dark_mode = true;
                                apply_theme(ctx, self.store.settings.theme_kind());
                                self.store.save();
                            }
                            if action_btn(ui, "PAPER", !self.store.settings.dark_mode, p) {
                                self.store.settings.dark_mode = false;
                                apply_theme(ctx, self.store.settings.theme_kind());
                                self.store.save();
                            }
                        });

                        setting_row(ui, "TYPOGRAPHY", p, |ui| {
                            let cur_f = self.store.settings.font_preset();
                            for (lbl, fp) in [
                                ("IBM PLEX", FontPreset::IbmPlex),
                                ("SPACE MONO", FontPreset::SpaceMono),
                                ("JETBRAINS", FontPreset::JetBrains),
                            ] {
                                if action_btn(ui, lbl, cur_f == fp, p) {
                                    self.store.settings.set_font_preset(fp);
                                    apply_fonts(ctx, fp);
                                    self.store.save();
                                }
                            }
                        });

                        setting_row(ui, "VISUAL MODE", p, |ui| {
                            let cur_m = self.store.settings.viz_mode;
                            for &m in VizMode::all() {
                                if action_btn(ui, m.label(), cur_m == m, p) {
                                    self.store.settings.viz_mode = m;
                                    self.store.save();
                                }
                            }
                        });

                        ui.add_space(12.0);
                        rule(ui, p);
                        ui.add_space(14.0);

                        // 02 / SCANNER & PRIVACY
                        ui.label(
                            RichText::new("02 / SCANNER & PRIVACY")
                                .monospace()
                                .size(10.0)
                                .color(p.ink_dim),
                        );
                        ui.add_space(10.0);

                        setting_row(ui, "REFRESH", p, |ui| {
                            let cur_iv = self.store.settings.refresh_interval;
                            for &iv in RefreshInterval::all() {
                                if action_btn(ui, iv.label(), cur_iv == iv, p) {
                                    self.store.settings.refresh_interval = iv;
                                    self.scanner.set_interval(iv.duration());
                                    self.store.save();
                                }
                            }
                        });

                        setting_row(ui, "PRIVACY / V6", p, |ui| {
                            if action_btn(
                                ui,
                                if self.store.settings.privacy_mask {
                                    "PRIVACY MASK: ON"
                                } else {
                                    "PRIVACY MASK: OFF"
                                },
                                self.store.settings.privacy_mask,
                                p,
                            ) {
                                self.store.settings.privacy_mask =
                                    !self.store.settings.privacy_mask;
                                self.store.save();
                            }
                            if action_btn(
                                ui,
                                if self.store.settings.show_ipv6 {
                                    "IPV6: ON"
                                } else {
                                    "IPV6: OFF"
                                },
                                self.store.settings.show_ipv6,
                                p,
                            ) {
                                self.store.settings.show_ipv6 = !self.store.settings.show_ipv6;
                                self.store.save();
                            }
                        });

                        ui.add_space(16.0);
                        rule(ui, p);
                        ui.add_space(14.0);

                        // Footer
                        ui.horizontal(|ui| {
                            if action_btn(ui, "EXPORT JSON SNAPSHOT", false, p) {
                                self.export_json_snapshot();
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if action_btn(ui, "DONE", true, p) {
                                    self.settings_open = false;
                                }
                            });
                        });
                    });
            });
    }
}

fn matches_query(s: &SocketEntry, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    s.local_port.to_string().contains(q)
        || s.remote_port.to_string().contains(q)
        || s.pid.to_string().contains(q)
        || s.process_name.to_lowercase().contains(q)
        || s.service.to_lowercase().contains(q)
        || s.local_addr.to_lowercase().contains(q)
        || s.remote_addr.to_lowercase().contains(q)
        || s.state.to_lowercase().contains(q)
        || s.proto.label().to_lowercase().contains(q)
}

fn short_state(state: &str) -> &str {
    match state {
        "ESTABLISHED" => "ESTAB",
        "TIME_WAIT" => "T_WAIT",
        "CLOSE_WAIT" => "C_WAIT",
        "SYN_SENT" => "SYN_S",
        "SYN_RECEIVED" => "SYN_R",
        "FIN_WAIT_1" => "FIN_1",
        "FIN_WAIT_2" => "FIN_2",
        other => other,
    }
}

fn metric_cell(ui: &mut egui::Ui, width: f32, label: &str, value: &str, p: &Palette) {
    ui.allocate_ui_with_layout(
        Vec2::new(width, 36.0),
        Layout::top_down(Align::LEFT),
        |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(label).monospace().size(8.5).color(p.ink_dim));
            ui.label(
                RichText::new(value)
                    .monospace()
                    .size(12.5)
                    .strong()
                    .color(p.ink),
            );
        },
    );
}

fn setting_row(
    ui: &mut egui::Ui,
    label: &str,
    p: &Palette,
    content: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [116.0, 28.0],
            egui::Label::new(RichText::new(label).monospace().size(10.0).color(p.ink_mid)),
        );
        ui.horizontal_wrapped(content);
    });
    ui.add_space(6.0);
}

fn window_ctrl_btn(ui: &mut egui::Ui, glyph: &str, is_close: bool, p: &Palette) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 26.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter_at(rect);
    let (fill, fg) = if resp.hovered() {
        if is_close {
            (p.invert_bg, p.invert_fg)
        } else {
            (p.hover, p.ink)
        }
    } else {
        (egui::Color32::TRANSPARENT, p.ink_mid)
    };
    painter.rect_filled(rect, Rounding::same(2.0), fill);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::monospace(12.0),
        fg,
    );
    resp.clicked()
}

fn socket_row(
    ui: &mut egui::Ui,
    left: &str,
    mid: &str,
    right: &str,
    active: bool,
    p: &Palette,
) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter_at(rect);
    if active {
        painter.rect_filled(rect, Rounding::same(2.0), p.invert_bg);
    } else if resp.hovered() {
        painter.rect_filled(rect, Rounding::same(2.0), p.hover);
    }

    let fg_main = if active { p.invert_fg } else { p.ink };
    let fg_sub = if active {
        with_alpha(p.invert_fg, 190)
    } else {
        p.ink_dim
    };

    let mid_disp: String = if mid.chars().count() > 22 {
        format!("{}…", mid.chars().take(21).collect::<String>())
    } else {
        mid.to_string()
    };
    let right_disp: String = if active {
        "→".into()
    } else if right.chars().count() > 18 {
        format!("{}…", right.chars().take(17).collect::<String>())
    } else {
        right.to_string()
    };

    painter.text(
        Pos2::new(rect.min.x + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        left,
        FontId::monospace(10.5),
        fg_main,
    );
    painter.text(
        Pos2::new(rect.min.x + 76.0, rect.center().y),
        Align2::LEFT_CENTER,
        mid_disp,
        FontId::monospace(10.5),
        fg_main,
    );
    painter.text(
        Pos2::new(rect.max.x - 8.0, rect.center().y),
        Align2::RIGHT_CENTER,
        right_disp,
        FontId::monospace(9.5),
        fg_sub,
    );

    rule(ui, p);
    resp.clicked()
}

fn minimal_bar(ui: &mut egui::Ui, label: &str, ratio: f32, detail: &str, p: &Palette) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).monospace().size(10.5).color(p.ink));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(detail)
                    .monospace()
                    .size(9.5)
                    .color(p.ink_mid),
            );
        });
    });
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, Rounding::ZERO, p.hairline);
    let fw = rect.width() * ratio.clamp(0.0, 1.0);
    painter.rect_filled(
        Rect::from_min_size(rect.min, Vec2::new(fw, rect.height())),
        Rounding::ZERO,
        p.ink,
    );
}

fn clickable_bar(ui: &mut egui::Ui, label: &str, ratio: f32, detail: &str, p: &Palette) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter_at(rect);
    if resp.hovered() {
        painter.rect_filled(rect.expand2(Vec2::new(4.0, 2.0)), Rounding::same(2.0), p.hover);
    }
    painter.text(
        Pos2::new(rect.min.x, rect.min.y + 7.0),
        Align2::LEFT_CENTER,
        label,
        FontId::monospace(10.5),
        p.ink,
    );
    painter.text(
        Pos2::new(rect.max.x, rect.min.y + 7.0),
        Align2::RIGHT_CENTER,
        detail,
        FontId::monospace(9.5),
        p.ink_mid,
    );
    let bar_rect = Rect::from_min_size(Pos2::new(rect.min.x, rect.max.y - 5.0), Vec2::new(w, 4.0));
    painter.rect_filled(bar_rect, Rounding::ZERO, p.hairline);
    painter.rect_filled(
        Rect::from_min_size(bar_rect.min, Vec2::new(w * ratio.clamp(0.0, 1.0), 4.0)),
        Rounding::ZERO,
        p.ink,
    );
    resp.clicked()
}
