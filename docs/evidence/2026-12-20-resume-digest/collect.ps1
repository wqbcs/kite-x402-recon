# Rebuilds docs/evidence/2026-12-20-resume-digest from the mock chain.
# Run from the repository root:  pwsh -NoProfile -File docs\evidence\2026-12-20-resume-digest\collect.ps1
#
# Every command line below is the literal one a reader can paste back: paths are
# relative to the repository root, and each scenario gets its own directory so
# the checkpoint beside its ledger is the one that capture wrote for it.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path '.').Path
$dir = Join-Path $root 'docs\evidence\2026-12-20-resume-digest'
$exe = Join-Path $root 'target\debug\recon.exe'
if (-not (Test-Path $exe)) { throw "build first: cargo build (missing $exe)" }

# Only generated transcripts and scratch files are rebuilt; the README, this
# script and the python helper stay.
Get-ChildItem -Path $dir -File | Where-Object {
    $_.Name -notin @('README.md', 'collect.ps1', 'rewrite_amount.py')
} | Remove-Item -Force
Remove-Item -Path (Join-Path $dir 'work') -Recurse -Force -ErrorAction SilentlyContinue
Set-Location $root

$rel = 'docs/evidence/2026-12-20-resume-digest'
$work = Join-Path $dir 'work'

function Run-Recon {
    param([string]$label, [string[]]$cli)
    $out = Join-Path $dir "$label.out"
    $err = Join-Path $dir "$label.log"
    $proc = Start-Process -FilePath $exe -ArgumentList $cli -NoNewWindow -Wait -PassThru `
        -RedirectStandardOutput $out -RedirectStandardError $err
    "{0,-26} exit {1}" -f $label, $proc.ExitCode
}

function Digest([string]$path) {
    (Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToLower()
}

function Records([string]$path) {
    (Get-Content -LiteralPath $path | Where-Object { $_.Trim() }).Count
}

foreach ($case in 'partial', 'edited', 'control', 'v1') {
    New-Item -ItemType Directory -Path (Join-Path $work $case) -Force | Out-Null
}

# 1. Stop a capture on the saturated block: one proven record, a checkpoint, no
#    summary line. This is the prefix every later step argues about.
Run-Recon '1-capture-stopped' @(
    '--config', 'recon.example.toml', 'capture',
    '--chunk-limit', '2',
    '--out', "$rel/work/partial/ledger.jsonl")

$prefix = Join-Path $work 'partial\ledger.jsonl'
$marker = Join-Path $work 'partial\ledger.jsonl.checkpoint.json'

# 2. Two copies of the prefix, each with the checkpoint that describes it. One is
#    then doctored in place: same number of records, one different amount.
foreach ($case in 'edited', 'control') {
    Copy-Item -LiteralPath $prefix -Destination (Join-Path $work "$case\ledger.jsonl")
    Copy-Item -LiteralPath $marker -Destination (Join-Path $work "$case\ledger.jsonl.checkpoint.json")
}
& python (Join-Path $dir 'rewrite_amount.py') (Join-Path $work 'edited\ledger.jsonl') '1'

Copy-Item -LiteralPath $prefix -Destination (Join-Path $dir '2-prefix-as-written.jsonl')
Copy-Item -LiteralPath (Join-Path $work 'edited\ledger.jsonl') -Destination (Join-Path $dir '2-prefix-as-edited.jsonl')
Copy-Item -LiteralPath $marker -Destination (Join-Path $dir '2-checkpoint.json')

"prefix as written  {0}  {1} record(s)" -f (Digest $prefix), (Records $prefix)
"prefix as edited   {0}  {1} record(s)" -f (Digest (Join-Path $work 'edited\ledger.jsonl')), (Records (Join-Path $work 'edited\ledger.jsonl'))

# 3. Resume the doctored prefix: refused, and the bytes are left alone.
Run-Recon '3-resume-edited' @(
    '--config', 'recon.example.toml', 'capture',
    '--chunk-limit', '4', '--resume',
    '--out', "$rel/work/edited/ledger.jsonl")

"edited after refusal  {0}" -f (Digest (Join-Path $work 'edited\ledger.jsonl'))
"edited window exists  {0}" -f (Test-Path (Join-Path $work 'edited\ledger.jsonl.window.json'))
"edited checkpoint     {0}" -f (Test-Path (Join-Path $work 'edited\ledger.jsonl.checkpoint.json'))

# 4. The control: the untouched copy of the same prefix resumes and completes, so
#    the refusal in step 3 is about the bytes and not about resuming at all.
Run-Recon '4-resume-untouched' @(
    '--config', 'recon.example.toml', 'capture',
    '--chunk-limit', '4', '--resume',
    '--out', "$rel/work/control/ledger.jsonl")

"control records       {0}" -f (Records (Join-Path $work 'control\ledger.jsonl'))
Copy-Item -LiteralPath (Join-Path $work 'control\ledger.jsonl.window.json') -Destination (Join-Path $dir '4-control-window.json')

# 5. A checkpoint from the build that only counted records: same question, same
#    count, no digest. It cannot say which bytes it wrote, so it is refused.
$v1 = Get-Content -LiteralPath $marker -Raw | ConvertFrom-Json
$v1.version = 1
$v1.PSObject.Properties.Remove('ledger_digest')
$v1Text = $v1 | ConvertTo-Json -Compress
[IO.File]::WriteAllText((Join-Path $dir '5-checkpoint-v1.json'), $v1Text + "`n")
Copy-Item -LiteralPath $prefix -Destination (Join-Path $work 'v1\ledger.jsonl')
# Written through the same relative path the resume is given, so the transcript
# names one path and not a mixture of separators.
[IO.File]::WriteAllText("$rel/work/v1/ledger.jsonl.checkpoint.json", $v1Text + "`n")
Run-Recon '5-resume-v1' @(
    '--config', 'recon.example.toml', 'capture',
    '--resume',
    '--out', "$rel/work/v1/ledger.jsonl")
"v1 after refusal      {0}" -f (Digest (Join-Path $work 'v1\ledger.jsonl'))
