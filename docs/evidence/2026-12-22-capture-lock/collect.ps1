# Evidence for 2026-12-22: a ledger has one writer.
#
# Runs against the bundled mock fixture, so nothing here touches a network. Each
# step's stdout and stderr are kept verbatim beside this script; `work/` holds the
# throwaway ledgers and is gitignored.
#
#   pwsh -NoProfile -File docs/evidence/2026-12-22-capture-lock/collect.ps1
$ErrorActionPreference = 'Stop'

$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = (Resolve-Path (Join-Path $here '..\..\..')).Path
$bin = Join-Path $root 'target\debug\recon.exe'
$work = Join-Path $here 'work'

Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Path $work | Out-Null
Get-ChildItem -LiteralPath $here -File |
    Where-Object { $_.Extension -in '.out', '.log', '.txt', '.json', '.jsonl' } |
    Remove-Item -Force

Push-Location $root
try {
    & cargo build -q --bin recon
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed: $LASTEXITCODE" }

    function Invoke-Recon([string] $name, [string[]] $arguments) {
        $out = Join-Path $here "$name.out"
        $log = Join-Path $here "$name.log"
        $process = Start-Process -FilePath $bin -ArgumentList $arguments `
            -WorkingDirectory $root -Wait -PassThru -NoNewWindow `
            -RedirectStandardOutput $out -RedirectStandardError $log
        Add-Content -LiteralPath $out -Value "exit=$($process.ExitCode)"
    }

    $ledger = Join-Path $work 'partial.jsonl'
    $lock = Join-Path $work 'partial.jsonl.lock'

    # 1. A capture that stops on the saturated block. It holds the lock while it
    #    runs and must give it back when it stops.
    Invoke-Recon '1-capture-stopped' @(
        '--config', 'recon.example.toml', 'capture', '--chunk-limit', '2', '--out', $ledger)
    "lock-after-a-66=$(Test-Path -LiteralPath $lock)" |
        Set-Content -LiteralPath (Join-Path $here '1-lock-after-66.txt')

    # 2. Seed the lock a second run would find, then resume over it.
    Set-Content -LiteralPath $lock -Value 'pid 999999' -NoNewline
    (Get-FileHash -LiteralPath $ledger -Algorithm SHA256).Hash.ToLower() |
        Set-Content -LiteralPath (Join-Path $here '2-bytes-before.txt')
    Invoke-Recon '2-lock-held' @(
        '--config', 'recon.example.toml', 'capture', '--resume', '--out', $ledger)
    (Get-FileHash -LiteralPath $ledger -Algorithm SHA256).Hash.ToLower() |
        Set-Content -LiteralPath (Join-Path $here '2-bytes-after.txt')

    # 3. The same command, once the lock is gone, finishes the window.
    Remove-Item -LiteralPath $lock -Force
    Invoke-Recon '3-resume-after-clearing' @(
        '--config', 'recon.example.toml', 'capture', '--chunk-limit', '4', '--resume', '--out', $ledger)

    Get-ChildItem -LiteralPath $work | Select-Object -ExpandProperty Name |
        Set-Content -LiteralPath (Join-Path $here '4-work-after.txt')
}
finally {
    Pop-Location
}
