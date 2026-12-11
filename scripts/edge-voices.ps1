# 重新生成 assets/edge_voices.json（微软 Edge 朗读支持的完整音色表）。
#
# 用法：.\scripts\edge-voices.ps1
# 输出按键名（locale、short_name）排序，便于 diff；只在 Edge 音色变化时手动运行。
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$url = 'https://speech.platform.bing.com/consumer/speech/synthesize/readaloud/voices/list?trustedclienttoken=6A5AA1D4EAFF4E9FB37E23D68491D6F4'
$voices = Invoke-RestMethod $url -TimeoutSec 30
$rows = $voices |
    Where-Object { $_.ShortName -and $_.Locale } |
    Sort-Object Locale, ShortName |
    ForEach-Object {
        [ordered]@{
            short_name = $_.ShortName
            locale     = $_.Locale
            gender     = [string]$_.Gender
        }
    }

$json = ConvertTo-Json -InputObject @($rows) -Depth 3
$path = Join-Path $PSScriptRoot '..\assets\edge_voices.json'
[System.IO.File]::WriteAllText($path, $json + "`n", [System.Text.UTF8Encoding]::new($false))
Write-Host "written $($rows.Count) voices to $path"
