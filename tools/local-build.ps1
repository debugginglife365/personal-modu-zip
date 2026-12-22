# Windows VM inside build. Sent and run by tools/local-build.sh
$ErrorActionPreference = "Stop"
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
$env:CARGO_TARGET_DIR = "C:\build\target-zip"
Set-Location C:\build\zip
cargo test --release -p engine
if ($LASTEXITCODE) { throw "engine test failed" }
Set-Location src-tauri
$key = "C:\build\zip-updater.key"
try {
  $env:TAURI_SIGNING_PRIVATE_KEY = (Get-Content $key -Raw).Trim()
  $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ""
  Remove-Item C:\build\target-zip\release\bundle -Recurse -Force -ErrorAction SilentlyContinue
  cargo tauri build
  if ($LASTEXITCODE) { throw "build failed" }
} finally {
  Remove-Item $key -ErrorAction SilentlyContinue
}
Write-Host "BUILD-OK"
