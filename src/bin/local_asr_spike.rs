//! 临时 spike：用 sherpa-onnx 跑 X-ASR 流式识别，测首字延迟与逐句结果。
//!
//! 只在 M1 阶段使用，用来验证「仓库里能静态链接 sherpa-onnx」以及真实流式行为；
//! 不随发布包分发，M3 接入 `asr_line` 后删除或改造成调试工具。
//!
//! ```text
//! cargo run --release --bin local_asr_spike -- <wav> --model <dir> [--chunk-ms 100]
//!     [--threads 2] [--streams 1] [--endpoint-silence 1.2]
//! ```

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use clap::Parser;
use sherpa_onnx::{OnlineRecognizer, OnlineRecognizerConfig, OnlineTransducerModelConfig};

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
    /// ONNX Runtime 线程数。
    #[arg(long, default_value_t = 2)]
    threads: i32,
    /// 同时解码几路（共享同一个 recognizer）。
    #[arg(long, default_value_t = 1)]
    streams: usize,
    /// 句终规则 2 的尾部静音（秒）。
    #[arg(long, default_value_t = 1.2)]
    endpoint_silence: f32,
}

/// 一路解码的结果。
struct StreamReport {
    first_text_ms: Option<u64>,
    sentences: Vec<(u64, u64, String)>,
    decode_ms: u128,
}

/// 第一段超过阈值的音频位置（毫秒），用于把首字延迟换算成「相对说话开始」。
fn speech_onset_ms(samples: &[f32]) -> u64 {
    let index = samples
        .iter()
        .position(|s| s.abs() > 0.01)
        .unwrap_or(samples.len());
    (index * 1000 / 16_000) as u64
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

fn pick(dir: &Path, names: &[&str]) -> Result<PathBuf> {
    for name in names {
        let path = dir.join(name);
        if path.exists() {
            return Ok(path);
        }
    }
    Err(anyhow!("{} 下找不到 {}", dir.display(), names.join(" 或 ")))
}

fn build_config(args: &Args) -> Result<OnlineRecognizerConfig> {
    let dir = &args.model;
    let transducer = OnlineTransducerModelConfig {
        encoder: Some(
            pick(dir, &["encoder.int8.onnx", "encoder.onnx"])?
                .to_string_lossy()
                .into_owned(),
        ),
        decoder: Some(
            pick(dir, &["decoder.onnx", "decoder.int8.onnx"])?
                .to_string_lossy()
                .into_owned(),
        ),
        joiner: Some(
            pick(dir, &["joiner.int8.onnx", "joiner.onnx"])?
                .to_string_lossy()
                .into_owned(),
        ),
    };
    let tokens = pick(dir, &["tokens.txt"])?.to_string_lossy().into_owned();

    let mut config = OnlineRecognizerConfig::default();
    config.model_config.transducer = transducer;
    config.model_config.tokens = Some(tokens);
    config.model_config.num_threads = args.threads;
    config.model_config.provider = Some("cpu".to_string());
    config.enable_endpoint = true;
    config.rule1_min_trailing_silence = 2.4;
    config.rule2_min_trailing_silence = args.endpoint_silence;
    config.rule3_min_utterance_length = 20.0;
    Ok(config)
}

fn run_stream(
    recognizer: &OnlineRecognizer,
    samples: &[f32],
    chunk: usize,
    pace: Option<Duration>,
) -> StreamReport {
    let stream = recognizer.create_stream();
    let mut report = StreamReport {
        first_text_ms: None,
        sentences: Vec::new(),
        decode_ms: 0,
    };
    let mut fed = 0usize;
    let mut sentence_start_ms = 0u64;

    for block in samples.chunks(chunk) {
        if let Some(delay) = pace {
            std::thread::sleep(delay);
        }
        stream.accept_waveform(16_000, block);
        fed += block.len();

        let started = Instant::now();
        while recognizer.is_ready(&stream) {
            recognizer.decode(&stream);
        }
        report.decode_ms += started.elapsed().as_millis();

        let text = recognizer
            .get_result(&stream)
            .map(|r| r.text)
            .unwrap_or_default();
        if report.first_text_ms.is_none() && !text.trim().is_empty() {
            report.first_text_ms = Some((fed * 1000 / 16_000) as u64);
        }

        if recognizer.is_endpoint(&stream) {
            let end_ms = (fed * 1000 / 16_000) as u64;
            let text = recognizer
                .get_result(&stream)
                .map(|r| r.text)
                .unwrap_or_default();
            if !text.trim().is_empty() {
                report
                    .sentences
                    .push((sentence_start_ms, end_ms, text.trim().to_string()));
            }
            recognizer.reset(&stream);
            sentence_start_ms = end_ms;
        }
    }

    // 末尾补 0.8 秒静音，让最后一两个 token 有机会吐出（与官方 CLI 的 tail padding 一致）。
    let tail = vec![0.0f32; 16_000 * 8 / 10];
    stream.accept_waveform(16_000, &tail);
    let started = Instant::now();
    while recognizer.is_ready(&stream) {
        recognizer.decode(&stream);
    }
    report.decode_ms += started.elapsed().as_millis();

    stream.input_finished();
    let started = Instant::now();
    while recognizer.is_ready(&stream) {
        recognizer.decode(&stream);
    }
    report.decode_ms += started.elapsed().as_millis();
    let text = recognizer
        .get_result(&stream)
        .map(|r| r.text)
        .unwrap_or_default();
    if !text.trim().is_empty() {
        report.sentences.push((
            sentence_start_ms,
            (samples.len() * 1000 / 16_000) as u64,
            text.trim().to_string(),
        ));
    }
    report
}

fn main() -> Result<()> {
    let args = Args::parse();
    let samples = read_wav(&args.wav)?;
    let audio_ms = (samples.len() * 1000 / 16_000) as u64;
    let onset = speech_onset_ms(&samples);

    let config = build_config(&args)?;
    let started = Instant::now();
    let recognizer = OnlineRecognizer::create(&config)
        .ok_or_else(|| anyhow!("创建 recognizer 失败（模型路径或模型类型不对）"))?;
    let load_ms = started.elapsed().as_millis();

    let chunk = (16_000 * args.chunk_ms as usize / 1000).max(160);
    println!(
        "audio={audio_ms}ms chunk={}ms threads={} streams={} load={load_ms}ms",
        args.chunk_ms, args.threads, args.streams
    );

    let wall = Instant::now();
    if args.streams <= 1 {
        let pace = None;
        let report = run_stream(&recognizer, &samples, chunk, pace);
        print_report(0, &report, audio_ms, onset);
    } else {
        let reports = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..args.streams)
                .map(|_| {
                    let recognizer = &recognizer;
                    let samples = &samples;
                    scope.spawn(move || run_stream(recognizer, samples, chunk, None))
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("解码线程 panic"))
                .collect::<Vec<_>>()
        });
        for (index, report) in reports.iter().enumerate() {
            print_report(index, report, audio_ms, onset);
        }
    }
    println!("wall={}ms", wall.elapsed().as_millis());
    Ok(())
}

fn print_report(index: usize, report: &StreamReport, audio_ms: u64, onset_ms: u64) {
    let rtf = report.decode_ms as f64 / audio_ms.max(1) as f64;
    println!(
        "stream{index}: first_text={:?} sentences={} decode={}ms rtf={rtf:.3}",
        report.first_text_ms.map(|ms| ms.saturating_sub(onset_ms)),
        report.sentences.len(),
        report.decode_ms
    );
    for (begin, end, text) in &report.sentences {
        println!("  [{begin:>7}-{end:>7}] {text}");
    }
}
