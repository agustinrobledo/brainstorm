# Builds target\Brainstorm-<version>-windows-x64.zip and target\Brainstorm-<version>-windows-x64-setup.exe
# from the release brain-app and brain-mcp. Needs Inno Setup 6.
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
Set-Location $root
cargo build -p brain-app -p brain-mcp --release
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$match = Select-String -Path crates\brain-app\Cargo.toml -Pattern '^version = "(.*)"$' | Select-Object -First 1
if (-not $match) { throw 'no version in crates\brain-app\Cargo.toml' }
$version = $match.Matches[0].Groups[1].Value

$stage = Join-Path $root 'target\windows\Brainstorm'
Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force (Join-Path $stage 'fonts') | Out-Null
Copy-Item target\release\brain-app.exe (Join-Path $stage 'Brainstorm.exe')
Copy-Item target\release\brain-mcp.exe (Join-Path $stage 'brain-mcp.exe')
Get-ChildItem crates\brain-app\assets\fonts -Recurse -Include *.otf, *.ttf, OFL.txt | Copy-Item -Destination (Join-Path $stage 'fonts')

# ZipFile keeps the fonts folder even when it is empty, which Compress-Archive drops.
$zip = Join-Path $root "target\Brainstorm-$version-windows-x64.zip"
Remove-Item $zip -Force -ErrorAction SilentlyContinue
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::CreateFromDirectory($stage, $zip)

$iscc = (Get-Command iscc.exe -ErrorAction SilentlyContinue).Source
if (-not $iscc) { $iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" }
& $iscc /Qp "/DVersion=$version" scripts\windows\brainstorm.iss
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$zip
Join-Path $root "target\Brainstorm-$version-windows-x64-setup.exe"
