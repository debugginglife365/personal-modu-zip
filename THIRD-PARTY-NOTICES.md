# 제3자 구성요소

## 7-Zip (`7z.dll`) - 동봉 예정, 아직 포함하지 않음
- Copyright (C) Igor Pavlov, https://www.7-zip.org
- 대부분 GNU LGPL 2.1 이상, 일부 BSD 2-clause / 3-clause, RAR 해제 코드에는 unRAR 제한
- unRAR 제한: 해당 코드는 RAR(WinRAR) 호환 압축기를 만드는 데 사용할 수 없습니다.
- 배포할 때: 수정 없이 별도 DLL로 동봉하고, 원본 `License.txt`와 소스 위치를 함께 넣습니다.

## Rust 라이브러리
`zip`, `encoding_rs`, `unicode-normalization`, `anyhow` 등. 배포 전에 전체 라이선스 목록을 생성해 넣습니다.
