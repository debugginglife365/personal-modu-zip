//! 7z·RAR·TAR 등은 동봉한 공식 7-Zip 실행 파일(수정 없음)로 처리한다.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};

use crate::Progress;

/// 동봉 위치: 실행 파일 옆 `7zip/7z.exe`. `MODUZIP_7Z`는 시험용.
fn exe() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("MODUZIP_7Z") {
        return Ok(p.into());
    }
    let beside = std::env::current_exe()?.parent().map(|d| d.join("7zip").join("7z.exe"));
    match beside {
        Some(p) if p.is_file() => Ok(p),
        _ if cfg!(windows) => bail!("7-Zip 구성 요소가 없습니다. 다시 설치해 주세요"),
        _ => Ok("7z".into()), // 개발용 Linux
    }
}

/// 7-Zip을 실행한다. 암호는 명령줄에 남지 않게 표준 입력으로 넘긴다.
pub(crate) fn run(
    args: &[&std::ffi::OsStr],
    password: Option<&str>,
    cwd: Option<&Path>,
    progress: Option<&mut Progress>,
) -> Result<String> {
    let mut cmd = Command::new(exe()?);
    // 암호(표준 입력)와 이름을 UTF-8로 주고받는다. 없으면 Windows는 CP949로 읽는다.
    cmd.arg(args[0]).arg("-sccUTF-8").args(&args[1..]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // 콘솔 창 없음
    let mut child = cmd.spawn().context("7-Zip을 실행할 수 없습니다")?;
    if let Some(mut input) = child.stdin.take() {
        if let Some(pw) = password {
            let _ = write!(input, "{pw}\n{pw}\n");
        }
    }
    let mut errors = child.stderr.take().context("7-Zip 출력 없음")?;
    let drain = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = errors.read_to_end(&mut s);
        String::from_utf8_lossy(&s).into_owned()
    });
    let mut out = child.stdout.take().context("7-Zip 출력 없음")?;
    let mut all = Vec::new();
    let mut buf = [0; 4096];
    let mut progress = progress;
    loop {
        let n = out.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if let Some(p) = progress.as_deref_mut() {
            // "-bsp1" 진행률: 마지막 '%' 앞의 숫자
            let text = String::from_utf8_lossy(&buf[..n]);
            if let Some(head) = text.rsplit_once('%').map(|x| x.0) {
                let digits = head.len() - head.trim_end_matches(|c: char| c.is_ascii_digit()).len();
                if let Ok(v) = head[head.len() - digits..].parse::<usize>() {
                    p(v.min(100), 100, "");
                }
            }
        }
        all.extend_from_slice(&buf[..n]);
    }
    let status = child.wait()?;
    let errors = drain.join().unwrap_or_default();
    let out = String::from_utf8_lossy(&all).into_owned();
    if !status.success() {
        if errors.contains("Wrong password") || out.contains("Wrong password") {
            bail!(if password.is_some() { "암호가 맞지 않습니다" } else { "암호가 필요합니다" });
        }
        if password.is_none() && out.contains("Enter password") {
            bail!("암호가 필요합니다");
        }
        let line = errors.lines().map(str::trim).filter(|l| !l.is_empty()).take(3).collect::<Vec<_>>().join(" ");
        bail!("7-Zip 오류: {line}");
    }
    Ok(out)
}

pub(crate) struct Listed {
    pub name: String,
    pub size: u64,
    pub packed: u64,
    pub modified: String,
    pub is_dir: bool,
    pub encrypted: bool,
    pub link: bool,
}

pub(crate) fn list(path: &Path, password: Option<&str>) -> Result<Vec<Listed>> {
    let out = run(
        &["l".as_ref(), "-slt".as_ref(), "--".as_ref(), path.as_os_str()],
        password,
        None,
        None,
    )?;
    let body = out.split_once("\n----------").map(|x| x.1).unwrap_or("");
    let mut items = Vec::new();
    for block in body.replace('\r', "").split("\n\n") {
        let get = |key: &str| block.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(" = "));
        let Some(name) = get("Path") else { continue };
        items.push(Listed {
            name: name.replace('\\', "/"),
            size: get("Size").and_then(|v| v.parse().ok()).unwrap_or(0),
            packed: get("Packed Size").and_then(|v| v.parse().ok()).unwrap_or(0),
            modified: get("Modified").map_or_else(String::new, |v| v.chars().take(16).collect()),
            is_dir: get("Folder") == Some("+") || get("Attributes").is_some_and(|a| a.starts_with('D')),
            encrypted: get("Encrypted") == Some("+"),
            link: ["Symbolic Link", "Hard Link"].iter().any(|k| get(k).is_some_and(|v| !v.is_empty())),
        });
    }
    Ok(items)
}
