#!/usr/bin/env bash
# Windows 빌드 VM에서 커밋된 HEAD로 설치 파일을 만든다. VM은 미리 claim·bstart 해 둔다.
set -euo pipefail
REPO=$(cd "$(dirname "$0")/.." && pwd); WINVM=$HOME/projects/personal/windows-vm/winvm
OUT=${1:-$HOME/tmp/modu-zip-build}; mkdir -p "$OUT"
SSHOPT=(-i "$HOME/.ssh/id_winvm" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -P 22022)
git -C "$REPO" archive --format=tar.gz -o "$OUT/src.tgz" HEAD
"$WINVM" ssh 'powershell -NoProfile -Command "Remove-Item C:\build\zip -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force C:\build\zip | Out-Null"'
scp "${SSHOPT[@]}" "$OUT/src.tgz" tester@127.0.0.1:/C:/build/zip-src.tgz
"$WINVM" ssh 'cd /d C:\build && tar -xzf zip-src.tgz -C zip && del zip-src.tgz'
"$WINVM" ssh 'powershell -NoProfile -ExecutionPolicy Bypass -File C:\build\zip\tools\local-build.ps1' 2>&1 | tee "$OUT/build.log" | tail -n 60
grep -q BUILD-OK "$OUT/build.log"
scp "${SSHOPT[@]}" 'tester@127.0.0.1:C:/build/target-zip/release/bundle/nsis/*-setup.exe' "$OUT/ModuZIP-setup-0.1.0.exe"
ls -l "$OUT"
