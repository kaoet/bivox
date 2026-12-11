//! 翻译页：两条线路**共用**的翻译设置（D27/D38）。
//!
//! 本页编辑 `[translate] provider` / `model` / `granularity` / `show_source`；
//! 每条线路的翻译开关与目标语言在「自己」/「他人」页。
//! 引擎、粒度与显示原文改值即走类型化写回：`show_source` 只影响渲染、不参与配置指纹、
//! 改后立即生效；引擎与粒度变化会触发 D20（停旧会话 → 用新配置自动重启）。
//! 模型用「应用模型」按钮单独写回。

use eframe::egui;

use crate::app::{BivoxApp, Tab};
use crate::config::{DEFAULT_TRANSLATE_MODEL, TranslateGranularity, TranslateProvider};
use crate::gui::widgets;

/// 本页编辑的当前值（都来自共用的 `[translate]`）。
struct Current {
    provider: TranslateProvider,
    granularity: TranslateGranularity,
    show_source: bool,
}

fn current(app: &BivoxApp) -> Current {
    Current {
        provider: app.config.translate.provider,
        granularity: app.config.translate.granularity,
        show_source: app.config.translate.show_source,
    }
}

pub fn show(app: &mut BivoxApp, ui: &mut egui::Ui) {
    ui.heading("翻译");
    ui.label(
        egui::RichText::new(
            "本页只放两条线路共用的翻译设置。要不要翻译、译成什么语言，在「自己」「他人」页设置。",
        )
        .weak(),
    );
    widgets::error_line(ui, app.error_for(Tab::Translate));
    ui.add_space(8.0);

    let configured = current(app);

    let mut provider = configured.provider;
    let mut granularity = configured.granularity;
    let mut show_source = configured.show_source;

    ui.label(egui::RichText::new("翻译引擎").strong());
    ui.horizontal(|ui| {
        ui.radio_value(
            &mut provider,
            TranslateProvider::Bailian,
            "百炼云端（需要 API Key）",
        );
        ui.radio_value(
            &mut provider,
            TranslateProvider::Edge,
            "Edge 翻译（无需 API Key）",
        );
    });
    if provider == TranslateProvider::Edge {
        ui.label(
            egui::RichText::new(
                "使用微软 Edge 网页翻译接口，不需要账号或 API Key；该接口非官方，\
                 可能随时失效；翻译文本会发送到微软。",
            )
            .weak(),
        );
    }
    ui.add_space(6.0);

    if provider == TranslateProvider::Bailian {
        ui.horizontal(|ui| {
            ui.label("翻译模型");
            ui.add(
                egui::TextEdit::singleline(&mut app.drafts.translate_model)
                    .desired_width(380.0)
                    .hint_text(DEFAULT_TRANSLATE_MODEL),
            );
            let can_apply =
                app.translate_model_dirty() && !app.drafts.translate_model.trim().is_empty();
            if ui
                .add_enabled(can_apply, egui::Button::new("应用模型"))
                .clicked()
            {
                app.save_translate_model();
            }
            if ui.button("恢复默认").clicked() {
                app.drafts.translate_model = DEFAULT_TRANSLATE_MODEL.to_string();
                app.save_translate_model();
            }
            if app.translate_model_dirty() {
                widgets::dirty_mark(ui, true);
            }
        });
        ui.label(
            egui::RichText::new("模型需与百炼兼容接口一致；运行中应用会自动重启实时管线。").weak(),
        );
        ui.add_space(6.0);
    }

    ui.label("翻译粒度");
    ui.radio_value(
        &mut granularity,
        TranslateGranularity::Clause,
        "标点即翻（延迟低，句子可能偏碎）",
    );
    ui.radio_value(
        &mut granularity,
        TranslateGranularity::Sentence,
        "整句再翻（质量优先，延迟约一整句）",
    );

    ui.add_space(6.0);
    ui.checkbox(&mut show_source, "字幕同时显示原文（弱色小字）");

    if provider != configured.provider
        || granularity != configured.granularity
        || show_source != configured.show_source
    {
        app.update_translate_settings(provider, granularity, show_source);
    }
}
