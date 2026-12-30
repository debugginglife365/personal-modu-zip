# 모두의 ZIP (ModuZIP)

파일명이 깨지지 않는 Windows·Ubuntu용 무료 오픈소스 압축 프로그램. 광고가 없습니다.

**설치 파일:** [최신 릴리스](https://github.com/debugginglife365/personal-modu-zip/releases/latest)

코드 서명이 없어 처음 설치할 때 Windows 경고(SmartScreen)가 뜰 수 있습니다.

Ubuntu 24.04 이상 64비트 설치 파일은 릴리스 목록에서 `[Linux]` 항목의 `.deb`를 받습니다.
설치할 때 7-Zip 시스템 패키지도 필요하며, 패키지 관리자가 의존성으로 설치합니다.
Linux에서는 Windows 탐색기 우클릭 메뉴를 제공하지 않습니다. 업데이트 버튼은 Linux 전용 채널을 확인하고 서명된 설치 파일을 설치합니다. 설치할 때 관리자 인증이 필요합니다.

다운로드한 폴더에서 설치할 수 있습니다.

```sh
sudo apt install ./ModuZIP_1.0.1_amd64.deb
```

## 기능
| 구분 | 내용 |
|---|---|
| 풀기 | ZIP, 7z, RAR, ALZ, EGG, TAR, GZ, XZ, BZ2, CAB, ISO, 분할 압축(.z01, .001, 분할 7z·RAR·EGG) |
| 압축 | ZIP, 7z, TAR.GZ. 압축률, 암호(AES-256), 분할(ZIP은 .z01 + .zip) |
| 파일명 | ZIP 인코딩 자동 판별(UTF-8, CP949, Shift_JIS, GBK, Big5), 직접 선택, 맥의 자모 분리 합치기, 맥 부가 파일 숨김 |
| 탐색기 | 우클릭 메뉴(알아서 풀기, 여기에 풀기, 새 폴더에 풀기, 바로 ZIP 압축, 압축 설정). Windows 11에서는 "추가 옵션 표시" 안 |
| 기타 | 선택한 파일만 풀기, 밝게/어둡게, 버튼을 눌러 업데이트 |

RAR, ALZ, EGG는 풀기만 됩니다. 기존 파일은 덮어쓰지 않습니다.

## 빌드
```
tools/fetch-deps.sh        # 공식 7-Zip 내려받기(Linux, 7z 필요)
cargo test -p engine       # 7z 필요
tools/local-release.sh     # Windows 빌드 VM에서 설치 파일 만들기
```

Linux 설치 파일은 `buildq`를 통해 로컬에서 만듭니다.

```sh
python3 tools/licenses.py x86_64-unknown-linux-gnu
```

```sh
buildq run --name '모두의 ZIP Linux' --kind rust -- cargo tauri build --bundles deb
```

라이선스: [MIT](LICENSE). 제3자 구성요소: [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)
