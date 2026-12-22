# Windows VM inside build. Sent and run by tools/local-build.sh
$ErrorActionPreference = "Stop"
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
$env:CARGO_TARGET_DIR = "C:\build\target-zip"
Set-Location C:\build\zip
# 엔진 시험이 동봉 7-Zip을 쓰고, 분할 검사용 "7z"도 찾을 수 있게 한다
$env:MODUZIP_7Z = "C:\build\zip\resources\7zip\7z.exe"
$env:Path = "C:\build\zip\resources\7zip;$env:Path"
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
