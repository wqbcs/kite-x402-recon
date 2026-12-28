# `recon diff`: a ledger is not a report, and now it says so
#
# Host: Windows (PowerShell 7). No network: the bundled mock fixture is the chain.
#
#   .\collect.ps1
#
# 1. Produce a real report with `scan --format json` — the thing `diff` is for.
# 2. Hand it the ledger it was scanned from: one JSON record per line, which the
#    parser reads as an object without `records`. The answer names the shape and
#    the command that turns it into a report, exit `66`.
# 3. Hand it a file that is neither: the old message still applies, so the two
#    cases stay distinguishable.
# 4. A report against itself: unchanged behaviour, `0`.

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = (Resolve-Path (Join-Path $here '..\..\..')).Path
$bin = if ($env:BIN) { $env:BIN } else { Join-Path $root 'target\debug\recon.exe' }
$work = Join-Path ([IO.Path]::GetTempPath()) ('recon-diff-ledger-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
$report = Join-Path $work 'report.json'
$text = Join-Path $work 'notes.txt'

function Emit([string]$name, [string]$body) {
    $body | Out-File -FilePath (Join-Path $here $name) -Encoding utf8
}

function Compare-Reports([string]$name, [string]$left, [string]$right) {
    $out = & $bin diff --before $left --after $right *>&1 | Out-String
    $out | Out-File -FilePath (Join-Path $here $name) -Encoding utf8
    Emit ($name -replace '\.out$', '-exit.txt') "$LASTEXITCODE"
}

Push-Location $root
try {
    # 1. A real report. The fixture carries differences, so `scan` gates (1).
    & $bin --config recon.example.toml scan --format json --out $report *>&1 |
        Out-File -FilePath (Join-Path $here '1-scan.out') -Encoding utf8
    Emit '1-scan-exit.txt' "$LASTEXITCODE"
    Emit '1-report-records.txt' "$(([regex]::Matches((Get-Content $report -Raw), '"outcome":')).Count)"
    Emit '1-ledger-lines.txt' "$((Get-Content (Join-Path $root 'fixtures\ledger.jsonl')).Count)"

    # 2. The ledger the report was scanned from, as a diff input.
    Compare-Reports '2-ledger.out' (Join-Path $root 'fixtures\ledger.jsonl') $report

    # 3. A file that is neither a ledger nor a report.
    Set-Content -LiteralPath $text -Value 'these are notes, not a document' -Encoding utf8 -NoNewline
    Compare-Reports '3-notjson.out' $text $report

    # 4. The normal path still works.
    Compare-Reports '4-same.out' $report $report
} finally {
    Pop-Location
}
