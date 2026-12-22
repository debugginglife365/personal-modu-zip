//! ZIP 만들기. 이름은 항상 UTF-8(표시 포함), 자모는 합쳐서 넣는다.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use unicode_normalization::UnicodeNormalization;
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipWriter};

use crate::Progress;

/// 이미 있으면 "이름 (2).확장자"처럼 비어 있는 경로를 고른다.
pub fn unique_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy()));
    (2..)
        .map(|n| path.with_file_name(format!("{stem} ({n}){}", ext.as_deref().unwrap_or(""))))
        .find(|p| !p.exists())
        .expect("빈 이름은 반드시 있다")
}

fn collect(path: &Path, name: String, out: &mut Vec<(PathBuf, String, bool)>) -> Result<()> {
    let meta = fs::symlink_metadata(path).with_context(|| format!("읽을 수 없음: {}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        out.push((path.to_path_buf(), format!("{name}/"), true));
        let mut children: Vec<_> = fs::read_dir(path)?.collect::<io::Result<_>>()?;
        children.sort_by_key(|c| c.file_name());
        for c in children {
            let child = c.file_name().to_string_lossy().nfc().collect::<String>();
            collect(&c.path(), format!("{name}/{child}"), out)?;
        }
    } else {
        out.push((path.to_path_buf(), name, false));
    }
    Ok(())
}

/// `sources`를 `out`에 압축한다. `out`이 이미 있으면 다른 이름을 쓰고, 실제로 만든 경로를 돌려준다.
/// `level`은 0(저장만)~9. 암호가 있으면 AES-256.
pub fn compress(
    sources: &[PathBuf],
    out: &Path,
    level: i64,
    password: Option<&str>,
    progress: &mut Progress,
) -> Result<PathBuf> {
    let mut items = Vec::new();
    for src in sources {
        let Some(name) = src.file_name() else { bail!("드라이브 전체는 압축할 수 없습니다") };
        collect(src, name.to_string_lossy().nfc().collect(), &mut items)?;
    }
    if items.is_empty() {
        bail!("압축할 파일이 없습니다");
    }
    let mut seen = std::collections::BTreeSet::new();
    if let Some(dup) = items.iter().find(|i| !seen.insert(i.1.to_lowercase())) {
        bail!("같은 이름이 두 번 들어갑니다: {}", dup.1);
    }

    // 임시 파일에 만든 뒤 이름을 바꿔서, 실패해도 반쪽짜리 ZIP이 남지 않게 한다
    let part = unique_path(&PathBuf::from(format!("{}.part", out.display())));
    let result = write_zip(&items, &part, level, password, progress);
    if let Err(e) = result {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    let target = unique_path(out);
    fs::rename(&part, &target)?;
    Ok(target)
}

fn write_zip(
    items: &[(PathBuf, String, bool)],
    part: &Path,
    level: i64,
    password: Option<&str>,
    progress: &mut Progress,
) -> Result<()> {
    let mut zip = ZipWriter::new(File::create_new(part)?);
    let skip = fs::canonicalize(part)?;
    for (done, (path, name, is_dir)) in items.iter().enumerate() {
        progress(done, items.len(), name);
        let base = if level == 0 {
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
        } else {
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .compression_level(Some(level))
        };
        if *is_dir {
            zip.add_directory(name.as_str(), base)?;
            continue;
        }
        if fs::canonicalize(path)? == skip {
            continue;
        }
        let mut src = File::open(path).with_context(|| format!("읽을 수 없음: {}", path.display()))?;
        let mut opts = base.large_file(src.metadata()?.len() >= u32::MAX as u64);
        if let Some(t) = modified(&src) {
            opts = opts.last_modified_time(t);
        }
        match password {
            Some(pw) => zip.start_file(name.as_str(), opts.with_aes_encryption(AesMode::Aes256, pw))?,
            None => zip.start_file(name.as_str(), opts)?,
        }
        io::copy(&mut src, &mut zip)?;
    }
    zip.finish()?;
    Ok(())
}

fn modified(file: &File) -> Option<zip::DateTime> {
    let time: chrono::DateTime<chrono::Local> = file.metadata().ok()?.modified().ok()?.into();
    zip::DateTime::try_from(time.naive_local()).ok()
}
