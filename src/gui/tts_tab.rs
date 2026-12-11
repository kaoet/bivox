//! 语音合成页：页头（保存/放弃更改）、中文方言选择、布局编排与自定义音色草稿的增删保存
//! （D11/D22/D29，见 docs/decisions.md）。
//!
//! 页面按职责拆成三个文件：
//! - 本文件：页头、中文方言、两栏布局编排、自定义音色草稿列表的选中/新增/删除与保存；
//! - `tts_current_voice`：顶部「当前音色」选择（现有音色 / 自定义音色）；
//! - `tts_voice_editor`：自定义音色的样本编辑、拖拽排序与语速滑条。
//!
//! 顶部编辑合成模型、选择「当前音色」与中文方言：现有音色（输入框，填内置音色名或任意 voice_id）
//! 或自定义音色（下拉，写 `custom:<键名>`），右上角「保存」同时写回 `[tts] model`、`voice`、
//! `dialect` 与 `custom_voices`。
//! 下方左栏是自定义音色草稿列表，右栏编辑选中音色：显示名、配置键名、语言声线、样例音频
//! 与每个样本的语速。
//! 草稿只在点「保存」后写回（`[tts.custom_voices]`，同时校验并备份）；
//! 保存后自动重载配置（运行中会按 D20 自动重启实时管线）。

use std::collections::HashSet;

use eframe::egui;

use crate::app::{BivoxApp, Tab};
use crate::client::edge_voices;
use crate::config::{DEFAULT_SAMPLE_RATE, DEFAULT_TTS_MODEL, TtsGranularity, TtsProvider};
use crate::gui::{tts_current_voice, tts_voice_editor, widgets};
use crate::language::{CLONING_LANGUAGES, language_display_name};
use crate::voice::editor::{SampleDraft, VoiceDraft};

pub fn show(app: &mut BivoxApp, ui: &mut egui::Ui) {
    // Tab 级操作：保存 / 放弃更改 作用于「当前音色 + 自定义音色草稿」全部改动
    let action = widgets::save_bar(ui, "语音合成", app.tts_tab_dirty());
    if action.save {
        app.save_tts_tab();
    }
    if action.reset {
        app.reset_tts_tab();
    }
    widgets::error_line(ui, app.error_for(Tab::Tts));
    ui.label(
        egui::RichText::new(
            "上方选择合成模型、当前音色与中文方言；下方编辑自定义音色。改动后点右上角「保存」\
             一次保存（运行中会自动重启实时管线），或点「放弃更改」还原。",
        )
        .weak(),
    );
    ui.add_space(6.0);

    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("合成引擎").strong());
        ui.radio_value(
            &mut app.drafts.tts.provider,
            TtsProvider::Bailian,
            "百炼云端（需要 API Key）",
        );
        ui.radio_value(
            &mut app.drafts.tts.provider,
            TtsProvider::Edge,
            "Edge 朗读（无需 API Key）",
        );
    });
    ui.add_space(6.0);

    if app.drafts.tts.provider == TtsProvider::Edge {
        show_edge_voices(app, ui);
        return;
    }

    ui.horizontal(|ui| {
        ui.label("合成模型");
        ui.add(
            egui::TextEdit::singleline(&mut app.drafts.tts.model)
                .desired_width(380.0)
                .hint_text(DEFAULT_TTS_MODEL),
        );
        if ui.button("恢复默认").clicked() {
            app.drafts.tts.model = DEFAULT_TTS_MODEL.to_string();
        }
    });
    ui.label(
        egui::RichText::new(
            "更换模型会重新解析音色，并影响复刻缓存；运行中保存会自动重启实时管线。",
        )
        .weak(),
    );
    ui.add_space(6.0);

    tts_current_voice::show(app, ui);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        widgets::dialect_combo(ui, "中文方言", &mut app.drafts.tts.dialect);
        ui.label(egui::RichText::new("仅中文句子生效；普通话不附加方言指令").weak())
            .on_hover_text(
                "复刻音色支持官方列出的 20 种方言；qwen-audio-3.1-tts-flash 的 4 个多语种/方言\
                 系统音色仅支持上海、广东、东北、重庆、陕西、云南、宁波、甘肃 8 种，\
                 其余系统音色可能只支持普通话。",
            );
    });
    ui.add_space(6.0);

    let exe_dir = app.paths.exe_dir.clone();

    let mut clicked_index: Option<usize> = None;
    let mut add_new = false;
    // 新增音色后，下一次绘制把列表滚到底（新音色追加在末尾）
    let scroll_to_end = app.voice_list_scroll_to_end;
    // 左侧面板只限制最大宽度（保证右侧编辑区不被挤没）；最小宽度保持很小，
    // 让面板按指针宽度收缩——内容最小宽度若大于指针宽度，egui 会把面板钳在
    // 较大值而内容仍按指针宽度布局，右侧就会出现空白。
    const LEFT_MIN_WIDTH: f32 = 110.0;
    const RIGHT_MIN_WIDTH: f32 = 360.0;
    let left_max_width = (ui.available_width() - RIGHT_MIN_WIDTH).max(LEFT_MIN_WIDTH);
    egui::Panel::left("tts_voice_list_panel")
        .resizable(true)
        .default_size(280.0)
        .min_size(LEFT_MIN_WIDTH)
        .max_size(left_max_width)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("自定义音色").strong());
            });
            if ui.button("＋ 新增音色").clicked() {
                add_new = true;
            }
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .id_salt("tts_voice_list_scroll")
                .show(ui, |ui| {
                    if app.drafts.tts.drafts.is_empty() {
                        ui.label(egui::RichText::new("还没有自定义音色。").weak());
                    }
                    let selected = app.selected_voice;
                    for (index, draft) in app.drafts.tts.drafts.iter().enumerate() {
                        let languages = draft
                            .samples
                            .iter()
                            .map(|sample| sample.language.as_str())
                            .collect::<Vec<_>>()
                            .join(", ");
                        let is_selected = selected == Some(index);
                        // 新增音色后把列表滚到末尾（最后一项底部对齐）
                        let scroll_here = scroll_to_end && index + 1 == app.drafts.tts.drafts.len();
                        if tts_voice_editor::voice_item(
                            ui,
                            index,
                            draft,
                            &languages,
                            is_selected,
                            scroll_here,
                        ) {
                            clicked_index = Some(index);
                        }
                    }
                });
        });

    if add_new {
        let key = unique_voice_key(&app.drafts.tts.drafts);
        // 新音色的第一个样本固定用中文，后续可在样本行里改语言
        let language = "zh".to_string();
        app.drafts.tts.drafts.push(VoiceDraft {
            key: key.clone(),
            display_name: String::new(),
            samples: vec![SampleDraft {
                language,
                audio: String::new(),
                rate: DEFAULT_SAMPLE_RATE,
            }],
        });
        app.selected_voice = Some(app.drafts.tts.drafts.len() - 1);
        app.errors.remove(&Tab::Tts);
        // 新音色追加在列表末尾：等它真正画出来后的下一帧再把列表滚到底
        app.voice_list_scroll_to_end = true;
    }
    if let Some(index) = clicked_index {
        app.selected_voice = Some(index);
    }
    // 已经用 stick_to_bottom 画过一帧（新音色出现在末尾）后清除滚动标记
    if !add_new {
        app.voice_list_scroll_to_end = false;
    }

    let Some(index) = app.selected_voice else {
        return;
    };
    if index >= app.drafts.tts.drafts.len() {
        app.selected_voice = None;
        return;
    }

    let mut draft = app.drafts.tts.drafts[index].clone();
    let mut delete_voice = false;
    // 样本删除在滚出闭包后统一应用（避免同时借用 app）；排序在 edit_samples 内直接改草稿
    let mut remove_sample: Option<usize> = None;

    // 右侧内容与中间分割线之间留出间距
    egui::Frame::NONE
        .inner_margin(egui::Margin {
            left: 12,
            right: 0,
            top: 0,
            bottom: 0,
        })
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .id_salt("tts_voice_detail_scroll")
                .show(ui, |ui| {
                    // 这里的标题/说明都是普通标签，不参与文本选择（否则拖动样本时
                    // 鼠标划过会把文字选成蓝色）。输入框不受这个开关影响。
                    ui.style_mut().interaction.selectable_labels = false;
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.heading(draft.label());
                    });
                    ui.add_space(4.0);

                    ui.horizontal(|ui| {
                        ui.label("显示名");
                        ui.add(
                            egui::TextEdit::singleline(&mut draft.display_name)
                                .desired_width(300.0)
                                .hint_text("留空则显示配置键名"),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label("配置键名");
                        ui.add(egui::TextEdit::singleline(&mut draft.key).desired_width(180.0));
                        ui.label(egui::RichText::new("用于 [tts] voice = custom:<键名>").weak());
                    });

                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("声线样本（有序，第一个是默认声线）").strong());
                    tts_voice_editor::edit_samples(ui, &mut draft, &exe_dir, &mut remove_sample);

                    if ui.button("＋ 添加样本").clicked() {
                        let used: HashSet<&str> = draft
                            .samples
                            .iter()
                            .map(|sample| sample.language.as_str())
                            .collect();
                        let language = CLONING_LANGUAGES
                            .iter()
                            .find(|code| !used.contains(**code))
                            .copied()
                            .unwrap_or("zh");
                        draft.samples.push(SampleDraft {
                            language: language.to_string(),
                            audio: String::new(),
                            rate: DEFAULT_SAMPLE_RATE,
                        });
                    }

                    ui.add_space(10.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("删除这个音色").clicked() {
                            delete_voice = true;
                        }
                    });
                });
        });

    // 把编辑后的草稿写回，并处理样本移动/删除（在草稿上进行）。
    // 顶部「自定义音色」下拉若正选中这个音色，键名被改名后要跟着走，
    // 否则下一帧在下拉选项里找不到旧键名，会退化成显示原始键名。
    let old_key = app.drafts.tts.drafts[index].key.clone();
    app.drafts.tts.drafts[index] = draft;
    let current_key = app.drafts.tts.drafts[index].key.clone();
    if app.drafts.tts.custom_key == old_key && app.drafts.tts.custom_key != current_key {
        app.drafts.tts.custom_key = current_key.clone();
    }
    if let Some(i) = remove_sample {
        app.drafts.tts.drafts[index].samples.remove(i);
    }

    if delete_voice {
        app.drafts.tts.drafts.remove(index);
        app.errors.remove(&Tab::Tts);
        app.selected_voice = None;
        // 顶部下拉选中的就是这个被删掉的音色时，换到剩余第一个（没有则清空）
        if app.drafts.tts.custom_key == current_key {
            app.drafts.tts.custom_key = app
                .drafts
                .tts
                .drafts
                .first()
                .map(|draft| draft.key.clone())
                .unwrap_or_default();
        }
    }
}

/// Edge 音色行：标签固定宽度右对齐，下拉框左对齐。
const EDGE_LABEL_WIDTH: f32 = 110.0;
const EDGE_COMBO_WIDTH: f32 = 300.0;

/// Edge 档：按语言选择音色（30 种语言，两栏显示，候选取该语言前缀）。
fn show_edge_voices(app: &mut BivoxApp, ui: &mut egui::Ui) {
    ui.label(
        egui::RichText::new(
            "使用微软 Edge 朗读接口，不需要账号或 API Key；不支持自定义复刻音色与方言；\
             接口非官方，可能随时失效；合成文本会发送到微软。",
        )
        .weak(),
    );
    ui.label(egui::RichText::new("每个语言可单独指定音色；未指定的语言使用默认音色。").weak());
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("发音粒度");
        egui::ComboBox::from_id_salt("tts_granularity")
            .selected_text(app.drafts.tts.granularity.display_name())
            .width(120.0)
            .show_ui(ui, |ui| {
                for granularity in [
                    TtsGranularity::Chunk,
                    TtsGranularity::Punctuation,
                    TtsGranularity::Sentence,
                ] {
                    ui.selectable_value(
                        &mut app.drafts.tts.granularity,
                        granularity,
                        granularity.display_name(),
                    );
                }
            });
        ui.label(egui::RichText::new("逐块延迟最低；按标点/整句更连贯，但会多等一点文本。").weak());
    });
    ui.add_space(4.0);

    let all = edge_voices::current();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .id_salt("edge_voice_list")
        .show(ui, |ui| {
            // 用 egui 的两栏布局平均分配窗口宽度；左右各 15 种语言。
            let half = edge_voices::LANGUAGES.len().div_ceil(2);
            ui.columns(2, |columns| {
                for (index, &language) in edge_voices::LANGUAGES.iter().enumerate() {
                    let column = &mut columns[if index < half { 0 } else { 1 }];
                    edge_voice_row(column, app, &all, language);
                }
            });
        });
}

fn edge_voice_row(
    ui: &mut egui::Ui,
    app: &mut BivoxApp,
    all: &[edge_voices::EdgeVoice],
    language: &'static str,
) {
    let default = edge_voices::default_voice(language);
    let selected = app.drafts.tts.edge_voices.get(language).cloned();
    let mut choice = selected.clone();
    let label_text = format!("{}（{}）", language_display_name(language), language);

    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(EDGE_LABEL_WIDTH, 22.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.label(label_text);
            },
        );

        let selected_text = match &selected {
            Some(voice) => voice.clone(),
            None => format!("默认（{default}）"),
        };
        egui::ComboBox::from_id_salt(("edge_voice", language))
            .selected_text(selected_text)
            .width(EDGE_COMBO_WIDTH)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut choice, None, format!("默认（{default}）"));
                let mut candidates: Vec<&edge_voices::EdgeVoice> = all
                    .iter()
                    .filter(|voice| edge_voices::locale_matches(language, &voice.locale))
                    .collect();
                candidates
                    .sort_by(|a, b| (&a.locale, &a.short_name).cmp(&(&b.locale, &b.short_name)));
                for voice in candidates {
                    ui.selectable_value(
                        &mut choice,
                        Some(voice.short_name.clone()),
                        &voice.short_name,
                    );
                }
            });
    });

    if choice != selected {
        match choice {
            Some(voice) => {
                app.drafts
                    .tts
                    .edge_voices
                    .insert(language.to_string(), voice);
            }
            None => {
                app.drafts.tts.edge_voices.remove(language);
            }
        }
    }
}

/// 生成一个当前草稿里没用过的配置键名（新增音色时用）。
fn unique_voice_key(drafts: &[VoiceDraft]) -> String {
    for index in 1.. {
        let key = format!("voice{index}");
        if !drafts.iter().any(|draft| draft.key == key) {
            return key;
        }
    }
    unreachable!()
}
