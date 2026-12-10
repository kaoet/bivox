# 本地识别模型准备脚本（开发运行与发布打包共用）
#
# X-ASR 480ms punct int8（Apache-2.0，见 THIRD_PARTY_NOTICES.md）：
#   - 归档缓存在 dist\.models-cache\，解压结果缓存在 dist\models\x-asr\；
#   - 只在缓存缺失时下载一次（约 134 MB），之后所有调用都复用；
#   - 通过 -Target 指定目标模型目录（默认就是 dist\models\x-asr）：
#       * 与缓存相同：直接复用；
#       * 不同：优先建立目录联接（junction，不占空间、改缓存即生效），
#         失败再复制文件。
#
# 用法：
#   .\scripts\local-model.ps1                                     # 准备 dist\models\x-asr
#   .\scripts\local-model.ps1 -Target target\debug\models\x-asr    # 给 dev-run 用
#   .\scripts\local-model.ps1 -Target dist\models\x-asr            # package 用（即默认值）

param([string]$Target = "")

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root "dist"
$cache = Join-Path $dist ".models-cache"
$canonical = Join-Path $dist "models\x-asr"

$modelArchive = "sherpa-onnx-x-asr-480ms-streaming-zipformer-transducer-zh-en-punct-int8-2026-06-05.tar.bz2"
$modelUrl = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/$modelArchive"
$modelStem = "sherpa-onnx-x-asr-480ms-streaming-zipformer-transducer-zh-en-punct-int8-2026-06-05"
$modelFiles = @("tokens.txt", "encoder.int8.onnx", "decoder.onnx", "joiner.int8.onnx")

if (-not $Target) { $Target = $canonical }

function Test-ModelComplete([string]$dir) {
    if (-not (Test-Path $dir)) { return $false }
    foreach ($name in $modelFiles) {
        if (-not (Test-Path (Join-Path $dir $name))) { return $false }
    }
    return $true
}

function Remove-DirLinkOrDir([string]$path) {
    if (-not (Test-Path $path)) { return }
    $item = Get-Item $path -Force
    if ($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) {
        # 只删联接本身，不递归进目标目录
        [System.IO.Directory]::Delete($path, $false)
    } else {
        Remove-Item $path -Recurse -Force
    }
}

# 1) 确保共享缓存 dist\models\x-asr 完整
if (-not (Test-ModelComplete $canonical)) {
    New-Item -ItemType Directory -Path $cache -Force | Out-Null
    $archivePath = Join-Path $cache $modelArchive
    if (-not (Test-Path $archivePath)) {
        Write-Host "下载本地识别模型（约 134 MB）：$modelUrl"
        Invoke-WebRequest -Uri $modelUrl -OutFile $archivePath -UseBasicParsing
    } else {
        Write-Host "复用已下载的模型归档：$archivePath"
    }

    $extract = Join-Path $cache "extract"
    if (Test-Path $extract) { Remove-Item $extract -Recurse -Force }
    New-Item -ItemType Directory -Path $extract -Force | Out-Null
    & tar -xf $archivePath -C $extract
    if ($LASTEXITCODE -ne 0) { throw "解压模型归档失败：$archivePath" }

    $source = Join-Path $extract $modelStem
    if (-not (Test-Path $source)) { throw "解压后找不到模型目录：$source" }
    New-Item -ItemType Directory -Path $canonical -Force | Out-Null
    foreach ($name in $modelFiles) {
        Copy-Item (Join-Path $source $name) (Join-Path $canonical $name) -Force
    }
    Remove-Item $extract -Recurse -Force
}

if (-not (Test-ModelComplete $canonical)) {
    throw "本地识别模型缓存不完整：$canonical"
}

# 2) 准备目标目录
$targetFull = [System.IO.Path]::GetFullPath($Target)
$canonicalFull = [System.IO.Path]::GetFullPath($canonical)
if ($targetFull -eq $canonicalFull -or (Test-ModelComplete $targetFull)) {
    exit 0
}

$parent = Split-Path -Parent $targetFull
if ($parent) { New-Item -ItemType Directory -Path $parent -Force | Out-Null }
Remove-DirLinkOrDir $Target

try {
    New-Item -ItemType Junction -Path $Target -Target $canonicalFull | Out-Null
    Write-Host "本地识别模型目录联接：$Target -> $canonicalFull"
} catch {
    New-Item -ItemType Directory -Path $Target -Force | Out-Null
    foreach ($name in $modelFiles) {
        Copy-Item (Join-Path $canonical $name) (Join-Path $Target $name) -Force
    }
    Write-Host "已复制本地识别模型到：$Target"
}
