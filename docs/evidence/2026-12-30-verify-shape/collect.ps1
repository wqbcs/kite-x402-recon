# `recon verify`: a report that agrees with itself
#
# Host: Windows (PowerShell 7) with `python` on PATH. No network: the bundled
# mock fixture is the chain.
#
#   .\collect.ps1
#
# 1. Produce a real report and verify it: fingerprint ok and `shape ok`, `0`.
# 2. Edit the summary and re-seal it with the recipe the report documents: the
#    digest is correct, the report is not — `fingerprint ok` plus
#    `shape disagrees`, `66`.
# 3. Edit something the shape does not judge and re-seal: still `0`, `shape ok`.
# 4. Edit the summary and *do not* re-seal: the edited body outranks the
#    incoherence, `1`, and the shape is reported alongside so the reader sees
#    both facts.

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = (Resolve-Path (Join-Path $here '..\..\..')).Path
$bin = if ($env:BIN) { $env:BIN } else { Join-Path $root 'target\debug\recon.exe' }
$work = Join-Path ([IO.Path]::GetTempPath()) ('recon-verify-shape-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
$report = Join-Path $work 'report.json'

function Emit([string]$name, [string]$body) {
    $body | Out-File -FilePath (Join-Path $here $name) -Encoding utf8
}

function Verify([string]$name, [string[]]$verifyArgs) {
    $out = & $bin verify @verifyArgs *>&1 | Out-String
    $out | Out-File -FilePath (Join-Path $here $name) -Encoding utf8
    Emit ($name -replace '\.out$', '-exit.txt') "$LASTEXITCODE"
}

Push-Location $root
try {
    & $bin --config recon.example.toml scan --format json --out $report *>&1 |
        Out-File -FilePath (Join-Path $here '1-scan.out') -Encoding utf8
    Emit '1-scan-exit.txt' "$LASTEXITCODE"
    Verify '1-clean.out' @('--report', $report)

    # 2. A summary that no longer adds up, re-sealed so the digest still holds.
    python (Join-Path $here 'reseal.py') $report 'total+n' 1
    Verify '2-sealed-incoherent.out' @('--report', $report)
    Verify '2-sealed-incoherent-json.out' @('--report', $report, '--json')
    Emit '2-summary.txt' "$((Get-Content $report -Raw | ConvertFrom-Json).summary.total) vs $((Get-Content $report -Raw | ConvertFrom-Json).records.Count)"

    # 3. Re-scan and change something the shape does not judge, then re-seal.
    Remove-Item -LiteralPath $report -Force
    & $bin --config recon.example.toml scan --format json --out $report *>&1 |
        Out-File -FilePath (Join-Path $here '3-scan.out') -Encoding utf8
    python (Join-Path $here 'reseal.py') $report 'window' 61
    Verify '3-sealed-coherent.out' @('--report', $report)

    # 4. The same edit without re-sealing: the body changed after the digest.
    Remove-Item -LiteralPath $report -Force
    & $bin --config recon.example.toml scan --format json --out $report *>&1 |
        Out-File -FilePath (Join-Path $here '4-scan.out') -Encoding utf8
    python (Join-Path $here 'reseal.py') $report 'bodily' 1
    Verify '4-edited.out' @('--report', $report)
} finally {
    Pop-Location
}
