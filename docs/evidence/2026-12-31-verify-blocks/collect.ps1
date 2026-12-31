# `recon verify`: the blocks a report names, on the chain it names
#
# Host: Windows (PowerShell 7) with `python` on PATH. No network: the bundled
# mock fixture is the chain.
#
#   .\collect.ps1
#
# 1. Produce a real report and verify it: `fingerprint ok`, `shape ok`, `0`.
# 2. Move one record's block above the tip the report itself names, re-sealed:
#    authentic bytes, impossible block — `66`.
# 3. Leave the block and break only the derived count: a record at block 990
#    under tip 1000 holds eleven confirmations, not ten — `66`.
# 4. Move an orphan outside the window it says it searched, re-sealed: an orphan
#    is a log hit inside the window, so it cannot come from this run — `66`.
# 5. Move the tip down instead of the record up, so the window ends above the
#    tip it was searched to — `66`.
# 6. Change something the shape does not judge and re-seal: still `0`,
#    `shape ok` — the control that keeps the four answers above from meaning
#    "any re-sealed file is refused".

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = (Resolve-Path (Join-Path $here '..\..\..')).Path
$bin = if ($env:BIN) { $env:BIN } else { Join-Path $root 'target\debug\recon.exe' }
$work = Join-Path ([IO.Path]::GetTempPath()) ('recon-verify-blocks-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
$report = Join-Path $work 'report.json'

function Emit([string]$name, [string]$body) {
    $body | Out-File -FilePath (Join-Path $here $name) -Encoding utf8
}

function Scan([string]$name) {
    Remove-Item -LiteralPath $report -Force -ErrorAction SilentlyContinue
    & $bin --config recon.example.toml scan --format json --out $report *>&1 |
        Out-File -FilePath (Join-Path $here $name) -Encoding utf8
    Emit (($name -replace '\.out$', '-exit.txt')) "$LASTEXITCODE"
}

function Verify([string]$name) {
    $out = & $bin verify --report $report *>&1 | Out-String
    $out | Out-File -FilePath (Join-Path $here $name) -Encoding utf8
    Emit (($name -replace '\.out$', '-exit.txt')) "$LASTEXITCODE"
}

Push-Location $root
try {
    Scan '0-scan.out'
    Verify '1-clean.out'
    Emit '1-figures.txt' ((
        Get-Content $report -Raw | ConvertFrom-Json) |
        ForEach-Object { "tip=$($_.chain_tip) window=$($_.search.from_block)..$($_.search.to_block) records=$($_.records.Count) orphans=$($_.orphans.Count)" })

    # 2. A receipt in a block the report says does not exist yet.
    python (Join-Path $here 'edit.py') $report 'record-block' 3 1001
    Verify '2-record-above-tip.out'

    # 3. The block is real; the derived confirmation count is not.
    Scan '3-scan.out'
    python (Join-Path $here 'edit.py') $report 'confirmations' 1 10
    Verify '3-confirmations.out'

    # 4. An orphan outside the window it says it searched.
    Scan '4-scan.out'
    python (Join-Path $here 'edit.py') $report 'orphan-block' 1 699
    Verify '4-orphan-outside.out'

    # 5. The same contradiction from the other side: the window ends past the tip.
    Scan '5-scan.out'
    python (Join-Path $here 'edit.py') $report 'tip' 999
    Verify '5-window-past-tip.out'

    # 6. Control: re-sealed, and nothing the shape judges moved.
    Scan '6-scan.out'
    python (Join-Path $here 'edit.py') $report 'control' 61
    Verify '6-control.out'
} finally {
    Pop-Location
}
