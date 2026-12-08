//! 底部日志面板：显示内存中的最近日志（上限 5000 行，界面只渲染最近 500 行）。
//!
//! 展开/折叠由页签区域与日志面板之间的一条细箭头条控制（[`collapse_toggle`]，D7）；
//! 收起后这条箭头条落在窗口底部。

use eframe::egui;

use crate::app::BivoxApp;
use crate::gui::theme;
use crate::log_sink::LogLine;

/// 界面每帧最多渲染的行数（避免大量 label 拖慢立即模式）。
const VISIBLE_LINES: usize = 500;

/// 折叠/展开条的固定高度（很细但仍是整行宽度的大点击区）。
pub const TOGGLE_HEIGHT: f32 = 16.0;

/// 绘制日志内容（不含折叠条）。
pub fn show(app: &mut BivoxApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("日志").strong());
        ui.label(
            egui::RichText::new(format!(
                "{} 条（显示最近 {} 条）",
                app.log.len(),
                VISIBLE_LINES
            ))
            .weak(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(format!("目录：{}", app.paths.log_dir.display())).weak());
        });
    });

    egui::ScrollArea::vertical()
        .stick_to_bottom(true)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.style_mut().override_text_style = Some(egui::TextStyle::Monospace);
            let skip = app.log.len().saturating_sub(VISIBLE_LINES);
            for line in app.log.iter().skip(skip) {
                ui.label(render(ui, line));
            }
        });
}

/// 占满可用宽度的细折叠条：展开时显示向下箭头（收起），折叠时显示向上箭头（展开）。
///
/// 用线段手绘箭头，避免依赖字体里的几何图形字形；整条都能点击。
pub fn collapse_toggle(ui: &mut egui::Ui, expanded: bool) -> bool {
    let label = if expanded {
        "收起日志"
    } else {
        "展开日志"
    };
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), ui.available_height()),
        egui::Sense::click(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));

    if response.hovered() {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(2),
            ui.visuals().widgets.hovered.bg_fill,
        );
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    // 收起：箭头向下（面板向下收起）；展开：箭头向上。
    let dir = if expanded { 1.0 } else { -1.0 };
    let center = rect.center();
    let half_w = 6.0;
    let half_h = 2.5;
    let color = if response.hovered() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let stroke = egui::Stroke::new(1.5, color);
    let painter = ui.painter();
    painter.line_segment(
        [
            center + egui::vec2(-half_w, -half_h * dir),
            center + egui::vec2(0.0, half_h * dir),
        ],
        stroke,
    );
    painter.line_segment(
        [
            center + egui::vec2(0.0, half_h * dir),
            center + egui::vec2(half_w, -half_h * dir),
        ],
        stroke,
    );

    response.on_hover_text(label).clicked()
}

fn render(ui: &egui::Ui, line: &LogLine) -> egui::RichText {
    let color = match line.level {
        log::Level::Error => theme::RED,
        log::Level::Warn => theme::AMBER,
        log::Level::Info => ui.visuals().text_color(),
        log::Level::Debug | log::Level::Trace => egui::Color32::GRAY,
    };
    egui::RichText::new(format!("{} {:5} {}", line.time, line.level, line.message)).color(color)
}
