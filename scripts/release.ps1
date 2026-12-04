[CmdletBinding()]
param(
    [switch]$SignedUpdates,
    [switch]$NsisOnly,
    [string]$Repository = 'oguzaliarslan/patchouli',
    [string]$Notes = ''
)

$ErrorActionPreference = 'Stop'
if ($Repository -notmatch '^[A-Za-z0-9_-]+/[A-Za-z0-9_.-]+$') {
    throw 'Repository must be owner/repo.'
}
# The updater key: cargo-packager's variables, or the Tauri-era names.
$signingKey = if ($env:CARGO_PACKAGER_SIGN_PRIVATE_KEY) { $env:CARGO_PACKAGER_SIGN_PRIVATE_KEY } else { $env:TAURI_SIGNING_PRIVATE_KEY }
$signingPassword = if ($env:CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD) { $env:CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD } else { $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD }
if ($SignedUpdates -and -not ($signingKey -and $signingPassword)) {
    throw 'Set CARGO_PACKAGER_SIGN_PRIVATE_KEY and CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD before building signed updates.'
}
if (-not (Get-Command cargo-packager -ErrorAction SilentlyContinue)) {
    throw 'Install cargo-packager first: cargo install cargo-packager --locked'
}
$certificate = $env:PATCHOULI_SIGNING_THUMBPRINT
if ($certificate -and $certificate -notmatch '^[A-Fa-f0-9]{40}$') {
    throw 'PATCHOULI_SIGNING_THUMBPRINT must be a 40-digit hexadecimal certificate thumbprint.'
}

$previousRepo = $env:TRACKER_GITHUB_REPO
$previousTarget = $env:CARGO_TARGET_DIR
$previousKey = $env:CARGO_PACKAGER_SIGN_PRIVATE_KEY
$previousPassword = $env:CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD
Push-Location (Join-Path $PSScriptRoot '..')
try {
    $env:TRACKER_GITHUB_REPO = $Repository
    $env:CARGO_TARGET_DIR = Join-Path (Get-Location).Path 'target'
    $metadata = & cargo metadata --format-version 1 --no-deps | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object { $_.name -eq 'patchouli' }).version
    $output = New-Item -ItemType Directory -Force "target/releases/v$version-$(Get-Date -Format yyyyMMdd-HHmmssfff)"
    $bundleTypes = if ($NsisOnly) { @('nsis') } else { @('nsis', 'wix') }
    if ($SignedUpdates) {
        $env:CARGO_PACKAGER_SIGN_PRIVATE_KEY = $signingKey
        $env:CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD = $signingPassword
    } else {
        Remove-Item Env:CARGO_PACKAGER_SIGN_PRIVATE_KEY, Env:CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD -ErrorAction SilentlyContinue
    }
    $started = [DateTime]::UtcNow
    # Build once for x86_64-pc-windows-msvc; app/Cargo.toml intentionally omits
    # before-packaging-command so cargo-packager packages this binary directly.
    & cargo build -p patchouli --release --target x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw "App build failed ($LASTEXITCODE)." }
    & cargo packager -p patchouli --release --target x86_64-pc-windows-msvc --formats ($bundleTypes -join ',')
    if ($LASTEXITCODE -ne 0) { throw "Packaging failed ($LASTEXITCODE)." }
    if ($certificate) {
        Write-Warning 'Sign the NSIS and MSI installers with signtool before publishing; cargo-packager does not sign them.'
    }

    $release = Join-Path $env:CARGO_TARGET_DIR 'x86_64-pc-windows-msvc/release'
    $platforms = @{}
    foreach ($type in $bundleTypes) {
        $pattern = if ($type -eq 'nsis') { "patchouli_${version}_*-setup.exe" } else { "patchouli_${version}_*.msi" }
        $asset = Get-ChildItem -LiteralPath 'target/release/bundle' -Filter $pattern -File -Recurse |
            Where-Object { $_.LastWriteTimeUtc -ge $started } | Select-Object -First 1
        if (-not $asset) { throw "The build did not produce a fresh $type installer." }
        Copy-Item -LiteralPath $asset.FullName -Destination $output.FullName
        if ($SignedUpdates) {
            $signature = Get-Item -LiteralPath "$($asset.FullName).sig"
            if ($signature.LastWriteTimeUtc -lt $started) { throw "The $type signature is stale." }
            $sigText = (Get-Content -Raw -LiteralPath $signature.FullName).Trim()
            $decodedSig = [System.Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($sigText))
            # cargo-packager embeds `timestamp:<ts>\tfile:<filename>` in the minisign
            # trusted comment, binding the signature to the artifact version.
            if ($decodedSig -notmatch "(?m)^trusted comment:.*\sfile:$([regex]::Escape($asset.Name))(?:\s|$)") {
                throw "The $type signature trusted comment does not bind $($asset.Name)."
            }
            Copy-Item -LiteralPath $signature.FullName -Destination $output.FullName
            $platforms["windows-x86_64-$type"] = @{
                url = "https://github.com/$Repository/releases/download/v$version/$($asset.Name)"
                signature = $sigText
            }
        }
    }

    # The custom setup window (setup/) embeds the NSIS installer built above and
    # runs it silently. The NSIS installer stays in the release for the updater.
    $nsis = Get-ChildItem -LiteralPath $output.FullName -Filter "patchouli_${version}_*-setup.exe" -File | Select-Object -First 1
    if (-not $nsis) { throw "The build did not copy an NSIS installer to $($output.FullName)." }
    $payloadBytes = (Get-Item -LiteralPath (Join-Path $release 'patchouli.exe')).Length +
        (Get-ChildItem -LiteralPath 'app/resources' -Recurse -File | Measure-Object -Property Length -Sum).Sum
    $env:PATCHOULI_NSIS_SETUP = $nsis.FullName
    $env:PATCHOULI_PAYLOAD_BYTES = [string][int64]$payloadBytes
    & cargo build -p patchouli-setup --release --target x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw "Setup window build failed ($LASTEXITCODE)." }
    $installer = Join-Path $output.FullName "Patchouli_${version}_x64-installer.exe"
    Copy-Item -LiteralPath (Join-Path $release 'patchouli-setup.exe') -Destination $installer
    if ($certificate) {
        $signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
            Sort-Object FullName | Select-Object -Last 1
        if (-not $signtool) { throw 'signtool.exe not found. Install the Windows SDK to sign the setup window.' }
        & $signtool.FullName sign /sha1 $certificate /fd sha256 /tr http://timestamp.digicert.com /td sha256 $installer
        if ($LASTEXITCODE -ne 0) { throw "Signing the setup window failed ($LASTEXITCODE)." }
    }

    $portable = New-Item -ItemType Directory (Join-Path $output.FullName 'portable')
    Copy-Item -LiteralPath (Join-Path $release 'patchouli.exe') -Destination $portable.FullName
    Copy-Item -LiteralPath 'app/resources' -Destination $portable.FullName -Recurse
    Copy-Item -LiteralPath 'THIRD_PARTY.md' -Destination $portable.FullName
    if (Test-Path -LiteralPath 'LICENSE') {
        Copy-Item -LiteralPath 'LICENSE' -Destination $portable.FullName
    }
    New-Item -ItemType File (Join-Path $portable.FullName 'portable') | Out-Null
    Compress-Archive -Path (Join-Path $portable.FullName '*') -DestinationPath (Join-Path $output.FullName "Patchouli_${version}_x64-portable.zip")

    if ($SignedUpdates) {
        $platforms['windows-x86_64'] = $platforms['windows-x86_64-nsis']
        $manifest = @{
            version = $version
            notes = $Notes
            pub_date = [DateTime]::UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'")
            platforms = $platforms
        } | ConvertTo-Json -Depth 6
        [System.IO.File]::WriteAllText((Join-Path $output.FullName 'latest.json'), $manifest)
    }
    Write-Host "Release files: $($output.FullName)"
}
finally {
    $env:TRACKER_GITHUB_REPO = $previousRepo
    $env:CARGO_TARGET_DIR = $previousTarget
    $env:CARGO_PACKAGER_SIGN_PRIVATE_KEY = $previousKey
    $env:CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD = $previousPassword
    Remove-Item Env:PATCHOULI_NSIS_SETUP, Env:PATCHOULI_PAYLOAD_BYTES -ErrorAction SilentlyContinue
    Pop-Location
}
