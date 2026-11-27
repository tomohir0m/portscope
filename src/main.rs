#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod scanner;
mod store;
mod theme;
mod visuals;

use app::PortscopeApp;
use eframe::egui;
use std::sync::Arc;

/// Generates a crisp 64x64 procedural monochrome geometric port/node reticle icon.
fn generate_app_icon() -> egui::IconData {
    let size = 64usize;
    let mut rgba = vec![0u8; size * size * 4];
    let c = 31.5_f32;

    for y in 0..size {
        for x in 0..size {
            let idx = (y * size + x) * 4;
            let in_box = x >= 4 && x < 60 && y >= 4 && y < 60;
            if !in_box {
                continue;
            }

            let is_border = x == 4 || x == 59 || y == 4 || y == 59;
            let dx = x as f32 - c;
            let dy = y as f32 - c;
            let dist = (dx * dx + dy * dy).sqrt();

            let mut v = 8u8;
            if is_border {
                v = 242;
            } else if (dist - 18.0).abs() <= 0.9 {
                // Outer architectural orbit ring
                v = 110;
            } else if (dist - 10.5).abs() <= 0.85 {
                // Inner orbit ring
                v = 72;
            } else if dx.abs() <= 0.8 && dist <= 18.0 && dist >= 5.0 {
                // Vertical cardinal spoke
                v = 140;
            } else if dy.abs() <= 0.8 && dist <= 18.0 && dist >= 5.0 {
                // Horizontal cardinal spoke
                v = 140;
            }

            // Central HOST monolith square
            if dx.abs() <= 4.0 && dy.abs() <= 4.0 {
                v = 248;
            }

            // 4 cardinal port terminal nodes on the outer ring
            for (nx, ny) in [(0.0_f32, -18.0_f32), (18.0, 0.0), (0.0, 18.0), (-18.0, 0.0)] {
                if (dx - nx).abs() <= 2.4 && (dy - ny).abs() <= 2.4 {
                    v = 250;
                }
            }

            rgba[idx] = v;
            rgba[idx + 1] = v;
            rgba[idx + 2] = v;
            rgba[idx + 3] = 255;
        }
    }

    egui::IconData {
        rgba,
        width: size as u32,
        height: size as u32,
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PORTSCOPE")
            .with_decorations(false)
            .with_inner_size([1320.0, 820.0])
            .with_min_inner_size([1020.0, 660.0])
            .with_icon(Arc::new(generate_app_icon())),
        ..Default::default()
    };

    eframe::run_native(
        "PORTSCOPE",
        options,
        Box::new(|cc| Ok(Box::new(PortscopeApp::new(cc)))),
    )
}
