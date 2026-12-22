# 모두의 ZIP (ModuZIP)

파일명이 깨지지 않는 Windows용 오픈소스 압축 프로그램. 개발 초기 단계이며 아직 설치 파일이 없습니다.

## 지금 되는 것 (0.2.0: ZIP 열기·인코딩 선택·풀기·압축·앱 업데이트)
- ZIP 파일명 인코딩 자동 판별: UTF-8(표시 없는 것 포함), CP949, Shift_JIS, GBK, Big5
- 맥에서 만든 분해형 한글 합치기
- 안전한 풀기: 상위 폴더 탈출 거부, 덮어쓰지 않음, Windows에서 못 쓰는 이름 바꾸기

```
cargo test
cargo run --bin modu-zip-cli -- list 파일.zip
```

계획은 [docs/PLAN.md](docs/PLAN.md), 라이선스는 MIT(제3자 구성요소는 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)).
