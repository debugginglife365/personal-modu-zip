//! ZIP 파일명 인코딩 판별.
//! ZIP은 UTF-8 플래그가 없으면 이름이 어떤 인코딩인지 적혀 있지 않아, 압축 파일 전체의 이름을 모아 판별한다.

use encoding_rs::{Encoding, BIG5, EUC_KR, GBK, SHIFT_JIS, UTF_8};
use unicode_normalization::UnicodeNormalization;

/// 한국어 파일명에 자주 나오는 음절. 다른 언어 바이트를 CP949로 잘못 읽으면 거의 나오지 않는다.
const COMMON_HANGUL: &str = "이다는의에하한고가사지기자서리아도인대수시보정해일을부장주그상어적여전국제원화성문안신선회업무공개발표계획보고자료내용관결과첨양식목록명단청서약증진료금액월년차분석설교육직팀객담원본복최종수변경추가참조번호파영사진음악설치";

/// 이름 목록을 가장 그럴듯한 인코딩으로 판별한다. 한국 사용자가 대상이라 점수가 같으면 CP949를 고른다.
pub fn detect(names: &[&[u8]]) -> &'static Encoding {
    if names.iter().all(|n| std::str::from_utf8(n).is_ok()) {
        return UTF_8;
    }
    let mut best = (EUC_KR, i64::MIN);
    for enc in [EUC_KR, SHIFT_JIS, GBK, BIG5] {
        let score = names.iter().map(|n| score(n, enc)).sum();
        if score > best.1 {
            best = (enc, score);
        }
    }
    best.0
}

fn score(raw: &[u8], enc: &'static Encoding) -> i64 {
    let (text, had_errors) = enc.decode_without_bom_handling(raw);
    if had_errors {
        return -1000;
    }
    text.chars()
        .filter(|c| !c.is_ascii())
        .map(|c| match c {
            '가'..='힣' if enc == EUC_KR => {
                if COMMON_HANGUL.contains(c) { 3 } else { 0 }
            }
            // 가나는 일본어라는 강한 증거
            'ぁ'..='ヿ' if enc == SHIFT_JIS => 3,
            '的' | '一' | '是' | '文' | '件' | '新' | '中' | '国' | '资' | '报' | '图' | '档' if enc == GBK => 3,
            '的' | '一' | '是' | '文' | '件' | '新' | '中' | '國' | '資' | '報' | '圖' | '檔' if enc == BIG5 => 3,
            '\u{4e00}'..='\u{9fff}' => 1,
            // 반각 가타카나·사용자 정의 영역은 잘못 읽었을 때 잘 나온다
            '\u{ff61}'..='\u{ff9f}' | '\u{e000}'..='\u{f8ff}' => -3,
            _ => 0,
        })
        .sum()
}

/// 디코딩한 뒤 맥에서 만든 분해형 한글(NFD)을 합친다.
pub fn decode(raw: &[u8], enc: &'static Encoding) -> String {
    let (text, _) = enc.decode_without_bom_handling(raw);
    text.nfc().collect()
}
