param([Parameter(Mandatory)][ValidateSet('dev','prod')][string]$Flavor)
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
$prod = $Flavor -eq 'prod'
$name = if ($prod) { 'Mandoor' } else { 'Mandoor Dev' }
$features = if ($prod) { 'desktop,production' } else { 'desktop' }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
cargo build --locked --release --features $features
if ($LASTEXITCODE) { throw 'Build failed' }
New-Item -ItemType Directory -Path "$target/packages" -Force | Out-Null
Copy-Item "$target/release/mandoor.exe" "$target/packages/$name.exe"
$id = if ($prod) { 'local.mandoor' } else { 'local.mandoor.dev' }
$check = Start-Process -FilePath "$target/packages/$name.exe" -ArgumentList '--verify-desktop', $id -PassThru -Wait
if ($check.ExitCode -ne 0) { throw "Unexpected desktop build for $name" }
Compress-Archive -Path "$target/packages/$name.exe" -DestinationPath "$target/packages/$name.zip" -Force
$package = (cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json).packages | Where-Object { $_.name -eq 'mandoor' }
$arch = ((rustc -vV | Select-String '^host: ').Line -split ' ')[1].Split('-')[0]
if ($arch -eq 'aarch64') { $arch = 'arm64' }
$archive = "mandoor-$Flavor-windows-$arch-v$($package.version).zip"
$check = Start-Process -FilePath "$target/packages/$name.exe" -ArgumentList '--verify-desktop', $id, $archive -PassThru -Wait
if ($check.ExitCode -ne 0) { throw 'Unexpected update archive' }
Copy-Item "$target/packages/$name.zip" "$target/packages/$archive" -Force
