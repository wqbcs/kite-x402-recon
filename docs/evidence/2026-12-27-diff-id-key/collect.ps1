# `recon diff`: the key a pair of reports shares.
#
# Host: Windows (PowerShell 7). No network: the bundled mock fixture is the chain.
#
#   .\collect.ps1
#
# 1. Produce a real report with `scan --format json`, so the documents under
#    test are the ones this tool writes, not hand-written JSON.
# 2. Put one record of that report back to the unsettled shape `scan` writes
#    for a claim with no transfer (outcome `pending`, no hash), then compare it
#    with the settled report: one record that gained its hash, not an appearance
#    beside a disappearance.
# 3. The same pair as `--json`, for a pipeline.
# 4. Same report twice, with every `id` removed: a pair with no ids still
#    matches on the hash, so nothing moves.
# 5. Two records claiming one transaction: still refused (`66`), because the
#    hash stays unique however the pair is keyed.

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = (Resolve-Path (Join-Path $here '..\..\..')).Path
$bin = if ($env:BIN) { $env:BIN } else { Join-Path $root 'target\debug\recon.exe' }
$work = Join-Path ([IO.Path]::GetTempPath()) ('recon-diff-id-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
$settled = Join-Path $work 'settled.json'
$unsettled = Join-Path $work 'unsettled.json'
$idless = Join-Path $work 'idless.json'
$doubled = Join-Path $work 'doubled.json'

function Emit([string]$name, [string]$text) {
    $text | Out-File -FilePath (Join-Path $here $name) -Encoding utf8
}

function Write-Json([string]$path, $document) {
    [IO.File]::WriteAllText(
        $path,
        ($document | ConvertTo-Json -Depth 8),
        (New-Object System.Text.UTF8Encoding($false)))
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
    & $bin --config recon.example.toml scan --format json --out $settled *>&1 |
        Out-File -FilePath (Join-Path $here '1-scan.out') -Encoding utf8
    Emit '1-scan-exit.txt' "$LASTEXITCODE"
    Emit '1-report-bytes.txt' "$((Get-Item $settled).Length)"
    $document = Get-Content -LiteralPath $settled -Raw | ConvertFrom-Json
    $record = $document.records[0]
    if (-not $record.tx_hash) { throw 'the first fixture record should be settled' }
    Emit '1-first-record.txt' "id=$($record.id) tx_hash=$($record.tx_hash) outcome=$($record.outcome)"

    # 2. The same ledger claim before it settled: what `scan` writes when no
    #    transfer carries the amount yet.
    $record.outcome = 'pending'
    $record.tx_hash = $null
    $record.reason = 'no transfer found'
    Write-Json $unsettled $document
    Compare-Reports '2-settled.out' $unsettled $settled

    # 3. The same answer as one object.
    Compare-Reports '3-json.out' $unsettled $settled -Json

    # 4. Every id removed: an unsettled claim that then has neither field cannot
    #    be matched, so the pair is refused rather than half-answered.
    $document = Get-Content -LiteralPath $settled -Raw | ConvertFrom-Json
    foreach ($each in $document.records) { $each.PSObject.Properties.Remove('id') }
    Write-Json $idless $document
    Compare-Reports '4-keyless.out' $idless $idless

    # 5. Ids removed from the records that have a hash: the hash is the only key
    #    there is, and it has not moved, so nothing drifts.
    $settled_only = @($document.records | Where-Object { $_.tx_hash })
    $hash_document = [ordered]@{
        mode = $document.mode
        chain_id = $document.chain_id
        generated_at = $document.generated_at
        search = $document.search
        records = $settled_only
    }
    Write-Json $idless $hash_document
    Compare-Reports '5-hash-only.out' $idless $idless

    # 6. Two records, one transaction: unanswerable however it is keyed.
    $clone = $settled_only[0] | ConvertTo-Json -Depth 8 | ConvertFrom-Json
    $clone | Add-Member -NotePropertyName id -NotePropertyValue 'inv_clone'
    $clone.tx_hash = $settled_only[1].tx_hash
    $doubled_document = [ordered]@{
        mode = $document.mode
        chain_id = $document.chain_id
        generated_at = $document.generated_at
        search = $document.search
        records = @($settled_only) + $clone
    }
    Write-Json $doubled $doubled_document
    Compare-Reports '6-doubled.out' $doubled $doubled
} finally {
    Pop-Location
}
