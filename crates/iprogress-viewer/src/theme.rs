//! Viewer color themes and persisted light/dark preference.
//!
//! The dark palette is built directly on the brand Ink / Sky / Mist colors.
//! The light palette keeps the same hue family while raising contrast for
//! small accent text on pale surfaces.

use eframe::egui::{self, Color32};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const THEME_FILE_NAME: &str = "viewer-theme";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            _ => None,
        }
    }

    pub fn preference(self) -> egui::ThemePreference {
        match self {
            Self::Dark => egui::ThemePreference::Dark,
            Self::Light => egui::ThemePreference::Light,
        }
    }

    pub fn palette(self) -> Palette {
        match self {
            Self::Dark => Palette::dark(),
            Self::Light => Palette::light(),
        }
    }
}

/// All semantic colors used by the viewer.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg: Color32,
    pub border: Color32,
    pub surface: Color32,
    pub surface_border: Color32,
    pub card_shadow: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub progress_fill: Color32,
    pub progress_track: Color32,
    pub progress_gloss: Color32,
    pub success: Color32,
    pub danger: Color32,
    pub warning: Color32,
    pub neutral: Color32,
    pub brand_track: Color32,
    pub brand_fill: Color32,
    pub brand_dot: Color32,
    pub control_hover: Color32,
    pub close_hover: Color32,
    pub pill_alpha: u8,
    pub badge_fill_alpha: u8,
    pub badge_ring_alpha: u8,
}

impl Palette {
    fn dark() -> Self {
        Self {
            bg: Color32::from_rgb(18, 22, 31), // Ink #12161F
            border: Color32::from_rgba_unmultiplied(255, 255, 255, 18),
            surface: Color32::from_rgb(25, 31, 43),
            surface_border: Color32::from_rgba_unmultiplied(255, 255, 255, 16),
            card_shadow: Color32::from_rgba_unmultiplied(0, 0, 0, 64),
            text_primary: Color32::from_rgb(241, 245, 250), // Mist #F1F5FA
            text_secondary: Color32::from_rgb(169, 180, 196),
            text_muted: Color32::from_rgb(126, 138, 160),
            accent: Color32::from_rgb(56, 189, 248), // Sky #38BDF8
            progress_fill: Color32::from_rgb(56, 189, 248),
            progress_track: Color32::from_rgb(38, 49, 68),
            progress_gloss: Color32::from_rgba_unmultiplied(255, 255, 255, 36),
            success: Color32::from_rgb(74, 222, 128),
            danger: Color32::from_rgb(248, 113, 113),
            warning: Color32::from_rgb(251, 191, 36),
            neutral: Color32::from_rgb(148, 163, 184),
            brand_track: Color32::from_rgb(59, 74, 102), // Slate #3B4A66
            brand_fill: Color32::from_rgb(241, 245, 250), // Mist #F1F5FA
            brand_dot: Color32::from_rgb(56, 189, 248),  // Sky #38BDF8
            control_hover: Color32::from_rgb(37, 40, 49),
            close_hover: Color32::from_rgb(50, 35, 42),
            pill_alpha: 30,
            badge_fill_alpha: 38,
            badge_ring_alpha: 88,
        }
    }

    fn light() -> Self {
        Self {
            bg: Color32::from_rgb(241, 245, 250), // Mist #F1F5FA
            border: Color32::from_rgb(207, 218, 231),
            surface: Color32::from_rgb(255, 255, 255),
            surface_border: Color32::from_rgb(221, 229, 239),
            card_shadow: Color32::from_rgba_unmultiplied(15, 23, 42, 24),
            text_primary: Color32::from_rgb(18, 22, 31), // Ink #12161F
            text_secondary: Color32::from_rgb(71, 85, 105),
            text_muted: Color32::from_rgb(91, 104, 122),
            accent: Color32::from_rgb(3, 105, 161),
            progress_fill: Color32::from_rgb(14, 165, 233),
            progress_track: Color32::from_rgb(214, 226, 240),
            progress_gloss: Color32::from_rgba_unmultiplied(255, 255, 255, 110),
            success: Color32::from_rgb(21, 128, 61),
            danger: Color32::from_rgb(220, 38, 38),
            warning: Color32::from_rgb(180, 83, 9),
            neutral: Color32::from_rgb(100, 116, 139),
            brand_track: Color32::from_rgb(197, 208, 223),
            brand_fill: Color32::from_rgb(18, 22, 31),
            brand_dot: Color32::from_rgb(2, 132, 199),
            control_hover: Color32::from_rgb(220, 225, 233),
            close_hover: Color32::from_rgb(240, 223, 226),
            pill_alpha: 28,
            badge_fill_alpha: 30,
            badge_ring_alpha: 70,
        }
    }
}

pub fn default_theme_path() -> PathBuf {
    iprogress_core::data_dir().join(THEME_FILE_NAME)
}

pub fn load_theme(path: &Path) -> ThemeMode {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| ThemeMode::parse(&raw))
        .unwrap_or_default()
}

pub fn save_theme(path: &Path, mode: ThemeMode) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, format!("{}\n", mode.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_mode_round_trips_through_text() {
        assert_eq!(ThemeMode::parse("dark\n"), Some(ThemeMode::Dark));
        assert_eq!(ThemeMode::parse("  LIGHT "), Some(ThemeMode::Light));
        assert_eq!(ThemeMode::parse("sepia"), None);
        assert_eq!(ThemeMode::Dark.toggled(), ThemeMode::Light);
        assert_eq!(ThemeMode::Light.toggled(), ThemeMode::Dark);
    }

    #[test]
    fn theme_preference_persists_on_disk() {
        let dir = std::env::temp_dir().join(format!(
            "iprogress-viewer-theme-test-{}",
            std::process::id()
        ));
        let path = dir.join("viewer-theme");
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(load_theme(&path), ThemeMode::Dark);
        save_theme(&path, ThemeMode::Light).unwrap();
        assert_eq!(load_theme(&path), ThemeMode::Light);
        save_theme(&path, ThemeMode::Dark).unwrap();
        assert_eq!(load_theme(&path), ThemeMode::Dark);

        fs::write(&path, "unknown").unwrap();
        assert_eq!(load_theme(&path), ThemeMode::Dark);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn palettes_are_distinct_and_brand_aligned() {
        let dark = ThemeMode::Dark.palette();
        let light = ThemeMode::Light.palette();
        assert_ne!(dark.bg, light.bg);
        assert_ne!(dark.text_primary, light.text_primary);
        assert_eq!(dark.accent, Color32::from_rgb(56, 189, 248));
        assert_eq!(light.bg, Color32::from_rgb(241, 245, 250));
    }
}
