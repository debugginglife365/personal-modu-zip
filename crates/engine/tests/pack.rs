use std::fs;

use engine::{compress, Archive};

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
    assert_eq!(a.extract_all(&target, Some("암호1".as_bytes())).unwrap(), 1);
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
