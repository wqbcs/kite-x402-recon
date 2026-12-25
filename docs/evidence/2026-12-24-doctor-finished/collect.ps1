# `recon doctor` tells a finished capture from a stopped one.
#
# Host: Windows (PowerShell 7). No network: the bundled mock fixture is the chain.
#
#   .\collect.ps1
#
# 1. A capture whose sidecar staging path is occupied: the range is read to the
#    end, only the window write fails, so the ledger is a checkpoint and no window
#    — the "stopped" state doctor has always reported.
# 2. Doctor on that state: `ledger.window` names a capture that stopped.
# 3. The window the interrupted run would have written is staged from an identical
#    capture of the same range (same bytes, so the same `ledger_digest`): the state
#    a kill between the two closing steps leaves. Doctor must say the range was
#    read to the end and only the removal is owed.
# 4. The resume reads nothing, removes the checkpoint, and doctor proves the file.

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = (Resolve-Path (Join-Path $here '..\..\..')).Path
$bin = if ($env:BIN) { $env:BIN } else { Join-Path $root 'target\debug\recon.exe' }
$work = Join-Path ([IO.Path]::GetTempPath()) ('recon-doctor-finished-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
$ledger = Join-Path $work 'ledger.jsonl'
$checkpoint = "$ledger.checkpoint.json"
$window = "$ledger.window.json"
$staging = "$window.tmp"
$donor = Join-Path $work 'donor.jsonl'
$donorWindow = "$donor.window.json"

function Emit([string]$name, [string]$text) {
    $text | Out-File -FilePath (Join-Path $here $name) -Encoding utf8
}

function Doctor([string]$name) {
    $env:RECON_LEDGER_PATH = $ledger
    $out = & $bin --config recon.example.toml doctor *>&1 | Out-String
    $out | Out-File -FilePath (Join-Path $here $name) -Encoding utf8
    Emit ($name -replace '\.out$', '-exit.txt') "$LASTEXITCODE"
    $line = ($out -split "`r?`n" | Where-Object { $_ -match '\[(ok|warn|fail|skip)\s*\] ledger\.window' }) -join ' '
    Emit ($name -replace '\.out$', '-window.txt') $line
}

Push-Location $root
try {
    # 1. Read the range, fail only on the window write.
    New-Item -ItemType Directory -Path $staging | Out-Null
    & $bin --config recon.example.toml capture --out $ledger *>&1 | Out-File -FilePath (Join-Path $here '1-capture.out') -Encoding utf8
    Emit '1-exit.txt' "$LASTEXITCODE"
    Emit '1-checkpoint-exists.txt' "$(Test-Path $checkpoint)"
    Emit '1-window-exists.txt' "$(Test-Path $window)"
    (Get-FileHash $ledger -Algorithm SHA256).Hash.ToLower() | Out-File -FilePath (Join-Path $here '1-ledger-sha256.txt') -Encoding utf8

    # 2. Doctor on the stopped state.
    Doctor '2-doctor-stopped.out'

    # 3. Stage the window an identical capture writes, then doctor again.
    & $bin --config recon.example.toml capture --out $donor *>&1 | Out-File -FilePath (Join-Path $here '3-donor-capture.out') -Encoding utf8
    Emit '3-donor-exit.txt' "$LASTEXITCODE"
    Copy-Item -Path $donorWindow -Destination $window -Force
    Remove-Item -Path $staging -Force
    Emit '3-both-files-exist.txt' "checkpoint=$(Test-Path $checkpoint) window=$(Test-Path $window)"
    Doctor '3-doctor-finished.out'

    # 4. The resume owes only the removal; doctor afterwards proves the file.
    & $bin --config recon.example.toml capture --resume --out $ledger *>&1 | Out-File -FilePath (Join-Path $here '4-resume.out') -Encoding utf8
    Emit '4-resume-exit.txt' "$LASTEXITCODE"
    Emit '4-checkpoint-exists.txt' "$(Test-Path $checkpoint)"
    (Get-FileHash $ledger -Algorithm SHA256).Hash.ToLower() | Out-File -FilePath (Join-Path $here '4-ledger-sha256.txt') -Encoding utf8
    Doctor '4-doctor-proven.out'
}
finally {
    Remove-Item Env:\RECON_LEDGER_PATH -ErrorAction SilentlyContinue
    Pop-Location
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
