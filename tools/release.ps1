<#
.SYNOPSIS
  Выпуск mdLister в GitLab: тесты, release-сборка, тег vX.Y.Z, загрузка exe и страница релиза.

.DESCRIPTION
  Версия берётся из Cargo.toml (поле version). Чтобы выпустить новую — поднимите её, закоммитьте и запушьте.
  Токен GitLab с правом api — в переменной окружения GITLAB_TOKEN (процесс или пользователь Windows).
  Если релиз упал после того, как тег уже ушёл в GitLab, просто запустите скрипт ещё раз — он продолжит.

  Запуск:  powershell -ExecutionPolicy Bypass -File tools\release.ps1 [-Notes "текст"] [-DryRun]

.PARAMETER Notes
  Текст «Что нового». По умолчанию — заголовки коммитов с прошлого релиза.

.PARAMETER DryRun
  Только проверки, тесты и сборка: без тега, загрузки и релиза. Токен не нужен.
#>
[CmdletBinding()]
param(
    [string]$Notes = '',
    [switch]$DryRun
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8   # заголовки коммитов на русском
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Stop-Release([string]$Text) { Write-Host "✗ $Text" -ForegroundColor Red; exit 1 }
function Write-Step([string]$Text) { Write-Host "→ $Text" -ForegroundColor Cyan }
function Invoke-Tool([string]$Exe, [string[]]$ToolArgs) {
    & $Exe @ToolArgs
    if ($LASTEXITCODE -ne 0) { Stop-Release "$Exe $($ToolArgs -join ' ') — код $LASTEXITCODE" }
}
function Get-Git([string[]]$GitArgs) {
    $out = & git @GitArgs
    if ($LASTEXITCODE -ne 0) { Stop-Release "git $($GitArgs -join ' ') — код $LASTEXITCODE" }
    return (($out | Out-String).Trim())
}

# --- откуда и что выпускаем
$token = $env:GITLAB_TOKEN
if (-not $token) { $token = [Environment]::GetEnvironmentVariable('GITLAB_TOKEN', 'User') }
if (-not $token -and -not $DryRun) {
    Stop-Release "Нет токена. Создайте в GitLab личный токен с правом api и выполните:`n  [Environment]::SetEnvironmentVariable('GITLAB_TOKEN', '<токен>', 'User')"
}

$remote = Get-Git @('remote', 'get-url', 'origin')
if ($remote -notmatch '^https://([^/]+)/(.+?)(\.git)?$') { Stop-Release "origin не похож на https-адрес GitLab: $remote" }
$gitlab = 'https://' + $Matches[1]
$projPath = $Matches[2]
$api = "$gitlab/api/v4/projects/" + [Uri]::EscapeDataString($projPath)
$headers = @{ 'PRIVATE-TOKEN' = $token }

$verLine = Select-String -Path 'Cargo.toml' -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
if (-not $verLine) { Stop-Release 'В Cargo.toml не нашлась строка version' }
$ver = $verLine.Matches[0].Groups[1].Value
$tag = "v$ver"
Write-Step "Выпуск mdLister $ver ($tag) → $gitlab"

# --- состояние репозитория
if ((Get-Git @('rev-parse', '--abbrev-ref', 'HEAD')) -ne 'main') { Stop-Release 'Выпускаем только из ветки main' }
if (Get-Git @('status', '--porcelain')) { Stop-Release 'Есть незакоммиченные изменения — закоммитьте или уберите их' }
Invoke-Tool 'git' @('fetch', '-q', '--tags', 'origin')
$head = Get-Git @('rev-parse', 'HEAD')
if ($head -ne (Get-Git @('rev-parse', 'origin/main'))) { Stop-Release 'main не совпадает с origin/main — сначала git push (или git pull)' }

$resume = $false
if (Get-Git @('tag', '--list', $tag)) {
    if ((Get-Git @('rev-list', '-n', '1', $tag)) -ne $head) {
        Stop-Release "Тег $tag уже есть на другом коммите — поднимите version в Cargo.toml"
    }
    if (-not $DryRun) {
        $exists = $true
        try { Invoke-RestMethod -Uri "$api/releases/$tag" -Headers $headers | Out-Null }
        catch {
            if ($_.Exception.Response -and [int]$_.Exception.Response.StatusCode -eq 404) { $exists = $false } else { throw }
        }
        if ($exists) { Stop-Release "Релиз $tag уже опубликован — поднимите version в Cargo.toml" }
    }
    $resume = $true
    Write-Step "Тег $tag уже стоит на этом коммите — продолжаю с загрузки"
}

# --- тесты и сборка
Write-Step 'Тесты'
Invoke-Tool 'cargo' @('test', '--quiet')
Invoke-Tool 'node' @('tools/sql_test.mjs')
Write-Step 'Release-сборка'
Invoke-Tool 'cargo' @('build', '--release')
if (Get-Git @('status', '--porcelain')) { Stop-Release 'Сборка изменила файлы (обычно Cargo.lock после смены версии) — закоммитьте их и запустите снова' }

$exe = Join-Path $root 'target\release\mdlister.exe'
$hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $exe).Hash.ToLower()
$sizeKb = [Math]::Round((Get-Item -LiteralPath $exe).Length / 1KB)

if (-not $Notes) {
    $prev = (Get-Git @('tag', '--list', 'v*', '--sort=-v:refname')) -split "`r?`n" | Where-Object { $_ -and $_ -ne $tag } | Select-Object -First 1
    $range = if ($prev) { "$prev..HEAD" } else { 'HEAD' }
    $Notes = Get-Git @('log', $range, '--no-merges', '--pretty=format:- %s')
}

if ($DryRun) {
    Write-Host ''
    Write-Host "Проверки и сборка прошли. Был бы выпущен ${tag}:" -ForegroundColor Green
    Write-Host "  exe: $exe ($sizeKb КБ, SHA-256 $hash)"
    Write-Host "  Что нового:`n$Notes"
    exit 0
}

# --- тег, загрузка, релиз
if (-not $resume) {
    Write-Step "Тег $tag"
    Invoke-Tool 'git' @('tag', '-a', $tag, '-m', "mdLister $ver")
    Invoke-Tool 'git' @('push', '-q', 'origin', $tag)
}

Write-Step 'Загрузка mdlister.exe'
Add-Type -AssemblyName System.Net.Http
$http = New-Object System.Net.Http.HttpClient
$http.DefaultRequestHeaders.Add('PRIVATE-TOKEN', $token)
$form = New-Object System.Net.Http.MultipartFormDataContent
$file = New-Object System.Net.Http.ByteArrayContent(, [IO.File]::ReadAllBytes($exe))
$file.Headers.ContentType = [System.Net.Http.Headers.MediaTypeHeaderValue]::Parse('application/octet-stream')
$form.Add($file, 'file', 'mdlister.exe')
$resp = $http.PostAsync("$api/uploads", $form).Result
$body = $resp.Content.ReadAsStringAsync().Result
if (-not $resp.IsSuccessStatusCode) { Stop-Release "Загрузка exe: $([int]$resp.StatusCode) $body" }
$up = $body | ConvertFrom-Json
if ($up.PSObject.Properties['full_path']) { $url = $gitlab + $up.full_path }
else { $url = (Invoke-RestMethod -Uri $api -Headers $headers).web_url + $up.url }

Write-Step 'Страница релиза'
$desc = "## Что нового`n`n$Notes`n`n## Скачать`n`n[mdlister.exe]($url) — $sizeKb КБ, Windows 10/11 x64. Установка не нужна.`n`nSHA-256: ``$hash``"
$payload = @{
    name        = "mdLister $ver"
    tag_name    = $tag
    description = $desc
    assets      = @{ links = @(@{ name = "mdlister.exe ($sizeKb КБ)"; url = $url; link_type = 'package' }) }
} | ConvertTo-Json -Depth 6
$rel = Invoke-RestMethod -Method Post -Uri "$api/releases" -Headers $headers `
    -ContentType 'application/json; charset=utf-8' -Body ([Text.Encoding]::UTF8.GetBytes($payload))

Write-Host ''
Write-Host "✓ Выпущен $tag" -ForegroundColor Green
if ($rel.PSObject.Properties['_links'] -and $rel._links.PSObject.Properties['self']) { Write-Host "  $($rel._links.self)" }
else { Write-Host "  $gitlab/$projPath/-/releases" }
