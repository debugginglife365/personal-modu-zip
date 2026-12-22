//! 엔진 확인용 도구: modu-zip-cli <list|extract> <파일.zip> [대상 폴더] [--enc cp949] [--password 암호]

use std::path::Path;

use anyhow::{bail, Result};
use encoding_rs::Encoding;

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut take = |flag: &str| -> Option<String> {
        let i = args.iter().position(|a| a == flag)?;
        args.remove(i);
        (i < args.len()).then(|| args.remove(i))
    };
    let enc = take("--enc");
    let password = take("--password");
    let forced = match enc {
        Some(label) => match Encoding::for_label(label.replace("cp949", "euc-kr").as_bytes()) {
            Some(e) => Some(e),
            None => bail!("모르는 인코딩: {label}"),
        },
        None => None,
    };
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["list", zip] => {
            let a = engine::Archive::open(Path::new(zip), forced)?;
            println!("인코딩: {}", a.encoding.name());
            for e in &a.entries {
                println!("{:>12}  {}", e.size, e.name);
            }
        }
        ["extract", zip, dest] => {
            let mut a = engine::Archive::open(Path::new(zip), forced)?;
            let n = a.extract_all(Path::new(dest), password.as_deref().map(str::as_bytes))?;
            println!("{n}개 파일을 풀었습니다");
        }
        _ => bail!("사용법: modu-zip-cli list <zip> | extract <zip> <폴더> [--enc cp949] [--password 암호]"),
    }
    Ok(())
}
