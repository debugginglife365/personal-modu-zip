use std::fs;

use std::path::{Path, PathBuf};

use engine::{Archive, Format, Options};

fn compress(
    s: &[PathBuf],
    out: &Path,
    level: i64,
    password: Option<&str>,
    p: &mut engine::Progress,
) -> anyhow::Result<PathBuf> {
    engine::compress(s, out, &Options { format: Format::Zip, level, password, split: None }, p)
}

#[test]
fn compress_then_extract_with_password() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("자료");
    fs::create_dir_all(src.join("하위")).unwrap();
    fs::write(src.join("하위/메모.txt"), "내용").unwrap();
    let out = dir.path().join("자료.zip");

    let made = compress(&[src.clone()], &out, 5, Some("암호1"), &mut |_, _, _| {}).unwrap();
    assert_eq!(made, out);
    // 같은 이름은 덮어쓰지 않는다
    let again = compress(&[src], &out, 0, None, &mut |_, _, _| {}).unwrap();
    assert_eq!(again, dir.path().join("자료 (2).zip"));

    let mut a = Archive::open(&out, None).unwrap();
    assert!(a.entries.iter().any(|e| e.name == "자료/하위/메모.txt" && e.encrypted));
    let target = dir.path().join("풀기");
    assert!(a.extract_all(&target, None).is_err());
    assert!(a.extract_all(&target, Some("틀림".as_bytes())).is_err());
    assert_eq!(a.extract_all(&target, Some("암호1".as_bytes())).unwrap(), 1); // CP949로 건 암호
    assert_eq!(fs::read_to_string(target.join("자료/하위/메모.txt")).unwrap(), "내용");
}

#[test]
fn smart_target_never_collides() {
    let dir = tempfile::tempdir().unwrap();
    for n in ["a.txt", "b.txt"] {
        fs::write(dir.path().join(n), n).unwrap();
    }
    let one = compress(&[dir.path().join("a.txt")], &dir.path().join("one.zip"), 5, None, &mut |_, _, _| {}).unwrap();
    let two = compress(
        &[dir.path().join("a.txt"), dir.path().join("b.txt")],
        &dir.path().join("two.zip"),
        5,
        None,
        &mut |_, _, _| {},
    )
    .unwrap();
    let dest = dir.path().join("dest");
    fs::create_dir(&dest).unwrap();
    // 항목 하나: 바로 풀기, 항목 여럿: 새 폴더
    let a = Archive::open(&one, None).unwrap();
    assert_eq!(a.smart_target(&dest, "one").unwrap(), dest);
    assert_eq!(Archive::open(&two, None).unwrap().smart_target(&dest, "two").unwrap(), dest.join("two"));
    fs::write(dest.join("a.txt"), "기존").unwrap();
    assert_eq!(a.smart_target(&dest, "one").unwrap(), dest.join("one"));
}

/// 압축이 잘 안 되는 자료
fn noise(n: usize, mut seed: u64) -> Vec<u8> {
    (0..n)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 24) as u8
        })
        .collect()
}

fn sample(dir: &Path) -> (PathBuf, Vec<(String, Vec<u8>)>) {
    let src = dir.join("자료");
    fs::create_dir_all(src.join("하위")).unwrap();
    fs::create_dir_all(src.join("빈폴더")).unwrap();
    let mut files = vec![("자료/큰파일.bin".to_string(), noise(700_000, 1))];
    for i in 0..300 {
        files.push((format!("자료/하위/작은 파일 {i}.txt"), noise(900, i + 2)));
    }
    for (n, d) in &files {
        fs::write(dir.join(n), d).unwrap();
    }
    (src, files)
}

fn roundtrip(format: Format, password: Option<&str>, split: Option<u64>, out_name: &str) {
    let dir = tempfile::tempdir().unwrap();
    let (src, files) = sample(dir.path());
    let out = dir.path().join(out_name);
    let opt = Options { format, level: 5, password, split };
    let made = engine::compress(&[src], &out, &opt, &mut |_, _, _| {}).unwrap();
    let mut a = Archive::open_with(&made, None, password).unwrap();
    let target = dir.path().join("풀기");
    assert_eq!(a.extract_all(&target, password.map(str::as_bytes)).unwrap(), files.len(), "{out_name}");
    for (n, d) in &files {
        assert!(fs::read(target.join(n)).unwrap() == *d, "{n}");
    }
    assert!(target.join("자료/빈폴더").is_dir());
    if let Some(v) = split {
        let parts: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.is_file())
            .collect();
        assert!(parts.len() > 3, "{parts:?}");
        assert!(parts.iter().all(|p| fs::metadata(p).unwrap().len() <= v));
        // 7-Zip도 같은 분할 파일을 읽을 수 있어야 한다
        let mut cmd = std::process::Command::new("7z");
        cmd.arg("t").arg(format!("-p{}", password.unwrap_or(""))).arg(&made);
        assert!(cmd.output().unwrap().status.success(), "7z t {out_name}");
    }
}

#[test]
fn split_zip() {
    roundtrip(Format::Zip, None, Some(100_000), "분할.zip");
    // Windows에서는 7-Zip이 한글 암호 ZIP을 읽는지도 함께 확인한다(Linux의 7z는 UTF-8로 다룬다)
    let password = if cfg!(windows) { "암호" } else { "pw1" };
    roundtrip(Format::Zip, Some(password), Some(100_000), "분할암호.zip");
    roundtrip(Format::Zip, Some("한글 암호"), None, "한글암호.zip");
}

#[test]
fn seven_and_targz() {
    roundtrip(Format::SevenZ, None, None, "a.7z");
    roundtrip(Format::SevenZ, Some("암호 1"), Some(100_000), "b.7z");
    roundtrip(Format::TarGz, None, None, "c.tar.gz");
}

#[test]
fn cut_into_001_is_readable() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.bin"), noise(5000, 9)).unwrap();
    let zip = compress(&[dir.path().join("a.bin")], &dir.path().join("x.zip"), 5, None, &mut |_, _, _| {}).unwrap();
    for (i, c) in fs::read(&zip).unwrap().chunks(1000).enumerate() {
        fs::write(dir.path().join(format!("y.zip.{:03}", i + 1)), c).unwrap();
    }
    let mut a = Archive::open(&dir.path().join("y.zip.001"), None).unwrap();
    assert_eq!(a.extract_all(&dir.path().join("o"), None).unwrap(), 1);
}

#[test]
fn alz_and_egg_fixtures() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (name, password) in [
        ("normal.alz", None),
        ("dir_tree.alz", None),
        ("enc_deflate.alz", Some("test1234")),
        ("low.egg", None),
        ("solid.egg", None),
        ("split_store.vol1.egg", None),
        ("enc_aes256.egg", Some("test1234")),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Archive::open(&fixtures.join(name), None).unwrap_or_else(|e| panic!("{name}: {e:#}"));
        let files = a.entries.iter().filter(|e| !e.is_dir).count();
        assert!(files > 0, "{name}");
        if password.is_some() {
            assert!(a.extract_all(&dir.path().join("x"), None).is_err(), "{name}");
            assert!(a.extract_all(&dir.path().join("y"), Some(b"wrong")).is_err(), "{name}");
        }
        let out = dir.path().join("o");
        let n = a.extract_all(&out, password.map(str::as_bytes)).unwrap_or_else(|e| panic!("{name}: {e:#}"));
        assert_eq!(n, files, "{name}");
        for e in a.entries.iter().filter(|e| !e.is_dir) {
            let path = out.join(engine::safe_path(&e.name).unwrap());
            assert_eq!(fs::metadata(path).unwrap().len(), e.size, "{name} {}", e.name);
        }
    }
}
