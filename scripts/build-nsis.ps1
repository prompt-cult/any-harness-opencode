[CmdletBinding()]
param(
    [string]$Configuration = "release",
    [string]$OutputDirectory = "dist"
)

$ErrorActionPreference = "Stop"

$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$cargoCommand = Get-Command cargo -ErrorAction SilentlyContinue
if (-not $cargoCommand) {
    $userCargo = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
    if (Test-Path $userCargo) {
        $cargoCommand = Get-Command $userCargo
    }
}
if (-not $cargoCommand) {
    throw "Cargo was not found. Install Rust with rustup, or add $env:USERPROFILE\.cargo\bin to PATH."
}

$makensisCommand = Get-Command makensis -ErrorAction SilentlyContinue
if (-not $makensisCommand) {
    foreach ($candidate in @(
        (Join-Path ${env:ProgramFiles(x86)} "NSIS\makensis.exe"),
        (Join-Path $env:ProgramFiles "NSIS\makensis.exe")
    )) {
        if ($candidate -and (Test-Path $candidate)) {
            $makensisCommand = Get-Command $candidate
            break
        }
    }
}
if (-not $makensisCommand) {
    throw "NSIS makensis.exe was not found. Install NSIS with Chocolatey (choco install nsis -y) or add it to PATH."
}

$manifest = Get-Content -Raw (Join-Path $root "Cargo.toml")
$versionMatch = [regex]::Match($manifest, '(?m)^version\s*=\s*"([^"]+)"')
if (-not $versionMatch.Success) {
    throw "Could not read the package version from Cargo.toml"
}
$version = $versionMatch.Groups[1].Value

$targetRoot = $env:CARGO_TARGET_DIR
if ([string]::IsNullOrWhiteSpace($targetRoot)) {
    $targetRoot = Join-Path $root "target"
} elseif (-not [IO.Path]::IsPathRooted($targetRoot)) {
    $targetRoot = Join-Path $root $targetRoot
}
$binary = Join-Path $targetRoot "x86_64-pc-windows-msvc\$Configuration\any-harness-opencode.exe"
if (-not (Test-Path $binary)) {
    throw "Missing $binary. Build it first with: cargo build --locked --$Configuration --target x86_64-pc-windows-msvc"
}

$output = Join-Path $root $OutputDirectory
New-Item -ItemType Directory -Force -Path $output | Out-Null
$installer = Join-Path $output "any-harness-opencode-$version-windows-x86_64-setup.exe"
$script = Join-Path $root "installer\any-harness-opencode.nsi"

& $makensisCommand.Source "/DVERSION=$version" "/DBINARY_PATH=$binary" "/DOUTFILE=$installer" $script
if ($LASTEXITCODE -ne 0) {
    throw "NSIS failed with exit code $LASTEXITCODE"
}

Get-FileHash -Algorithm SHA256 $installer | Format-List
Write-Host "Created $installer"
