use crate::scanner::{format_rate, mask_addr, ScanSnapshot, SocketEntry, TelemetrySample};
use crate::store::VizMode;
use crate::theme::{with_alpha, Palette};
use egui::{Align2, FontId, Pos2, Rect, Rounding, Sense, Shape, Stroke, Vec2};
use std::collections::{HashMap, HashSet};
use std::f32::consts::{FRAC_PI_2, TAU};

#[derive(Debug, Default, Clone)]
pub struct StageInteraction {
    pub hovered_telemetry: Option<String>,
    pub clicked_socket_id: Option<String>,
}

/// Renders the framed monochrome exhibition plate in the selected VizMode.
#[allow(clippy::too_many_arguments)]
pub fn draw_exhibition_plate(
    ui: &mut egui::Ui,
    snapshot: &ScanSnapshot,
    visible_sockets: &[&SocketEntry],
    history: &[TelemetrySample],
    watched_ports: &HashSet<u16>,
    selected_socket_id: Option<&str>,
    mode: VizMode,
    masked: bool,
    pulse_phase: f32,
    size: Vec2,
    p: &Palette,
) -> StageInteraction {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let painter = ui.painter_at(rect);

    draw_plate_frame(&painter, rect, p);

    let inner = rect.shrink2(Vec2::new(22.0, 26.0));
    painter.rect_stroke(inner, Rounding::ZERO, Stroke::new(1.0_f32, p.rule_strong));
    draw_cutout_labels(&painter, inner, "PORTSCOPE", mode.cutout(), p);

    let content = inner.shrink2(Vec2::new(14.0, 16.0));
    let hover_pos = resp.hover_pos();
    let clicked_pos = if resp.clicked() {
        resp.interact_pointer_pos().or(hover_pos)
    } else {
        None
    };

    let interaction = match mode {
        VizMode::Orbit => draw_mode_orbit(
            &painter,
            content,
            visible_sockets,
            watched_ports,
            selected_socket_id,
            masked,
            pulse_phase,
            hover_pos,
            clicked_pos,
            p,
        ),
        VizMode::Circuit => draw_mode_circuit(
            &painter,
            content,
            visible_sockets,
            selected_socket_id,
            masked,
            pulse_phase,
            hover_pos,
            clicked_pos,
            p,
        ),
        VizMode::Timeline => draw_mode_timeline(
            &painter,
            content,
            snapshot,
            history,
            hover_pos,
            p,
        ),
        VizMode::Console => draw_mode_console(
            &painter,
            content,
            visible_sockets,
            selected_socket_id,
            masked,
            pulse_phase,
            hover_pos,
            clicked_pos,
            p,
        ),
    };

    if interaction.hovered_telemetry.is_some() && !matches!(mode, VizMode::Timeline) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    interaction
}

fn draw_plate_frame(painter: &egui::Painter, rect: Rect, p: &Palette) {
    painter.rect(
        rect,
        Rounding::same(3.0),
        p.well,
        Stroke::new(1.0_f32, p.hairline),
    );

    // Photographic print crop marks at all 4 corners
    let arm = 9.0_f32;
    let m = 7.0_f32;
    let cs = Stroke::new(1.0_f32, p.rule_strong);
    painter.line_segment(
        [Pos2::new(rect.min.x + m, rect.min.y + m), Pos2::new(rect.min.x + m + arm, rect.min.y + m)],
        cs,
    );
    painter.line_segment(
        [Pos2::new(rect.min.x + m, rect.min.y + m), Pos2::new(rect.min.x + m, rect.min.y + m + arm)],
        cs,
    );
    painter.line_segment(
        [Pos2::new(rect.max.x - m, rect.min.y + m), Pos2::new(rect.max.x - m - arm, rect.min.y + m)],
        cs,
    );
    painter.line_segment(
        [Pos2::new(rect.max.x - m, rect.min.y + m), Pos2::new(rect.max.x - m, rect.min.y + m + arm)],
        cs,
    );
    painter.line_segment(
        [Pos2::new(rect.min.x + m, rect.max.y - m), Pos2::new(rect.min.x + m + arm, rect.max.y - m)],
        cs,
    );
    painter.line_segment(
        [Pos2::new(rect.min.x + m, rect.max.y - m), Pos2::new(rect.min.x + m, rect.max.y - m - arm)],
        cs,
    );
    painter.line_segment(
        [Pos2::new(rect.max.x - m, rect.max.y - m), Pos2::new(rect.max.x - m - arm, rect.max.y - m)],
        cs,
    );
    painter.line_segment(
        [Pos2::new(rect.max.x - m, rect.max.y - m), Pos2::new(rect.max.x - m, rect.max.y - m - arm)],
        cs,
    );
}

fn draw_cutout_labels(
    painter: &egui::Painter,
    inner_box: Rect,
    top_label: &str,
    bot_label: &str,
    p: &Palette,
) {
    let top_text = format!(" [ {} ] ", top_label.to_uppercase());
    let top_center = Pos2::new(inner_box.center().x, inner_box.min.y);
    let top_galley = painter.layout_no_wrap(top_text.clone(), FontId::monospace(10.0), p.ink);
    painter.rect_filled(
        Rect::from_center_size(top_center, Vec2::new(top_galley.size().x + 6.0, 14.0)),
        Rounding::ZERO,
        p.well,
    );
    painter.text(
        top_center,
        Align2::CENTER_CENTER,
        top_text,
        FontId::monospace(10.0),
        p.ink,
    );

    let bot_text = format!(" [ {} ] ", bot_label.to_uppercase());
    let bot_center = Pos2::new(inner_box.center().x, inner_box.max.y);
    let bot_galley = painter.layout_no_wrap(bot_text.clone(), FontId::monospace(9.5), p.ink_mid);
    painter.rect_filled(
        Rect::from_center_size(bot_center, Vec2::new(bot_galley.size().x + 6.0, 14.0)),
        Rounding::ZERO,
        p.well,
    );
    painter.text(
        bot_center,
        Align2::CENTER_CENTER,
        bot_text,
        FontId::monospace(9.5),
        p.ink_mid,
    );
}

// ===========================================================================
// 01 ORBIT — Polar Radial Port Scope
// ===========================================================================

struct OrbitNode<'a> {
    socket: &'a SocketEntry,
    pos: Pos2,
    ring: u8, // 0 = privileged <1024, 1 = app/dev >=1024, 2 = remote peer
    label: String,
    is_watched: bool,
}

#[allow(clippy::too_many_arguments)]
fn draw_mode_orbit(
    painter: &egui::Painter,
    area: Rect,
    sockets: &[&SocketEntry],
    watched_ports: &HashSet<u16>,
    selected_socket_id: Option<&str>,
    masked: bool,
    pulse_phase: f32,
    hover_pos: Option<Pos2>,
    clicked_pos: Option<Pos2>,
    p: &Palette,
) -> StageInteraction {
    let center = area.center();
    let max_r = (area.width().min(area.height()) * 0.45).max(80.0);
    let r_sys = max_r * 0.36;
    let r_app = max_r * 0.67;
    let r_peer = max_r * 0.96;

    // Crosshairs & degree registration ticks
    let axis_stroke = Stroke::new(1.0_f32, with_alpha(p.hairline, 180));
    painter.line_segment(
        [Pos2::new(center.x - r_peer - 12.0, center.y), Pos2::new(center.x + r_peer + 12.0, center.y)],
        axis_stroke,
    );
    painter.line_segment(
        [Pos2::new(center.x, center.y - r_peer - 10.0), Pos2::new(center.x, center.y + r_peer + 10.0)],
        axis_stroke,
    );
    for deg in (0..360).step_by(15) {
        let ang = (deg as f32).to_radians();
        let tick_len = if deg % 90 == 0 { 7.0 } else if deg % 45 == 0 { 5.0 } else { 3.0 };
        let p0 = Pos2::new(center.x + ang.cos() * r_peer, center.y + ang.sin() * r_peer);
        let p1 = Pos2::new(
            center.x + ang.cos() * (r_peer + tick_len),
            center.y + ang.sin() * (r_peer + tick_len),
        );
        painter.line_segment([p0, p1], Stroke::new(1.0_f32, p.hairline));
    }

    // Concentric architectural orbit rings
    painter.circle_stroke(center, r_sys, Stroke::new(1.0_f32, p.hairline));
    painter.circle_stroke(center, r_app, Stroke::new(1.0_f32, p.hairline));
    painter.circle_stroke(center, r_peer, Stroke::new(1.0_f32, p.rule_strong));

    // Minimal orbit labels on the north-west diagonal
    for (r, tag) in [(r_sys, "SYS <1024"), (r_app, "APP"), (r_peer, "PEER")] {
        let lp = Pos2::new(center.x + 5.0, center.y - r + 8.0);
        painter.text(lp, Align2::LEFT_CENTER, tag, FontId::monospace(8.5), p.ink_dim);
    }

    // Partition sockets into the 3 orbits cleanly (deduplicating listening ports by port number)
    let mut sys_list: Vec<&SocketEntry> = Vec::new();
    let mut app_list: Vec<&SocketEntry> = Vec::new();
    let mut peer_list: Vec<&SocketEntry> = Vec::new();
    let mut seen_sys_ports: HashSet<u16> = HashSet::new();
    let mut seen_app_ports: HashSet<u16> = HashSet::new();
    let mut seen_peers: HashSet<(String, u16)> = HashSet::new();

    // Ensure selected socket is always included first in its orbit
    for &s in sockets {
        if selected_socket_id == Some(s.id.as_str()) {
            if s.is_listening() {
                if s.local_port < 1024 {
                    if seen_sys_ports.insert(s.local_port) {
                        sys_list.push(s);
                    }
                } else if seen_app_ports.insert(s.local_port) {
                    app_list.push(s);
                }
            } else {
                let key = (s.remote_addr.clone(), s.remote_port);
                if seen_peers.insert(key) {
                    peer_list.push(s);
                }
            }
        }
    }

    // Prioritize watched listening ports next
    for &s in sockets {
        if s.is_listening() && watched_ports.contains(&s.local_port) {
            if s.local_port < 1024 {
                if sys_list.len() < 14 && seen_sys_ports.insert(s.local_port) {
                    sys_list.push(s);
                }
            } else if app_list.len() < 22 && seen_app_ports.insert(s.local_port) {
                app_list.push(s);
            }
        }
    }

    // Fill remaining listening & peer slots
    for &s in sockets {
        if s.is_listening() {
            if s.local_port < 1024 {
                if sys_list.len() < 14 && seen_sys_ports.insert(s.local_port) {
                    sys_list.push(s);
                }
            } else if app_list.len() < 22 && seen_app_ports.insert(s.local_port) {
                app_list.push(s);
            }
        } else if s.remote_addr != "*" && s.remote_port > 0 {
            let key = (s.remote_addr.clone(), s.remote_port);
            if peer_list.len() < 20 && seen_peers.insert(key) {
                peer_list.push(s);
            }
        }
    }

    sys_list.sort_by_key(|s| s.local_port);
    app_list.sort_by_key(|s| s.local_port);
    peer_list.sort_by(|a, b| a.remote_port.cmp(&b.remote_port).then_with(|| a.local_port.cmp(&b.local_port)));

    let mut nodes: Vec<OrbitNode<'_>> = Vec::new();
    let mut local_port_pos: HashMap<u16, Pos2> = HashMap::new();

    for (i, s) in sys_list.iter().enumerate() {
        let ang = -FRAC_PI_2 + (i as f32 / sys_list.len().max(1) as f32) * TAU;
        let pos = Pos2::new(center.x + ang.cos() * r_sys, center.y + ang.sin() * r_sys);
        local_port_pos.insert(s.local_port, pos);
        nodes.push(OrbitNode {
            socket: s,
            pos,
            ring: 0,
            label: format!(":{}", s.local_port),
            is_watched: watched_ports.contains(&s.local_port),
        });
    }

    for (i, s) in app_list.iter().enumerate() {
        let ang = -FRAC_PI_2 + 0.17 + (i as f32 / app_list.len().max(1) as f32) * TAU;
        let pos = Pos2::new(center.x + ang.cos() * r_app, center.y + ang.sin() * r_app);
        local_port_pos.insert(s.local_port, pos);
        nodes.push(OrbitNode {
            socket: s,
            pos,
            ring: 1,
            label: format!(":{}", s.local_port),
            is_watched: watched_ports.contains(&s.local_port),
        });
    }

    for (i, s) in peer_list.iter().enumerate() {
        let ang = -FRAC_PI_2 + 0.09 + (i as f32 / peer_list.len().max(1) as f32) * TAU;
        let pos = Pos2::new(center.x + ang.cos() * r_peer, center.y + ang.sin() * r_peer);
        let addr_short = mask_addr(&s.remote_addr, masked);
        let short_lbl = if addr_short.len() > 14 {
            format!("…{}", &addr_short[addr_short.len().saturating_sub(11)..])
        } else {
            addr_short
        };
        nodes.push(OrbitNode {
            socket: s,
            pos,
            ring: 2,
            label: format!("{}:{}", short_lbl, s.remote_port),
            is_watched: watched_ports.contains(&s.local_port),
        });
    }

    // Hit-test hover & click
    let hit_radius = 15.0_f32;
    let hovered_idx = hover_pos.and_then(|hp| {
        nodes
            .iter()
            .enumerate()
            .filter_map(|(idx, n)| {
                let d = hp.distance(n.pos);
                if d <= hit_radius {
                    Some((idx, d))
                } else {
                    None
                }
            })
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(idx, _)| idx)
    });

    let clicked_socket_id = clicked_pos.and_then(|cp| {
        nodes
            .iter()
            .filter_map(|n| {
                let d = cp.distance(n.pos);
                if d <= hit_radius {
                    Some((n.socket.id.clone(), d))
                } else {
                    None
                }
            })
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(id, _)| id)
    });

    let focus_pid = hovered_idx.map(|i| nodes[i].socket.pid);

    // Draw connection hairlines + animated pulse dots along active connections
    for (idx, n) in nodes.iter().enumerate() {
        let is_hovered = hovered_idx == Some(idx);
        let is_selected = selected_socket_id == Some(n.socket.id.as_str());
        let same_pid = focus_pid == Some(n.socket.pid);
        let origin = if n.ring == 2 {
            local_port_pos.get(&n.socket.local_port).copied().unwrap_or(center)
        } else {
            center
        };

        let (stroke_w, col) = if is_hovered || is_selected {
            (1.6_f32, p.ink)
        } else if same_pid {
            (1.2_f32, p.ink_mid)
        } else if hovered_idx.is_some() {
            (0.8_f32, with_alpha(p.hairline, 110))
        } else if n.ring == 2 && n.socket.is_established() {
            (1.0_f32, p.rule_strong)
        } else {
            (0.9_f32, with_alpha(p.rule_strong, 150))
        };

        painter.line_segment([origin, n.pos], Stroke::new(stroke_w, col));

        // Subtle animated pulse dot traveling along active ESTABLISHED routes
        if n.ring == 2 && n.socket.is_established() {
            let phase = (pulse_phase * 0.42 + idx as f32 * 0.23).fract();
            let dot_pos = Pos2::new(
                origin.x + (n.pos.x - origin.x) * phase,
                origin.y + (n.pos.y - origin.y) * phase,
            );
            let dot_col = if is_hovered || is_selected {
                p.ink
            } else if hovered_idx.is_some() {
                with_alpha(p.ink_dim, 120)
            } else {
                p.ink
            };
            painter.circle_filled(dot_pos, if is_hovered { 2.6 } else { 1.9 }, dot_col);
        }
    }

    // Draw central HOST monolith
    let host_r = 24.0_f32;
    let host_rect = Rect::from_center_size(center, Vec2::splat(host_r * 2.0));
    painter.rect(
        host_rect,
        Rounding::same(2.0),
        p.surface,
        Stroke::new(1.3_f32, p.ink),
    );
    painter.rect_stroke(
        host_rect.expand(4.0),
        Rounding::same(2.0),
        Stroke::new(1.0_f32, p.hairline),
    );
    painter.text(
        Pos2::new(center.x, center.y - 6.0),
        Align2::CENTER_CENTER,
        "HOST",
        FontId::monospace(9.5),
        p.ink,
    );
    painter.text(
        Pos2::new(center.x, center.y + 7.0),
        Align2::CENTER_CENTER,
        format!("{:02}", sockets.len()),
        FontId::monospace(9.0),
        p.ink_mid,
    );

    // Draw nodes
    for (idx, n) in nodes.iter().enumerate() {
        let is_hovered = hovered_idx == Some(idx);
        let is_selected = selected_socket_id == Some(n.socket.id.as_str());
        let same_pid = focus_pid == Some(n.socket.pid);
        let dimmed = hovered_idx.is_some() && !is_hovered && !same_pid && !is_selected;

        // Breathing pulse ring for newly detected ports
        if n.socket.is_new {
            let breath = 0.5 + 0.5 * (pulse_phase * 3.2).sin();
            painter.circle_stroke(
                n.pos,
                7.0 + breath * 5.0,
                Stroke::new(1.0_f32, with_alpha(p.ink, (180.0 * (1.0 - breath * 0.5)) as u8)),
            );
        }

        let r = if is_hovered || is_selected {
            5.5
        } else if n.is_watched {
            4.8
        } else if n.ring == 2 {
            3.5
        } else {
            4.0
        };

        if is_hovered || is_selected {
            painter.rect_stroke(
                Rect::from_center_size(n.pos, Vec2::splat(18.0)),
                Rounding::ZERO,
                Stroke::new(1.0_f32, p.ink),
            );
            painter.circle_filled(n.pos, r, p.invert_bg);
            painter.circle_filled(n.pos, 2.0, p.invert_fg);
        } else if n.ring == 2 {
            let c = if dimmed { p.hairline } else if n.socket.is_established() { p.ink } else { p.ink_mid };
            painter.circle_filled(n.pos, r, p.well);
            painter.circle_stroke(n.pos, r, Stroke::new(1.2_f32, c));
        } else {
            let fill = if dimmed {
                p.hairline
            } else if n.is_watched {
                p.ink
            } else if n.ring == 0 {
                p.ink
            } else {
                p.ink_mid
            };
            painter.rect_filled(
                Rect::from_center_size(n.pos, Vec2::splat(r * 1.9)),
                Rounding::ZERO,
                fill,
            );
        }

        // Draw crisp micro-label outward from center
        let dir = (n.pos - center).normalized();
        let show_label = is_hovered || is_selected || n.is_watched || n.ring < 2 || nodes.len() <= 24;
        if show_label && !dimmed {
            let offset = if n.ring == 2 { 11.0 } else { 10.0 };
            let lp = n.pos + dir * offset;
            let align = if dir.x.abs() < 0.25 {
                if dir.y < 0.0 { Align2::CENTER_BOTTOM } else { Align2::CENTER_TOP }
            } else if dir.x >= 0.0 {
                Align2::LEFT_CENTER
            } else {
                Align2::RIGHT_CENTER
            };
            let lbl_col = if is_hovered || is_selected {
                p.ink
            } else if n.is_watched {
                p.ink
            } else {
                p.ink_mid
            };
            painter.text(lp, align, &n.label, FontId::monospace(8.5), lbl_col);
        }
    }

    // Hover callout badge in top-left of content area
    let mut hovered_telemetry = None;
    if let Some(idx) = hovered_idx {
        let s = nodes[idx].socket;
        let svc = if s.service != "—" { format!(" ({})", s.service) } else { String::new() };
        let info = if s.is_listening() {
            format!(
                "{} :{}{svc}  ·  {} [PID {}]",
                s.proto.label(),
                s.local_port,
                s.process_name,
                s.pid
            )
        } else {
            format!(
                "{} :{} → {}  ·  {} [PID {}]",
                s.proto.label(),
                s.local_port,
                s.remote_endpoint(masked),
                s.process_name,
                s.pid
            )
        };
        draw_hover_tag(painter, Pos2::new(area.min.x + 4.0, area.min.y + 4.0), &info, p);
        hovered_telemetry = Some(info);
    }

    // Bottom-left legend
    painter.text(
        Pos2::new(area.min.x + 2.0, area.max.y - 4.0),
        Align2::LEFT_BOTTOM,
        format!(
            "SYS {:02}  ·  APP {:02}  ·  PEERS {:02}  ·  CLICK NODE TO INSPECT",
            sys_list.len(),
            app_list.len(),
            peer_list.len()
        ),
        FontId::monospace(8.5),
        p.ink_dim,
    );

    StageInteraction {
        hovered_telemetry,
        clicked_socket_id,
    }
}

// ===========================================================================
// 02 CIRCUIT — Process-to-Port Octilinear Bus
// ===========================================================================

#[allow(clippy::too_many_arguments)]
fn draw_mode_circuit(
    painter: &egui::Painter,
    area: Rect,
    sockets: &[&SocketEntry],
    selected_socket_id: Option<&str>,
    masked: bool,
    pulse_phase: f32,
    hover_pos: Option<Pos2>,
    clicked_pos: Option<Pos2>,
    p: &Palette,
) -> StageInteraction {
    let header_y = area.min.y + 8.0;
    let body = Rect::from_min_max(Pos2::new(area.min.x, area.min.y + 22.0), area.max);

    let x_proc_l = body.min.x + 4.0;
    let proc_w = (body.width() * 0.27).clamp(112.0, 175.0);
    let x_proc_r = x_proc_l + proc_w;

    let port_w = (body.width() * 0.21).clamp(88.0, 130.0);
    let x_port_l = body.center().x - port_w * 0.5;
    let x_port_r = x_port_l + port_w;

    let peer_w = (body.width() * 0.26).clamp(108.0, 170.0);
    let x_peer_r = body.max.x - 4.0;
    let x_peer_l = x_peer_r - peer_w;

    // Column headers
    painter.text(Pos2::new(x_proc_l, header_y), Align2::LEFT_CENTER, "01 PROCESS", FontId::monospace(8.5), p.ink_dim);
    painter.text(Pos2::new(x_port_l, header_y), Align2::LEFT_CENTER, "02 LOCAL PORT", FontId::monospace(8.5), p.ink_dim);
    painter.text(Pos2::new(x_peer_l, header_y), Align2::LEFT_CENTER, "03 ENDPOINT", FontId::monospace(8.5), p.ink_dim);
    painter.line_segment(
        [Pos2::new(body.min.x, header_y + 9.0), Pos2::new(body.max.x, header_y + 9.0)],
        Stroke::new(1.0_f32, p.hairline),
    );

    // Group sockets by PID to build Left Rail (max 9 processes)
    let mut pid_groups: HashMap<u32, Vec<&SocketEntry>> = HashMap::new();
    for &s in sockets {
        pid_groups.entry(s.pid).or_default().push(s);
    }

    let selected_pid = selected_socket_id.and_then(|sid| {
        sockets.iter().find(|s| s.id == sid).map(|s| s.pid)
    });

    let mut proc_list: Vec<(u32, Vec<&SocketEntry>)> = pid_groups.into_iter().collect();
    proc_list.sort_by(|a, b| {
        let a_sel = selected_pid == Some(a.0);
        let b_sel = selected_pid == Some(b.0);
        b_sel
            .cmp(&a_sel)
            .then_with(|| b.1.len().cmp(&a.1.len()))
            .then_with(|| a.0.cmp(&b.0))
    });
    proc_list.truncate(9);

    let included_pids: HashSet<u32> = proc_list.iter().map(|(pid, _)| *pid).collect();

    // Collect Port nodes (up to 14) belonging to visible processes
    let mut port_nodes: Vec<&SocketEntry> = Vec::new();
    let mut seen_port_keys: HashSet<(u32, u16)> = HashSet::new();

    // Selected socket first
    if let Some(sid) = selected_socket_id {
        if let Some(&s) = sockets.iter().find(|s| s.id == sid) {
            if seen_port_keys.insert((s.pid, s.local_port)) {
                port_nodes.push(s);
            }
        }
    }
    // Listening sockets of visible PIDs next
    for &s in sockets {
        if included_pids.contains(&s.pid) && s.is_listening() && port_nodes.len() < 14 {
            if seen_port_keys.insert((s.pid, s.local_port)) {
                port_nodes.push(s);
            }
        }
    }
    // Active sockets of visible PIDs
    for &s in sockets {
        if included_pids.contains(&s.pid) && port_nodes.len() < 14 {
            if seen_port_keys.insert((s.pid, s.local_port)) {
                port_nodes.push(s);
            }
        }
    }
    port_nodes.sort_by_key(|s| (s.local_port, s.pid));

    // Collect Right Rail endpoint nodes (up to 12)
    let mut peer_nodes: Vec<&SocketEntry> = Vec::new();
    for &s in &port_nodes {
        if peer_nodes.len() < 12 {
            peer_nodes.push(s);
        }
    }
    // Also add extra ESTABLISHED sockets from visible PIDs if room
    for &s in sockets {
        if included_pids.contains(&s.pid)
            && s.is_established()
            && peer_nodes.len() < 12
            && !peer_nodes.iter().any(|x| x.id == s.id)
        {
            peer_nodes.push(s);
        }
    }

    // Compute rectangles
    let top_y = body.min.y + 4.0;
    let avail_h = (body.height() - 10.0).max(80.0);

    let mut proc_rects: Vec<(u32, Rect, &SocketEntry, usize)> = Vec::new();
    let n_procs = proc_list.len().max(1);
    let proc_step = avail_h / n_procs as f32;
    let proc_h = (proc_step - 7.0).clamp(20.0, 34.0);
    for (i, (pid, list)) in proc_list.iter().enumerate() {
        let cy = top_y + proc_step * (i as f32 + 0.5);
        let r = Rect::from_min_size(Pos2::new(x_proc_l, cy - proc_h * 0.5), Vec2::new(proc_w, proc_h));
        proc_rects.push((*pid, r, list[0], list.len()));
    }

    let mut port_rects: Vec<(&SocketEntry, Rect)> = Vec::new();
    let n_ports = port_nodes.len().max(1);
    let port_step = avail_h / n_ports as f32;
    let port_h = (port_step - 5.0).clamp(16.0, 24.0);
    for (i, &s) in port_nodes.iter().enumerate() {
        let cy = top_y + port_step * (i as f32 + 0.5);
        let r = Rect::from_min_size(Pos2::new(x_port_l, cy - port_h * 0.5), Vec2::new(port_w, port_h));
        port_rects.push((s, r));
    }

    let mut peer_rects: Vec<(&SocketEntry, Rect)> = Vec::new();
    let n_peers = peer_nodes.len().max(1);
    let peer_step = avail_h / n_peers as f32;
    let peer_h = (peer_step - 5.0).clamp(16.0, 24.0);
    for (i, &s) in peer_nodes.iter().enumerate() {
        let cy = top_y + peer_step * (i as f32 + 0.5);
        let r = Rect::from_min_size(Pos2::new(x_peer_l, cy - peer_h * 0.5), Vec2::new(peer_w, peer_h));
        peer_rects.push((s, r));
    }

    // Hit detection
    let hovered_proc_pid = hover_pos.and_then(|hp| {
        proc_rects.iter().find(|(_, r, _, _)| r.contains(hp)).map(|(pid, _, _, _)| *pid)
    });
    let hovered_port = hover_pos.and_then(|hp| {
        port_rects.iter().find(|(_, r)| r.contains(hp)).map(|(s, _)| *s)
    });
    let hovered_peer = hover_pos.and_then(|hp| {
        peer_rects.iter().find(|(_, r)| r.contains(hp)).map(|(s, _)| *s)
    });

    let active_focus_pid = hovered_proc_pid
        .or_else(|| hovered_port.map(|s| s.pid))
        .or_else(|| hovered_peer.map(|s| s.pid));
    let active_focus_sid = hovered_port
        .map(|s| s.id.as_str())
        .or_else(|| hovered_peer.map(|s| s.id.as_str()));

    let mut clicked_socket_id = None;
    if let Some(cp) = clicked_pos {
        if let Some((s, _)) = port_rects.iter().find(|(_, r)| r.contains(cp)) {
            clicked_socket_id = Some(s.id.clone());
        } else if let Some((s, _)) = peer_rects.iter().find(|(_, r)| r.contains(cp)) {
            clicked_socket_id = Some(s.id.clone());
        } else if let Some((_, _, primary, _)) = proc_rects.iter().find(|(_, r, _, _)| r.contains(cp)) {
            clicked_socket_id = Some(primary.id.clone());
        }
    }

    // Lookup map for PID right pin Y
    let proc_pin_map: HashMap<u32, Pos2> = proc_rects
        .iter()
        .map(|(pid, r, _, _)| (*pid, Pos2::new(x_proc_r, r.center().y)))
        .collect();
    let port_pin_map: HashMap<(u32, u16), Pos2> = port_rects
        .iter()
        .map(|(s, r)| ((s.pid, s.local_port), Pos2::new(x_port_r, r.center().y)))
        .collect();

    // 1. Draw octilinear 45°/90° bus lines: PROC -> PORT
    let bus_gap_l = (x_port_l - x_proc_r).max(16.0);
    for (idx, (s, r)) in port_rects.iter().enumerate() {
        let Some(&start) = proc_pin_map.get(&s.pid) else {
            continue;
        };
        let end = Pos2::new(x_port_l, r.center().y);
        let highlighted = active_focus_sid == Some(s.id.as_str())
            || (hovered_proc_pid.is_some() && active_focus_pid == Some(s.pid))
            || (active_focus_pid.is_none() && selected_socket_id == Some(s.id.as_str()));
        let dimmed = active_focus_pid.is_some() && !highlighted;

        let lane_frac = 0.22 + ((idx % 7) as f32 / 7.0) * 0.56;
        let turn_x = x_proc_r + bus_gap_l * lane_frac;
        let stroke = if highlighted {
            Stroke::new(1.7_f32, p.ink)
        } else if dimmed {
            Stroke::new(0.8_f32, with_alpha(p.hairline, 100))
        } else {
            Stroke::new(1.0_f32, p.rule_strong)
        };
        draw_octilinear_bus(painter, start, end, turn_x, stroke);
        // Via pad at junction
        painter.circle_filled(end, 2.0, if dimmed { p.hairline } else { p.ink });
    }

    // 2. Draw octilinear 45°/90° bus lines: PORT -> PEER
    let bus_gap_r = (x_peer_l - x_port_r).max(16.0);
    for (idx, (s, r)) in peer_rects.iter().enumerate() {
        let Some(&start) = port_pin_map.get(&(s.pid, s.local_port)) else {
            continue;
        };
        let end = Pos2::new(x_peer_l, r.center().y);
        let highlighted = active_focus_sid == Some(s.id.as_str())
            || (hovered_proc_pid.is_some() && active_focus_pid == Some(s.pid))
            || (active_focus_pid.is_none() && selected_socket_id == Some(s.id.as_str()));
        let dimmed = active_focus_pid.is_some() && !highlighted;

        let lane_frac = 0.22 + ((idx % 6) as f32 / 6.0) * 0.56;
        let turn_x = x_port_r + bus_gap_r * lane_frac;
        let stroke = if highlighted {
            Stroke::new(1.7_f32, p.ink)
        } else if dimmed {
            Stroke::new(0.8_f32, with_alpha(p.hairline, 100))
        } else if s.is_established() {
            Stroke::new(1.1_f32, p.ink_mid)
        } else {
            Stroke::new(0.9_f32, p.hairline)
        };
        draw_octilinear_bus(painter, start, end, turn_x, stroke);

        // Pulse tick on ESTABLISHED bus lines
        if s.is_established() && !dimmed {
            let t = (pulse_phase * 0.55 + idx as f32 * 0.19).fract();
            let px = start.x + (end.x - start.x) * t;
            let py = if px < turn_x { start.y } else { end.y };
            painter.rect_filled(Rect::from_center_size(Pos2::new(px, py), Vec2::splat(3.0)), Rounding::ZERO, p.ink);
        }
    }

    // 3. Draw Left Rail Process IC blocks
    for (pid, r, primary, count) in &proc_rects {
        let is_focus = active_focus_pid == Some(*pid);
        let is_sel = selected_pid == Some(*pid) && active_focus_pid.is_none();
        let dimmed = active_focus_pid.is_some() && !is_focus;

        let (fill, border, fg, sub_fg) = if is_focus || is_sel {
            (p.invert_bg, p.invert_bg, p.invert_fg, with_alpha(p.invert_fg, 190))
        } else if dimmed {
            (p.well, p.hairline, p.ink_dim, p.ink_dim)
        } else {
            (p.surface, p.rule_strong, p.ink, p.ink_dim)
        };
        painter.rect(*r, Rounding::same(1.5), fill, Stroke::new(1.0_f32, border));
        // IC notch on left edge
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(r.min.x, r.center().y - 3.0), Vec2::new(2.5, 6.0)),
            Rounding::ZERO,
            if is_focus || is_sel { p.invert_fg } else { p.rule_strong },
        );

        let name = truncate_str(&primary.process_name, 14);
        painter.text(
            Pos2::new(r.min.x + 8.0, r.center().y - 4.5),
            Align2::LEFT_CENTER,
            name,
            FontId::monospace(9.5),
            fg,
        );
        painter.text(
            Pos2::new(r.min.x + 8.0, r.center().y + 6.0),
            Align2::LEFT_CENTER,
            format!("PID {} · ×{:02}", pid, count),
            FontId::monospace(8.0),
            sub_fg,
        );
    }

    // 4. Draw Center Port Terminal Pads
    for (s, r) in &port_rects {
        let is_focus = active_focus_sid == Some(s.id.as_str())
            || (hovered_proc_pid.is_some() && active_focus_pid == Some(s.pid));
        let is_sel = selected_socket_id == Some(s.id.as_str());
        let dimmed = active_focus_pid.is_some() && !is_focus;

        let (fill, border, fg) = if is_focus || is_sel {
            (p.invert_bg, p.invert_bg, p.invert_fg)
        } else if dimmed {
            (p.well, p.hairline, p.ink_dim)
        } else {
            (p.surface, p.hairline, p.ink)
        };
        painter.rect(*r, Rounding::same(1.5), fill, Stroke::new(1.0_f32, border));
        let svc = if s.service != "—" { s.service.as_str() } else { s.proto.label() };
        painter.text(
            Pos2::new(r.min.x + 6.0, r.center().y),
            Align2::LEFT_CENTER,
            format!(":{}", s.local_port),
            FontId::monospace(9.5),
            fg,
        );
        painter.text(
            Pos2::new(r.max.x - 6.0, r.center().y),
            Align2::RIGHT_CENTER,
            truncate_str(svc, 8),
            FontId::monospace(8.0),
            if is_focus || is_sel { with_alpha(p.invert_fg, 190) } else { p.ink_dim },
        );
    }

    // 5. Draw Right Rail Endpoint Blocks
    for (s, r) in &peer_rects {
        let is_focus = active_focus_sid == Some(s.id.as_str())
            || (hovered_proc_pid.is_some() && active_focus_pid == Some(s.pid));
        let is_sel = selected_socket_id == Some(s.id.as_str());
        let dimmed = active_focus_pid.is_some() && !is_focus;

        let (fill, border, fg) = if is_focus || is_sel {
            (p.invert_bg, p.invert_bg, p.invert_fg)
        } else if dimmed {
            (p.well, p.hairline, p.ink_dim)
        } else {
            (p.surface, p.hairline, p.ink_mid)
        };
        painter.rect(*r, Rounding::same(1.5), fill, Stroke::new(1.0_f32, border));
        let text = if s.is_listening() {
            format!("{} {}", s.proto.label(), s.state)
        } else {
            truncate_str(&s.remote_endpoint(masked), 18)
        };
        painter.text(
            Pos2::new(r.min.x + 6.0, r.center().y),
            Align2::LEFT_CENTER,
            text,
            FontId::monospace(8.5),
            fg,
        );
    }

    let hovered_telemetry = if let Some(pid) = hovered_proc_pid {
        proc_rects.iter().find(|(p_id, _, _, _)| *p_id == pid).map(|(_, _, primary, cnt)| {
            format!(
                "PROCESS {} [PID {}]  ·  {} SOCKETS  ·  {:.1} MB",
                primary.process_name, pid, cnt, primary.memory_mb
            )
        })
    } else if let Some(s) = hovered_port.or(hovered_peer) {
        Some(format!(
            "{} :{} → {}  ·  {} [PID {}]",
            s.proto.label(),
            s.local_port,
            s.remote_endpoint(masked),
            s.process_name,
            s.pid
        ))
    } else {
        None
    };

    StageInteraction {
        hovered_telemetry,
        clicked_socket_id,
    }
}

/// Draws a clean 45°/90° octilinear PCB bus trace between two horizontally separated points.
fn draw_octilinear_bus(
    painter: &egui::Painter,
    start: Pos2,
    end: Pos2,
    turn_x: f32,
    stroke: Stroke,
) {
    let dy = end.y - start.y;
    if dy.abs() < 2.0 {
        painter.line_segment([start, end], stroke);
        return;
    }
    let max_chamfer = ((turn_x - start.x).min(end.x - turn_x)).max(0.0).min(14.0);
    let c = dy.abs().min(max_chamfer * 2.0) * 0.5;
    let sgn = dy.signum();

    let p1 = Pos2::new(turn_x - c, start.y);
    let p2 = Pos2::new(turn_x, start.y + sgn * c);
    let p3 = Pos2::new(turn_x, end.y - sgn * c);
    let p4 = Pos2::new(turn_x + c, end.y);

    painter.add(Shape::line(vec![start, p1, p2, p3, p4, end], stroke));
}

// ===========================================================================
// 03 TIMELINE — Multi-Channel Live Oscilloscope / Ridge
// ===========================================================================

fn draw_mode_timeline(
    painter: &egui::Painter,
    area: Rect,
    snapshot: &ScanSnapshot,
    history: &[TelemetrySample],
    hover_pos: Option<Pos2>,
    p: &Palette,
) -> StageInteraction {
    let channels: [(&str, Vec<f64>, String, bool); 4] = [
        (
            "CH01 · LISTEN",
            history.iter().map(|h| h.listening_count as f64).collect(),
            format!("{:02}", snapshot.listening_count),
            false,
        ),
        (
            "CH02 · ACTIVE",
            history.iter().map(|h| h.active_count as f64).collect(),
            format!("{:02}", snapshot.active_count),
            false,
        ),
        (
            "CH03 · RX RATE",
            history.iter().map(|h| h.rx_kbs).collect(),
            format_rate(snapshot.rx_kbs),
            true,
        ),
        (
            "CH04 · TX RATE",
            history.iter().map(|h| h.tx_kbs).collect(),
            format_rate(snapshot.tx_kbs),
            true,
        ),
    ];

    let footer_h = 18.0_f32;
    let header_h = 18.0_f32;
    let plot_area = Rect::from_min_max(
        Pos2::new(area.min.x, area.min.y + header_h),
        Pos2::new(area.max.x, area.max.y - footer_h),
    );
    let ch_gap = 10.0_f32;
    let ch_h = ((plot_area.height() - ch_gap * 3.0) / 4.0).max(32.0);
    let left_pad = 104.0_f32;
    let wave_x0 = plot_area.min.x + left_pad;
    let wave_x1 = plot_area.max.x - 4.0;
    let wave_w = (wave_x1 - wave_x0).max(40.0);

    // Subtle vertical time-division rules across all 4 channels
    let n_samples = history.len();
    for div in 0..=4 {
        let x = wave_x0 + wave_w * (div as f32 / 4.0);
        painter.line_segment(
            [Pos2::new(x, plot_area.min.y), Pos2::new(x, plot_area.max.y)],
            Stroke::new(1.0_f32, with_alpha(p.hairline, 140)),
        );
        let tick_lbl = match div {
            0 => "-60",
            1 => "-45",
            2 => "-30",
            3 => "-15",
            _ => "NOW",
        };
        painter.text(
            Pos2::new(x, area.max.y - 4.0),
            if div == 4 { Align2::RIGHT_BOTTOM } else if div == 0 { Align2::LEFT_BOTTOM } else { Align2::CENTER_BOTTOM },
            tick_lbl,
            FontId::monospace(8.5),
            p.ink_dim,
        );
    }

    // Determine hovered sample index for vertical scrubber
    let scrub_idx: Option<usize> = hover_pos.and_then(|hp| {
        if n_samples == 0 || !plot_area.contains(hp) || hp.x < wave_x0 {
            return None;
        }
        let t = ((hp.x - wave_x0) / wave_w).clamp(0.0, 1.0);
        let max_slots = 59.0_f32;
        let slot = (t * max_slots).round() as usize;
        let offset = 60usize.saturating_sub(n_samples);
        if slot >= offset {
            Some((slot - offset).min(n_samples - 1))
        } else {
            Some(0)
        }
    });

    // Draw each stacked channel
    for (ci, (label, values, cur_val, is_rate)) in channels.iter().enumerate() {
        let y0 = plot_area.min.y + ci as f32 * (ch_h + ch_gap);
        let y1 = y0 + ch_h;
        let base_y = y1 - 3.0;
        let top_y = y0 + 13.0;
        let span_y = (base_y - top_y).max(10.0);

        let max_v = values
            .iter()
            .copied()
            .fold(0.0_f64, f64::max)
            .max(if *is_rate { 4.0 } else { 4.0 });

        // Left channel metadata
        painter.text(
            Pos2::new(plot_area.min.x + 2.0, y0 + 8.0),
            Align2::LEFT_CENTER,
            *label,
            FontId::monospace(8.5),
            p.ink_dim,
        );
        let display_val = if let Some(si) = scrub_idx {
            let v = values.get(si).copied().unwrap_or(0.0);
            if *is_rate { format_rate(v) } else { format!("{:02}", v.round() as usize) }
        } else {
            cur_val.clone()
        };
        painter.text(
            Pos2::new(plot_area.min.x + 2.0, y0 + 23.0),
            Align2::LEFT_CENTER,
            display_val,
            FontId::monospace(11.5),
            p.ink,
        );

        // Baseline + peak rule
        painter.line_segment(
            [Pos2::new(wave_x0, base_y), Pos2::new(wave_x1, base_y)],
            Stroke::new(1.0_f32, p.rule_strong),
        );
        painter.line_segment(
            [Pos2::new(wave_x0, top_y), Pos2::new(wave_x1, top_y)],
            Stroke::new(1.0_f32, with_alpha(p.hairline, 120)),
        );
        let peak_lbl = if *is_rate {
            format!("MAX {}", format_rate(max_v))
        } else {
            format!("MAX {:.0}", max_v)
        };
        painter.text(
            Pos2::new(wave_x1, y0 + 6.0),
            Align2::RIGHT_CENTER,
            peak_lbl,
            FontId::monospace(8.0),
            p.ink_dim,
        );

        if values.is_empty() {
            continue;
        }

        // Right-aligned across 60 sample slots
        let offset = 60usize.saturating_sub(values.len());
        let mut pts: Vec<Pos2> = Vec::with_capacity(values.len());
        for (i, &v) in values.iter().enumerate() {
            let slot = offset + i;
            let x = wave_x0 + (slot as f32 / 59.0) * wave_w;
            let norm = (v / max_v).clamp(0.0, 1.0) as f32;
            let y = base_y - norm * span_y;
            pts.push(Pos2::new(x, y));
        }

        // Subtle monochrome ridge occlusion fill under the curve
        if pts.len() >= 2 {
            let fill_alpha = if ci % 2 == 0 { 26 } else { 16 };
            for pair in pts.windows(2) {
                let quad = vec![
                    pair[0],
                    pair[1],
                    Pos2::new(pair[1].x, base_y),
                    Pos2::new(pair[0].x, base_y),
                ];
                painter.add(Shape::convex_polygon(
                    quad,
                    with_alpha(p.ink, fill_alpha),
                    Stroke::NONE,
                ));
            }
            let stroke_col = if ci == 0 || ci == 2 { p.ink } else { p.ink_mid };
            painter.add(Shape::line(pts.clone(), Stroke::new(1.5_f32, stroke_col)));
        } else if let Some(&pt) = pts.first() {
            painter.circle_filled(pt, 2.5, p.ink);
        }

        // Scrubber dot on this channel
        if let Some(si) = scrub_idx {
            if let Some(&pt) = pts.get(si) {
                painter.circle_filled(pt, 4.0, p.invert_bg);
                painter.circle_filled(pt, 1.6, p.invert_fg);
            }
        }
    }

    // Vertical hover scrubber line + top timestamp header
    let mut hovered_telemetry = None;
    if let Some(si) = scrub_idx {
        if let Some(sample) = history.get(si) {
            let offset = 60usize.saturating_sub(history.len());
            let x = wave_x0 + ((offset + si) as f32 / 59.0) * wave_w;
            painter.line_segment(
                [Pos2::new(x, plot_area.min.y), Pos2::new(x, plot_area.max.y)],
                Stroke::new(1.0_f32, p.ink),
            );
            let info = format!(
                "{}  ·  LSN {:02}  ·  ACT {:02}  ·  RX {}  ·  TX {}",
                sample.timestamp.format("%H:%M:%S"),
                sample.listening_count,
                sample.active_count,
                format_rate(sample.rx_kbs),
                format_rate(sample.tx_kbs),
            );
            painter.text(
                Pos2::new(area.min.x + 2.0, area.min.y + 6.0),
                Align2::LEFT_CENTER,
                &info,
                FontId::monospace(9.0),
                p.ink,
            );
            hovered_telemetry = Some(info);
        }
    } else {
        painter.text(
            Pos2::new(area.min.x + 2.0, area.min.y + 6.0),
            Align2::LEFT_CENTER,
            format!("WINDOW {:02}/60 SAMPLES  ·  HOVER TO SCRUB", history.len()),
            FontId::monospace(8.5),
            p.ink_dim,
        );
    }

    StageInteraction {
        hovered_telemetry,
        clicked_socket_id: None,
    }
}

// ===========================================================================
// 04 CONSOLE — Interactive Pure Monochrome CUI Table (ZERO scanlines!)
// ===========================================================================

#[allow(clippy::too_many_arguments)]
fn draw_mode_console(
    painter: &egui::Painter,
    area: Rect,
    sockets: &[&SocketEntry],
    selected_socket_id: Option<&str>,
    masked: bool,
    pulse_phase: f32,
    hover_pos: Option<Pos2>,
    clicked_pos: Option<Pos2>,
    p: &Palette,
) -> StageInteraction {
    let mut y = area.min.y + 8.0;

    // Clean modern terminal command header
    painter.text(
        Pos2::new(area.min.x + 2.0, y),
        Align2::LEFT_CENTER,
        format!("$ portscope --live --count={} --sort=port", sockets.len()),
        FontId::monospace(9.5),
        p.ink_mid,
    );
    y += 16.0;

    // Column layout
    let x_proto = area.min.x + 4.0;
    let x_local = area.min.x + 54.0;
    let x_remote = area.min.x + area.width() * 0.36;
    let x_state = area.min.x + area.width() * 0.64;
    let x_pid = area.min.x + area.width() * 0.80;
    let x_proc = area.max.x - 4.0;

    painter.text(Pos2::new(x_proto, y), Align2::LEFT_CENTER, "PROTO", FontId::monospace(8.5), p.ink_dim);
    painter.text(Pos2::new(x_local, y), Align2::LEFT_CENTER, "LOCAL", FontId::monospace(8.5), p.ink_dim);
    painter.text(Pos2::new(x_remote, y), Align2::LEFT_CENTER, "REMOTE", FontId::monospace(8.5), p.ink_dim);
    painter.text(Pos2::new(x_state, y), Align2::LEFT_CENTER, "STATE", FontId::monospace(8.5), p.ink_dim);
    painter.text(Pos2::new(x_pid, y), Align2::LEFT_CENTER, "PID", FontId::monospace(8.5), p.ink_dim);
    painter.text(Pos2::new(x_proc, y), Align2::RIGHT_CENTER, "PROC", FontId::monospace(8.5), p.ink_dim);
    y += 9.0;

    painter.line_segment(
        [Pos2::new(area.min.x, y), Pos2::new(area.max.x, y)],
        Stroke::new(1.0_f32, p.rule_strong),
    );
    y += 5.0;

    let footer_reserve = 22.0_f32;
    let row_h = 18.0_f32;
    let max_rows = (((area.max.y - footer_reserve - y) / row_h).floor() as usize).max(1);

    // Ensure selected socket is inside the visible slice
    let sel_pos = selected_socket_id
        .and_then(|sid| sockets.iter().position(|s| s.id == sid))
        .unwrap_or(0);
    let start_idx = if sel_pos >= max_rows {
        sel_pos + 1 - max_rows
    } else {
        0
    };
    let end_idx = (start_idx + max_rows).min(sockets.len());
    let slice = &sockets[start_idx..end_idx];

    let mut hovered_telemetry = None;
    let mut clicked_socket_id = None;

    for (i, &s) in slice.iter().enumerate() {
        let row_y = y + i as f32 * row_h;
        let row_rect = Rect::from_min_size(Pos2::new(area.min.x, row_y), Vec2::new(area.width(), row_h));
        let is_selected = selected_socket_id == Some(s.id.as_str());
        let is_hovered = hover_pos.is_some_and(|hp| row_rect.contains(hp));

        if clicked_pos.is_some_and(|cp| row_rect.contains(cp)) {
            clicked_socket_id = Some(s.id.clone());
        }

        if is_selected {
            painter.rect_filled(row_rect, Rounding::ZERO, p.invert_bg);
        } else if is_hovered {
            painter.rect_filled(row_rect, Rounding::ZERO, p.hover);
        }

        let (fg_main, fg_sub) = if is_selected {
            (p.invert_fg, with_alpha(p.invert_fg, 195))
        } else if is_hovered {
            (p.ink, p.ink_mid)
        } else if s.is_listening() {
            (p.ink, p.ink_mid)
        } else {
            (p.ink_mid, p.ink_dim)
        };

        let cy = row_rect.center().y;
        painter.text(Pos2::new(x_proto, cy), Align2::LEFT_CENTER, s.proto.label(), FontId::monospace(9.0), fg_sub);
        painter.text(
            Pos2::new(x_local, cy),
            Align2::LEFT_CENTER,
            truncate_str(&s.local_endpoint(masked), 19),
            FontId::monospace(9.0),
            fg_main,
        );
        painter.text(
            Pos2::new(x_remote, cy),
            Align2::LEFT_CENTER,
            truncate_str(&s.remote_endpoint(masked), 18),
            FontId::monospace(9.0),
            fg_sub,
        );
        painter.text(
            Pos2::new(x_state, cy),
            Align2::LEFT_CENTER,
            truncate_str(&s.state, 10),
            FontId::monospace(8.5),
            fg_main,
        );
        painter.text(
            Pos2::new(x_pid, cy),
            Align2::LEFT_CENTER,
            format!("{}", s.pid),
            FontId::monospace(8.5),
            fg_sub,
        );
        painter.text(
            Pos2::new(x_proc, cy),
            Align2::RIGHT_CENTER,
            truncate_str(&s.process_name, 13),
            FontId::monospace(8.5),
            fg_main,
        );

        if is_hovered {
            hovered_telemetry = Some(format!(
                "ROW {:02}  ·  {} {} → {}  ·  {} [PID {}]",
                start_idx + i + 1,
                s.proto.label(),
                s.local_endpoint(masked),
                s.remote_endpoint(masked),
                s.process_name,
                s.pid
            ));
        }
    }

    // Bottom prompt with blinking solid block cursor (NO scanlines)
    let prompt_y = area.max.y - 6.0;
    let blink_on = (pulse_phase * 2.0) as u64 % 2 == 0;
    let cursor = if blink_on { "█" } else { " " };
    painter.text(
        Pos2::new(area.min.x + 2.0, prompt_y),
        Align2::LEFT_BOTTOM,
        format!(
            "SHOWING {:02}–{:02} OF {:02}  ·  READY {}",
            if sockets.is_empty() { 0 } else { start_idx + 1 },
            end_idx,
            sockets.len(),
            cursor
        ),
        FontId::monospace(8.5),
        p.ink_dim,
    );

    StageInteraction {
        hovered_telemetry,
        clicked_socket_id,
    }
}

fn draw_hover_tag(painter: &egui::Painter, top_left: Pos2, text: &str, p: &Palette) {
    let font = FontId::monospace(9.0);
    let galley = painter.layout_no_wrap(text.to_string(), font.clone(), p.invert_fg);
    let r = Rect::from_min_size(top_left, Vec2::new(galley.size().x + 12.0, 20.0));
    painter.rect_filled(r, Rounding::same(1.5), p.invert_bg);
    painter.text(r.center(), Align2::CENTER_CENTER, text, font, p.invert_fg);
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        format!(
            "{}…",
            s.chars()
                .take(max_chars.saturating_sub(1))
                .collect::<String>()
        )
    }
}

// ===========================================================================
// Vector SVG Archival Poster Export (1200x840)
// ===========================================================================

fn svg_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[allow(clippy::too_many_arguments)]
pub fn generate_poster_svg(
    snapshot: &ScanSnapshot,
    visible_sockets: &[&SocketEntry],
    history: &[TelemetrySample],
    mode: VizMode,
    dark_mode: bool,
    masked: bool,
    font_stack: &str,
) -> String {
    let (bg, well, hairline, strong, ink, ink_mid, ink_dim) = if dark_mode {
        ("#060607", "#030304", "#1E1E23", "#40404A", "#F5F5F7", "#9C9CA6", "#565660")
    } else {
        ("#F4F3EE", "#ECEBE5", "#D6D4CC", "#94928A", "#0C0C0E", "#54545A", "#908E88")
    };

    let mut body = String::new();
    let px = 80.0_f64;
    let py = 120.0_f64;
    let pw = 1040.0_f64;
    let ph = 590.0_f64;

    match mode {
        VizMode::Orbit => {
            let cx = px + pw * 0.5;
            let cy = py + ph * 0.5;
            let max_r = ph * 0.44;
            let r_sys = max_r * 0.36;
            let r_app = max_r * 0.67;
            let r_peer = max_r * 0.96;

            body.push_str(&format!(
                r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{hairline}" stroke-width="1"/>
<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{hairline}" stroke-width="1"/>
<circle cx="{cx:.1}" cy="{cy:.1}" r="{r_sys:.1}" fill="none" stroke="{hairline}" stroke-width="1"/>
<circle cx="{cx:.1}" cy="{cy:.1}" r="{r_app:.1}" fill="none" stroke="{hairline}" stroke-width="1"/>
<circle cx="{cx:.1}" cy="{cy:.1}" r="{r_peer:.1}" fill="none" stroke="{strong}" stroke-width="1.2"/>"#,
                cx - r_peer - 20.0, cy, cx + r_peer + 20.0, cy,
                cx, cy - r_peer - 16.0, cx, cy + r_peer + 16.0,
            ));

            let sys_s: Vec<&&SocketEntry> = visible_sockets.iter().filter(|s| s.is_listening() && s.local_port < 1024).take(14).collect();
            let app_s: Vec<&&SocketEntry> = visible_sockets.iter().filter(|s| s.is_listening() && s.local_port >= 1024).take(20).collect();
            let peer_s: Vec<&&SocketEntry> = visible_sockets.iter().filter(|s| !s.is_listening() && s.remote_port > 0).take(18).collect();

            for (i, s) in sys_s.iter().enumerate() {
                let ang = -std::f64::consts::FRAC_PI_2 + (i as f64 / sys_s.len().max(1) as f64) * std::f64::consts::TAU;
                let nx = cx + ang.cos() * r_sys;
                let ny = cy + ang.sin() * r_sys;
                body.push_str(&format!(
                    r#"<line x1="{cx:.1}" y1="{cy:.1}" x2="{nx:.1}" y2="{ny:.1}" stroke="{strong}" stroke-width="1"/>
<rect x="{:.1}" y="{:.1}" width="8" height="8" fill="{ink}"/>
<text x="{:.1}" y="{:.1}" fill="{ink_mid}" font-size="11" text-anchor="middle">:{}</text>"#,
                    nx - 4.0, ny - 4.0, nx + ang.cos() * 18.0, ny + ang.sin() * 18.0 + 4.0, s.local_port
                ));
            }
            for (i, s) in app_s.iter().enumerate() {
                let ang = -std::f64::consts::FRAC_PI_2 + 0.17 + (i as f64 / app_s.len().max(1) as f64) * std::f64::consts::TAU;
                let nx = cx + ang.cos() * r_app;
                let ny = cy + ang.sin() * r_app;
                body.push_str(&format!(
                    r#"<line x1="{cx:.1}" y1="{cy:.1}" x2="{nx:.1}" y2="{ny:.1}" stroke="{hairline}" stroke-width="1"/>
<rect x="{:.1}" y="{:.1}" width="7" height="7" fill="{ink_mid}"/>
<text x="{:.1}" y="{:.1}" fill="{ink_mid}" font-size="10" text-anchor="middle">:{}</text>"#,
                    nx - 3.5, ny - 3.5, nx + ang.cos() * 18.0, ny + ang.sin() * 18.0 + 4.0, s.local_port
                ));
            }
            for (i, s) in peer_s.iter().enumerate() {
                let ang = -std::f64::consts::FRAC_PI_2 + 0.09 + (i as f64 / peer_s.len().max(1) as f64) * std::f64::consts::TAU;
                let nx = cx + ang.cos() * r_peer;
                let ny = cy + ang.sin() * r_peer;
                body.push_str(&format!(
                    r#"<line x1="{cx:.1}" y1="{cy:.1}" x2="{nx:.1}" y2="{ny:.1}" stroke="{strong}" stroke-width="0.9" stroke-dasharray="3 3"/>
<circle cx="{nx:.1}" cy="{ny:.1}" r="4" fill="{well}" stroke="{ink}" stroke-width="1.3"/>
<text x="{:.1}" y="{:.1}" fill="{ink_dim}" font-size="10" text-anchor="middle">:{}</text>"#,
                    nx + ang.cos() * 18.0, ny + ang.sin() * 18.0 + 4.0, s.remote_port
                ));
            }

            body.push_str(&format!(
                r#"<rect x="{:.1}" y="{:.1}" width="64" height="64" rx="2" fill="{bg}" stroke="{ink}" stroke-width="1.6"/>
<text x="{cx:.1}" y="{:.1}" fill="{ink}" font-size="12" font-weight="600" text-anchor="middle">HOST</text>
<text x="{cx:.1}" y="{:.1}" fill="{ink_mid}" font-size="11" text-anchor="middle">{:02}</text>"#,
                cx - 32.0, cy - 32.0, cy - 4.0, cy + 14.0, visible_sockets.len()
            ));
        }
        VizMode::Circuit => {
            let mut pids: Vec<u32> = Vec::new();
            for s in visible_sockets {
                if !pids.contains(&s.pid) && pids.len() < 8 {
                    pids.push(s.pid);
                }
            }
            let ports: Vec<&&SocketEntry> = visible_sockets.iter().filter(|s| pids.contains(&s.pid)).take(12).collect();
            let x1 = px + 44.0;
            let x2 = px + 430.0;
            let x3 = px + 760.0;

            for (pi, &pid) in pids.iter().enumerate() {
                let y = py + 60.0 + pi as f64 * 62.0;
                let pname = visible_sockets.iter().find(|s| s.pid == pid).map(|s| s.process_name.as_str()).unwrap_or("proc");
                body.push_str(&format!(
                    r#"<rect x="{x1:.1}" y="{:.1}" width="210" height="36" fill="{bg}" stroke="{strong}" stroke-width="1.2"/>
<text x="{:.1}" y="{:.1}" fill="{ink}" font-size="12">{}</text>
<text x="{:.1}" y="{:.1}" fill="{ink_dim}" font-size="10">PID {}</text>"#,
                    y - 18.0, x1 + 12.0, y - 2.0, svg_escape(&truncate_str(pname, 18)), x1 + 12.0, y + 12.0, pid
                ));
            }
            for (i, s) in ports.iter().enumerate() {
                let y = py + 52.0 + i as f64 * 42.0;
                if let Some(pi) = pids.iter().position(|&p_id| p_id == s.pid) {
                    let sy = py + 60.0 + pi as f64 * 62.0;
                    let mx = x1 + 210.0 + 40.0 + (i % 5) as f64 * 24.0;
                    body.push_str(&format!(
                        r#"<polyline points="{:.1},{sy:.1} {mx:.1},{sy:.1} {mx:.1},{y:.1} {x2:.1},{y:.1}" fill="none" stroke="{strong}" stroke-width="1.1"/>"#,
                        x1 + 210.0
                    ));
                }
                body.push_str(&format!(
                    r#"<rect x="{x2:.1}" y="{:.1}" width="160" height="28" fill="{bg}" stroke="{hairline}" stroke-width="1.1"/>
<text x="{:.1}" y="{:.1}" fill="{ink}" font-size="12">:{}</text>
<text x="{:.1}" y="{:.1}" fill="{ink_dim}" font-size="10" text-anchor="end">{}</text>
<line x1="{:.1}" y1="{y:.1}" x2="{x3:.1}" y2="{y:.1}" stroke="{hairline}" stroke-width="1"/>
<rect x="{x3:.1}" y="{:.1}" width="220" height="28" fill="{bg}" stroke="{hairline}" stroke-width="1"/>
<text x="{:.1}" y="{:.1}" fill="{ink_mid}" font-size="11">{}</text>"#,
                    y - 14.0,
                    x2 + 10.0, y + 4.0, s.local_port,
                    x2 + 150.0, y + 4.0, svg_escape(s.proto.label()),
                    x2 + 160.0,
                    y - 14.0,
                    x3 + 10.0, y + 4.0, svg_escape(&truncate_str(&s.remote_endpoint(masked), 22))
                ));
            }
        }
        VizMode::Timeline => {
            let chans: [(&str, Vec<f64>); 4] = [
                ("CH01 · LISTEN", history.iter().map(|h| h.listening_count as f64).collect()),
                ("CH02 · ACTIVE", history.iter().map(|h| h.active_count as f64).collect()),
                ("CH03 · RX KB/S", history.iter().map(|h| h.rx_kbs).collect()),
                ("CH04 · TX KB/S", history.iter().map(|h| h.tx_kbs).collect()),
            ];
            let wx0 = px + 160.0;
            let wx1 = px + pw - 40.0;
            let ww = wx1 - wx0;
            for (ci, (lbl, vals)) in chans.iter().enumerate() {
                let by = py + 135.0 + ci as f64 * 125.0;
                let max_v = vals.iter().copied().fold(0.0_f64, f64::max).max(4.0);
                body.push_str(&format!(
                    r#"<text x="{:.1}" y="{:.1}" fill="{ink_mid}" font-size="11">{lbl}</text>
<line x1="{wx0:.1}" y1="{by:.1}" x2="{wx1:.1}" y2="{by:.1}" stroke="{strong}" stroke-width="1"/>"#,
                    px + 34.0, by - 26.0
                ));
                if !vals.is_empty() {
                    let off = 60usize.saturating_sub(vals.len());
                    let pts: Vec<String> = vals
                        .iter()
                        .enumerate()
                        .map(|(i, &v)| {
                            let x = wx0 + ((off + i) as f64 / 59.0) * ww;
                            let y = by - (v / max_v).clamp(0.0, 1.0) * 82.0;
                            format!("{x:.1},{y:.1}")
                        })
                        .collect();
                    let col = if ci % 2 == 0 { ink } else { ink_mid };
                    body.push_str(&format!(
                        r#"<polyline points="{}" fill="none" stroke="{col}" stroke-width="1.8"/>"#,
                        pts.join(" ")
                    ));
                }
            }
        }
        VizMode::Console => {
            body.push_str(&format!(
                r#"<text x="{:.1}" y="{:.1}" fill="{ink_mid}" font-size="12">$ portscope --live --count={}</text>
<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{strong}" stroke-width="1"/>"#,
                px + 36.0, py + 52.0, visible_sockets.len(), px + 36.0, py + 68.0, px + pw - 36.0, py + 68.0
            ));
            for (i, s) in visible_sockets.iter().take(20).enumerate() {
                let ry = py + 94.0 + i as f64 * 23.0;
                let line = format!(
                    "{:<5} {:<22} {:<22} {:<12} {:<7} {}",
                    s.proto.label(),
                    truncate_str(&s.local_endpoint(masked), 21),
                    truncate_str(&s.remote_endpoint(masked), 21),
                    truncate_str(&s.state, 11),
                    s.pid,
                    truncate_str(&s.process_name, 16)
                );
                body.push_str(&format!(
                    r#"<text x="{:.1}" y="{ry:.1}" fill="{ink}" font-size="12" xml:space="preserve">{}</text>"#,
                    px + 36.0,
                    svg_escape(&line)
                ));
            }
        }
    }

    let cutout = mode.cutout();
    let ts = snapshot.captured_at.format("%Y-%m-%d %H:%M:%S");
    format!(
        r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="840" viewBox="0 0 1200 840">
  <style>text {{ font-family: {font_stack}; }}</style>
  <rect width="1200" height="840" fill="{bg}"/>
  <text x="80" y="64" fill="{ink}" font-size="16" font-weight="600" letter-spacing="4">PORTSCOPE</text>
  <text x="1120" y="64" fill="{ink_dim}" font-size="11" text-anchor="end">{ts}</text>
  <rect x="{px}" y="{py}" width="{pw}" height="{ph}" rx="3" fill="{well}" stroke="{hairline}" stroke-width="1"/>
  <rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="none" stroke="{strong}" stroke-width="1"/>
  <rect x="520" y="{:.1}" width="160" height="20" fill="{well}"/>
  <text x="600" y="{:.1}" fill="{ink}" font-size="12" text-anchor="middle">[ PORTSCOPE ]</text>
  <rect x="530" y="{:.1}" width="140" height="20" fill="{well}"/>
  <text x="600" y="{:.1}" fill="{ink_mid}" font-size="11" text-anchor="middle">[ {cutout} ]</text>
  {body}
  <line x1="80" y1="752" x2="1120" y2="752" stroke="{hairline}" stroke-width="1"/>
  <text x="80" y="784" fill="{ink_mid}" font-size="12">LISTENING {:02}  ·  ESTABLISHED {:02}  ·  RX {}  ·  TX {}</text>
  <text x="1120" y="784" fill="{ink_dim}" font-size="11" text-anchor="end">HOST: {}</text>
</svg>
"##,
        px + 24.0, py + 28.0, pw - 48.0, ph - 56.0,
        py + 18.0, py + 32.0,
        py + ph - 38.0, py + ph - 24.0,
        snapshot.listening_count,
        snapshot.established_count,
        svg_escape(&format_rate(snapshot.rx_kbs)),
        svg_escape(&format_rate(snapshot.tx_kbs)),
        svg_escape(&snapshot.host_name),
    )
}
