//! 모두의 압축 엔진: ZIP 목록 보기와 안전한 풀기.

mod alzegg;
pub mod names;
pub mod netproxy;
mod pack;
mod seven;
mod split;

pub use pack::{compress, unique_path, Format, Options};

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};

use anyhow::{bail, ensure, Context, Result};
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

trait Source: Read + Seek + Send {}
impl<T: Read + Seek + Send> Source for T {}

enum Backend {
    Zip(ZipArchive<Box<dyn Source>>),
    /// 7-Zip이 읽는 파일. tar.gz는 임시 폴더에 푼 tar를 가리킨다.
    Seven { path: PathBuf, _temp: Option<tempfile::TempDir> },
    Alz { path: PathBuf, kind: alzegg::Kind },
}

pub struct Archive {
    backend: Backend,
    /// ZIP만 인코딩을 판별한다. 다른 형식은 UTF-8.
    pub encoding: &'static Encoding,
    /// "ZIP", "7Z", "RAR" …
    pub kind: String,
    pub entries: Vec<Entry>,
    /// 숨긴 맥 부가 파일 수
    pub hidden: usize,
}

/// ZIP 방식으로 직접 읽는 파일인지
pub fn is_zip(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    name.ends_with(".zip") || name.ends_with(".zip.001") || name.ends_with(".z01")
}

impl Archive {
    /// `forced`를 주면 ZIP 이름을 자동 판별 대신 그 인코딩으로 읽는다.
    /// `password`는 파일 이름까지 암호화한 7z·RAR의 목록을 볼 때 필요하다.
    pub fn open(path: &Path, forced: Option<&'static Encoding>) -> Result<Self> {
        Self::open_with(path, forced, None)
    }

    pub fn open_with(path: &Path, forced: Option<&'static Encoding>, password: Option<&str>) -> Result<Self> {
        if is_zip(path) {
            Self::open_zip(path, forced)
        } else if let Some(kind) = alzegg::kind(path) {
            let entries = alzegg::list(path, &kind)?;
            let label = match kind {
                alzegg::Kind::Alz => "ALZ",
                alzegg::Kind::Egg => "EGG",
            };
            let backend = Backend::Alz { path: path.to_path_buf(), kind };
            Ok(Self { backend, encoding: encoding_rs::UTF_8, kind: label.into(), entries, hidden: 0 })
        } else {
            Self::open_seven(path, password)
        }
    }

    fn open_seven(path: &Path, password: Option<&str>) -> Result<Self> {
        ensure!(path.is_file(), "열 수 없음: {}", path.display());
        let lower = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let tarred = [".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tar.zst"];
        let (inner, temp) = if tarred.iter().any(|e| lower.ends_with(e)) {
            let temp = tempfile::Builder::new().prefix("moduzip-tar-").tempdir()?;
            let out = format!("-o{}", temp.path().display());
            seven::run(&["x".as_ref(), "-y".as_ref(), out.as_ref(), "--".as_ref(), path.as_os_str()], None, None, None)?;
            let tar = fs::read_dir(temp.path())?.next().context("TAR가 없습니다")??.path();
            (tar, Some(temp))
        } else {
            (std::path::absolute(path)?, None)
        };
        let mut entries: Vec<Entry> = seven::list(&inner, password)?
            .into_iter()
            .filter(|l| !l.link) // 링크는 바깥을 가리킬 수 있어 다루지 않는다
            .enumerate()
            .map(|(id, l)| Entry {
                id,
                name: if l.is_dir { format!("{}/", l.name) } else { l.name },
                size: l.size,
                packed: l.packed,
                modified: l.modified,
                is_dir: l.is_dir,
                encrypted: l.encrypted,
            })
            .collect();
        let total = entries.len();
        entries.retain(|e| {
            let base = e.name.trim_end_matches('/').rsplit('/').next().unwrap_or("");
            !(e.name.starts_with("__MACOSX/") || base == ".DS_Store")
        });
        let hidden = total - entries.len();
        let kind = path.extension().map_or_else(String::new, |e| e.to_string_lossy().to_uppercase());
        Ok(Self { backend: Backend::Seven { path: inner, _temp: temp }, encoding: encoding_rs::UTF_8, kind, entries, hidden })
    }

    fn open_zip(path: &Path, forced: Option<&'static Encoding>) -> Result<Self> {
        // .z01을 골랐으면 같은 이름의 .zip이 시작점이다
        let lower = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let path = if lower.ends_with(".z01") { path.with_extension("zip") } else { path.to_path_buf() };
        let source: Box<dyn Source> = match split::open_split(&path)? {
            Some(joined) => Box::new(joined),
            None => Box::new(File::open(&path).with_context(|| format!("열 수 없음: {}", path.display()))?),
        };
        let mut zip = ZipArchive::new(source).context("ZIP 형식이 아니거나 손상됨")?;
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
        Ok(Self { backend: Backend::Zip(zip), encoding, kind: "ZIP".into(), entries, hidden })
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
        let chosen: Vec<Entry> = indices
            .iter()
            .map(|&i| self.entries.get(i).cloned().context("없는 항목"))
            .collect::<Result<_>>()?;
        if password.is_none() && chosen.iter().any(|e| e.encrypted) {
            bail!("암호가 필요합니다");
        }
        match &mut self.backend {
            Backend::Zip(zip) => extract_zip(zip, dest, &chosen, password, progress),
            Backend::Seven { path, .. } => {
                let password = password.map(|p| std::str::from_utf8(p)).transpose()?;
                extract_seven(path, dest, &chosen, password, progress)
            }
            Backend::Alz { path, kind } => {
                let password = password.map(|p| std::str::from_utf8(p)).transpose()?;
                alzegg::extract(path, kind, dest, &chosen, password, progress)
            }
        }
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

fn extract_zip(
    zip: &mut ZipArchive<Box<dyn Source>>,
    dest: &Path,
    chosen: &[Entry],
    password: Option<&[u8]>,
    progress: &mut Progress,
) -> Result<usize> {
    let mut count = 0;
    for (done, entry) in chosen.iter().enumerate() {
        progress(done, chosen.len(), &entry.name);
        let out = dest.join(safe_path(&entry.name)?);
        // ZIP 암호의 바이트는 만든 프로그램마다 다르다: 맥은 UTF-8, Windows는 CP949
        let mut keys: Vec<Vec<u8>> = Vec::new();
        if let Some(pw) = password.filter(|_| entry.encrypted) {
            keys.push(pw.to_vec());
            if let Ok(text) = std::str::from_utf8(pw) {
                let (bytes, _, lossy) = encoding_rs::EUC_KR.encode(text);
                if !lossy && *bytes != *pw {
                    keys.push(bytes.into_owned());
                }
            }
        }
        let mut tries = keys.len().max(1);
        let mut at = 0;
        loop {
            tries -= 1;
            let result = write_entry(zip, entry, &out, keys.get(at).map(Vec::as_slice));
            match result {
                Ok(written) => {
                    count += written;
                    break;
                }
                Err(_) if tries > 0 => at += 1,
                Err(e) => return Err(e).with_context(|| format!("풀기 실패: {}", entry.name)),
            }
        }
    }
    Ok(count)
}

/// 파일 하나를 쓴다. 쓴 파일 수(폴더·링크는 0)를 돌려준다.
fn write_entry(zip: &mut ZipArchive<Box<dyn Source>>, entry: &Entry, out: &Path, key: Option<&[u8]>) -> Result<usize> {
    let mut src = match key {
        Some(key) => zip.by_index_decrypt(entry.id, key)?,
        None => zip.by_index(entry.id)?,
    };
    if src.is_symlink() {
        return Ok(0); // 링크를 따라 바깥에 쓰는 것을 막는다
    }
    if entry.is_dir {
        fs::create_dir_all(out)?;
        return Ok(0);
    }
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(out)
        .with_context(|| format!("만들 수 없음: {}", out.display()))?;
    if let Err(e) = io::copy(&mut src, &mut file) {
        drop(file);
        let _ = fs::remove_file(out); // 깨진 파일은 남기지 않는다
        return Err(e.into());
    }
    Ok(1)
}

fn extract_seven(
    path: &Path,
    dest: &Path,
    chosen: &[Entry],
    password: Option<&str>,
    progress: &mut Progress,
) -> Result<usize> {
    let mut list = String::new();
    let mut count = 0;
    for e in chosen {
        let out = dest.join(safe_path(&e.name)?);
        if !e.is_dir {
            ensure!(!out.exists(), "만들 수 없음(이미 있음): {}", out.display());
            count += 1;
        }
        // 폴더 이름을 넘기면 숨긴 파일까지 따라오므로 빈 폴더만 넘긴다
        let prefix = &e.name;
        if !e.is_dir || !chosen.iter().any(|o| o.name != *prefix && o.name.starts_with(prefix.as_str())) {
            list.push_str(e.name.trim_end_matches('/'));
            list.push('\n');
        }
    }
    if list.is_empty() {
        return Ok(0);
    }
    let temp = tempfile::Builder::new().prefix("moduzip-list-").tempdir()?;
    let listfile = temp.path().join("list.txt");
    fs::write(&listfile, list)?;
    let include = format!("-i@{}", listfile.display());
    let out = format!("-o{}", std::path::absolute(dest)?.display());
    seven::run(
        &[
            "x".as_ref(), "-y".as_ref(), "-aos".as_ref(), "-spd".as_ref(), "-scsUTF-8".as_ref(), "-bsp1".as_ref(),
            out.as_ref(), include.as_ref(), "--".as_ref(), path.as_os_str(),
        ],
        password,
        None,
        Some(progress),
    )?;
    Ok(count)
}

/// 맥이 압축할 때 끼워 넣는 부가 파일(`__MACOSX`, `.DS_Store`, `._이름`).
/// `._이름`은 확장자가 같아 깨진 그림·문서처럼 보인다. 이름만 같은 사용자 파일은 내용 머리(AppleDouble)로 구별한다.
fn is_mac_metadata(zip: &mut ZipArchive<Box<dyn Source>>, e: &Entry) -> bool {
    let base = e.name.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if e.name.starts_with("__MACOSX/") || base == ".DS_Store" {
        return true;
    }
    if e.is_dir || !base.starts_with("._") {
        return false;
    }
    let mut head = [0u8; 4];
    let read = zip.by_index(e.id).is_ok_and(|mut f| Read::read_exact(&mut f, &mut head).is_ok());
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
