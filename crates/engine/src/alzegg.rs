//! ALZ·EGG(알집 형식) 풀기. 만들기는 지원하지 않는다.
//! MIT 라이선스의 unalz·unegg 라이브러리를 쓰고, 경로 검사와 덮어쓰기 방지는 우리 규칙을 적용한다.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::{Context, Result};
use unalz::AlzArchive;
use unegg::{EggArchive, EggError};

use crate::{safe_path, Entry, Progress};

pub(crate) enum Kind {
    Alz,
    Egg,
}

pub(crate) fn kind(path: &Path) -> Option<Kind> {
    match path.extension()?.to_string_lossy().to_lowercase().as_str() {
        "alz" => Some(Kind::Alz),
        "egg" => Some(Kind::Egg),
        _ => None,
    }
}

fn minute(t: Option<std::time::SystemTime>) -> String {
    t.map_or_else(String::new, |t| {
        chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M").to_string()
    })
}

fn entry(id: usize, name: &str, size: u64, packed: u64, modified: String, is_dir: bool, encrypted: bool) -> Entry {
    let mut name = name.replace('\\', "/").trim_end_matches('/').to_string();
    if is_dir {
        name.push('/');
    }
    Entry { id, name, size, packed, modified, is_dir, encrypted }
}

pub(crate) fn list(path: &Path, kind: &Kind) -> Result<Vec<Entry>> {
    Ok(match kind {
        Kind::Alz => AlzArchive::open(path)
            .context("ALZ를 열 수 없음")?
            .entries()
            .iter()
            .enumerate()
            .map(|(i, e)| {
                entry(i, &e.file_name, e.uncompressed_size, e.compressed_size, minute(e.modified_time()), e.is_directory(), e.is_encrypted())
            })
            .collect(),
        Kind::Egg => EggArchive::open_path(path)
            .context("EGG를 열 수 없음")?
            .entries()
            .iter()
            .enumerate()
            .map(|(i, e)| {
                entry(i, &e.file_name, e.uncompressed_size, e.compressed_size(), minute(e.modified_time()), e.is_directory(), e.is_encrypted())
            })
            .collect(),
    })
}

fn create(out: &Path) -> io::Result<File> {
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    OpenOptions::new().write(true).create_new(true).open(out)
}

pub(crate) fn extract(
    path: &Path,
    kind: &Kind,
    dest: &Path,
    chosen: &[Entry],
    password: Option<&str>,
    progress: &mut Progress,
) -> Result<usize> {
    let mut files = Vec::new(); // (항목, 대상 경로)
    for e in chosen {
        let out = dest.join(safe_path(&e.name)?);
        if e.is_dir {
            fs::create_dir_all(&out)?;
        } else {
            anyhow::ensure!(!out.exists(), "만들 수 없음(이미 있음): {}", out.display());
            files.push((e, out));
        }
    }
    match kind {
        Kind::Alz => {
            let mut a = AlzArchive::open(path)?;
            for (done, (e, out)) in files.iter().enumerate() {
                progress(done, files.len(), &e.name);
                let mut file = create(out).with_context(|| format!("만들 수 없음: {}", out.display()))?;
                if let Err(err) = a.extract_to(e.id, &mut file, password) {
                    drop(file);
                    let _ = fs::remove_file(out); // 깨진 파일은 남기지 않는다
                    return Err(err).with_context(|| format!("풀기 실패: {}", e.name));
                }
            }
        }
        Kind::Egg => {
            // 솔리드 압축은 한 번에 훑어야 해서 라이브러리가 부르는 순서대로 받는다
            let mut a = EggArchive::open_path(path)?;
            let wanted: HashMap<u32, PathBuf> =
                files.iter().map(|(e, out)| (a.entries()[e.id].file_id, out.clone())).collect();
            let last: Rc<RefCell<Option<PathBuf>>> = Rc::default();
            let mut done = 0;
            let result = unegg::extract::extract_with(&mut a, password, |e| {
                let Some(out) = wanted.get(&e.file_id) else { return Ok(None) };
                progress(done, wanted.len(), &e.file_name);
                done += 1;
                let file = create(out).map_err(EggError::CantOpenDestFile)?;
                *last.borrow_mut() = Some(out.clone());
                Ok(Some(Box::new(file) as Box<dyn Write>))
            });
            if let Err(err) = result {
                if let Some(partial) = last.borrow().as_ref() {
                    let _ = fs::remove_file(partial);
                }
                return Err(err).context("풀기 실패");
            }
        }
    }
    Ok(files.len())
}
