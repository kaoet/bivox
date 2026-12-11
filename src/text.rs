//! 文本边界工具：统一的标点切分规则。
//!
//! ASR/翻译分块（`pipeline::chunker`）和 TTS 发音粒度（`client::edge_tts`）
//! 共用这里的字符集与切点扫描，避免两套标点集合逐渐漂移。两边的**状态机**
//! 仍各自保留：ASR 需要修订对齐、安全尾与无标点兜底；TTS 只需要缓冲区。

/// 触发切分的标点：英文半角 + 中文全角 + 顿号 + 省略号。
pub const CUT_PUNCTUATION: &[char] = &[
    ',', '.', '?', '!', ';', ':', '，', '。', '？', '！', '；', '：', '、', '…',
];

/// 该字符是否触发切分。
pub fn is_cut_punctuation(c: char) -> bool {
    CUT_PUNCTUATION.contains(&c)
}

/// 返回第一组连续标点之后的字节位置（连续标点算一组）。
pub fn next_punctuation_end(text: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    while let Some((index, ch)) = chars.next() {
        if !is_cut_punctuation(ch) {
            continue;
        }
        let mut end = index + ch.len_utf8();
        for (next_index, next_ch) in chars {
            if !is_cut_punctuation(next_ch) {
                break;
            }
            end = next_index + next_ch.len_utf8();
        }
        return Some(end);
    }
    None
}

/// 按标点切成完整段，标点留在前一段；返回 `(完整段, 未完成的尾巴)`。
pub fn split_at_punctuation(text: &str) -> (Vec<String>, String) {
    let mut segments = Vec::new();
    let mut start = 0;
    while let Some(end) = next_punctuation_end(&text[start..]).map(|end| start + end) {
        let segment = text[start..end].trim();
        if !segment.is_empty() {
            segments.push(segment.to_string());
        }
        start = end;
    }
    (segments, text[start..].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn punctuation_set_includes_cjk_enumeration_and_ellipsis() {
        assert!(is_cut_punctuation('、'));
        assert!(is_cut_punctuation('…'));
        assert!(is_cut_punctuation('，'));
        assert!(is_cut_punctuation('.'));
        assert!(!is_cut_punctuation('你'));
    }

    #[test]
    fn next_punctuation_groups_consecutive_marks() {
        let text = "真的？！好吧";
        let end = next_punctuation_end(text).unwrap();
        assert_eq!(&text[..end], "真的？！");
    }

    #[test]
    fn split_keeps_marks_with_previous_segment() {
        let (segments, remainder) = split_at_punctuation("你好，世界。再见");
        assert_eq!(segments, vec!["你好，", "世界。"]);
        assert_eq!(remainder, "再见");
    }

    #[test]
    fn split_handles_new_cjk_marks() {
        let (segments, remainder) = split_at_punctuation("一、二…三");
        assert_eq!(segments, vec!["一、", "二…"]);
        assert_eq!(remainder, "三");
    }

    #[test]
    fn split_without_marks_returns_whole_remainder() {
        let (segments, remainder) = split_at_punctuation("没有标点");
        assert!(segments.is_empty());
        assert_eq!(remainder, "没有标点");
    }

    #[test]
    fn split_at_end_leaves_empty_remainder() {
        let (segments, remainder) = split_at_punctuation("结尾。");
        assert_eq!(segments, vec!["结尾。"]);
        assert!(remainder.is_empty());
    }
}
