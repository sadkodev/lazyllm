pub enum AppEvent {
    Input(crossterm::event::KeyEvent),
    Paste(String),
    Mouse(crossterm::event::MouseEvent),
    LlmResponseChunk(String),
    LlmResponseEnd { input_tokens: u32, output_tokens: u32 },
    SendMessage(String),
    OpenModelPicker,
    ParallelActionRequest { command: String, context: String },
    ParallelActionUpdate(String),
    ParallelActionEnd,
    Error(String),
    Tick,
}
