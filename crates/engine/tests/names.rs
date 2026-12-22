//! UTF-8 플래그 없이 이름 바이트를 그대로 넣은 ZIP을 만들어 판별과 풀기를 확인한다.

use std::fs;
use std::path::PathBuf;

use encoding_rs::{Encoding, BIG5, EUC_KR, GBK, SHIFT_JIS, UTF_8};
use engine::{safe_path, Archive};

fn raw_zip(files: &[(&[u8], &[u8])]) -> Vec<u8> {
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let offset = out.len() as u32;
        let mut common = Vec::new();
        for v in [20u16, 0, 0, 0, 0x21] {
            common.extend(v.to_le_bytes()); // 버전, 플래그(UTF-8 표시 없음), 저장 방식, 시각, 날짜
        }
        for v in [crc32fast::hash(data), data.len() as u32, data.len() as u32] {
            common.extend(v.to_le_bytes());
        }
        common.extend((name.len() as u16).to_le_bytes());
        common.extend(0u16.to_le_bytes());

        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend(&common);
        out.extend(*name);
        out.extend(*data);

        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend(20u16.to_le_bytes());
        central.extend(&common);
        central.extend([0u8; 10]);
        central.extend(offset.to_le_bytes());
        central.extend(*name);
    }
    let (start, len) = (out.len() as u32, central.len() as u32);
    out.extend(central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend(len.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0u8; 2]);
    out
}

fn write(dir: &tempfile::TempDir, names: &[Vec<u8>]) -> PathBuf {
    let files: Vec<(&[u8], &[u8])> = names.iter().map(|n| (n.as_slice(), &b"x"[..])).collect();
    let path = dir.path().join("t.zip");
    fs::write(&path, raw_zip(&files)).unwrap();
    path
}

fn check(enc: &'static Encoding, names: &[&str]) {
    let dir = tempfile::tempdir().unwrap();
    let raw: Vec<Vec<u8>> = names.iter().map(|n| enc.encode(n).0.into_owned()).collect();
    let a = Archive::open(&write(&dir, &raw), None).unwrap();
    assert_eq!(a.encoding, enc);
    assert_eq!(a.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), names);
}

#[test]
fn korean_cp949() {
    check(EUC_KR, &["회의자료/2026년 사업계획.hwp", "고객명단_최종.xlsx"]);
    check(EUC_KR, &["사진.jpg"]);
}

#[test]
fn utf8_without_flag() {
    check(UTF_8, &["보고서/결과.txt"]);
}

#[test]
fn japanese_chinese() {
    check(SHIFT_JIS, &["資料/はじめに.txt", "テスト用ファイル.doc"]);
    check(GBK, &["新建文件夹/我的资料.txt", "中国报告的图.doc"]);
    check(BIG5, &["新增資料夾/我的檔案.txt", "中國報告的圖.doc"]);
}

#[test]
fn mac_nfd_is_composed() {
    let dir = tempfile::tempdir().unwrap();
    // "한글.txt"를 자모로 분해한 형태
    let nfd = "\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}.txt";
    let a = Archive::open(&write(&dir, &[nfd.as_bytes().to_vec()]), None).unwrap();
    assert_eq!(a.entries[0].name, "한글.txt");
}

#[test]
fn extracts_and_never_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let zip = write(&dir, &[EUC_KR.encode("폴더/파일.txt").0.into_owned()]);
    let out = dir.path().join("out");
    let mut a = Archive::open(&zip, None).unwrap();
    assert_eq!(a.extract_all(&out, None).unwrap(), 1);
    assert_eq!(fs::read(out.join("폴더/파일.txt")).unwrap(), b"x");
    assert!(a.extract_all(&out, None).is_err());
}

#[test]
fn refuses_path_escape() {
    assert!(safe_path("../../evil.exe").is_err());
    assert!(safe_path("a\\..\\..\\evil").is_err());
    assert_eq!(safe_path("/etc/passwd").unwrap(), PathBuf::from("etc/passwd"));
    assert_eq!(safe_path("C:/x").unwrap(), PathBuf::from("C_/x"));
    assert_eq!(safe_path("con.txt/a. ").unwrap(), PathBuf::from("_con.txt/a"));
}

#[test]
fn hides_mac_metadata_only() {
    let dir = tempfile::tempdir().unwrap();
    let apple: &[u8] = &[0, 5, 0x16, 7, 0, 2, 0, 0];
    let path = dir.path().join("t.zip");
    fs::write(&path, raw_zip(&[
        ("__MACOSX/a/._그림.png".as_bytes(), apple),
        ("a/._그림.png".as_bytes(), apple),
        (b"a/.DS_Store", b"x"),
        (b"a/._mine.txt", b"user file"),
        ("a/그림.png".as_bytes(), b"png"),
    ])).unwrap();
    let mut a = Archive::open(&path, None).unwrap();
    assert_eq!(a.hidden, 3);
    assert_eq!(a.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["a/._mine.txt", "a/그림.png"]);
    let out = dir.path().join("out");
    assert_eq!(a.extract_all(&out, None).unwrap(), 2);
    assert_eq!(fs::read(out.join("a/그림.png")).unwrap(), b"png");
}
