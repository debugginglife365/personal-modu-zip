#!/usr/bin/env bash
# 공식 7-Zip 실행 파일을 받아 resources/7zip/ 에 둔다(수정 없음, SHA-256 고정). Linux 7z 필요.
set -euo pipefail
REPO=$(cd "$(dirname "$0")/.." && pwd); DEST=$REPO/resources/7zip
VER=26.06; FILE=7z2606-x64.exe
SHA=9b697f65ecc2d9b0152f5ee96d72dde522a7827690349d9307935dacf40f42ec
[ -f "$DEST/7z.exe" ] && [ -f "$DEST/7z.dll" ] && [ -f "$DEST/License.txt" ] && exit 0
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
curl -fsSL --max-time 300 -o "$T/$FILE" "https://github.com/ip7z/7zip/releases/download/$VER/$FILE"
echo "$SHA  $T/$FILE" | sha256sum -c - >/dev/null
mkdir -p "$DEST"; 7z x -y -o"$DEST" "$T/$FILE" 7z.exe 7z.dll License.txt >/dev/null
