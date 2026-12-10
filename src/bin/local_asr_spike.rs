//! 临时 spike：用正式引擎 [`LocalAsrEngine`] 跑一段 WAV，验证 `AsrEvent` 契约与延迟。
//!
//! 只在本地识别接入阶段使用；不随发布包分发。
//!
//! ```text
//! cargo run --release --bin local_asr_spike -- <wav> --model <dir> [--chunk-ms 100] [--pace]
//! ```

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::Parser;
use tokio::sync::mpsc;

use bivox::client::AsrEvent;
use bivox::client::local_asr::LocalAsrEngine;

#[derive(Parser)]
struct Args {
    /// 16 kHz 单声道 PCM16 WAV。
    wav: PathBuf,
    /// 模型目录（tokens.txt + encoder/decoder/joiner）。
    #[arg(long)]
    model: PathBuf,
    /// 每次送入的音频长度（毫秒）。
    #[arg(long, default_value_t = 100)]
    chunk_ms: u32,
    /// 按实时速率送包（默认尽快送完，只测算法延迟）。
    #[arg(long)]
    pace: bool,
}

fn read_wav(path: &Path) -> Result<Vec<f32>> {
    let mut reader = hound::WavReader::open(path)
        .with_context(|| format!("打开 WAV 失败：{}", path.display()))?;
    let spec = reader.spec();
    if spec.channels != 1 || spec.sample_rate != 16_000 {
        bail!(
            "需要 16 kHz 单声道 WAV，实际 {} Hz / {} 声道",
            spec.sample_rate,
            spec.channels
        );
    }
    let samples: Result<Vec<f32>, _> = match spec.sample_format {
        hound::SampleFormat::Int => reader
            .samples::<i16>()
            .map(|s| s.map(|v| v as f32 / 32768.0))
            .collect(),
        hound::SampleFormat::Float => reader.samples::<f32>().collect(),
    };
    samples.context("读取 WAV 采样失败")
}

/// 第一段超过阈值的音频位置（毫秒），用于把首字延迟换算成「相对说话开始」。
fn speech_onset_ms(samples: &[f32]) -> u64 {
    let index = samples
        .iter()
        .position(|s| s.abs() > 0.01)
        .unwrap_or(samples.len());
    (index * 1000 / 16_000) as u64
}

fn pcm16_bytes(samples: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn main() -> Result<()> {
    let args = Args::parse();
    let samples = read_wav(&args.wav)?;
    let audio_ms = (samples.len() * 1000 / 16_000) as u64;
    let onset = speech_onset_ms(&samples);

    let started = Instant::now();
    let engine = LocalAsrEngine::load(&args.model)?;
    let load_ms = started.elapsed().as_millis();
    println!(
        "audio={audio_ms}ms onset={onset}ms chunk={}ms load={load_ms}ms",
        args.chunk_ms
    );

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("创建 tokio runtime 失败")?;
    runtime.block_on(async move {
        let engine = Arc::new(engine);
        let (tx_audio, rx_audio) = mpsc::channel::<Vec<u8>>(100);
        let (tx_events, mut rx_events) = mpsc::channel::<AsrEvent>(100);
        let running = Arc::new(AtomicBool::new(true));

        let worker_engine = engine.clone();
        let worker_running = running.clone();
        let worker = tokio::task::spawn_blocking(move || {
            worker_engine.run_stream(rx_audio, tx_events, worker_running)
        });

        let chunk_samples = (16_000 * args.chunk_ms as usize / 1000).max(160);
        let started = Instant::now();
        let mut fed_ms = 0u64;
        let mut first_text_ms: Option<u64> = None;
        let mut sentences: Vec<(u64, u64, String)> = Vec::new();
        let mut sentence_start = 0u64;

        let drain = |rx: &mut mpsc::Receiver<AsrEvent>,
                     fed_ms: u64,
                     first: &mut Option<u64>,
                     sentences: &mut Vec<(u64, u64, String)>,
                     start: &mut u64| {
            while let Ok(event) = rx.try_recv() {
                let len = event.text.chars().count() as u64;
                if event.is_sentence_end {
                    if !event.text.trim().is_empty() {
                        sentences.push((*start, fed_ms, event.text.trim().to_string()));
                    }
                    *start = fed_ms;
                } else if len > 0 && first.is_none() {
                    *first = Some(fed_ms);
                }
            }
        };

        for block in samples.chunks(chunk_samples) {
            let pcm = pcm16_bytes(block);
            if tx_audio.send(pcm).await.is_err() {
                break;
            }
            fed_ms += block.len() as u64 * 1000 / 16_000;
            drain(
                &mut rx_events,
                fed_ms,
                &mut first_text_ms,
                &mut sentences,
                &mut sentence_start,
            );
            if args.pace {
                tokio::time::sleep(Duration::from_millis(args.chunk_ms as u64)).await;
            }
        }
        drop(tx_audio);

        while let Some(event) = rx_events.recv().await {
            if event.is_sentence_end && !event.text.trim().is_empty() {
                sentences.push((sentence_start, fed_ms, event.text.trim().to_string()));
                sentence_start = fed_ms;
            }
        }
        running.store(false, Ordering::SeqCst);
        let _ = worker.await;

        let wall = started.elapsed().as_millis();
        println!(
            "first_text={:?}ms sentences={} wall={wall}ms",
            first_text_ms.map(|ms| ms.saturating_sub(onset)),
            sentences.len()
        );
        for (begin, end, text) in &sentences {
            println!("  [{begin:>7}-{end:>7}] {text}");
        }
    });
    Ok(())
}
