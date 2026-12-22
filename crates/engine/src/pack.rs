//! ZIP 만들기. 이름은 항상 UTF-8(표시 포함), 자모는 합쳐서 넣는다.

use std::ffi::OsStr;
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Zip,
    SevenZ,
    TarGz,
}

pub struct Options<'a> {
    pub format: Format,
    /// 0(저장만)~9
    pub level: i64,
    /// ZIP은 AES-256, 7z는 파일 이름까지 암호화
    pub password: Option<&'a str>,
    /// 조각 하나의 최대 바이트
    pub split: Option<u64>,
}

/// 겹치지 않는 임시 작업 폴더. 버려지면 내용까지 지운다.
fn work_dir(out: &Path) -> Result<tempfile::TempDir> {
    let parent = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    Ok(tempfile::Builder::new().prefix(".moduzip-").tempdir_in(parent)?)
}

/// `sources`를 `out`에 압축한다. `out`이 이미 있으면 다른 이름을 쓰고, 실제로 만든 첫 파일을 돌려준다.
/// 임시 폴더에 다 만든 뒤 옮겨서, 실패해도 반쪽짜리 파일이 남지 않는다.
pub fn compress(sources: &[PathBuf], out: &Path, opt: &Options, progress: &mut Progress) -> Result<PathBuf> {
    if sources.is_empty() {
        bail!("압축할 파일이 없습니다");
    }
    let work = work_dir(out)?;
    let name = out.file_name().context("파일 이름이 없습니다")?.to_string_lossy().into_owned();
    let first = work.path().join(&name);
    match opt.format {
        Format::Zip => {
            let items = gather(sources)?;
            match opt.split {
                None => write_zip(&items, &first, opt.level, opt.password, progress)?,
                Some(volume) => {
                    let whole = work.path().join("whole.tmp");
                    write_zip(&items, &whole, opt.level, opt.password, progress)?;
                    if fs::metadata(&whole)?.len() <= volume {
                        fs::rename(&whole, &first)?;
                    } else {
                        crate::split::split_zip(&whole, &first, volume)?;
                        fs::remove_file(&whole)?;
                    }
                }
            }
        }
        Format::SevenZ => {
            let level = format!("-mx={}", opt.level);
            let volume = opt.split.map(|v| format!("-v{v}b"));
            let mut args: Vec<&OsStr> = vec!["a".as_ref(), "-t7z".as_ref(), "-bsp1".as_ref(), level.as_ref()];
            if let Some(v) = &volume {
                args.push(v.as_ref());
            }
            if opt.password.is_some() {
                args.extend([OsStr::new("-p"), OsStr::new("-mhe=on")]);
            }
            args.extend([OsStr::new("--"), first.as_os_str()]);
            let full = absolute(sources)?;
            args.extend(full.iter().map(|p| p.as_os_str()));
            crate::seven::run(&args, opt.password, None, Some(progress))?;
        }
        Format::TarGz => {
            if opt.password.is_some() || opt.split.is_some() {
                bail!("TAR.GZ는 암호와 분할을 지원하지 않습니다");
            }
            let tar = work.path().join(name.trim_end_matches(".gz").trim_end_matches(".tgz"));
            let tar = if tar.extension().is_some_and(|e| e == "tar") { tar } else { tar.with_extension("tar") };
            let full = absolute(sources)?;
            let mut args: Vec<&OsStr> = vec!["a".as_ref(), "-ttar".as_ref(), "--".as_ref(), tar.as_os_str()];
            args.extend(full.iter().map(|p| p.as_os_str()));
            crate::seven::run(&args, None, None, None)?;
            let level = format!("-mx={}", opt.level.max(1));
            crate::seven::run(
                &["a".as_ref(), "-tgzip".as_ref(), "-bsp1".as_ref(), level.as_ref(), "--".as_ref(), first.as_os_str(), tar.as_os_str()],
                None,
                None,
                Some(progress),
            )?;
            fs::remove_file(&tar)?;
        }
    }
    publish(work.path(), out)
}

fn absolute(sources: &[PathBuf]) -> Result<Vec<PathBuf>> {
    sources.iter().map(|p| std::path::absolute(p).map_err(Into::into)).collect()
}

/// 작업 폴더의 결과(조각 여러 개일 수 있음)를 겹치지 않는 이름으로 목적지에 옮긴다.
fn publish(work: &Path, out: &Path) -> Result<PathBuf> {
    let mut made: Vec<String> = fs::read_dir(work)?
        .map(|e| Ok(e?.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<_>>()?;
    made.sort();
    let name = out.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let lower = name.to_lowercase();
    let ext_len = [".tar.gz", ".zip", ".7z", ".tgz"].iter().find(|e| lower.ends_with(*e)).map_or(0, |e| e.len());
    let (stem, ext) = name.split_at(name.len() - ext_len);
    let parent = out.parent().unwrap_or(Path::new(""));
    // 만든 파일의 이름은 모두 stem으로 시작한다. 겹치면 stem에 번호를 붙인다.
    let renamed = |new: &str, file: &str| format!("{new}{}", file.strip_prefix(stem).unwrap_or(ext));
    let new = (1..)
        .map(|n| if n == 1 { stem.to_string() } else { format!("{stem} ({n})") })
        .find(|s| {
            !parent.join(format!("{s}{ext}")).exists() && made.iter().all(|f| !parent.join(renamed(s, f)).exists())
        })
        .context("이름을 정할 수 없습니다")?;
    for f in &made {
        fs::rename(work.join(f), parent.join(renamed(&new, f)))?;
    }
    // 열 때 고를 파일: .zip(.z01 분할 포함), 7z는 .001
    let pick = made.iter().find(|f| **f == name).or_else(|| made.first()).context("결과 파일이 없습니다")?;
    Ok(parent.join(renamed(&new, pick)))
}

fn gather(sources: &[PathBuf]) -> Result<Vec<(PathBuf, String, bool)>> {
    let mut items = Vec::new();
    for src in sources {
        let Some(name) = src.file_name() else { bail!("드라이브 전체는 압축할 수 없습니다") };
        collect(src, name.to_string_lossy().nfc().collect(), &mut items)?;
    }
    let mut seen = std::collections::BTreeSet::new();
    if let Some(dup) = items.iter().find(|i| !seen.insert(i.1.to_lowercase())) {
        bail!("같은 이름이 두 번 들어갑니다: {}", dup.1);
    }
    Ok(items)
}

fn write_zip(
    items: &[(PathBuf, String, bool)],
    part: &Path,
    level: i64,
    password: Option<&str>,
    progress: &mut Progress,
) -> Result<()> {
    let mut zip = ZipWriter::new(File::create_new(part)?);
    let skip = fs::canonicalize(part.parent().context("폴더 없음")?)?;
    // Windows의 다른 압축 프로그램(7-Zip 등)은 ZIP 암호를 CP949로 다루므로 같은 방식으로 건다
    let key = password.map(|pw| {
        let (bytes, _, lossy) = encoding_rs::EUC_KR.encode(pw);
        if lossy { pw.as_bytes().to_vec() } else { bytes.into_owned() }
    });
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
        if fs::canonicalize(path)?.starts_with(&skip) {
            continue; // 압축 중인 임시 폴더 자신은 넣지 않는다
        }
        let mut src = File::open(path).with_context(|| format!("읽을 수 없음: {}", path.display()))?;
        let mut opts = base.large_file(src.metadata()?.len() >= u32::MAX as u64);
        if let Some(t) = modified(&src) {
            opts = opts.last_modified_time(t);
        }
        match password {
            Some(_) => zip.start_file(name.as_str(), opts.with_aes_encryption_bytes(AesMode::Aes256, &key))?,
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
