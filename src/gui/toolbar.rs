//! 顶部工具栏：麦克风/他人侦听快捷开关与电平条、会话状态、开始/停止、清除聊天框（D43/D44）。
//!
//! 顺序固定为「音量开关和音量条 → 流水线状态 → 开始/停止 → 清除 VRChat 聊天框」；
//! 版本号仍靠右。

use eframe::egui;

use crate::app::BivoxApp;
use crate::events::SessionState;
use crate::gui::meter::{self, AudioIcon, MeterSpec};
use crate::gui::theme;

/// 状态灯颜色。
fn state_color(state: SessionState) -> egui::Color32 {
    match state {
        SessionState::Idle => egui::Color32::GRAY,
        SessionState::Starting | SessionState::Stopping => theme::AMBER,
        SessionState::Running => theme::GREEN,
        SessionState::Failed => theme::RED,
    }
}

pub fn show(app: &mut BivoxApp, ui: &mut egui::Ui) {
    ui.add_space(4.0);

    let mut toggle_mic = false;
    let mut toggle_others = false;
    let mut start = false;
    let mut stop = false;
    let mut clear_chatbox = false;

    let state = app.state;
    let session_running = app.session.is_some();
    let osc_enabled = app.config.vrchat.osc.enabled;
    let mic_on = app.config.local.mic;
    let others_on = app.config.others.enabled;
    let mic_spec = MeterSpec {
        on: mic_on,
        level: app.mic_level,
        session_running,
    };
    let others_spec = MeterSpec {
        on: others_on,
        level: app.others_level,
        session_running,
    };
    let can_start = matches!(state, SessionState::Idle | SessionState::Failed);
    let can_stop = matches!(state, SessionState::Starting | SessionState::Running);

    ui.horizontal(|ui| {
        if meter::audio_group(ui, AudioIcon::Mic, mic_spec, "麦克风") {
            toggle_mic = true;
        }
        ui.add_space(14.0);
        if meter::audio_group(ui, AudioIcon::Listen, others_spec, "他人侦听") {
            toggle_others = true;
        }
        ui.separator();

        ui.colored_label(state_color(state), format!("● {}", state.label()));
        ui.separator();

        if ui
            .add_enabled(can_start, egui::Button::new("开始"))
            .clicked()
        {
            start = true;
        }
        if ui
            .add_enabled(can_stop, egui::Button::new("停止"))
            .clicked()
        {
            stop = true;
        }

        ui.separator();
        if ui
            .add_enabled(osc_enabled, egui::Button::new("清除 VRChat 聊天框"))
            .on_hover_text(
                "立即清空 VRChat 聊天框；聊天框里的历史句一并丢弃（界面字幕历史不受影响）",
            )
            .on_disabled_hover_text("先在「VRChat」页启用 OSC 聊天框")
            .clicked()
        {
            clear_chatbox = true;
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).weak());
        });
    });

    // 点击后再改状态：避免在绘制闭包里同时可变/不可变借用 app。
    if toggle_mic {
        app.set_local_mic(!mic_on);
    }
    if toggle_others {
        app.set_others_enabled(!others_on);
    }
    if start {
        let ctx = ui.ctx().clone();
        app.start_session(ctx);
    }
    if stop {
        app.stop_session();
    }
    if clear_chatbox {
        app.clear_chatbox();
    }

    ui.add_space(4.0);
}
