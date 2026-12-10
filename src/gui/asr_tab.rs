//! 语音识别页：两条线路**共用**的识别引擎、云端模型与预编译热词（D22/D31/D32/D38）。
//!
//! 本页编辑 `[asr] provider`、`model` 与 `hotwords`；语言列表属于各条线路，在「自己」/「他人」页。
//! 本地引擎只用中英、不支持热词，所以模型与热词只在选「百炼云端」时显示。
//! 改动只写本页草稿，点右上角「保存」后由 `BivoxApp::save_asr_tab` 合并成一次
//! 类型化写回（一次校验 + 一份 `.bak`）；「放弃更改」恢复配置文件里的值。
//! 运行中保存会按 D20 重启实时管线；热词列表在下一次会话启动时
//! 自动创建/更新为百炼预编译热词列表（D31）。
//!
//! 布局只用 `ui.horizontal` 与 `ScrollArea`，不用 [`egui::Grid`]：Grid 会触发
//! multi-pass，而 eframe 的 `__screenshot` 调试特性会抓到空帧。

use eframe::egui;

use crate::app::{BivoxApp, Tab};
use crate::config::{AsrProvider, DEFAULT_ASR_MODEL, MAX_ASR_HOTWORDS, normalize_hotwords};
use crate::gui::{theme, widgets};

pub fn show(app: &mut BivoxApp, ui: &mut egui::Ui) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .id_salt("asr_tab_scroll")
        .show(ui, |ui| show_content(app, ui));
}

fn show_content(app: &mut BivoxApp, ui: &mut egui::Ui) {
    // Tab 级操作：保存 / 放弃更改 作用于「引擎 + 模型 + 热词」
    let action = widgets::save_bar(ui, "语音识别", app.asr_tab_dirty());
    if action.save {
        app.save_asr_tab();
    }
    if action.reset {
        app.reset_asr_tab();
    }
    widgets::error_line(ui, app.error_for(Tab::Asr));
    ui.label(
        egui::RichText::new(
            "本页只放两条线路共用的部分：识别引擎与云端模型/热词。语言列表在「自己」「他人」页。",
        )
        .weak(),
    );

    ui.add_space(8.0);
    show_provider(app, ui);

    if app.drafts.asr.provider == AsrProvider::Bailian {
        ui.add_space(10.0);
        show_model(app, ui);
        ui.add_space(10.0);
        show_hotwords(app, ui);
    } else {
        ui.add_space(10.0);
        show_local_model(app, ui);
    }
    ui.add_space(8.0);
}

/// 「识别引擎」：本地模型 / 百炼云端。
fn show_provider(app: &mut BivoxApp, ui: &mut egui::Ui) {
    ui.label(egui::RichText::new("识别引擎").strong());
    ui.horizontal(|ui| {
        ui.radio_value(
            &mut app.drafts.asr.provider,
            AsrProvider::Local,
            "本地模型（离线、中英）",
        );
        ui.radio_value(
            &mut app.drafts.asr.provider,
            AsrProvider::Bailian,
            "百炼云端（多语种）",
        );
    });
    ui.label(
        egui::RichText::new(
            "本地模型随程序分发，不联网、不需要 API Key、不支持热词，只识别中文与英文；\
             百炼云端支持多语种与预编译热词，需要 API Key。",
        )
        .weak(),
    );
}

/// 本地档：只显示模型目录与文件是否齐备（不能编辑）。
fn show_local_model(app: &BivoxApp, ui: &mut egui::Ui) {
    let dir = app.config.local_asr_model_dir();
    ui.label(egui::RichText::new("本地模型").strong());
    ui.label(
        egui::RichText::new(format!("目录：{}", dir.display()))
            .weak()
            .small(),
    );
    let missing: Vec<&str> = [
        "tokens.txt",
        "encoder.int8.onnx",
        "decoder.onnx",
        "joiner.int8.onnx",
    ]
    .into_iter()
    .filter(|name| !dir.join(name).exists())
    .collect();
    if missing.is_empty() {
        ui.colored_label(theme::GREEN, "模型文件就绪");
    } else {
        ui.colored_label(
            theme::AMBER,
            format!(
                "模型文件不完整：缺少 {}；发布包应把模型放在该目录",
                missing.join("、")
            ),
        );
    }

    // 本地模型只认中英：语言列表在「自己」「他人」页，这里只提示不会生效的语种。
    let mut unsupported: Vec<&str> = app
        .config
        .local
        .languages
        .iter()
        .chain(app.config.others.languages.iter())
        .map(String::as_str)
        .filter(|code| !matches!(*code, "zh" | "en"))
        .collect();
    unsupported.sort_unstable();
    unsupported.dedup();
    if !unsupported.is_empty() {
        ui.colored_label(
            theme::AMBER,
            format!(
                "本地模型只识别中文与英文，这些语种不会被识别：{}；改用百炼云端或删掉它们",
                unsupported.join("、")
            ),
        );
    }
}

/// 「云端模型」：单行输入框 + 恢复默认（仅百炼档）。
fn show_model(app: &mut BivoxApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label("云端模型");
        ui.add(egui::TextEdit::singleline(&mut app.drafts.asr.model).desired_width(380.0));
        if ui.button("恢复默认").clicked() {
            app.drafts.asr.model = DEFAULT_ASR_MODEL.to_string();
        }
    });
    ui.label(
        egui::RichText::new(
            "模型需与百炼支持的实时识别模型一致；更换模型会重建对应的预编译热词列表。",
        )
        .weak(),
    );
}

/// 「预编译热词」：多行文本（一行一个）；标题右侧显示归一化后的条数 / 上限。
fn show_hotwords(app: &mut BivoxApp, ui: &mut egui::Ui) {
    let lines: Vec<String> = app
        .drafts
        .asr
        .hotwords
        .lines()
        .map(str::to_string)
        .collect();
    let count = normalize_hotwords(&lines).len();
    let over_limit = count > MAX_ASR_HOTWORDS;

    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("预编译热词").strong());
        let counter = egui::RichText::new(format!("({count}/{MAX_ASR_HOTWORDS})")).small();
        if over_limit {
            ui.colored_label(theme::RED, counter);
        } else {
            ui.label(counter.weak());
        }
    });
    ui.add(
        egui::TextEdit::multiline(&mut app.drafts.asr.hotwords)
            .desired_rows(6)
            .desired_width(f32::INFINITY)
            .hint_text("一行一个热词，例如：原神"),
    );
}
