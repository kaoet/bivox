//! 微软 Edge 朗读 TTS 客户端（无需 API Key）。
//!
//! 协议由 `msedge-tts` 负责（Sec-MS-GEC 鉴权、SSML、MP3 流）；本模块负责：
//! - 按句子的语言选择 Edge 音色（`[tts.edge_voices]` 覆盖 → 默认映射）；
//! - 逐 chunk 合成：收到一个 `TtsChunkRequest` 就发一次 SSML，不等句终；
//! - 每个 chunk 的 MP3 先完整收下，再用 `minimp3` 解码、去掉首尾静音后推进
//!   `AudioPlaybackHandle`（24 kHz 单声道）。
//!
//! 为什么按 chunk 完整解码而不是边收边解：Edge 每个 turn 末尾会发一个空音频帧，
//! 直接喂给流式解码器会被当成 EOF，导致只播出该 chunk 的前几帧；而且 Edge 的
//! 音频首尾带明显静音，逐 chunk 合成时必须在边界处裁掉，否则句内全是停顿。
//!
//! 失败语义：单 chunk 失败重连一次后跳过并告警；无法建连时返回错误，
//! 由会话上报「语音合成服务异常」。不自动切换云端。

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use msedge_tts::tts::SpeechConfig;
use msedge_tts::tts::stream::{self, SynthesizedResponse};
use tokio::sync::mpsc::Receiver;

use crate::audio::playback::AudioPlaybackHandle;
use crate::client::edge_voices;
use crate::client::qwen_tts::TtsChunkRequest;
use crate::language::canonical_language;

/// Edge 朗读输出格式（24 kHz / 48 kbps / 单声道 MP3）。
const AUDIO_FORMAT: &str = "audio-24khz-48kbitrate-mono-mp3";

/// 裁剪首尾静音时保留的采样数（24 kHz 下 50 ms）。
const SILENCE_PAD_SAMPLES: usize = 1200;

/// 判定静音的幅度阈值（约 0.9% 满量程）。
const SILENCE_THRESHOLD: u16 = 300;

/// Edge TTS 运行配置。
#[derive(Debug, Clone)]
pub struct EdgeTtsConfig {
    /// `[tts.edge_voices]`：语言 → Edge ShortName；未写的语言用默认映射。
    pub voices: BTreeMap<String, String>,
}

/// 启动 Edge TTS 任务（阻塞线程；由 `spawn_blocking` 调用）。
///
/// `on_warning` 用于把单句失败上报到界面（会话传入 `PipelineEvent::Warning`）。
pub fn run_duplex(
    config: EdgeTtsConfig,
    mut rx_chunks: Receiver<TtsChunkRequest>,
    playback: AudioPlaybackHandle,
    running: Arc<AtomicBool>,
    on_warning: impl Fn(String) + Send + 'static,
) -> Result<()> {
    let mut connection = Connection::connect().context("连接 Edge 朗读服务失败")?;
    let mut warned = HashSet::new();
    let result = run_chunks(
        &config,
        &mut rx_chunks,
        &mut connection,
        &playback,
        &running,
        &mut warned,
        &on_warning,
    );
    playback.flush();
    result
}

/// 消费 `TtsChunkRequest`：逐 chunk 合成、解码并播放，失败时重连一次。
fn run_chunks(
    config: &EdgeTtsConfig,
    rx_chunks: &mut Receiver<TtsChunkRequest>,
    connection: &mut Connection,
    playback: &AudioPlaybackHandle,
    running: &Arc<AtomicBool>,
    warned: &mut HashSet<String>,
    on_warning: &impl Fn(String),
) -> Result<()> {
    while running.load(Ordering::SeqCst) {
        let Some(chunk) = rx_chunks.blocking_recv() else {
            break;
        };
        if !running.load(Ordering::SeqCst) {
            break;
        }
        if chunk.text.trim().is_empty() {
            // 句终收口用的空切片：Edge 没有 finish-task，不需要动作。
            continue;
        }
        let voice = voice_for(config, &chunk.language, warned, on_warning);
        let audio = match connection.synthesize(&chunk, &voice) {
            Ok(audio) => audio,
            Err(error) => {
                on_warning(format!("Edge 合成失败，重连后重试：{error:#}"));
                match Connection::connect() {
                    Ok(new_connection) => {
                        *connection = new_connection;
                        match connection.synthesize(&chunk, &voice) {
                            Ok(audio) => audio,
                            Err(error) => {
                                on_warning(format!("Edge 合成重试仍失败，跳过该片段：{error:#}"));
                                continue;
                            }
                        }
                    }
                    Err(error) => {
                        on_warning(format!("Edge 朗读重连失败，停止本会话合成：{error:#}"));
                        break;
                    }
                }
            }
        };
        if let Err(error) = decode_and_push(&audio, playback) {
            on_warning(format!("Edge 音频解码失败，跳过该片段：{error:#}"));
        }
    }
    Ok(())
}

/// 当前片段应使用的音色。
fn voice_for(
    config: &EdgeTtsConfig,
    language: &str,
    warned: &mut HashSet<String>,
    on_warning: &impl Fn(String),
) -> String {
    let language = canonical_language(language);
    let configured = config
        .voices
        .get(language)
        .map(String::as_str)
        .filter(|voice| !voice.is_empty());
    if let Some(voice) = configured {
        if edge_voices::is_valid(language, voice) {
            return voice.to_string();
        }
        let key = format!("{language}:{voice}");
        if warned.insert(key) {
            on_warning(format!(
                "Edge 音色 {voice:?} 不属于语言 {language:?}，改用默认音色"
            ));
        }
    }
    edge_voices::default_voice(language).to_string()
}

/// 一条已经建立的 Edge 朗读连接。
struct Connection {
    sender: stream::Sender<std::net::TcpStream>,
    receiver: stream::Receiver<std::net::TcpStream>,
}

impl Connection {
    fn connect() -> Result<Self> {
        let (sender, receiver) = stream::msedge_tts_split()?;
        Ok(Self { sender, receiver })
    }

    /// 合成一个 chunk，返回完整 MP3 字节（跳过只有头的空音频帧）。
    fn synthesize(&mut self, chunk: &TtsChunkRequest, voice: &str) -> Result<Vec<u8>> {
        let config = SpeechConfig {
            voice_name: voice.to_string(),
            audio_format: AUDIO_FORMAT.to_string(),
            pitch: 0,
            rate: rate_percent(chunk.rate),
            volume: 0,
        };
        self.sender
            .send(&escape_ssml(&chunk.text), &config)
            .context("发送 Edge 合成请求失败")?;
        let mut audio = Vec::new();
        loop {
            if !self.receiver.can_read() {
                break;
            }
            match self.receiver.read().context("读取 Edge 合成响应失败")? {
                Some(SynthesizedResponse::AudioBytes(bytes)) => {
                    // Edge 会在 turn.end 前发一个只有头的空帧；它不是音频数据。
                    if !bytes.is_empty() {
                        audio.extend_from_slice(&bytes);
                    }
                }
                Some(SynthesizedResponse::AudioMetadata(_)) => {}
                None => {}
            }
        }
        Ok(audio)
    }
}

/// 把播放层传入的语速倍率转成 Edge 的 prosody 百分比。
fn rate_percent(rate: f32) -> i32 {
    (((rate - 1.0) * 100.0).round() as i32).clamp(-50, 100)
}

/// SSML 文本转义：`msedge-tts` 把文本原样插进 SSML，含 `&`/`<` 会让整句失败。
fn escape_ssml(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// 解码一个 chunk 的 MP3，裁掉首尾静音后推给播放层。
fn decode_and_push(bytes: &[u8], playback: &AudioPlaybackHandle) -> Result<()> {
    let mut decoder = minimp3::Decoder::new(std::io::Cursor::new(bytes));
    let mut samples = Vec::new();
    loop {
        match decoder.next_frame() {
            Ok(frame) => samples.extend(frame.data),
            Err(minimp3::Error::Eof) => break,
            Err(minimp3::Error::SkippedData) => continue,
            Err(error) => anyhow::bail!("MP3 解码失败: {error}"),
        }
    }
    trim_silence(&mut samples);
    if samples.is_empty() {
        return Ok(());
    }
    let mut pcm = Vec::with_capacity(samples.len() * 2);
    for sample in samples {
        pcm.extend_from_slice(&sample.to_le_bytes());
    }
    playback.push_pcm16(&pcm);
    Ok(())
}

/// 裁掉首尾静音，并在语音前后各保留 [`SILENCE_PAD_SAMPLES`]。
fn trim_silence(samples: &mut Vec<i16>) {
    let is_voice = |sample: &i16| sample.unsigned_abs() > SILENCE_THRESHOLD;
    let Some(first) = samples.iter().position(is_voice) else {
        samples.clear();
        return;
    };
    let last = samples
        .iter()
        .rposition(is_voice)
        .expect("position 已找到语音，rposition 必然也找到");
    let start = first.saturating_sub(SILENCE_PAD_SAMPLES);
    let end = (last + 1 + SILENCE_PAD_SAMPLES).min(samples.len());
    samples.truncate(end);
    samples.drain(..start);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn config() -> EdgeTtsConfig {
        EdgeTtsConfig {
            voices: BTreeMap::new(),
        }
    }

    #[test]
    fn rate_is_mapped_to_percent() {
        assert_eq!(rate_percent(1.0), 0);
        assert_eq!(rate_percent(1.3), 30);
        assert_eq!(rate_percent(0.5), -50);
        assert_eq!(rate_percent(3.0), 100);
    }

    #[test]
    fn voice_for_uses_configured_voice_when_valid() {
        let mut cfg = config();
        cfg.voices
            .insert("zh".to_string(), "zh-CN-YunxiNeural".to_string());
        let mut warned = HashSet::new();
        let voice = voice_for(&cfg, "zh", &mut warned, &|_| {});
        assert_eq!(voice, "zh-CN-YunxiNeural");
        assert!(warned.is_empty());
    }

    #[test]
    fn voice_for_falls_back_when_configured_voice_is_invalid() {
        let mut cfg = config();
        cfg.voices
            .insert("zh".to_string(), "en-US-AriaNeural".to_string());
        let mut warned = HashSet::new();
        let warnings = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = warnings.clone();
        let voice = voice_for(&cfg, "zh", &mut warned, &move |message| {
            captured.lock().unwrap().push(message);
        });
        assert_eq!(voice, edge_voices::default_voice("zh"));
        assert_eq!(warned.len(), 1);
        assert_eq!(warnings.lock().unwrap().len(), 1);
    }

    #[test]
    fn voice_for_uses_default_without_override() {
        let mut warned = HashSet::new();
        let voice = voice_for(&config(), "ja", &mut warned, &|_| {});
        assert_eq!(voice, "ja-JP-NanamiNeural");
    }

    #[test]
    fn ssml_text_is_escaped() {
        assert_eq!(
            escape_ssml("A&B <C> \"D\" 'E'"),
            "A&amp;B &lt;C&gt; &quot;D&quot; &apos;E&apos;"
        );
    }

    #[test]
    fn trim_silence_removes_edges_but_keeps_padding() {
        let mut samples = vec![0i16; 3000];
        for sample in &mut samples[1000..2000] {
            *sample = 3000;
        }
        trim_silence(&mut samples);
        // 1000 - 1200 饱和到 0；2000 + 1200 截到原长度。
        assert_eq!(samples.len(), 3000);
        assert_eq!(samples.iter().filter(|s| s.abs() > 0).count(), 1000);
    }

    #[test]
    fn trim_silence_clears_all_silence() {
        let mut samples = vec![0i16; 100];
        trim_silence(&mut samples);
        assert!(samples.is_empty());
    }
}
