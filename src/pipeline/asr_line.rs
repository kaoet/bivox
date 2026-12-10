//! 「未门控音频块 → ASR」的共用接线（D36/D39/D43）。
//!
//! 我方（麦克风）与他人（进程环回）线路只负责把 16 kHz / 单声道 / PCM16 块送进
//! `audio_rx`，这里做两件事：
//!
//! ```text
//! audio_rx ──▶ 电平 tap ──▶ QwenAsrClient ──▶ AsrEvent
//! ```
//!
//! 电平 tap 供顶栏的两条分段电平条使用（D43）。音频**全量上传**：识别服务自己会跳过
//! 静音（静音与非语音不计费），本地门控只会把轻声和短句一起丢掉。
//!
//! 断线重连由 ASR 客户端自己处理；它在断开时向下游发「空文本 + 句终」让半句收口。

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::{Result, anyhow};
use eframe::egui;
use tokio::sync::mpsc::{self, UnboundedSender};
use tokio::task::JoinHandle as TaskHandle;

use crate::audio::meter;
use crate::client::AsrEvent;
use crate::client::local_asr::LocalAsrEngine;
use crate::client::qwen_asr::QwenAsrClient;
use crate::events::PipelineEvent;

/// 一条识别线路：ASR 任务 + 电平 tap 任务。
pub struct AsrLine {
    /// 识别事件流（句级中间结果/最终结果）；取走后为 `None`。
    pub events: Option<mpsc::Receiver<AsrEvent>>,
    /// ASR 任务；会话收尾时 await。
    pub task: TaskHandle<()>,
    /// 电平 tap 任务（PCM16 → 0..1）。
    pub level_task: TaskHandle<()>,
    /// 供 GUI 读取的共享电平（f32 bits）。
    pub level: Arc<AtomicU32>,
}

impl AsrLine {
    /// 停止一条线路：先关音频输入，再等 ASR 任务退出。
    ///
    /// 调用方应在此之前 drop 采集/请求进程环回停止，并置位 `running=false`。
    pub async fn shutdown(self, timeout: std::time::Duration) {
        let AsrLine {
            events,
            task,
            level_task,
            level,
        } = self;
        level.store(0.0_f32.to_bits(), Ordering::Relaxed);
        // 关掉事件接收端；ASR 任务随后发送失败会自行退出。
        drop(events);
        // 先让电平 tap 退出，从而关闭 ASR 的音频输入端。
        level_task.abort();
        let _ = level_task.await;
        if tokio::time::timeout(timeout, task).await.is_err() {
            log::warn!("等待识别任务收尾超时（{}s）", timeout.as_secs());
        }
    }
}

/// 启动一条识别线路所需的参数。
pub struct AsrLineParams<'a> {
    pub api_key: String,
    pub model: &'a str,
    pub ws_url: &'a str,
    pub language_hints: Vec<String>,
    /// 预编译热词列表 ID；`None` = 本次识别不使用热词（本地档始终为 `None`）。
    pub vocabulary_id: Option<String>,
    /// 本地引擎；`Some` 时走本地识别，忽略云端连接参数。
    pub local: Option<Arc<LocalAsrEngine>>,
    /// 未门控的 16 kHz 单声道 PCM16 块（来自麦克风或进程环回）。
    pub audio_rx: mpsc::Receiver<Vec<u8>>,
    /// 电平条共享值（f32 bits）。
    pub level: Arc<AtomicU32>,
    /// 会话是否仍在运行（ASR 客户端在致命错误时也会置 false）。
    pub running: Arc<std::sync::atomic::AtomicBool>,
    /// 是否用户主动停止（决定错误要不要上报）。
    pub user_stopped: Arc<std::sync::atomic::AtomicBool>,
    pub events: UnboundedSender<PipelineEvent>,
    pub repaint: egui::Context,
}

/// 启动电平 tap 与 ASR 任务，返回识别事件流与需要收尾的任务。
pub fn spawn(params: AsrLineParams<'_>) -> Result<AsrLine> {
    let AsrLineParams {
        api_key,
        model,
        ws_url,
        language_hints,
        vocabulary_id,
        local,
        audio_rx,
        level,
        running,
        user_stopped,
        events,
        repaint,
    } = params;

    // 电平 tap：取原始输入的 RMS 供顶栏显示，同时把音频原样转发给 ASR。
    let (level_tx, level_rx) = mpsc::channel::<Vec<u8>>(100);
    let meter_level = level.clone();
    let level_task = tokio::spawn(async move {
        let mut rx = audio_rx;
        while let Some(chunk) = rx.recv().await {
            meter_level.store(meter::pcm16_percent(&chunk).to_bits(), Ordering::Relaxed);
            if level_tx.send(chunk).await.is_err() {
                break;
            }
        }
        meter_level.store(0.0_f32.to_bits(), Ordering::Relaxed);
    });

    // ASR 任务
    let (tx_asr, rx_asr) = mpsc::channel(100);
    let model = model.to_string();
    let ws_url = ws_url.to_string();
    let task = if let Some(engine) = local {
        // 本地推理是阻塞 CPU 活：放进 spawn_blocking，不占 tokio worker。
        let user_stopped = user_stopped.clone();
        tokio::spawn(async move {
            let result =
                tokio::task::spawn_blocking(move || engine.run_stream(level_rx, tx_asr, running))
                    .await;
            let err = match result {
                Ok(Ok(())) => None,
                Ok(Err(err)) => Some(err),
                Err(join) => Some(anyhow!("本地识别线程异常退出：{join}")),
            };
            if let Some(err) = err
                && !user_stopped.load(Ordering::SeqCst)
            {
                // best-effort: 界面可能已退出，失败只上报不阻塞
                let _ = events.send(PipelineEvent::Error {
                    context: "本地语音识别异常".to_string(),
                    detail: format!("{err:#}"),
                });
                repaint.request_repaint();
            }
        })
    } else {
        tokio::spawn(async move {
            if let Err(err) = QwenAsrClient::run_duplex(
                api_key,
                model,
                ws_url,
                language_hints,
                vocabulary_id,
                level_rx,
                tx_asr,
                running,
            )
            .await
            {
                // 用户主动停止时的连接错误属于预期收尾，不弹错误条
                if !user_stopped.load(Ordering::SeqCst) {
                    // best-effort: 界面可能已退出，失败只上报不阻塞
                    let _ = events.send(PipelineEvent::Error {
                        context: "语音识别服务异常".to_string(),
                        detail: format!("{err:#}"),
                    });
                    repaint.request_repaint();
                }
            }
        })
    };

    Ok(AsrLine {
        events: Some(rx_asr),
        task,
        level_task,
        level,
    })
}
