#!/usr/bin/env bash
# Ubuntu 패키지 빌드. --publish면 Linux 전용 릴리스와 업데이트 채널을 갱신한다.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
REPO=debugginglife365/personal-modu-zip
KEY=$HOME/.config/modu-zip/updater.key
VER=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["version"])' "$ROOT/src-tauri/tauri.conf.json")
TAG=linux-v$VER
OUT_BASE=$HOME/tmp/modu-zip-linux-release/$TAG
DEB=ModuZIP_${VER}_amd64.deb
cd "$ROOT"
if [ "${1:-}" = --publish ]; then
  [ -s "$KEY" ] || { echo '업데이트 서명 키가 없습니다' >&2; exit 1; }
  [ -z "$(git status --porcelain)" ] || { echo '커밋되지 않은 변경이 있습니다' >&2; exit 1; }
  ! gh release view "$TAG" --repo "$REPO" >/dev/null 2>&1 || { echo '이미 릴리스가 있습니다' >&2; exit 1; }
  [ "$(gh api "repos/$REPO/actions/workflows" --jq .total_count)" = 0 ] || { echo '워크플로를 확인해 태그 자동 빌드가 없는지 확인해야 합니다' >&2; exit 1; }
  git log -p --all --no-ext-diff | python3 -c 'import re,sys; s=sys.stdin.read(); p=[r"ghp_[A-Za-z0-9]{36}",r"github_pat_[A-Za-z0-9_]{30,}",r"-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----",r"AKIA[0-9A-Z]{16}",r"xox[baprs]-[A-Za-z0-9-]{20,}"]; n=sum(len(re.findall(x,s)) for x in p); print("이력 비밀 패턴:",n); sys.exit(bool(n))'
fi
python3 tools/licenses.py x86_64-unknown-linux-gnu
buildq run --name '모두의 ZIP Ubuntu 설치 파일' --kind rust -- "$HOME/.cargo/bin/cargo" tauri build --bundles deb
mkdir -p "$OUT_BASE"
OUT=$(mktemp -d "$OUT_BASE/run-XXXXXX")
cp "target/release/bundle/deb/$DEB" "$OUT/$DEB"
(cd "$OUT" && sha256sum "$DEB" > SHA256SUMS)
if [ "${1:-}" != --publish ]; then printf '설치 파일: %s\n' "$OUT/$DEB"; exit 0; fi
TAURI_SIGNING_PRIVATE_KEY_PASSWORD='' "$HOME/.cargo/bin/cargo" tauri signer sign -f "$KEY" "$OUT/$DEB" >/dev/null
python3 - "$OUT" "$VER" "$REPO" "$TAG" "$DEB" <<'PY'
import datetime,json,sys
out,ver,repo,tag,deb=sys.argv[1:]
entry={'signature':open(f'{out}/{deb}.sig').read(),'url':f'https://github.com/{repo}/releases/download/{tag}/{deb}'}
data={'version':ver,'notes':'모두의 ZIP Ubuntu 버전','pub_date':datetime.datetime.now(datetime.timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ'),'platforms':{'linux-x86_64':entry,'linux-x86_64-deb':entry}}
with open(f'{out}/latest-linux.json','w') as f: json.dump(data,f,ensure_ascii=False,indent=2)
PY
printf '%s\n' 'Ubuntu 24.04 이상 64비트 설치 파일입니다. 7-Zip 시스템 패키지가 필요합니다.' 'Windows 탐색기 우클릭 메뉴는 제공하지 않습니다.' > "$OUT/notes.md"
git tag "$TAG"
git push origin HEAD:linux "$TAG"
gh release create "$TAG" "$OUT/$DEB" "$OUT/$DEB.sig" "$OUT/SHA256SUMS" --repo "$REPO" --verify-tag --latest=false --title "[Linux] 모두의 ZIP $VER" --notes-file "$OUT/notes.md"
gh release view linux-update --repo "$REPO" >/dev/null 2>&1 || gh release create linux-update --repo "$REPO" --target linux --prerelease --latest=false --title '[Linux] 업데이트 확인용' --notes 'Linux 업데이트 확인용입니다. 설치 파일은 Linux 릴리스에서 받으세요.'
gh release upload linux-update "$OUT/latest-linux.json" --clobber --repo "$REPO"
