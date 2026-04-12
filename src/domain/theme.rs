use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Theme {
    pub name: String,
    pub colors: ThemeColors,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ThemeColors {
    pub background: [u8; 3],
    pub foreground: [u8; 3],
    pub accent_primary: [u8; 3],
    pub accent_secondary: [u8; 3],
    pub border: [u8; 3],
    pub success: [u8; 3],
    pub error: [u8; 3],
    pub warning: [u8; 3],
    pub inactive: Option<[u8; 3]>,
    pub highlight: Option<[u8; 3]>,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            name: "ocean-dark".to_string(),
            colors: ThemeColors {
                background: [15, 20, 25],
                foreground: [200, 210, 220],
                accent_primary: [100, 150, 255],
                accent_secondary: [150, 100, 255],
                border: [60, 70, 80],
                success: [100, 255, 150],
                error: [255, 100, 100],
                warning: [255, 200, 100],
                inactive: None,
                highlight: None,
            },
        }
    }
}

impl Theme {
    pub fn to_ratatui_color(rgb: [u8; 3]) -> ratatui::style::Color {
        ratatui::style::Color::Rgb(rgb[0], rgb[1], rgb[2])
    }

    pub fn get_inactive(&self) -> ratatui::style::Color {
        self.colors
            .inactive
            .map(Self::to_ratatui_color)
            .unwrap_or(ratatui::style::Color::DarkGray)
    }

    pub fn get_highlight(&self) -> ratatui::style::Color {
        self.colors
            .highlight
            .map(Self::to_ratatui_color)
            .unwrap_or(Self::to_ratatui_color(self.colors.accent_primary))
    }
}
