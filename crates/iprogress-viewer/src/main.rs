//! Standalone, always-on-top progress viewer.
//!
//! The viewer is intentionally read-only: it subscribes to `/v1/stream` and
//! renders at most three running tasks. It stays open until the user closes
//! it (or a host plugin takes over via a UI lease); there is no lifetime
//! timer.

mod theme;

use chrono::{DateTime, Utc};
use eframe::egui;
use iprogress_core::{Progress, RunStatus, RunSummary, UiSnapshot, load_token};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use theme::{Palette, ThemeMode};
use tracing::{debug, warn};

const WINDOW_WIDTH: f32 = 420.0;
const MAX_VISIBLE_RUNS: usize = 3;
const CARD_RADIUS: u8 = 20;
const SEMIBOLD_FAMILY: &str = "semibold";

/// 128×128 RGBA (straight alpha) rendering of the small-size app mark,
/// generated from `brand/masters/iprogress-symbol-small.svg`.
const VIEWER_ICON_RGBA: &[u8] = include_bytes!("../assets/icon-128.rgba");
const VIEWER_ICON_SIZE: u32 = 128;

fn main() -> eframe::Result {
    #[cfg(windows)]
    let _single_instance = match acquire_single_instance(&single_instance_name()) {
        Some(handle) => handle,
        None => {
            eprintln!("iProgress viewer is already running");
            return Ok(());
        }
    };

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("iProgress")
            .with_inner_size([WINDOW_WIDTH, 240.0])
            .with_min_inner_size([WINDOW_WIDTH, 120.0])
            .with_max_inner_size([WINDOW_WIDTH, 660.0])
            .with_decorations(false)
            // Transparent layered window: the egui card paints its own
            // anti-aliased rounded corners, so the silhouette and border share
            // one radius at every DPI.
            .with_transparent(true)
            .with_has_shadow(false)
            .with_taskbar(false)
            .with_resizable(false)
            .with_always_on_top()
            .with_icon(egui::IconData {
                rgba: VIEWER_ICON_RGBA.to_vec(),
                width: VIEWER_ICON_SIZE,
                height: VIEWER_ICON_SIZE,
            }),
        ..Default::default()
    };

    eframe::run_native(
        "iProgress",
        options,
        Box::new(|cc| Ok(Box::new(ViewerApp::new(cc)))),
    )
}

enum Update {
    Connected(bool),
    Snapshot(UiSnapshot),
    Run(RunSummary),
    Removed(String),
}

struct ViewerApp {
    runs: BTreeMap<String, RunSummary>,
    connected: bool,
    has_snapshot: bool,
    theme: ThemeMode,
    updates: Receiver<Update>,
}

impl ViewerApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = &cc.egui_ctx;
        let theme = theme::load_theme(&theme::default_theme_path());
        install_fonts(ctx);
        configure_styles(ctx);
        apply_theme(ctx, theme);
        let (tx, rx) = mpsc::channel();
        spawn_sse_worker(tx, ctx.clone());

        #[cfg(windows)]
        {
            // egui-winit enables the undecorated drop shadow by default, which
            // leaves a DWM shadow halo and a 1px rectangular line above the
            // rounded card. The card supplies its own corners, so clear it.
            if let Some(window) = cc.winit_window() {
                use winit::platform::windows::WindowExtWindows as _;
                window.set_undecorated_shadow(false);
            }
            if let Some(hwnd) = native_hwnd(cc) {
                configure_native_chrome(hwnd);
            }
        }

        Self {
            runs: BTreeMap::new(),
            connected: false,
            has_snapshot: false,
            theme,
            updates: rx,
        }
    }

    fn drain_updates(&mut self) {
        while let Ok(update) = self.updates.try_recv() {
            match update {
                Update::Connected(connected) => {
                    self.connected = connected;
                }
                Update::Snapshot(snapshot) => {
                    self.has_snapshot = true;
                    self.runs = snapshot
                        .runs
                        .into_iter()
                        .map(|run| (run.run_id.clone(), run))
                        .collect();
                }
                Update::Run(run) => {
                    self.has_snapshot = true;
                    self.runs.insert(run.run_id.clone(), run);
                }
                Update::Removed(run_id) => {
                    self.runs.remove(&run_id);
                }
            }
        }
    }

    fn active_runs(&self) -> Vec<&RunSummary> {
        let mut runs: Vec<_> = self
            .runs
            .values()
            .filter(|run| run.status == RunStatus::Running)
            .collect();
        runs.sort_by_key(|run| std::cmp::Reverse(run.updated_at));
        runs
    }

    fn running_count(&self) -> usize {
        self.runs
            .values()
            .filter(|run| run.status == RunStatus::Running)
            .count()
    }

    fn last_finished(&self) -> Option<&RunSummary> {
        self.runs
            .values()
            .filter(|run| run.status != RunStatus::Running)
            .max_by_key(|run| run.ended_at.unwrap_or(run.updated_at))
    }
}

impl eframe::App for ViewerApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Fully transparent outside the rounded card. The card itself is
        // opaque, so only the anti-aliased corner cut-outs reveal the desktop.
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.drain_updates();

        let running = self.running_count();
        let repaint_ms = if running > 0 {
            33
        } else if self.connected || self.has_snapshot {
            50
        } else {
            250
        };
        ctx.request_repaint_after(Duration::from_millis(repaint_ms));

        // Keep a single palette for the whole frame. Toggling schedules an
        // immediate repaint so the next frame is fully rendered in the new
        // theme without a half-old, half-new intermediate frame.
        let palette = self.theme.palette();
        let mut toggle_theme = false;

        // The window is exactly the card: no outer padding and no translucent
        // shadow layer. The native window stays transparent only at the four
        // rounded corners.
        let card = egui::Frame::new()
            .fill(palette.bg)
            .stroke(egui::Stroke::new(1.0, palette.border))
            .corner_radius(CARD_RADIUS)
            .inner_margin(egui::Margin::symmetric(16, 14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                toggle_theme = self.header(ui, &palette);
                ui.add_space(10.0);

                let active = self.active_runs();
                if active.is_empty() {
                    self.finished_state(ui, &palette);
                } else {
                    let total = active.len();
                    for (index, run) in active.iter().take(MAX_VISIBLE_RUNS).enumerate() {
                        if index > 0 {
                            ui.add_space(8.0);
                        }
                        self.run_card(ui, run, &palette);
                    }
                    if total > MAX_VISIBLE_RUNS {
                        ui.add_space(8.0);
                        more_running(ui, total - MAX_VISIBLE_RUNS, &palette);
                    }
                }
            });

        if toggle_theme {
            self.theme = self.theme.toggled();
            apply_theme(&ctx, self.theme);
            let path = theme::default_theme_path();
            if let Err(error) = theme::save_theme(&path, self.theme) {
                warn!(%error, path = %path.display(), "failed to persist viewer theme");
            }
            ctx.request_repaint();
        }

        // Fit the native window to the actual rendered card. Estimating the
        // height left a transparent strip below the card when fonts or content
        // changed; measuring the frame response removes that gap entirely.
        let desired_height = card.response.rect.height().clamp(120.0, 660.0);
        let current_height = ctx.viewport_rect().height();
        if (current_height - desired_height).abs() > 1.0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                WINDOW_WIDTH,
                desired_height,
            )));
        }
    }
}

impl ViewerApp {
    fn header(&self, ui: &mut egui::Ui, palette: &Palette) -> bool {
        let time = ui.input(|input| input.time) as f32;
        let has_active = self.running_count() > 0;
        let (status, status_color, pulse) = if self.connected {
            ("Live", palette.success, has_active)
        } else if self.has_snapshot {
            ("Reconnecting", palette.warning, true)
        } else {
            ("Waiting", palette.neutral, false)
        };

        let available = ui.available_rect_before_wrap();
        let mut controls_left = available.right();
        let mut toggle_theme = false;
        let header = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (mark_rect, _) =
                ui.allocate_exact_size(egui::vec2(12.0, 22.0), egui::Sense::hover());
            draw_brand_mark(ui.painter(), mark_rect.center(), palette);
            ui.label(strong("iProgress", 15.5, palette.text_primary));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let close = icon_button(ui, palette, Icon::Close, "Close");
                if close.clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                let (theme_icon, theme_tip) = match self.theme {
                    ThemeMode::Dark => (Icon::Sun, "Switch to light theme"),
                    ThemeMode::Light => (Icon::Moon, "Switch to dark theme"),
                };
                let theme_button = icon_button(ui, palette, theme_icon, theme_tip);
                if theme_button.clicked() {
                    toggle_theme = true;
                }
                controls_left = controls_left
                    .min(close.rect.left())
                    .min(theme_button.rect.left());
                let status_response = status_pill(ui, status, status_color, palette, pulse, time);
                controls_left = controls_left.min(status_response.rect.left());
            });
        });

        // The whole left side of the title bar is a drag handle. Starting the
        // drag on the initial press is what makes ViewportCommand::StartDrag
        // reliable on Windows. The right side above stays reserved for the
        // status pill, theme toggle and close button.
        let header_rect = header.response.rect;
        let drag_right = (controls_left - 6.0).max(available.left());
        let drag_rect = egui::Rect::from_min_max(
            egui::pos2(available.left(), header_rect.top()),
            egui::pos2(
                drag_right,
                header_rect.bottom().max(header_rect.top() + 28.0),
            ),
        );
        let drag = ui.interact(
            drag_rect,
            ui.scope_id().with("viewer-titlebar-drag"),
            egui::Sense::drag(),
        );
        if drag.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        let pressed = ui.input(|input| input.pointer.primary_pressed());
        if drag.drag_started() || (drag.hovered() && pressed) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }

        toggle_theme
    }

    fn run_card(&self, ui: &mut egui::Ui, run: &RunSummary, palette: &Palette) {
        let time = ui.input(|input| input.time);
        let title_raw = single_line(&run.title);
        let title = if title_raw.is_empty() {
            "Untitled task".to_string()
        } else {
            truncate_to_width(&title_raw, 38)
        };

        egui::Frame::new()
            .fill(palette.surface)
            .stroke(egui::Stroke::new(1.0, palette.surface_border))
            .corner_radius(14)
            .inner_margin(egui::Margin::symmetric(13, 12))
            .shadow(egui::epaint::Shadow {
                offset: [0, 3],
                blur: 10,
                spread: 0,
                color: palette.card_shadow,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;

                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(strong(title, 14.5, palette.text_primary)).truncate());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = match &run.progress {
                            Some(progress) => match progress.percent() {
                                Some(percent) => format!("{percent:.0}%"),
                                None => "Working".to_string(),
                            },
                            None => "Working".to_string(),
                        };
                        pill(ui, &label, palette.accent, palette);
                    });
                });

                ui.add_space(8.0);
                match &run.progress {
                    Some(progress) => match progress.fraction() {
                        Some(fraction) => {
                            let animated = ui.ctx().animate_value_with_time(
                                egui::Id::unique(("iprogress-fill", &run.run_id)),
                                fraction,
                                0.28,
                            );
                            progress_bar(ui, animated, palette);
                            ui.add_space(7.0);
                            bottom_row(ui, &progress_count(progress), &run.started_at, palette);
                        }
                        None => {
                            indeterminate_bar(ui, palette, time);
                            ui.add_space(7.0);
                            bottom_row(
                                ui,
                                &indeterminate_count(progress),
                                &run.started_at,
                                palette,
                            );
                        }
                    },
                    None => {
                        indeterminate_bar(ui, palette, time);
                        ui.add_space(7.0);
                        bottom_row(ui, "Starting…", &run.started_at, palette);
                    }
                }

                let message = single_line(&run.message);
                if !message.is_empty() && message != title_raw {
                    ui.add_space(7.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(truncate_to_width(&message, 58))
                                .size(11.5)
                                .color(palette.text_secondary),
                        )
                        .truncate(),
                    );
                }
            });
    }

    fn finished_state(&self, ui: &mut egui::Ui, palette: &Palette) {
        let time = ui.input(|input| input.time) as f32;
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(18.0);
            if let Some(run) = self.last_finished() {
                let (color, label) = match run.status {
                    RunStatus::Completed => (palette.success, "Finished"),
                    RunStatus::Failed => (palette.danger, "Failed"),
                    RunStatus::Running => (palette.neutral, ""),
                };
                let (badge, _) =
                    ui.allocate_exact_size(egui::vec2(50.0, 50.0), egui::Sense::hover());
                let center = badge.center();
                ui.painter().circle_filled(
                    center,
                    24.0,
                    with_alpha(color, palette.badge_fill_alpha),
                );
                ui.painter().circle_stroke(
                    center,
                    24.0,
                    egui::Stroke::new(1.0, with_alpha(color, palette.badge_ring_alpha)),
                );
                draw_status_icon(ui.painter(), center, &run.status, color);
                ui.add_space(9.0);
                ui.label(strong(label, 15.0, palette.text_primary));
                ui.add_space(4.0);
                let title = single_line(&run.title);
                let title = if title.is_empty() {
                    "Untitled task".to_string()
                } else {
                    truncate_to_width(&title, 56)
                };
                ui.label(
                    egui::RichText::new(title)
                        .size(12.0)
                        .color(palette.text_secondary),
                );
                if let Some(ended) = run.ended_at {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(format_ago(ended))
                            .size(10.5)
                            .color(palette.text_muted),
                    );
                }
                ui.add_space(8.0);
            } else {
                let (badge, _) =
                    ui.allocate_exact_size(egui::vec2(50.0, 50.0), egui::Sense::hover());
                let center = badge.center();
                ui.painter().circle_filled(
                    center,
                    24.0,
                    with_alpha(palette.accent, palette.badge_fill_alpha),
                );
                let dot_time = if self.connected || self.has_snapshot {
                    time
                } else {
                    0.9
                };
                draw_pulsing_dots(ui.painter(), center, palette, dot_time);
                ui.add_space(9.0);
                ui.label(strong("No active tasks", 14.0, palette.text_primary));
                ui.add_space(4.0);
                let subtitle = if !self.connected {
                    if self.has_snapshot {
                        "Reconnecting to the iProgress service"
                    } else {
                        "Waiting for the iProgress service"
                    }
                } else if !self.has_snapshot {
                    "Connected, waiting for the first run"
                } else {
                    "Tasks will appear here while they run"
                };
                ui.label(
                    egui::RichText::new(subtitle)
                        .size(11.5)
                        .color(palette.text_muted),
                );
                ui.add_space(8.0);
            }
        });
    }
}

fn more_running(ui: &mut egui::Ui, count: usize, palette: &Palette) {
    ui.horizontal(|ui| {
        ui.add_space(2.0);
        egui::Frame::new()
            .fill(palette.surface)
            .stroke(egui::Stroke::new(1.0, palette.surface_border))
            .corner_radius(9)
            .inner_margin(egui::Margin::symmetric(9, 4))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(format!("+{count} more running"))
                        .size(11.0)
                        .color(palette.text_secondary),
                );
            });
    });
}

fn bottom_row(ui: &mut egui::Ui, left_text: &str, started_at: &DateTime<Utc>, palette: &Palette) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(left_text)
                .size(11.0)
                .color(palette.text_secondary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(format!("{} elapsed", format_elapsed(*started_at)))
                    .size(10.5)
                    .color(palette.text_muted),
            );
        });
    });
}

fn progress_count(progress: &Progress) -> String {
    let total = progress.total.unwrap_or_default();
    match progress.unit.as_deref() {
        Some(unit) if !unit.is_empty() => format!("{} / {} {}", progress.current, total, unit),
        _ => format!("{} / {}", progress.current, total),
    }
}

fn indeterminate_count(progress: &Progress) -> String {
    if progress.current > 0 {
        let unit = progress.unit.as_deref().filter(|unit| !unit.is_empty());
        format!("{} {} processed", progress.current, unit.unwrap_or("steps"))
    } else {
        "Working…".to_string()
    }
}

fn progress_bar(ui: &mut egui::Ui, fraction: f32, palette: &Palette) {
    let width = ui.available_width();
    let height = 8.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let painter = ui.painter();
    let radius = (height * 0.5) as u8;
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(radius),
        palette.progress_track,
    );

    let fraction = fraction.clamp(0.0, 1.0);
    if fraction > 0.0 {
        let fill_width = (rect.width() * fraction).max(height).min(rect.width());
        let fill = egui::Rect::from_min_size(rect.min, egui::vec2(fill_width, height));
        paint_bar_fill(painter, fill, palette);
    }
}

fn indeterminate_bar(ui: &mut egui::Ui, palette: &Palette, time: f64) {
    let width = ui.available_width();
    let height = 8.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let painter = ui.painter();
    let radius = (height * 0.5) as u8;
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(radius),
        palette.progress_track,
    );

    // Smooth ping-pong sweep so unknown-total runs visibly keep moving.
    let phase = ((time * 0.85) % 2.0) as f32;
    let position = if phase <= 1.0 { phase } else { 2.0 - phase };
    let eased = position * position * (3.0 - 2.0 * position);
    let segment_width = (rect.width() * 0.36).max(52.0).min(rect.width());
    let x = rect.left() + (rect.width() - segment_width) * eased;
    let segment =
        egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(segment_width, height));
    paint_bar_fill(painter, segment, palette);
}

fn paint_bar_fill(painter: &egui::Painter, rect: egui::Rect, palette: &Palette) {
    painter.rect_filled(rect, egui::CornerRadius::same(4), palette.progress_fill);
    if rect.width() > 14.0 {
        let gloss = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 4.0, rect.top() + 1.6),
            egui::vec2(rect.width() - 8.0, 1.3),
        );
        painter.rect_filled(gloss, egui::CornerRadius::same(1), palette.progress_gloss);
    }
}

#[cfg(windows)]
fn native_hwnd(cc: &eframe::CreationContext<'_>) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

/// The card paints its own anti-aliased rounded corners and outline. Turn off
/// DWM's non-client frame, border and corner clip so Windows does not draw a
/// second, rectangular window chrome or a shadow halo around the card.
#[cfg(windows)]
fn configure_native_chrome(hwnd: isize) {
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
        DwmSetWindowAttribute,
    };

    let border_color: u32 = DWMWA_COLOR_NONE;
    let corner_preference: i32 = DWMWCP_DONOTROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd as _,
            DWMWA_BORDER_COLOR as u32,
            &border_color as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd as _,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &corner_preference as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

/// Builds one mutex name per service endpoint so viewers for different ports
/// or daemons do not block each other.
#[cfg(windows)]
fn single_instance_name() -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in iprogress_core::base_url().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("Local\\iprogress-viewer-{hash:016x}")
}

/// Prevents duplicate viewer windows for the same service when the daemon
/// restarts while an old viewer is still reconnecting. Returns the mutex
/// handle, which must stay alive for the lifetime of the process.
#[cfg(windows)]
fn acquire_single_instance(name: &str) -> Option<*mut core::ffi::c_void> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
    if handle.is_null() {
        // Cannot create a mutex: proceed without the guard rather than hiding
        // progress entirely.
        return Some(null_mut());
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { CloseHandle(handle) };
        return None;
    }
    Some(handle)
}

fn with_alpha(color: egui::Color32, alpha: u8) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

fn semibold_family() -> egui::FontFamily {
    egui::FontFamily::Name(SEMIBOLD_FAMILY.into())
}

fn strong(text: impl Into<String>, size: f32, color: egui::Color32) -> egui::RichText {
    egui::RichText::new(text)
        .size(size)
        .color(color)
        .family(semibold_family())
}

enum Icon {
    Sun,
    Moon,
    Close,
}

fn icon_button(ui: &mut egui::Ui, palette: &Palette, icon: Icon, tooltip: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::click());
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let active = hovered || pressed;
    let background = match (&icon, active) {
        (Icon::Close, true) => Some(palette.close_hover),
        (_, true) => Some(palette.control_hover),
        (_, false) => None,
    };
    if let Some(background) = background {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(9), background);
    }

    let (color, moon_background) = match icon {
        Icon::Close => (
            if active {
                palette.danger
            } else {
                palette.text_secondary
            },
            palette.bg,
        ),
        Icon::Sun => (
            if active {
                palette.accent
            } else {
                palette.text_secondary
            },
            background.unwrap_or(palette.bg),
        ),
        Icon::Moon => (
            if active {
                palette.accent
            } else {
                palette.text_secondary
            },
            background.unwrap_or(palette.bg),
        ),
    };

    let center = rect.center();
    let painter = ui.painter();
    match icon {
        Icon::Close => {
            let stroke = egui::Stroke::new(1.8, color);
            let r = 4.4;
            painter.line_segment(
                [center + egui::vec2(-r, -r), center + egui::vec2(r, r)],
                stroke,
            );
            painter.line_segment(
                [center + egui::vec2(r, -r), center + egui::vec2(-r, r)],
                stroke,
            );
        }
        Icon::Sun => {
            painter.circle_stroke(center, 3.0, egui::Stroke::new(1.7, color));
            for i in 0..8 {
                let angle = i as f32 * std::f32::consts::TAU / 8.0;
                let direction = egui::vec2(angle.cos(), angle.sin());
                painter.line_segment(
                    [center + direction * 5.2, center + direction * 6.6],
                    egui::Stroke::new(1.6, color),
                );
            }
        }
        Icon::Moon => {
            painter.circle_filled(center + egui::vec2(-0.4, 0.0), 5.0, color);
            painter.circle_filled(center + egui::vec2(2.1, -1.2), 4.4, moon_background);
        }
    }

    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn status_pill(
    ui: &mut egui::Ui,
    label: &str,
    color: egui::Color32,
    palette: &Palette,
    pulse: bool,
    time: f32,
) -> egui::Response {
    let pulse_amount = if pulse {
        0.5 + 0.5 * (time * 2.6).sin()
    } else {
        1.0
    };
    let halo_alpha = (54.0 * pulse_amount).max(14.0) as u8;
    let dot_alpha = (185.0 + 70.0 * pulse_amount) as u8;
    egui::Frame::new()
        .fill(with_alpha(color, palette.pill_alpha))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(9, 4))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(7.0, 7.0), egui::Sense::hover());
            let center = dot_rect.center();
            if pulse {
                ui.painter()
                    .circle_filled(center, 4.5, with_alpha(color, halo_alpha));
            }
            ui.painter()
                .circle_filled(center, 2.6, with_alpha(color, dot_alpha));
            ui.label(strong(label, 10.5, color));
        })
        .response
}

fn pill(ui: &mut egui::Ui, text: &str, color: egui::Color32, palette: &Palette) -> egui::Response {
    egui::Frame::new()
        .fill(with_alpha(color, palette.pill_alpha))
        .corner_radius(9)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(strong(text, 10.5, color));
        })
        .response
}

/// Draws the iProgress gauge `i` (dot, track and fill) centred on `center`.
/// Geometry follows `brand/masters/iprogress-symbol.svg` (bare i, 256 grid),
/// scaled to about 22 px tall so it sits level with the title-bar text.
fn draw_brand_mark(painter: &egui::Painter, center: egui::Pos2, palette: &Palette) {
    let scale = 22.0 / 159.0;
    let origin_x = center.x - 128.0 * scale;
    let origin_y = center.y - 126.5 * scale;
    let x = |v: f32| origin_x + v * scale;
    let y = |v: f32| origin_y + v * scale;

    let track = egui::Rect::from_min_max(
        egui::pos2(x(103.0), y(106.0)),
        egui::pos2(x(153.0), y(206.0)),
    );
    painter.rect_filled(track, egui::CornerRadius::same(3), palette.brand_track);

    let fill = egui::Rect::from_min_max(
        egui::pos2(x(103.0), y(146.0)),
        egui::pos2(x(153.0), y(206.0)),
    );
    painter.rect_filled(
        fill,
        egui::CornerRadius {
            nw: 0,
            ne: 0,
            sw: 3,
            se: 3,
        },
        palette.brand_fill,
    );

    painter.circle_filled(
        egui::pos2(x(128.0), y(70.0)),
        23.0 * scale,
        palette.brand_dot,
    );
}

fn draw_pulsing_dots(painter: &egui::Painter, center: egui::Pos2, palette: &Palette, time: f32) {
    for index in 0..3 {
        let phase = time * 2.4 - index as f32 * 0.55;
        let pulse = (0.5 + 0.5 * phase.sin()).clamp(0.0, 1.0);
        let alpha = (110.0 + 145.0 * pulse) as u8;
        let offset = egui::vec2((index as f32 - 1.0) * 8.0, 0.0);
        painter.circle_filled(center + offset, 2.6, with_alpha(palette.accent, alpha));
    }
}

fn draw_status_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    status: &RunStatus,
    color: egui::Color32,
) {
    let stroke = egui::Stroke::new(2.4, color);
    match status {
        RunStatus::Completed => {
            painter.line_segment(
                [
                    center + egui::vec2(-8.0, 0.0),
                    center + egui::vec2(-2.5, 5.5),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(-2.5, 5.5),
                    center + egui::vec2(8.0, -6.5),
                ],
                stroke,
            );
        }
        RunStatus::Failed => {
            painter.line_segment(
                [
                    center + egui::vec2(-5.5, -5.5),
                    center + egui::vec2(5.5, 5.5),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(5.5, -5.5),
                    center + egui::vec2(-5.5, 5.5),
                ],
                stroke,
            );
        }
        RunStatus::Running => {}
    }
}

fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Truncates by approximate display width: ASCII counts as 1 unit, wide
/// characters (CJK) as 2. Keeps mixed-language titles inside the card row.
fn truncate_to_width(text: &str, max_units: usize) -> String {
    let mut out = String::new();
    let mut units = 0usize;
    let mut truncated = false;
    for ch in text.chars() {
        let width = if ch.is_ascii() { 1 } else { 2 };
        if units + width > max_units {
            truncated = true;
            break;
        }
        out.push(ch);
        units += width;
    }
    if truncated {
        while out.ends_with(' ') {
            out.pop();
        }
        out.push('…');
    }
    out
}

fn format_ago(at: DateTime<Utc>) -> String {
    let seconds = (Utc::now() - at).num_seconds().max(0);
    if seconds < 60 {
        format!("{seconds}s ago")
    } else if seconds < 3600 {
        format!("{}m ago", seconds / 60)
    } else {
        format!("{}h ago", seconds / 3600)
    }
}

fn format_elapsed(started: DateTime<Utc>) -> String {
    let seconds = (Utc::now() - started).num_seconds().max(0);
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{}h {:02}m", seconds / 3600, (seconds % 3600) / 60)
    }
}

fn configure_styles(ctx: &egui::Context) {
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let palette = match theme {
            egui::Theme::Dark => ThemeMode::Dark.palette(),
            egui::Theme::Light => ThemeMode::Light.palette(),
        };
        let mut style = (*ctx.style_of(theme)).clone();
        let mut visuals = match theme {
            egui::Theme::Dark => egui::Visuals::dark(),
            egui::Theme::Light => egui::Visuals::light(),
        };
        visuals.panel_fill = egui::Color32::TRANSPARENT;
        visuals.window_fill = palette.bg;
        visuals.window_stroke = egui::Stroke::new(1.0, palette.surface_border);
        visuals.window_corner_radius = egui::CornerRadius::same(10);
        visuals.extreme_bg_color = palette.surface;
        visuals.selection.bg_fill = palette.progress_fill;
        visuals.selection.stroke = egui::Stroke::new(1.0, palette.text_primary);
        visuals.hyperlink_color = palette.accent;
        visuals.override_text_color = Some(palette.text_primary);
        style.visuals = visuals;
        // Labels must not swallow pointer presses in the title bar as text selection.
        style.interaction.selectable_labels = false;
        style.spacing.item_spacing = egui::vec2(8.0, 7.0);
        style.spacing.button_padding = egui::vec2(5.0, 3.0);
        ctx.set_style_of(theme, style);
    }
}

fn apply_theme(ctx: &egui::Context, mode: ThemeMode) {
    ctx.set_theme(mode.preference());
}

/// Installs `Segoe UI` and its semibold cut for crisp native typography, plus
/// a Windows CJK fallback so task titles in Chinese render correctly. Missing
/// fonts are non-fatal: the built-in defaults remain in each fallback chain.
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut proportional = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut monospace = fonts
        .families
        .get(&egui::FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();

    #[cfg(windows)]
    {
        if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
            fonts.font_data.insert(
                "ui-sans".to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            proportional.insert(0, "ui-sans".to_owned());
            debug!("installed Segoe UI font");
        }

        let candidates = [
            r"C:\Windows\Fonts\simhei.ttf",
            r"C:\Windows\Fonts\Deng.ttf",
            r"C:\Windows\Fonts\msyh.ttc",
        ];
        for path in candidates {
            let Ok(bytes) = std::fs::read(path) else {
                continue;
            };
            fonts.font_data.insert(
                "cjk".to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            proportional.push("cjk".to_owned());
            monospace.push("cjk".to_owned());
            debug!(path, "installed CJK fallback font");
            break;
        }
    }

    let mut semibold = Vec::new();
    #[cfg(windows)]
    {
        if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\seguisb.ttf") {
            fonts.font_data.insert(
                "ui-semibold".to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            semibold.push("ui-semibold".to_owned());
            debug!("installed Segoe UI Semibold font");
        }
    }
    semibold.extend(proportional.iter().cloned());

    fonts
        .families
        .insert(egui::FontFamily::Proportional, proportional);
    fonts
        .families
        .insert(egui::FontFamily::Monospace, monospace);
    fonts.families.insert(semibold_family(), semibold);
    ctx.set_fonts(fonts);
}

fn spawn_sse_worker(tx: Sender<Update>, ctx: egui::Context) {
    let worker_ctx = ctx.clone();
    std::thread::Builder::new()
        .name("iprogress-sse".to_string())
        .spawn(move || {
            let mut connected = false;
            loop {
                match stream_once(&tx, &mut connected, &worker_ctx) {
                    Ok(()) => {}
                    Err(error) => {
                        debug!(%error, "SSE stream ended");
                    }
                }
                if connected {
                    connected = false;
                    let _ = tx.send(Update::Connected(false));
                    ctx.request_repaint();
                }
                std::thread::sleep(Duration::from_millis(800));
            }
        })
        .expect("spawn SSE worker");
}

fn stream_once(
    tx: &Sender<Update>,
    connected: &mut bool,
    ctx: &egui::Context,
) -> anyhow::Result<()> {
    let token = std::env::var("IPROGRESS_TOKEN")
        .ok()
        .map(|token| token.trim().to_string())
        .filter(|token| !token.is_empty())
        .or_else(load_token)
        .ok_or_else(|| anyhow::anyhow!("bearer token not created yet"))?;
    let url = format!("{}/v1/stream", iprogress_core::base_url());
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(3600))
        .build()?;
    let response = client
        .get(&url)
        .bearer_auth(token)
        .header(reqwest::header::ACCEPT, "text/event-stream")
        .send()?;
    if !response.status().is_success() {
        anyhow::bail!("SSE endpoint returned {}", response.status());
    }
    if !*connected {
        *connected = true;
        let _ = tx.send(Update::Connected(true));
        ctx.request_repaint();
    }
    let reader = BufReader::new(response);
    let mut event_name = String::new();
    let mut data = String::new();
    for line in reader.lines() {
        let line = line?;
        if line.is_empty() {
            dispatch(tx, &event_name, &data);
            ctx.request_repaint();
            event_name.clear();
            data.clear();
            continue;
        }
        if let Some(value) = line.strip_prefix("event:") {
            event_name = value.trim().to_string();
        } else if let Some(value) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(value.strip_prefix(' ').unwrap_or(value));
        }
    }
    Ok(())
}

fn dispatch(tx: &Sender<Update>, event_name: &str, data: &str) {
    if data.is_empty() {
        return;
    }
    let update = match event_name {
        "snapshot" => serde_json::from_str::<UiSnapshot>(data)
            .map(Update::Snapshot)
            .map_err(|err| err.to_string()),
        "run" => serde_json::from_str::<RunSummary>(data)
            .map(Update::Run)
            .map_err(|err| err.to_string()),
        "removed" => serde_json::from_str::<serde_json::Value>(data)
            .ok()
            .and_then(|value| {
                value["run_id"]
                    .as_str()
                    .map(|id| Update::Removed(id.to_string()))
            })
            .ok_or_else(|| "removed event missing run_id".to_string()),
        _ => return,
    };
    match update {
        Ok(update) => {
            let _ = tx.send(update);
        }
        Err(error) => warn!(%error, event = event_name, "ignored malformed SSE event"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_by_display_width() {
        assert_eq!(truncate_to_width("abcdef", 4), "abcd…");
        assert_eq!(truncate_to_width("abcd", 4), "abcd");
        assert_eq!(truncate_to_width("进度条测试", 6), "进度条…");
        assert_eq!(truncate_to_width("ab  cd", 4), "ab…");
    }

    #[test]
    fn collapses_messages_to_single_line() {
        assert_eq!(single_line("  hello \n  world\t "), "hello world");
        assert_eq!(single_line("   "), "");
    }

    #[test]
    fn formats_elapsed_and_ago() {
        let now = Utc::now();
        assert!(format_elapsed(now).ends_with('s'));
        assert!(format_ago(now).ends_with("s ago"));
    }
}
