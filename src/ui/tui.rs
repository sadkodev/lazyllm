use std::io;
use std::sync::Arc;
use std::time::Duration;

use crossterm::event::{self, Event as CEvent};
use ratatui::Frame;

use crate::{application::ChatService, ui::components::header::HeaderData, util::Project};

use super::{
    components::{ChatArea, Header, InputArea, LayoutManager, StatusBar, View},
    handler::{EventHandler, TerminalManager},
};

pub struct Tui {
    terminal_manager: TerminalManager,
    input_area: InputArea,
    chat_area: ChatArea,
    header: Header,
    status_bar: StatusBar,
    current_view: View,
    //DEBUG: Remove this field
    #[allow(dead_code)]
    chat_service: Arc<ChatService>,
}

impl Tui {
    pub fn new(chat_service: Arc<ChatService>) -> io::Result<Self> {
        Ok(Self {
            terminal_manager: TerminalManager::new()?,
            input_area: InputArea::new(),
            chat_area: ChatArea::new(),
            header: Header {
                data: HeaderData {
                    provider: "ollama".to_string(),
                    model: "qwen3:4b".to_string(),
                    project: Project::new("lazyllm"),
                },
                loading: true,
            },
            status_bar: StatusBar {
                hint: "i: Insert | h: Help | q: Quit".to_string(),
            },
            current_view: View::Normal,
            chat_service,
        })
    }

    pub fn run(mut self) -> io::Result<()> {
        loop {
            self.render()?;

            if self.handle_events()? {
                break;
            }
        }
        self.shutdown()
    }

    fn render(&mut self) -> io::Result<()> {
        self.terminal_manager.terminal_mut().draw(|f| {
            Self::render_current_view(
                f,
                &self.current_view,
                &self.input_area,
                &self.chat_area,
                &self.header,
                &self.status_bar,
            )
        })?;
        Ok(())
    }

    fn render_current_view(
        f: &mut Frame,
        current_view: &View,
        input_area: &InputArea,
        chat_area: &ChatArea,
        header: &Header,
        status_bar: &StatusBar,
    ) {
        match current_view {
            View::Normal => {
                LayoutManager::render_main_ui(f, input_area, chat_area, header, status_bar);
            }
            View::Help => {
                LayoutManager::render_help_screen(f, Self::get_help_text());
            }
            View::Visual => {
                LayoutManager::render_main_ui(f, input_area, chat_area, header, status_bar)
            }
            View::WithPopup(popup_type) => LayoutManager::render_with_popup(
                f,
                input_area,
                chat_area,
                header,
                status_bar,
                &format!("Popup: {}", popup_type),
            ),

            View::Settings => {
                LayoutManager::render_main_ui(f, input_area, chat_area, header, status_bar)
            }
        }
    }

    // fn render_with_confirmation_modal(
    //     f: &mut Frame,
    //     input_area: &InputArea,
    //     chat_area: &ChatArea,
    //     header: &Header,
    //     status_bar: &StatusBar,
    //     message: &str,
    // ) {
    //     // Render base UI
    //     LayoutManager::render_main_ui(f, input_area, chat_area, header, status_bar);
    //
    //     // Render confirmation modal on top
    //     LayoutManager::render_with_popup(f, input_area, chat_area, header, status_bar, message);
    // }
    //
    // fn render_settings_view(
    //     f: &mut Frame,
    //     _input_area: &InputArea,
    //     _chat_area: &ChatArea,
    //     _header: &Header,
    //     _status_bar: &StatusBar,
    // ) {
    //     use ratatui::{
    //         style::{Color, Style},
    //         widgets::{Block, Borders, Paragraph},
    //     };
    //
    //     let settings_text = "Settings\n\n\
    //         Provider: Ollama\n\
    //         Model: llama2\n\
    //         Temperature: 0.7\n\n\
    //         Press Esc to return";
    //
    //     let settings = Paragraph::new(settings_text)
    //         .block(Block::default().title("Settings").borders(Borders::ALL))
    //         .style(Style::default().fg(Color::White));
    //
    //     f.render_widget(settings, f.area());
    // }

    fn handle_events(&mut self) -> io::Result<bool> {
        if event::poll(Duration::from_millis(100))? {
            if let CEvent::Key(key) = event::read()? {
                let should_quit = EventHandler::handle_key_event(
                    key,
                    &mut self.input_area,
                    &mut self.current_view,
                );

                self.update_status_bar();

                if should_quit {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn update_status_bar(&mut self) {
        let (_mode_text, hint_text) =
            EventHandler::update_status_hints(&self.input_area, &self.current_view);
        self.status_bar.hint = hint_text;
    }

    fn get_help_text() -> &'static str {
        "LazyLLM Help\n\n\
         Normal Mode:\n\
         - i: Enter Insert mode\n\
         - h: Show this help\n\
         - F1: Show info popup\n\
         - q: Quit\n\n\
         Insert Mode:\n\
         - Type your message\n\
         - Enter: Send message\n\
         - Esc: Return to Normal mode\n\n\
         Visual Mode:\n\
         - Select text with arrow keys\n\
         - y: Copy selection\n\
         - p: Paste\n\
         - Esc: Return to Normal mode\n\n\
         Press Esc to return to Normal mode"
    }

    fn shutdown(self) -> io::Result<()> {
        self.terminal_manager.shutdown()
    }
}
