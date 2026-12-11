//! 共用的翻译请求类型。
//!
//! 云端 `qwen-mt` 与微软 Edge 网页翻译都只需要一段文本、源语言与目标语言；
//! 语言映射、协议与错误归类由各自的客户端负责。

/// 一次翻译请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslateRequest {
    pub text: String,
    /// 源语言：ISO 代码或 `auto`（自动检测）。
    pub source_language: String,
    /// 目标语言：ISO 代码。
    pub target_language: String,
}

impl TranslateRequest {
    /// 构造请求（文本去掉首尾空白；空文本由各客户端拒绝）。
    pub fn new(
        text: impl Into<String>,
        source_language: impl Into<String>,
        target_language: impl Into<String>,
    ) -> Self {
        Self {
            text: text.into().trim().to_string(),
            source_language: source_language.into(),
            target_language: target_language.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_trims_text_only() {
        let request = TranslateRequest::new("  你好  ", " zh ", "en");
        assert_eq!(request.text, "你好");
        assert_eq!(request.source_language, " zh ");
        assert_eq!(request.target_language, "en");
    }
}
