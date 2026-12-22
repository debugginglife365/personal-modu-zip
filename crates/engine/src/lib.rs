//! 모두의 압축 엔진: ZIP 목록 보기와 안전한 풀기.

pub mod names;

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use encoding_rs::Encoding;
use zip::ZipArchive;

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
    pub encrypted: bool,
}

pub struct Archive {
    zip: ZipArchive<File>,
    pub encoding: &'static Encoding,
    pub entries: Vec<Entry>,
}

impl Archive {
    /// `forced`를 주면 자동 판별 대신 그 인코딩으로 읽는다.
    pub fn open(path: &Path, forced: Option<&'static Encoding>) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("열 수 없음: {}", path.display()))?;
        let mut zip = ZipArchive::new(file).context("ZIP 형식이 아니거나 손상됨")?;
        let mut raw = Vec::with_capacity(zip.len());
        for i in 0..zip.len() {
            let f = zip.by_index_raw(i)?;
            raw.push((f.name_raw().to_vec(), f.size(), f.is_dir(), f.encrypted()));
        }
        let encoding = forced.unwrap_or_else(|| {
            names::detect(&raw.iter().map(|r| r.0.as_slice()).collect::<Vec<_>>())
        });
        let entries = raw
            .into_iter()
            .map(|(n, size, is_dir, encrypted)| {
                // 파일마다 인코딩이 섞인 ZIP: 올바른 UTF-8인 이름은 UTF-8로 읽는다
                let enc = match std::str::from_utf8(&n) {
                    Ok(_) if forced.is_none() => encoding_rs::UTF_8,
                    _ => encoding,
                };
                let name = names::decode(&n, enc);
                Entry { name, size, is_dir, encrypted }
            })
            .collect();
        Ok(Self { zip, encoding, entries })
    }

    /// 모든 항목을 `dest` 아래에 푼다. 이미 있는 파일은 덮어쓰지 않고 오류로 끝낸다.
    pub fn extract_all(&mut self, dest: &Path, password: Option<&[u8]>) -> Result<usize> {
        fs::create_dir_all(dest)?;
        let mut count = 0;
        for (i, entry) in self.entries.iter().enumerate() {
            let out = dest.join(safe_path(&entry.name)?);
            let mut src = match password {
                Some(pw) if entry.encrypted => self.zip.by_index_decrypt(i, pw)?,
                _ => self.zip.by_index(i)?,
            };
            if src.is_symlink() {
                continue; // 링크를 따라 바깥에 쓰는 것을 막는다
            }
            if entry.is_dir {
                fs::create_dir_all(&out)?;
                continue;
            }
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&out)
                .with_context(|| format!("만들 수 없음: {}", out.display()))?;
            if let Err(e) = io::copy(&mut src, &mut file) {
                drop(file);
                let _ = fs::remove_file(&out); // 깨진 파일은 남기지 않는다
                return Err(e).with_context(|| format!("풀기 실패: {}", entry.name));
            }
            count += 1;
        }
        Ok(count)
    }
}

/// 압축 파일 속 이름을 안전한 상대 경로로 바꾼다. 상위 폴더 이동은 거부하고, Windows에서 못 쓰는 글자는 `_`로 바꾼다.
pub fn safe_path(name: &str) -> Result<PathBuf> {
    let mut out = PathBuf::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => bail!("위험한 경로라서 풀지 않음: {name}"),
            _ => {}
        }
        let mut clean: String = part
            .chars()
            .map(|c| if c < ' ' || "<>:\"|?*".contains(c) { '_' } else { c })
            .collect();
        clean.truncate(clean.trim_end_matches(['.', ' ']).len());
        let stem = clean.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
        let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.ends_with(|c: char| c.is_ascii_digit()));
        if clean.is_empty() || reserved {
            clean.insert(0, '_');
        }
        out.push(clean);
    }
    if out.as_os_str().is_empty() {
        bail!("이름이 빈 항목: {name:?}");
    }
    Ok(out)
}
