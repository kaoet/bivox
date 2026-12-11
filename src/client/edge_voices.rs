//! Edge 朗读音色表：内置快照 + 启动时的 best-effort 刷新。
//!
//! 快照来自 `assets/edge_voices.json`（由 `scripts/edge-voices.ps1` 从微软
//! `voices/list` 生成）；启动时静默拉取一次最新列表替换内存候选，失败继续用快照。
//! 配置校验只查语言前缀，不依赖快照——刷新在配置加载之后发生，若按快照校验，
//! 新增音色反而会让旧配置启动失败。

use std::sync::{Arc, Once, OnceLock, RwLock};

use serde::Deserialize;

/// 一个 Edge 朗读音色。
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct EdgeVoice {
    pub short_name: String,
    pub locale: String,
    #[serde(default)]
    pub gender: String,
}

/// `[tts.edge_voices]` 允许的语言代码（30 种 ASR 语言，`tl` 归一为 `fil`）。
pub const LANGUAGES: &[&str] = &[
    "zh", "en", "ja", "ko", "vi", "th", "id", "ms", "fil", "hi", "ar", "fr", "de", "es", "pt",
    "ru", "it", "nl", "sv", "da", "fi", "no", "el", "pl", "cs", "hu", "ro", "bg", "hr", "sk",
];

/// 内置快照（315 个音色）。
const SNAPSHOT_JSON: &str = include_str!("../../assets/edge_voices.json");

static SNAPSHOT: OnceLock<Arc<Vec<EdgeVoice>>> = OnceLock::new();
static CURRENT: OnceLock<RwLock<Arc<Vec<EdgeVoice>>>> = OnceLock::new();
static REFRESH: Once = Once::new();

/// 当前候选：刷新成功用刷新结果，否则用内置快照。
pub fn current() -> Arc<Vec<EdgeVoice>> {
    if let Some(lock) = CURRENT.get() {
        return lock.read().expect("edge voices lock").clone();
    }
    SNAPSHOT.get_or_init(load_snapshot).clone()
}

fn load_snapshot() -> Arc<Vec<EdgeVoice>> {
    let voices: Vec<EdgeVoice> =
        serde_json::from_str(SNAPSHOT_JSON).expect("assets/edge_voices.json 必须是合法音色表");
    debug_assert!(!voices.is_empty(), "内置音色表不能为空");
    Arc::new(voices)
}

/// 判断是否为 `[tts.edge_voices]` 接受的键。
pub fn is_language(code: &str) -> bool {
    LANGUAGES.contains(&crate::language::canonical_language(code))
}

/// 某语言的全部候选音色（按 locale、音色名排序）。
pub fn voices_for(language: &str) -> Vec<EdgeVoice> {
    let language = crate::language::canonical_language(language);
    let mut voices: Vec<EdgeVoice> = current()
        .iter()
        .filter(|voice| locale_matches(language, &voice.locale))
        .cloned()
        .collect();
    voices.sort_by(|a, b| (&a.locale, &a.short_name).cmp(&(&b.locale, &b.short_name)));
    voices
}

/// 该语言的默认音色；未知语言退回英文音色。
pub fn default_voice(language: &str) -> &'static str {
    match crate::language::canonical_language(language) {
        "zh" => "zh-CN-XiaoxiaoNeural",
        "en" => "en-US-AriaNeural",
        "ja" => "ja-JP-NanamiNeural",
        "ko" => "ko-KR-SunHiNeural",
        "vi" => "vi-VN-HoaiMyNeural",
        "th" => "th-TH-PremwadeeNeural",
        "id" => "id-ID-GadisNeural",
        "ms" => "ms-MY-YasminNeural",
        "fil" => "fil-PH-BlessicaNeural",
        "hi" => "hi-IN-SwaraNeural",
        "ar" => "ar-SA-ZariyahNeural",
        "fr" => "fr-FR-YvetteNeural",
        "de" => "de-DE-TanjaNeural",
        "es" => "es-ES-ElviraNeural",
        "pt" => "pt-BR-FranciscaNeural",
        "ru" => "ru-RU-SvetlanaNeural",
        "it" => "it-IT-ElsaNeural",
        "nl" => "nl-NL-ColetteNeural",
        "sv" => "sv-SE-SofieNeural",
        "da" => "da-DK-ChristelNeural",
        "fi" => "fi-FI-NooraNeural",
        "no" => "nb-NO-PernilleNeural",
        "el" => "el-GR-AthinaNeural",
        "pl" => "pl-PL-ZofiaNeural",
        "cs" => "cs-CZ-VlastaNeural",
        "hu" => "hu-HU-NoemiNeural",
        "ro" => "ro-RO-AlinaNeural",
        "bg" => "bg-BG-KalinaNeural",
        "hr" => "hr-HR-GabrijelaNeural",
        "sk" => "sk-SK-ViktoriaNeural",
        _ => "en-US-AriaNeural",
    }
}

/// 音色是否属于该语言（配置校验用）。
///
/// 当前候选里存在该音色时按 locale 判断；不存在时退回 ShortName 前缀判断，
/// 这样刷新后新增的音色也能通过配置校验。
pub fn is_valid(language: &str, voice: &str) -> bool {
    let language = crate::language::canonical_language(language);
    if voice.trim().is_empty() {
        return false;
    }
    if let Some(found) = current()
        .iter()
        .find(|candidate| candidate.short_name == voice)
    {
        return locale_matches(language, &found.locale);
    }
    let prefix = locale_prefix(language);
    voice.starts_with(&format!("{prefix}-"))
}

/// 启动时静默刷新一次；只在首次调用时真正发请求。
pub fn refresh_in_background() {
    REFRESH.call_once(|| {
        std::thread::spawn(|| {
            let Ok(list) = msedge_tts::voice::get_voices_list() else {
                return;
            };
            let voices: Vec<EdgeVoice> = list
                .into_iter()
                .filter_map(|voice| {
                    Some(EdgeVoice {
                        short_name: voice.short_name?,
                        locale: voice.locale?,
                        gender: voice.gender.unwrap_or_default(),
                    })
                })
                .collect();
            if voices.is_empty() {
                return;
            }
            let lock = CURRENT.get_or_init(|| RwLock::new(load_snapshot()));
            *lock.write().expect("edge voices lock") = Arc::new(voices);
        });
    });
}

/// 判断 locale 是否属于该语言（供 GUI 过滤候选）。
pub fn locale_matches(language: &str, locale: &str) -> bool {
    let prefix = locale_prefix(language);
    locale == prefix || locale.starts_with(&format!("{prefix}-"))
}

/// 应用语言代码对应的 locale 前缀；挪威语在 Edge 里是 `nb-*`。
fn locale_prefix(language: &str) -> &str {
    match crate::language::canonical_language(language) {
        "no" => "nb",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_is_non_empty_and_covers_all_languages() {
        let all = current();
        assert!(all.len() > 300, "内置快照应包含完整音色表");
        for language in LANGUAGES {
            assert!(
                !voices_for(language).is_empty(),
                "语言 {language} 没有候选音色"
            );
            let default = default_voice(language);
            assert!(
                is_valid(language, default),
                "{language} 的默认音色 {default} 应通过校验"
            );
        }
    }

    #[test]
    fn zh_accepts_all_zh_prefixes_and_no_maps_to_nb() {
        assert!(is_valid("zh", "zh-CN-XiaoxiaoNeural"));
        assert!(is_valid("zh", "zh-TW-HsiaoChenNeural"));
        assert!(is_valid("zh", "zh-HK-HiuGaaiNeural"));
        assert!(is_valid("zh", "zh-CN-liaoning-XiaobeiNeural"));
        assert!(!is_valid("zh", "en-US-AriaNeural"));

        assert!(is_valid("no", "nb-NO-PernilleNeural"));
        assert!(!is_valid("no", "no-NO-NoSuchVoice"));

        assert_eq!(
            crate::language::canonical_language("tl"),
            "fil",
            "tl 应归一为 fil"
        );
        assert!(is_valid("tl", "fil-PH-BlessicaNeural"));
    }

    #[test]
    fn voices_for_filters_by_locale() {
        let zh = voices_for("zh");
        assert!(zh.iter().all(|voice| voice.locale.starts_with("zh-")));
        let en = voices_for("en");
        assert!(en.iter().all(|voice| voice.locale.starts_with("en-")));
    }
}
