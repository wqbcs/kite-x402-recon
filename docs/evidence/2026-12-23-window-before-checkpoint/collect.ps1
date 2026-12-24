# The window is written before the checkpoint is removed.
#
# Host: Windows (PowerShell 7). No network: the bundled mock fixture is the chain.
#
#   .\collect.ps1
#
# 1. A capture whose sidecar staging path is occupied: the whole range is read,
#    only the last write fails. What survives is the point of the record.
# 2. The path is freed and `--resume` finishes the run: the window appears, the
#    checkpoint goes, and the ledger is not rewritten.

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = (Resolve-Path (Join-Path $here '..\..\..')).Path
$bin = if ($env:BIN) { $env:BIN } else { Join-Path $root 'target\debug\recon.exe' }
$work = Join-Path ([IO.Path]::GetTempPath()) ('recon-window-order-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
$ledger = Join-Path $work 'ledger.jsonl'
$checkpoint = "$ledger.checkpoint.json"
$window = "$ledger.window.json"
$staging = "$window.tmp"
$lock = "$ledger.lock"

function Emit([string]$name, [string]$text) {
    $text | Out-File -FilePath (Join-Path $here $name) -Encoding utf8
}

Push-Location $root
try {
    # 1. The staging path is a directory, so `write_window` cannot put its
    #    temporary file there after the range has been read to the end.
    New-Item -ItemType Directory -Path $staging | Out-Null
    & $bin --config recon.example.toml capture --out $ledger *>&1 | Out-File -FilePath (Join-Path $here '1-capture.out') -Encoding utf8
    Emit '1-exit.txt' "$LASTEXITCODE"
    Emit '1-ledger-records.txt' "$((Get-Content $ledger | Where-Object { $_.Trim() }).Count)"
    Emit '1-checkpoint-exists.txt' "$(Test-Path $checkpoint)"
    Emit '1-window-exists.txt' "$(Test-Path $window)"
    Emit '1-lock-exists.txt' "$(Test-Path $lock)"
    (Get-FileHash $ledger -Algorithm SHA256).Hash.ToLower() | Out-File -FilePath (Join-Path $here '1-ledger-sha256.txt') -Encoding utf8

    # 2. Free the path: the resume has nothing left to read and still finishes.
    Remove-Item -Path $staging -Force
    & $bin --config recon.example.toml capture --resume --out $ledger *>&1 | Out-File -FilePath (Join-Path $here '2-resume.out') -Encoding utf8
    Emit '2-exit.txt' "$LASTEXITCODE"
    Emit '2-window-exists.txt' "$(Test-Path $window)"
    Emit '2-checkpoint-exists.txt' "$(Test-Path $checkpoint)"
    Emit '2-ledger-records.txt' "$((Get-Content $ledger | Where-Object { $_.Trim() }).Count)"
    (Get-FileHash $ledger -Algorithm SHA256).Hash.ToLower() | Out-File -FilePath (Join-Path $here '2-ledger-sha256.txt') -Encoding utf8
    Emit '2-window-records.txt' "$((Get-Content $window -Raw | ConvertFrom-Json).records)"
}
finally {
    Pop-Location
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
