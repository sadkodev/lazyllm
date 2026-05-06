use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Color, Style},
    widgets::Paragraph,
};

/// Renders a dim centered hint line below a popup area if there is room.
pub fn render_footer_hint(
    f: &mut Frame,
    outer_area: Rect,
    picker_area: Rect,
    text: &str,
    color: Color,
) {
    if picker_area.y + picker_area.height < outer_area.height {
        let footer = Paragraph::new(text)
            .style(Style::default().fg(color))
            .alignment(Alignment::Center);
        let footer_area = Rect {
            x: picker_area.x,
            y: picker_area.y + picker_area.height,
            width: picker_area.width,
            height: 1,
        };
        f.render_widget(footer, footer_area);
    }
}
