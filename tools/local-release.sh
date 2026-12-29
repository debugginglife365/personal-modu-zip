#!/usr/bin/env bash
# 로컬 빌드·릴리스. VM은 미리 claim·bstart 해 둔다.
#   tools/local-release.sh            커밋된 HEAD를 빌드해 ~/tmp/modu-zip-build/ 에 둔다
#   tools/local-release.sh --publish  빌드 뒤 태그를 밀고 GitHub 릴리스(Latest)를 만든다
set -euo pipefail
REPO=$(cd "$(dirname "$0")/.." && pwd); WINVM=$HOME/projects/personal/windows-vm/winvm
GHREPO=debugginglife365/personal-modu-zip; KEY=$HOME/.config/modu-zip/updater.key
VER=$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["version"])' "$REPO/src-tauri/tauri.conf.json")
TAG=v$VER; OUT=$HOME/tmp/modu-zip-build/$TAG; EXE=ModuZIP-windows-setup-$VER.exe
[ -s "$KEY" ] || { echo "업데이트 서명 키가 없습니다: $KEY" >&2; exit 1; }
if [ "${1:-}" = --publish ]; then
  ! gh release view "$TAG" --repo "$GHREPO" >/dev/null 2>&1 || { echo "이미 있는 릴리스: $TAG" >&2; exit 1; }
  [ -z "$(git -C "$REPO" status --porcelain)" ] || { echo "커밋 안 된 변경이 있습니다" >&2; exit 1; }
fi
mkdir -p "$OUT"
SSHOPT=(-i "$HOME/.ssh/id_winvm" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -P 22022)
"$REPO/tools/fetch-deps.sh"; python3 "$REPO/tools/licenses.py"
git -C "$REPO" archive --format=tar.gz -o "$OUT/src.tgz" HEAD
tar -C "$REPO" -czf "$OUT/res.tgz" resources THIRD_PARTY_LICENSES.txt
"$WINVM" ssh 'powershell -NoProfile -Command "Remove-Item C:\build\zip -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force C:\build\zip | Out-Null"'
scp "${SSHOPT[@]}" "$OUT/src.tgz" tester@127.0.0.1:/C:/build/zip-src.tgz
scp "${SSHOPT[@]}" "$OUT/res.tgz" tester@127.0.0.1:/C:/build/zip-res.tgz
scp "${SSHOPT[@]}" "$KEY" tester@127.0.0.1:/C:/build/zip-updater.key >/dev/null
"$WINVM" ssh 'cd /d C:\build && tar -xzf zip-src.tgz -C zip && tar -xzf zip-res.tgz -C zip && del zip-src.tgz zip-res.tgz'
"$WINVM" ssh 'powershell -NoProfile -ExecutionPolicy Bypass -File C:\build\zip\tools\local-build.ps1' 2>&1 | tee "$OUT/build.log" | tail -n 30
grep -q BUILD-OK "$OUT/build.log"
B='tester@127.0.0.1:C:/build/target-zip/release/bundle/nsis'
scp "${SSHOPT[@]}" "$B/*-setup.exe" "$OUT/$EXE"
scp "${SSHOPT[@]}" "$B/*-setup.exe.sig" "$OUT/$EXE.sig"
NOTES=$(awk -v h="## $VER" '$0==h{f=1;next} /^## /{f=0} f' "$REPO/CHANGELOG.md")
python3 - "$OUT" "$VER" "$GHREPO" "$EXE" "$NOTES" <<'PY'
import json,sys,datetime
out,ver,repo,exe,notes=sys.argv[1:]
json.dump({"version":ver,"notes":notes.strip(),"pub_date":datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
 "platforms":{"windows-x86_64":{"signature":open(f"{out}/{exe}.sig").read(),"url":f"https://github.com/{repo}/releases/download/v{ver}/{exe}"}}},
 open(out+"/latest.json","w"),ensure_ascii=False,indent=2)
PY
ls -l "$OUT"
if [ "${1:-}" = --publish ]; then
  git -C "$REPO" tag "$TAG" && git -C "$REPO" push -q origin HEAD "$TAG"
  gh release create "$TAG" --repo "$GHREPO" --latest --title "[Windows] 모두의 ZIP $VER" --notes "$NOTES" "$OUT/$EXE" "$OUT/$EXE.sig" "$OUT/latest.json"
fi
