//! 本地流式识别引擎：sherpa-onnx + X-ASR（中英双语，模型随包分发）。
//!
//! 会话启动时 [`LocalAsrEngine::load`] 加载一次（约 5 秒），两条线路共享同一个
//! recognizer，各自 [`LocalAsrEngine::run_stream`] 跑一个 stream。`run_stream` 是阻塞
//! 的 CPU 循环，必须放在专用线程（`spawn_blocking`），不能占 tokio worker。
//!
//! 输出契约与云端一致：`AsrEvent.text` 是**当前句的完整文本**（会随识别修订），
//! `sentence_end` 由 sherpa 的端点检测给出；`sentence_id` 由本引擎按句自增。
//! 本地档没有 VAD（音频全量进入模型），也没有热词。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, anyhow, bail};
use sherpa_onnx::{
    OnlineRecognizer, OnlineRecognizerConfig, OnlineStream, OnlineTransducerModelConfig,
};
use tokio::sync::mpsc::{Receiver, Sender};

use crate::client::AsrEvent;

/// 模型目录下必须存在的文件（sherpa-onnx X-ASR 导出）。
const MODEL_FILES: [&str; 4] = [
    "tokens.txt",
    "encoder.int8.onnx",
    "decoder.onnx",
    "joiner.int8.onnx",
];

/// 返回模型目录里缺少的必需文件；空表示就绪。
pub fn missing_model_files(model_dir: &Path) -> Vec<&'static str> {
    MODEL_FILES
        .iter()
        .copied()
        .filter(|name| !model_dir.join(name).is_file())
        .collect()
}

const SAMPLE_RATE: i32 = 16_000;
/// ONNX Runtime 线程数（M1 实测 2 线程：RTF 约 0.07）。
const NUM_THREADS: i32 = 2;
/// 句终规则 2：有内容后尾部静音多久算一句说完。
const ENDPOINT_SILENCE_SECS: f32 = 0.8;
/// 输入流结束后补的静音时长，帮最后一个词吐出来。
const TAIL_PADDING_SECS: f32 = 0.8;

/// 加载好的本地识别引擎（可在多条线路间共享）。
pub struct LocalAsrEngine {
    recognizer: OnlineRecognizer,
}

impl LocalAsrEngine {
    /// 校验模型文件并创建 recognizer（阻塞，约 5 秒）。
    pub fn load(model_dir: &Path) -> Result<Self> {
        let missing = missing_model_files(model_dir);
        if !missing.is_empty() {
            bail!(
                "本地识别模型目录 {} 缺少文件：{}",
                model_dir.display(),
                missing.join("、")
            );
        }

        let mut config = OnlineRecognizerConfig::default();
        config.model_config.transducer = OnlineTransducerModelConfig {
            encoder: Some(path_string(model_dir, "encoder.int8.onnx")),
            decoder: Some(path_string(model_dir, "decoder.onnx")),
            joiner: Some(path_string(model_dir, "joiner.int8.onnx")),
        };
        config.model_config.tokens = Some(path_string(model_dir, "tokens.txt"));
        config.model_config.num_threads = NUM_THREADS;
        config.model_config.provider = Some("cpu".to_string());
        config.enable_endpoint = true;
        config.rule1_min_trailing_silence = 2.4;
        config.rule2_min_trailing_silence = ENDPOINT_SILENCE_SECS;
        config.rule3_min_utterance_length = 20.0;

        let recognizer = OnlineRecognizer::create(&config)
            .ok_or_else(|| anyhow!("加载本地识别模型失败：{}", model_dir.display()))?;
        log::info!("本地识别模型已加载：{}", model_dir.display());
        Ok(Self { recognizer })
    }

    /// 阻塞式解码一条线路：收 16 kHz PCM16 块，产出 `AsrEvent`。
    ///
    /// 音频通道关闭（`None`）时补尾部静音收口，然后返回。
    pub fn run_stream(
        &self,
        mut rx_audio: Receiver<Vec<u8>>,
        tx_events: Sender<AsrEvent>,
        is_running: Arc<AtomicBool>,
    ) -> Result<()> {
        let stream = self.recognizer.create_stream();
        let mut state = SentenceState::default();

        while is_running.load(Ordering::SeqCst) {
            let Some(chunk) = rx_audio.blocking_recv() else {
                break;
            };
            let samples = pcm16_to_f32(&chunk);
            stream.accept_waveform(SAMPLE_RATE, &samples);
            if !self.step(&stream, &tx_events, &mut state) {
                return Ok(());
            }
        }

        // 收尾：补静音 + 结束输入，把最后一个词和未句终的句子送出去。
        let tail = vec![0.0f32; (SAMPLE_RATE as f32 * TAIL_PADDING_SECS) as usize];
        stream.accept_waveform(SAMPLE_RATE, &tail);
        stream.input_finished();
        while self.recognizer.is_ready(&stream) {
            self.recognizer.decode(&stream);
        }
        if state.open && !tx_events.is_closed() {
            let text = self.text(&stream);
            let _ = tx_events.blocking_send(AsrEvent {
                text,
                is_sentence_end: true,
                sentence_id: Some(state.sentence_id),
            });
        }
        Ok(())
    }

    /// 解一步：发增量、检查句终。返回 `false` 表示下游已关闭。
    fn step(
        &self,
        stream: &OnlineStream,
        tx: &Sender<AsrEvent>,
        state: &mut SentenceState,
    ) -> bool {
        while self.recognizer.is_ready(stream) {
            self.recognizer.decode(stream);
        }

        let text = self.text(stream);
        if text != state.last_text {
            state.last_text = text.clone();
            if !text.is_empty() {
                state.open = true;
                if tx
                    .blocking_send(AsrEvent {
                        text,
                        is_sentence_end: false,
                        sentence_id: Some(state.sentence_id),
                    })
                    .is_err()
                {
                    return false;
                }
            }
        }

        if self.recognizer.is_endpoint(stream) {
            let final_text = self.text(stream);
            if tx
                .blocking_send(AsrEvent {
                    text: final_text,
                    is_sentence_end: true,
                    sentence_id: Some(state.sentence_id),
                })
                .is_err()
            {
                return false;
            }
            self.recognizer.reset(stream);
            state.last_text.clear();
            state.open = false;
            state.sentence_id += 1;
        }
        true
    }

    fn text(&self, stream: &OnlineStream) -> String {
        self.recognizer
            .get_result(stream)
            .map(|result| result.text.trim().to_string())
            .unwrap_or_default()
    }
}

/// 当前句的发送状态。
#[derive(Default)]
struct SentenceState {
    last_text: String,
    open: bool,
    sentence_id: u64,
}

fn path_string(dir: &Path, name: &str) -> String {
    let path: PathBuf = dir.join(name);
    path.to_string_lossy().into_owned()
}

fn pcm16_to_f32(chunk: &[u8]) -> Vec<f32> {
    chunk
        .as_chunks::<2>()
        .0
        .iter()
        .map(|bytes| i16::from_le_bytes(*bytes) as f32 / 32768.0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_reports_missing_model_files() {
        let dir = std::env::temp_dir().join(format!(
            "bivox-local-asr-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let err = match LocalAsrEngine::load(&dir) {
            Ok(_) => panic!("空目录不应加载成功"),
            Err(err) => format!("{err:#}"),
        };
        assert!(err.contains("缺少文件"), "{err}");
        assert!(err.contains("encoder.int8.onnx"), "{err}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pcm16_bytes_are_scaled_to_unit_range() {
        let samples = pcm16_to_f32(&[0x00, 0x00, 0x00, 0x40, 0x00, 0xC0]);
        assert!((samples[0] - 0.0).abs() < 1e-6);
        assert!((samples[1] - 0.5).abs() < 1e-6);
        assert!((samples[2] + 0.5).abs() < 1e-6);
    }
}
