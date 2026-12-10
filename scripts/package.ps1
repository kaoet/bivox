# 发布打包脚本
#
# 产物：dist\bivox-<version>-win64.zip
#   包含 bivox.exe + models\x-asr\（本地识别模型）+ README.md +
#   THIRD_PARTY_NOTICES.md + LICENSE-MIT + LICENSE-APACHE
#   （不含 config.toml / 调试工具 / 缓存 / 日志；运行时全部静态链接）
#
# 本地识别模型由 scripts\local-model.ps1 统一准备：归档缓存在 dist\.models-cache\，
# 解压结果缓存在 dist\models\x-asr\，只在缺失时下载一次，重复打包直接复用。
#
# 用法：
#   .\scripts\package.ps1             # 构建 release 并打包
#   .\scripts\package.ps1 -NoBuild    # 跳过 cargo build（用现有 target\release\bivox.exe 打包）

param([switch]$NoBuild)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$versionLine = Select-String -Path "Cargo.toml" -Pattern '^version = "([^"]+)"' | Select-Object -First 1
if (-not $versionLine) { throw "Cargo.toml 里找不到 package version" }
$version = $versionLine.Matches[0].Groups[1].Value

if (-not $NoBuild) {
    & cargo build --release --bin bivox
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

$exe = Join-Path $root "target\release\bivox.exe"
if (-not (Test-Path $exe)) {
    throw "找不到 $exe；先执行 cargo build --release --bin bivox 或去掉 -NoBuild"
}

$dist = Join-Path $root "dist"
$stage = Join-Path $dist "bivox-$version-win64"
$zip = Join-Path $dist "bivox-$version-win64.zip"
$modelDir = Join-Path $dist "models\x-asr"

& (Join-Path $PSScriptRoot "local-model.ps1") -Target $modelDir
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
if (-not (Test-Path (Join-Path $modelDir "encoder.int8.onnx"))) {
    throw "本地识别模型不完整：$modelDir"
}

if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Path $stage -Force | Out-Null

Copy-Item $exe $stage
Copy-Item (Join-Path $root "README.md") $stage
Copy-Item (Join-Path $root "THIRD_PARTY_NOTICES.md") $stage
Copy-Item (Join-Path $root "LICENSE-MIT") $stage
Copy-Item (Join-Path $root "LICENSE-APACHE") $stage
$stageModelDir = Join-Path $stage "models\x-asr"
New-Item -ItemType Directory -Path $stageModelDir -Force | Out-Null
Get-ChildItem $modelDir -File | ForEach-Object {
    Copy-Item $_.FullName (Join-Path $stageModelDir $_.Name)
}

if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip -CompressionLevel Optimal

function Get-DirSizeMb([string]$path) {
    $bytes = (Get-ChildItem $path -Recurse -File | Measure-Object -Property Length -Sum).Sum
    return [math]::Round($bytes / 1MB, 2)
}

$sizeMb = [math]::Round((Get-Item $zip).Length / 1MB, 2)
$exeMb = [math]::Round((Get-Item $exe).Length / 1MB, 2)
$modelMb = Get-DirSizeMb $stageModelDir
Write-Host "打包完成：$zip"
Write-Host "  版本：$version"
Write-Host "  bivox.exe：$exeMb MB"
Write-Host "  models\x-asr：$modelMb MB"
Write-Host "  zip：$sizeMb MB"
Write-Host "  内容：bivox.exe + models\x-asr\ + README.md + THIRD_PARTY_NOTICES.md + LICENSE-MIT + LICENSE-APACHE"
Write-Host "  （无 config.toml、无密钥、无 DLL）"
