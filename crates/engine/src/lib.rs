//! 모두의 압축 엔진: ZIP 목록 보기와 안전한 풀기.

pub mod names;
mod pack;

pub use pack::{compress, unique_path};

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use encoding_rs::Encoding;
use unicode_normalization::UnicodeNormalization;
use zip::ZipArchive;

#[derive(Debug, Clone)]
pub struct Entry {
    /// ZIP 안의 순번
    id: usize,
    pub name: String,
    pub size: u64,
    pub packed: u64,
    /// "2026-12-22 14:02" 형식. ZIP에 시각이 없으면 빈 문자열.
    pub modified: String,
    pub is_dir: bool,
    pub encrypted: bool,
}

/// (끝난 항목 수, 전체 항목 수, 지금 항목 이름)
pub type Progress<'a> = dyn FnMut(usize, usize, &str) + 'a;

pub struct Archive {
    zip: ZipArchive<File>,
    pub encoding: &'static Encoding,
    pub entries: Vec<Entry>,
    /// 숨긴 맥 부가 파일 수
    pub hidden: usize,
}

impl Archive {
    /// `forced`를 주면 자동 판별 대신 그 인코딩으로 읽는다.
    pub fn open(path: &Path, forced: Option<&'static Encoding>) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("열 수 없음: {}", path.display()))?;
        let mut zip = ZipArchive::new(file).context("ZIP 형식이 아니거나 손상됨")?;
        let mut raw = Vec::with_capacity(zip.len());
        for i in 0..zip.len() {
            let f = zip.by_index_raw(i)?;
            let modified = f.last_modified().map_or_else(String::new, |t| {
                format!(
                    "{:04}-{:02}-{:02} {:02}:{:02}",
                    t.year(), t.month(), t.day(), t.hour(), t.minute()
                )
            });
            let meta = (f.size(), f.compressed_size(), f.is_dir(), f.encrypted(), modified);
            raw.push((f.name_raw().to_vec(), meta));
        }
        let encoding = forced.unwrap_or_else(|| {
            names::detect(&raw.iter().map(|r| r.0.as_slice()).collect::<Vec<_>>())
        });
        let mut entries: Vec<Entry> = raw
            .into_iter()
            .enumerate()
            .map(|(id, (n, (size, packed, is_dir, encrypted, modified)))| {
                // 파일마다 인코딩이 섞인 ZIP: 올바른 UTF-8인 이름은 UTF-8로 읽는다
                let enc = match std::str::from_utf8(&n) {
                    Ok(_) if forced.is_none() => encoding_rs::UTF_8,
                    _ => encoding,
                };
                let name = names::decode(&n, enc);
                Entry { id, name, size, packed, modified, is_dir, encrypted }
            })
            .collect();
        let total = entries.len();
        entries.retain(|e| !is_mac_metadata(&mut zip, e));
        let hidden = total - entries.len();
        Ok(Self { zip, encoding, entries, hidden })
    }

    /// 모든 항목을 `dest` 아래에 푼다.
    pub fn extract_all(&mut self, dest: &Path, password: Option<&[u8]>) -> Result<usize> {
        let all: Vec<usize> = (0..self.entries.len()).collect();
        self.extract(dest, &all, password, &mut |_, _, _| {})
    }

    /// 고른 항목만 푼다. 이미 있는 파일은 덮어쓰지 않고 오류로 끝낸다.
    pub fn extract(
        &mut self,
        dest: &Path,
        indices: &[usize],
        password: Option<&[u8]>,
        progress: &mut Progress,
    ) -> Result<usize> {
        fs::create_dir_all(dest)?;
        let mut count = 0;
        for (done, &i) in indices.iter().enumerate() {
            let entry = self.entries.get(i).context("없는 항목")?;
            progress(done, indices.len(), &entry.name);
            let out = dest.join(safe_path(&entry.name)?);
            if entry.encrypted && password.is_none() {
                bail!("암호가 필요합니다");
            }
            let id = entry.id;
            let mut src = match password {
                Some(pw) if entry.encrypted => self.zip.by_index_decrypt(id, pw)?,
                _ => self.zip.by_index(id)?,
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

    /// 알아서 풀기의 대상 폴더. 최상위 항목이 하나뿐이고 같은 이름이 없으면 `parent`에 바로,
    /// 아니면 `parent` 아래 압축 파일 이름의 새 폴더에 푼다. 기존 파일과 겹치지 않는다.
    pub fn smart_target(&self, parent: &Path, stem: &str) -> Result<PathBuf> {
        let mut roots = BTreeSet::new();
        for e in &self.entries {
            if let Some(first) = safe_path(&e.name)?.components().next() {
                roots.insert(PathBuf::from(first.as_os_str()));
            }
        }
        match roots.iter().next() {
            Some(only) if roots.len() == 1 && !parent.join(only).exists() => Ok(parent.to_path_buf()),
            _ => Ok(unique_path(&parent.join(safe_path(&stem.nfc().collect::<String>())?))),
        }
    }
}

/// 맥이 압축할 때 끼워 넣는 부가 파일(`__MACOSX`, `.DS_Store`, `._이름`).
/// `._이름`은 확장자가 같아 깨진 그림·문서처럼 보인다. 이름만 같은 사용자 파일은 내용 머리(AppleDouble)로 구별한다.
fn is_mac_metadata(zip: &mut ZipArchive<File>, e: &Entry) -> bool {
    let base = e.name.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if e.name.starts_with("__MACOSX/") || base == ".DS_Store" {
        return true;
    }
    if e.is_dir || !base.starts_with("._") {
        return false;
    }
    let mut head = [0u8; 4];
    let read = zip.by_index(e.id).is_ok_and(|mut f| io::Read::read_exact(&mut f, &mut head).is_ok());
    read && head == [0x00, 0x05, 0x16, 0x07]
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
