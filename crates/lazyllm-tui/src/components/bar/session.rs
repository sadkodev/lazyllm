use ratatui::style::Color;

use crate::components::bar::BarModule;
use lazyllm_core::theme::Theme;

pub struct SessionModule<'a> {
    session_id: &'a str,
}

impl<'a> SessionModule<'a> {
    pub fn new(session_id: &'a str) -> Self {
        // Session ids are ASCII (uuid); `get` keeps this panic-free anyway.
        let display_id = session_id.get(..6).unwrap_or(session_id);
        Self { session_id: display_id }
    }
}

impl BarModule for SessionModule<'_> {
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
