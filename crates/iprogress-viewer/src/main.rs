//! Standalone, always-on-top progress viewer.
//!
//! The viewer is intentionally read-only: it subscribes to `/v1/stream` and
//! renders at most three running tasks. It stays open until the user closes
//! it (or a host plugin takes over via a UI lease); there is no lifetime
//! timer.

use chrono::{DateTime, Utc};
use eframe::egui;
use iprogress_core::{RunStatus, RunSummary, UiSnapshot, load_token};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use tracing::{debug, warn};

const WINDOW_WIDTH: f32 = 420.0;
const MAX_VISIBLE_RUNS: usize = 3;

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
            // Opaque native window: no per-pixel alpha and no transparent
            // backdrop. Rounded corners are provided by the OS window shape.
            .with_transparent(false)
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
    updates: Receiver<Update>,
    #[cfg(windows)]
    hwnd: Option<isize>,
    #[cfg(windows)]
    use_region_fallback: bool,
    #[cfg(windows)]
    region_key: Option<(i32, i32, i32)>,
}

impl ViewerApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = &cc.egui_ctx;
        install_cjk_font(ctx);
        configure_style(ctx);
        let (tx, rx) = mpsc::channel();
        spawn_sse_worker(tx, ctx.clone());

        #[cfg(windows)]
        let (hwnd, use_region_fallback) = {
            let hwnd = native_hwnd(cc);
            let rounded_by_dwm = hwnd.is_some_and(enable_native_rounding);
            (hwnd, !rounded_by_dwm)
        };

        Self {
            runs: BTreeMap::new(),
            connected: false,
            has_snapshot: false,
            updates: rx,
            #[cfg(windows)]
            hwnd,
            #[cfg(windows)]
            use_region_fallback,
            #[cfg(windows)]
            region_key: None,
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

    fn last_finished(&self) -> Option<&RunSummary> {
        self.runs
            .values()
            .filter(|run| run.status != RunStatus::Running)
            .max_by_key(|run| run.ended_at.unwrap_or(run.updated_at))
    }
}

impl eframe::App for ViewerApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // The native window is fully opaque. Any pixel not covered by the card
        // uses the same card color, so there is never a transparent backdrop.
        let color = card_bg();
        [
            color.r() as f32 / 255.0,
            color.g() as f32 / 255.0,
            color.b() as f32 / 255.0,
            1.0,
        ]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.drain_updates();
        ctx.request_repaint_after(Duration::from_millis(100));

        // The window is exactly the card: no outer padding and no translucent
        // shadow layer. The native window stays transparent only at the four
        // rounded corners.
        let card = egui::Frame::new()
            .fill(card_bg())
            .stroke(egui::Stroke::new(1.0, card_border()))
            .corner_radius(20)
            .inner_margin(egui::Margin::symmetric(16, 14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.header(ui);
                ui.add_space(9.0);

                let active = self.active_runs();
                if active.is_empty() {
                    self.finished_state(ui);
                } else {
                    let total = active.len();
                    for run in active.iter().take(MAX_VISIBLE_RUNS) {
                        self.run_card(ui, run);
                        ui.add_space(8.0);
                    }
                    if total > MAX_VISIBLE_RUNS {
                        ui.label(
                            egui::RichText::new(format!(
                                "+{} more running",
                                total - MAX_VISIBLE_RUNS
                            ))
                            .small()
                            .color(muted()),
                        );
                    }
                }
            });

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
        #[cfg(windows)]
        self.refresh_window_region(&ctx);
    }
}

impl ViewerApp {
    /// Fallback for Windows versions where DWM corner rounding is unavailable,
    /// or where the window handle was not exposed. Shapes the opaque native
    /// window with a rounded region instead of using per-pixel transparency.
    #[cfg(windows)]
    fn refresh_window_region(&mut self, ctx: &egui::Context) {
        if !self.use_region_fallback {
            return;
        }
        let Some(hwnd) = self.hwnd else {
            return;
        };
        let mut rect = windows_sys::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let ok = unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd as _, &mut rect)
        };
        if ok == 0 {
            return;
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 {
            return;
        }
        let radius = (20.0 * ctx.pixels_per_point()).round().max(1.0) as i32;
        let key = (width, height, radius);
        if self.region_key == Some(key) {
            return;
        }
        self.region_key = Some(key);
        apply_round_region(hwnd, width, height, radius);
    }
}

impl ViewerApp {
    fn header(&mut self, ui: &mut egui::Ui) {
        let status_color = if self.connected {
            egui::Color32::from_rgb(74, 222, 128)
        } else {
            egui::Color32::from_rgb(251, 191, 36)
        };
        let available = ui.available_rect_before_wrap();
        let header = ui.horizontal(|ui| {
            let (mark_rect, _) =
                ui.allocate_exact_size(egui::vec2(10.0, 20.0), egui::Sense::hover());
            draw_brand_mark(ui.painter(), mark_rect.center());

            ui.label(
                egui::RichText::new("iProgress")
                    .strong()
                    .size(15.5)
                    .color(egui::Color32::from_rgb(238, 242, 248)),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let close = ui.add(
                    egui::Button::new(
                        egui::RichText::new("×")
                            .size(18.0)
                            .color(egui::Color32::from_rgb(168, 176, 190)),
                    )
                    .frame(false)
                    .min_size(egui::vec2(24.0, 24.0)),
                );
                if close.clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                ui.add_space(4.0);
                let status = if self.connected {
                    "live"
                } else if self.has_snapshot {
                    "reconnecting"
                } else {
                    "waiting"
                };
                pill(ui, status, status_color);
            });
        });

        // The whole left side of the title bar is a drag handle. Starting the
        // drag on the initial press is what makes ViewportCommand::StartDrag
        // reliable on Windows. The right 140 px stay reserved for status and
        // close so the close button keeps working.
        let drag_width = (available.width() - 140.0).max(0.0);
        let drag_rect = egui::Rect::from_min_size(
            available.min,
            egui::vec2(drag_width, header.response.rect.height().max(28.0)),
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
    }

    fn run_card(&self, ui: &mut egui::Ui, run: &RunSummary) {
        egui::Frame::new()
            .fill(egui::Color32::from_rgba_unmultiplied(255, 255, 255, 7))
            .stroke(egui::Stroke::new(
                1.0,
                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 12),
            ))
            .corner_radius(14)
            .inner_margin(egui::Margin::symmetric(12, 11))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let title = truncate(&run.title, 34);
                    ui.label(
                        egui::RichText::new(title)
                            .strong()
                            .size(14.5)
                            .color(egui::Color32::from_rgb(238, 242, 248)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = match &run.progress {
                            Some(progress) => match progress.percent() {
                                Some(percent) => format!("{percent:.0}%"),
                                None => "working".to_string(),
                            },
                            None => "working".to_string(),
                        };
                        pill(ui, &label, accent());
                    });
                });

                ui.add_space(5.0);
                match &run.progress {
                    Some(progress) => match progress.fraction() {
                        Some(fraction) => {
                            let total = progress.total.unwrap_or_default();
                            let unit = progress.unit.as_deref().unwrap_or("");
                            let text = if unit.is_empty() {
                                format!("{} / {}", progress.current, total)
                            } else {
                                format!("{} / {} {}", progress.current, total, unit)
                            };
                            ui.add(
                                egui::ProgressBar::new(fraction)
                                    .fill(accent())
                                    .corner_radius(6)
                                    .text(egui::RichText::new(text).small()),
                            );
                        }
                        None => {
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new().size(14.0).color(accent()));
                                let count = progress.current;
                                let text = if count > 0 {
                                    format!(
                                        "{count} {} processed",
                                        progress.unit.as_deref().unwrap_or("steps")
                                    )
                                } else {
                                    "working…".to_string()
                                };
                                ui.label(egui::RichText::new(text).small().color(muted()));
                            });
                        }
                    },
                    None => {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(14.0).color(accent()));
                            ui.label(egui::RichText::new("working…").small().color(muted()));
                        });
                    }
                }

                if !run.message.trim().is_empty() && run.message != run.title {
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(truncate(&run.message, 72))
                                .small()
                                .color(egui::Color32::from_rgb(160, 169, 184)),
                        )
                        .truncate(),
                    );
                }
            });
    }

    fn finished_state(&self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(18.0);
            if let Some(run) = self.last_finished() {
                let (color, text) = match run.status {
                    RunStatus::Completed => (egui::Color32::from_rgb(74, 222, 128), "Finished"),
                    RunStatus::Failed => (egui::Color32::from_rgb(248, 113, 113), "Failed"),
                    RunStatus::Running => (muted(), ""),
                };
                let (badge, _) =
                    ui.allocate_exact_size(egui::vec2(38.0, 38.0), egui::Sense::hover());
                ui.painter()
                    .circle_filled(badge.center(), 19.0, color.gamma_multiply(0.16));
                draw_status_icon(ui.painter(), badge.center(), &run.status, color);
                ui.add_space(5.0);
                ui.label(
                    egui::RichText::new(text)
                        .strong()
                        .size(14.5)
                        .color(egui::Color32::from_rgb(232, 236, 244)),
                );
                ui.label(
                    egui::RichText::new(truncate(&run.title, 44))
                        .small()
                        .color(muted()),
                );
                if let Some(ended) = run.ended_at {
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(format_ago(ended))
                            .small()
                            .color(egui::Color32::from_rgb(126, 134, 150)),
                    );
                }
            } else {
                ui.add(egui::Spinner::new().color(accent()));
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("No active tasks")
                        .small()
                        .color(muted()),
                );
            }
        });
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

/// Ask DWM to round the opaque window natively (Windows 11). No layered alpha
/// is involved: the OS shapes the window itself.
#[cfg(windows)]
fn enable_native_rounding(hwnd: isize) -> bool {
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
    };
    let preference: i32 = DWMWCP_ROUND;
    let result = unsafe {
        DwmSetWindowAttribute(
            hwnd as _,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &preference as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        )
    };
    if result < 0 {
        debug!(%hwnd, %result, "DWM window rounding unavailable; using window region");
        false
    } else {
        true
    }
}

#[cfg(windows)]
fn apply_round_region(hwnd: isize, width: i32, height: i32, radius: i32) {
    use windows_sys::Win32::Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn};
    let diameter = radius * 2;
    let region = unsafe { CreateRoundRectRgn(0, 0, width + 1, height + 1, diameter, diameter) };
    if region.is_null() {
        return;
    }
    let accepted = unsafe { SetWindowRgn(hwnd as _, region, 1) };
    if accepted == 0 {
        unsafe {
            DeleteObject(region as _);
        }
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

fn accent() -> egui::Color32 {
    egui::Color32::from_rgb(56, 189, 248)
}

/// Draws the iProgress gauge `i` (dot, track and fill) centred on `center`.
/// Geometry follows `brand/masters/iprogress-symbol.svg` (bare i, 256 grid),
/// scaled to about 21 px tall so it sits level with the title-bar text.
fn draw_brand_mark(painter: &egui::Painter, center: egui::Pos2) {
    let scale = 21.0 / 159.0;
    let origin_x = center.x - 128.0 * scale;
    let origin_y = center.y - 126.5 * scale;
    let x = |v: f32| origin_x + v * scale;
    let y = |v: f32| origin_y + v * scale;

    let track = egui::Rect::from_min_max(
        egui::pos2(x(103.0), y(106.0)),
        egui::pos2(x(153.0), y(206.0)),
    );
    painter.rect_filled(
        track,
        egui::CornerRadius::same(3),
        egui::Color32::from_rgb(59, 74, 102),
    );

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
        egui::Color32::from_rgb(241, 245, 250),
    );

    painter.circle_filled(egui::pos2(x(128.0), y(70.0)), 23.0 * scale, accent());
}

fn card_bg() -> egui::Color32 {
    egui::Color32::from_rgb(18, 22, 31)
}

fn card_border() -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(255, 255, 255, 18)
}

fn muted() -> egui::Color32 {
    egui::Color32::from_rgb(150, 158, 172)
}

fn draw_status_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    status: &RunStatus,
    color: egui::Color32,
) {
    let stroke = egui::Stroke::new(2.2, color);
    match status {
        RunStatus::Completed => {
            painter.line_segment(
                [
                    center + egui::vec2(-7.0, 0.0),
                    center + egui::vec2(-2.0, 5.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(-2.0, 5.0),
                    center + egui::vec2(7.0, -6.0),
                ],
                stroke,
            );
        }
        RunStatus::Failed => {
            painter.line_segment(
                [
                    center + egui::vec2(-5.0, -5.0),
                    center + egui::vec2(5.0, 5.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(5.0, -5.0),
                    center + egui::vec2(-5.0, 5.0),
                ],
                stroke,
            );
        }
        RunStatus::Running => {}
    }
}

fn pill(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    egui::Frame::new()
        .fill(egui::Color32::from_rgba_unmultiplied(
            color.r(),
            color.g(),
            color.b(),
            28,
        ))
        .corner_radius(9)
        .inner_margin(egui::Margin::symmetric(7, 3))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(10.5).color(color));
        });
}

fn truncate(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let mut out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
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

fn configure_style(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = egui::Color32::TRANSPARENT;
    style.visuals.window_fill = card_bg();
    style.visuals.extreme_bg_color = egui::Color32::from_rgb(10, 14, 20);
    style.visuals.selection.bg_fill = accent();
    style.visuals.override_text_color = Some(egui::Color32::from_rgb(225, 230, 238));
    // Labels must not swallow pointer presses in the title bar as text selection.
    style.interaction.selectable_labels = false;
    style.spacing.item_spacing = egui::vec2(8.0, 7.0);
    style.spacing.button_padding = egui::vec2(5.0, 3.0);
    ctx.set_style_of(egui::Theme::Dark, style);
}

/// Loads a Windows CJK font as a fallback so task titles in Chinese render
/// correctly. Failure is non-fatal: the built-in fonts remain in use.
fn install_cjk_font(ctx: &egui::Context) {
    #[cfg(windows)]
    {
        let candidates = [
            r"C:\Windows\Fonts\simhei.ttf",
            r"C:\Windows\Fonts\Deng.ttf",
            r"C:\Windows\Fonts\msyh.ttc",
        ];
        for path in candidates {
            let Ok(bytes) = std::fs::read(path) else {
                continue;
            };
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "cjk".to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                if let Some(list) = fonts.families.get_mut(&family) {
                    list.push("cjk".to_owned());
                }
            }
            ctx.set_fonts(fonts);
            debug!(path, "installed CJK fallback font");
            return;
        }
    }
    let _ = ctx;
}

fn spawn_sse_worker(tx: Sender<Update>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("iprogress-sse".to_string())
        .spawn(move || {
            let mut connected = false;
            loop {
                match stream_once(&tx, &mut connected) {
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

fn stream_once(tx: &Sender<Update>, connected: &mut bool) -> anyhow::Result<()> {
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
    }
    let reader = BufReader::new(response);
    let mut event_name = String::new();
    let mut data = String::new();
    for line in reader.lines() {
        let line = line?;
        if line.is_empty() {
            dispatch(tx, &event_name, &data);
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
