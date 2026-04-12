pub enum AppEvent {
    Input(crossterm::event::KeyEvent),
    Paste(String),
    Mouse(crossterm::event::MouseEvent),
    LlmResponseChunk(String),
    LlmResponseEnd {
        input_tokens: u32,
        output_tokens: u32,
    },
    StopSignal,
    SendMessage(String),
    OpenModelPicker,
    OpenSessions,
    NewSession,
    DeleteSession,
    ParallelActionRequest {
        command: String,
        context: String,
    },
    ParallelActionUpdate(String),
    ParallelActionEnd,
    Error(String),
    Tick,
}
