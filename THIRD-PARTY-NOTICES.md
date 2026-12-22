# 제3자 구성요소

모두의 ZIP 자체 코드는 MIT입니다. 아래 구성요소는 각자의 라이선스를 따릅니다.

## 7-Zip 26.06 (`7zip/7z.exe`, `7zip/7z.dll`) - 7z·RAR·TAR 등
- Copyright (C) 1999-2026 Igor Pavlov, https://www.7-zip.org
- 공식 배포본을 **수정 없이** 별도 실행 파일로 동봉합니다. 원하는 버전으로 바꿔 넣을 수 있습니다.
- 대부분 GNU LGPL 2.1 이상, 일부 BSD 2-clause / 3-clause. 전문은 설치 폴더의 `7zip/License.txt`
- RAR 해제 코드는 unRAR 제한을 받습니다: RAR(WinRAR) 호환 압축기를 만드는 데 사용할 수 없습니다.
- 소스: https://github.com/ip7z/7zip/releases/tag/26.06

## ALZ·EGG 해제: unalz, unegg, libazo (MIT)
- Copyright (c) 2026 Sungjoon Moon, https://github.com/alkegi
- kippler 님의 unalz, xunazo(zlib 라이선스)를 참고한 라이브러리이므로 원저작 고지를 함께 적습니다.
  - unalz Copyright (C) 2004-2009 kippler@gmail.com (zlib License)
  - xunazo Copyright (C) 2018 kippler@gmail.com (zlib License)
- 해제만 지원합니다. ESTsoft의 코드나 SDK는 사용하지 않았습니다. EGG·ALZ는 ESTsoft의 형식입니다.

## zlib License
This software is provided 'as-is', without any express or implied warranty. In no event will the authors be held
liable for any damages arising from the use of this software. Permission is granted to anyone to use this software
for any purpose, including commercial applications, and to alter it and redistribute it freely, subject to the
following restrictions: 1. The origin of this software must not be misrepresented; you must not claim that you
wrote the original software. 2. Altered source versions must be plainly marked as such, and must not be
misrepresented as being the original software. 3. This notice may not be removed or altered from any source
distribution.

## Rust 라이브러리
전체 목록과 라이선스 전문은 설치 폴더의 `THIRD_PARTY_LICENSES.txt` (`tools/licenses.py`로 생성)
