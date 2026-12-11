//! 无 Key 引导窗口：说明需要 Key 的功能，提供「使用免费模式 / 填写 API Key / 取消」。

use eframe::egui;

use crate::app::{BivoxApp, Tab};
use crate::gui::theme;

enum Action {
    Free,
    Settings,
    Cancel,
}

pub fn show(app: &mut BivoxApp, ctx: &egui::Context) {
    let Some(guide) = app.key_guide else {
        return;
    };
    let features = guide.features;
    let missing = app.local_model_missing();
    let changes = app.free_mode_changes();
    let mut action = None;

    let modal = egui::Modal::new(egui::Id::unique("key_guide")).show(ctx, |ui| {
        ui.set_width(480.0);
        ui.heading("无法开始：需要百炼 API Key");
        ui.add_space(6.0);
        ui.label("以下功能需要百炼 API Key：");
        for label in features.labels() {
            ui.label(format!("• {label}"));
        }
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(
                "不填 Key 也可以使用：本地识别 + Edge 翻译（免费）+Edge 朗读（免费）。",
            )
            .weak(),
        );
        ui.add_space(8.0);

        if changes.is_empty() {
            ui.label("当前配置已经全部是免费档，直接关闭窗口即可。");
        } else {
            ui.label("「使用免费模式」只会修改以下配置，不会自动开始：");
            for change in &changes {
                ui.label(format!("• {change}"));
            }
        }

        if !missing.is_empty() {
            ui.add_space(6.0);
            ui.colored_label(
                theme::AMBER,
                format!(
                    "本地模型缺失：缺少 {}；免费模式不可用。",
                    missing.join("、")
                ),
            );
        }

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(missing.is_empty(), egui::Button::new("使用免费模式"))
                .clicked()
            {
                action = Some(Action::Free);
            }
            if ui.button("填写 API Key").clicked() {
                action = Some(Action::Settings);
            }
            if ui.button("取消").clicked() {
                action = Some(Action::Cancel);
            }
        });
    });

    let action = action.or_else(|| modal.should_close().then_some(Action::Cancel));
    match action {
        Some(Action::Free) => app.apply_free_mode(),
        Some(Action::Settings) => {
            app.key_guide = None;
            app.tab = Tab::Settings;
        }
        Some(Action::Cancel) => app.key_guide = None,
        None => {}
    }
    ctx.request_repaint();
}
