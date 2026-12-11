# 第三方组件与许可声明

Bivox 的发布包（`bivox.exe` 与 `models/x-asr/`）包含以下第三方组件。按各自许可要求，随附版权与许可声明。

## sherpa-onnx

- 项目：<https://github.com/k2-fsa/sherpa-onnx>
- 版本：2.0.4（Rust crate `sherpa-onnx`，静态链接进 `bivox.exe`）
- 许可：Apache-2.0，版权归 k2-fsa / Next-gen Kaldi 项目贡献者；许可全文见随包 `LICENSE-APACHE`
- 说明：本地流式识别的推理运行时；其静态库内含 ONNX Runtime。

## ONNX Runtime

- 项目：<https://github.com/microsoft/onnxruntime>
- 版本：1.28.2（随 sherpa-onnx 静态库一起链接进 `bivox.exe`）
- 许可：MIT，Copyright (c) Microsoft Corporation
- 说明：ONNX Runtime 自身还包含第三方组件，完整声明见其仓库的
  [`ThirdPartyNotices.txt`](https://github.com/microsoft/onnxruntime/blob/main/ThirdPartyNotices.txt)。

```text
MIT License

Copyright (c) Microsoft Corporation

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## X-ASR（本地识别模型）

- 项目：<https://github.com/Gilgamesh-J/X-ASR>
- 模型页：<https://huggingface.co/GilgameshWind/X-ASR-zh-en>
- 版本：`sherpa-onnx-x-asr-480ms-streaming-zipformer-transducer-zh-en-punct-int8-2026-06-05`
- 文件：`models/x-asr/` 下的 `tokens.txt`、`encoder.int8.onnx`、`decoder.onnx`、`joiner.int8.onnx`
- 许可：Apache-2.0，版权归 X-ASR 项目作者；许可全文见随包 `LICENSE-APACHE`

## msedge-tts

- 项目：<https://github.com/hs-CN/msedge-tts>
- 版本：0.4.1（`vendor/msedge-tts`，仅改动 WebSocket 端点为 `api.msedgeservices.com`）
- 许可：MIT，Copyright (c) 2024 shuai.huang

```text
MIT License

Copyright (c) 2024 shuai.huang

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## minimp3

- 项目：<https://github.com/germangb/minimp3-rs>
- 版本：0.6.1（Rust crate `minimp3`）
- 许可：MIT，Copyright (c) 2018 German Gomez Bajo / Copyright (c) 2025 Philipp Schuster
- 说明：Edge TTS 返回的 MP3 在本地逐帧解码为 PCM。

## 其他 Rust 依赖

其余 Rust crate 的许可信息见仓库的 `Cargo.lock` 与各 crate 的仓库页面；它们以源码形式编译进
`bivox.exe`。
