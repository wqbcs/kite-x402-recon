# `recon diff`: what moved between two saved reports.
#
# Host: Windows (PowerShell 7). No network: the bundled mock fixture is the chain.
#
#   .\collect.ps1
#
# 1. Produce a real report with `scan --format json`, so the documents under test
#    are the ones this tool writes, not hand-written JSON.
# 2. Same report compared with itself: no drift.
# 3. A copy whose first record's `amount_atomic` moved by one unit: drift, named
#    by field and by hash.
# 4. A copy whose `confirmations` grew (and whose `reason` says so): not drift —
#    the tip moves those on every re-run.
# 5. A copy that claims another chain: refused (`66`), not compared.
# 6. The same drift as `--json`, for a pipeline.

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = (Resolve-Path (Join-Path $here '..\..\..')).Path
$bin = if ($env:BIN) { $env:BIN } else { Join-Path $root 'target\debug\recon.exe' }
$work = Join-Path ([IO.Path]::GetTempPath()) ('recon-diff-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
$before = Join-Path $work 'before.json'
$amount = Join-Path $work 'amount.json'
$confirmations = Join-Path $work 'confirmations.json'
$chain = Join-Path $work 'chain.json'

function Emit([string]$name, [string]$text) {
    $text | Out-File -FilePath (Join-Path $here $name) -Encoding utf8
}

function Compare-Reports([string]$name, [string]$left, [string]$right, [switch]$Json) {
    $arguments = @('diff', '--before', $left, '--after', $right)
    if ($Json) { $arguments += '--json' }
    $out = & $bin @arguments *>&1 | Out-String
    $out | Out-File -FilePath (Join-Path $here $name) -Encoding utf8
    Emit ($name -replace '\.out$', '-exit.txt') "$LASTEXITCODE"
}

Push-Location $root
try {
    # 1. A real report. The fixture carries differences, so `scan` gates (1).
    & $bin --config recon.example.toml scan --format json --out $before *>&1 |
        Out-File -FilePath (Join-Path $here '1-scan.out') -Encoding utf8
    Emit '1-scan-exit.txt' "$LASTEXITCODE"
    $text = Get-Content -LiteralPath $before -Raw
    Emit '1-report-bytes.txt' "$((Get-Item $before).Length)"
    Emit '1-report-sha256.txt' (Get-FileHash $before -Algorithm SHA256).Hash.ToLower()
    Emit '1-report-records.txt' "$(([regex]::Matches($text, '"outcome":')).Count)"

    # 2. The pair with nothing between them.
    Compare-Reports '2-same.out' $before $before

    # 3. One unit of money moved in the first record. The count is the third
    #    argument of the Regex instance (`1`), not RegexOptions on the static
    #    overload — there it would mean IgnoreCase and change every record.
    $edited = [regex]::new('"amount_atomic": "10000"').Replace($text, '"amount_atomic": "10001"', 1)
    if ($edited -eq $text) { throw 'the fixture no longer carries a 10000-atomic record' }
    [IO.File]::WriteAllText($amount, $edited, (New-Object System.Text.UTF8Encoding($false)))
    Compare-Reports '3-amount.out' $before $amount

    # 4. Burial depth moved, which happens on every re-run.
    $grown = [regex]::new('"confirmations": 11,').Replace($text, '"confirmations": 12,', 1)
    if ($grown -eq $text) { throw 'the fixture no longer carries an 11-confirmation record' }
    [IO.File]::WriteAllText($confirmations, $grown, (New-Object System.Text.UTF8Encoding($false)))
    Compare-Reports '4-confirmations.out' $before $confirmations

    # 5. A report of a different chain has nothing to compare with.
    $other = [regex]::new('"chain_id": 2368').Replace($text, '"chain_id": 2366', 1)
    if ($other -eq $text) { throw 'the fixture report no longer names chain 2368' }
    [IO.File]::WriteAllText($chain, $other, (New-Object System.Text.UTF8Encoding($false)))
    Compare-Reports '5-chain.out' $before $chain

    # 6. The same drift, machine-readable.
    Compare-Reports '6-json.out' $before $amount -Json
} finally {
    Pop-Location
}
