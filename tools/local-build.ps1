# Windows VM inside build. Sent and run by tools/local-build.sh
$ErrorActionPreference = "Stop"
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
$env:CARGO_TARGET_DIR = "C:\build\target-zip"
Set-Location C:\build\zip
cargo test --release -p engine
if ($LASTEXITCODE) { throw "engine test failed" }
Set-Location src-tauri
cargo tauri build
if ($LASTEXITCODE) { throw "build failed" }
Write-Host "BUILD-OK"
