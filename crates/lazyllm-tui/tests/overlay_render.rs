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
fn text_popups_render_and_report_visible_rows() {
    let theme = Theme::default();
    let text = (0..200).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
    let mut rows = 0;
    let out = screen(120, 40, |f, r| {
        rows = LayoutManager::render_text_popup(f, r, "Help", &text, 10, &theme);
    });
    assert!(rows > 10 && rows < 35, "rows={rows}");
    assert!(out.contains("line 10") && !out.contains("line 9\n"), "{out}");

    let out = screen(120, 40, |f, r| LayoutManager::render_agent_action_popup(f, r, &text, &theme));
    // Tail mode: newest line visible, at the bottom of the popup.
    assert!(out.contains("line 199"), "{out}");
    let pos_last = out.find("line 199").unwrap();
    let pos_prev = out.find("line 198").unwrap();
    assert!(pos_prev < pos_last, "newest line should be below older ones");
}
