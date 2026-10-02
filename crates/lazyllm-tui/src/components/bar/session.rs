use ratatui::style::Color;

use crate::components::bar::BarModule;
use lazyllm_core::theme::Theme;

pub struct SessionModule {
    session_id: String,
    theme: Theme,
}

impl SessionModule {
    pub fn new(session_id: String, theme: Theme) -> Self {
        let display_id = if session_id.len() >= 6 {
            &session_id[..6]
        } else {
            &session_id
        };
        Self { session_id: display_id.to_string(), theme }
    }
}

impl BarModule for SessionModule {
    fn icon(&self) -> &str {
        crate::icons::ICON_SESSION
    }

    fn content(&self) -> String {
        format!("ID:{}", self.session_id)
    }

    fn color(&self, theme: &Theme) -> Color {
        theme.get_inactive()
    }
}
