//! Smoke tests for overlays: every popup renders inside the overlay region,
//! on both a roomy and a cramped terminal, without panicking.

use lazyllm_core::config::IconConfig;
use lazyllm_core::events::{McpServerItem, ModelInfo};
use lazyllm_core::model::ModelProvider;
use lazyllm_core::security::RiskLevel;
use lazyllm_core::theme::Theme;
use lazyllm_tui::components::{
    ActionItem, ActionMenu, LayoutManager, McpPicker, ModelPicker, PermissionBar, SessionPicker,
    ShortcutPicker,
};
use ratatui::{Frame, Terminal, backend::TestBackend, layout::Rect};

fn screen(w: u16, h: u16, draw: impl FnOnce(&mut Frame, Rect)) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| {
        // Overlay region as the real layout gives it: everything above the
        // thinking bar / input / status bar.
        let region = Rect { height: f.area().height.saturating_sub(5), ..f.area() };
        draw(f, region)
    })
    .unwrap();
    let buf = term.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    if std::env::var("SHOW_OVERLAYS").is_ok() {
        println!("{out}");
    }
    out
}

fn sizes() -> [(u16, u16); 3] {
    [(120, 40), (60, 16), (20, 7)]
}

fn bottom_rows_untouched(out: &str, h: u16) {
    // The 5 rows below the region (thinking bar, input, status) stay blank.
    for line in out.lines().skip((h - 5) as usize) {
        assert!(line.trim().is_empty(), "overlay leaked below region:\n{out}");
    }
}

#[test]
fn action_menu_renders() {
    let theme = Theme::default();
    let menu = ActionMenu::new(
        "Actions",
        vec![
            ActionItem { label: "Explain".into(), command: "/explain".into(), description: "Explain selection".into() },
            ActionItem { label: "Copy".into(), command: "/copy".into(), description: "Copy to clipboard".into() },
        ],
    );
    for (w, h) in sizes() {
        let out = screen(w, h, |f, r| menu.render(f, r, &IconConfig::default(), &theme));
        bottom_rows_untouched(&out, h);
        if w >= 60 {
            assert!(out.contains("Explain") && out.contains("Actions"), "{out}");
        }
    }
}

#[test]
fn model_picker_renders_with_and_without_models() {
    let theme = Theme::default();
    let mut picker = ModelPicker::new();
    for (w, h) in sizes() {
        let out = screen(w, h, |f, r| picker.render(f, r, &theme));
        bottom_rows_untouched(&out, h);
    }
    picker.set_models(
        ModelProvider::Ollama,
        vec![
            ModelInfo { name: "qwen3-coder:30b".into(), context_length: Some(262_144) },
            ModelInfo { name: "llama3".into(), context_length: None },
        ],
    );
    picker.is_selecting_model = true;
    let out = screen(120, 40, |f, r| picker.render(f, r, &theme));
    assert!(out.contains("qwen3-coder:30b") && out.contains("262k ctx"), "{out}");
}

#[test]
fn session_and_mcp_pickers_render_empty_and_filled() {
    let theme = Theme::default();
    let mut sessions = SessionPicker::new();
    let mut mcp = McpPicker::new();
    for (w, h) in sizes() {
        let out = screen(w, h, |f, r| sessions.render(f, r, &theme));
        bottom_rows_untouched(&out, h);
        let out = screen(w, h, |f, r| mcp.render(f, r, &theme));
        bottom_rows_untouched(&out, h);
    }
    mcp.set_servers(vec![McpServerItem {
        name: "github".into(),
        transport: "http".into(),
        url: "http://localhost:3000/mcp".into(),
        connected: true,
        tool_count: 12,
    }]);
    let out = screen(120, 40, |f, r| mcp.render(f, r, &theme));
    assert!(out.contains("github") && out.contains("1/1 connected"), "{out}");
}

#[test]
fn shortcut_picker_and_prompts_render() {
    let theme = Theme::default();
    let mut shortcuts = ShortcutPicker::new();
    let perm = PermissionBar::new("shell_command".into(), "rm -rf target".into(), RiskLevel::High);
    let input = "cargo build --release".to_string();
    for (w, h) in sizes() {
        let out = screen(w, h, |f, r| shortcuts.render(f, r, &theme, &IconConfig::default(), &[]));
        bottom_rows_untouched(&out, h);
        let out = screen(w, h, |f, r| perm.render(f, r, &theme));
        bottom_rows_untouched(&out, h);
        let out = screen(w, h, |f, r| {
            LayoutManager::render_confirmation_popup(f, r, Some(&input), "shell", &theme)
        });
        bottom_rows_untouched(&out, h);
        let out = screen(w, h, |f, r| LayoutManager::render_quit_popup(f, r, &theme));
        bottom_rows_untouched(&out, h);
    }
}

#[test]
fn content_windows_render_inside_the_overlay_region() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use lazyllm_tui::components::activity::ActivityLog;
    use lazyllm_tui::window::lines::{LineBuffer, LineStyle};
    use lazyllm_tui::window::panes::{ActionLog, ActionsPane, ActivityPane, ChangesPane, TextPane};
    use lazyllm_tui::window::{Pane, PaneCx};

    let theme = Theme::default();
    let text = (0..200).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
    let mut actions = ActionLog::default();
    for i in 0..30 {
        actions.record(&format!("tool{i}"), "ok", false, 3, None);
    }
    let explanation = LineBuffer::from_text("streamed", LineStyle::Normal);
    let mut activity = ActivityLog::new();
    activity.begin("m", None);
    activity.on_reasoning("thinking hard");
    let cx = PaneCx { theme: &theme, activity: &activity, actions: &actions, explanation: &explanation, journal: None };

    // A document opens at the top and scrolls with the cursor.
    let mut help = TextPane::help("Help", &text);
    let out = screen(120, 40, |f, r| help.render(f, r, &cx));
    assert!(out.contains("line 0") && !out.contains("line 199"), "{out}");
    for _ in 0..60 {
        help.handle_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE), &cx);
    }
    let out = screen(120, 40, |f, r| help.render(f, r, &cx));
    assert!(out.contains("line 60") && !out.contains("line 0 "), "{out}");

    // A log opens at the tail, newest entry at the bottom.
    let mut pane = ActionsPane::default();
    let out = screen(120, 40, |f, r| pane.render(f, r, &cx));
    let last = out.find("tool29").expect("newest entry visible");
    let prev = out.find("tool28").expect("previous entry visible");
    assert!(prev < last, "newest entry should be below older ones");

    // Every window stays inside the overlay region on any terminal size.
    for (w, h) in sizes() {
        let out = screen(w, h, |f, r| TextPane::help("Help", &text).render(f, r, &cx));
        bottom_rows_untouched(&out, h);
        let out = screen(w, h, |f, r| ActionsPane::default().render(f, r, &cx));
        bottom_rows_untouched(&out, h);
        let out = screen(w, h, |f, r| ActivityPane::default().render(f, r, &cx));
        bottom_rows_untouched(&out, h);
        let out = screen(w, h, |f, r| TextPane::explanation().render(f, r, &cx));
        bottom_rows_untouched(&out, h);
        let out = screen(w, h, |f, r| ChangesPane::default().render(f, r, &cx));
        bottom_rows_untouched(&out, h);
    }
}

mod chrome {
    use super::*;
    use lazyllm_core::config::LinebarConfig;
    use lazyllm_core::mode::AgentMode;
    use lazyllm_tui::components::header::{CallStatus, HeaderData, HEADER_ROWS};
    use lazyllm_tui::components::{Header, StatusBar, TuiMode};

    fn header() -> Header {
        Header {
            data: HeaderData {
                name: "LazyLLM".into(),
                version: "0.9.15".into(),
                model: "qwen3-coder:30b".into(),
                agents_count: 3,
                skills_count: 7,
                mcp_count: 2,
                status: CallStatus::Idle,
                spinner_frame: 0,
                nvim_connected: true,
                active_agent: Some("reviewer".into()),
                agent_mode: AgentMode::Build,
            },
            theme: Theme::default(),
            icons: IconConfig::default(),
            nvim_integration: true,
        }
    }

    fn status_bar(hint: &str) -> StatusBar {
        StatusBar {
            mode: TuiMode::Insert,
            mode_label: None,
            hint: hint.into(),
            session_id: "0123456789".into(),
            pwd: "/mnt/nvme-1/labs/lazyllm/crates/lazyllm-tui".into(),
            git_branch: "ui-overlays".into(),
            input_tokens: 0,
            output_tokens: 0,
            context_tokens: 45_400,
            max_context_tokens: 128_000,
            theme: Theme::default(),
            config: LinebarConfig::default(),
            icons: IconConfig::default(),
            streaming_chars: 0,
            is_streaming: false,
            workspace: String::new(),
        }
    }

    #[test]
    fn header_and_status_bar_fit_on_wide_and_narrow_terminals() {
        let h = header();
        let sb = status_bar("Enter: Send | Shift+Enter: NewLine | Esc: Normal");
        for w in [140u16, 80, 50] {
            let out = screen(w, HEADER_ROWS + 6, |f, _| {
                let a = f.area();
                h.render(f, Rect { height: HEADER_ROWS, ..a });
                sb.render(f, Rect { y: a.height - 1, height: 1, ..a });
            });
            let status_line = out.lines().last().unwrap();
            assert!(status_line.contains("INSERT"), "{out}");
            assert!(status_line.contains("45.4K/128.0K"), "{out}");
            assert!(!status_line.contains("rust 1.85") && !status_line.contains("ID:"), "{out}");
            assert!(out.lines().next().unwrap().contains("BUILD"), "{out}");
        }
    }
}
