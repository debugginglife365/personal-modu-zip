#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::time::Instant;

use encoding_rs::Encoding;
use engine::Archive;
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_updater::UpdaterExt;
use unicode_normalization::UnicodeNormalization;

type Res<T> = Result<T, String>;

const ENCODINGS: [&str; 5] = ["utf-8", "euc-kr", "shift_jis", "gbk", "big5"];

fn msg(e: anyhow::Error) -> String {
    let text = format!("{e:#}");
    if text.to_lowercase().contains("password") {
        "암호가 맞지 않습니다".into()
    } else {
        text
    }
}

fn open(path: &str, encoding: Option<&str>) -> Res<Archive> {
    let forced = encoding.and_then(|l| Encoding::for_label(l.as_bytes()));
    Archive::open(Path::new(path), forced).map_err(msg)
}

#[derive(Serialize)]
struct Item {
    name: String,
    size: u64,
    packed: u64,
    modified: String,
    dir: bool,
    locked: bool,
}

#[derive(Serialize)]
struct Preview {
    encoding: &'static str,
    sample: String,
}

#[derive(Serialize)]
struct Opened {
    encoding: String,
    items: Vec<Item>,
    hidden: usize,
    previews: Vec<Preview>,
}

#[tauri::command(async)]
fn open_zip(path: String, encoding: Option<String>) -> Res<Opened> {
    let a = open(&path, encoding.as_deref())?;
    // 인코딩마다 결과가 달라지는 첫 이름을 미리보기로 보여 준다
    let all: Vec<Archive> = ENCODINGS.iter().map(|e| open(&path, Some(e))).collect::<Res<_>>()?;
    let pick = (0..a.entries.len())
        .find(|&i| all.iter().any(|x| x.entries[i].name != a.entries[i].name))
        .unwrap_or(0);
    let previews = ENCODINGS
        .iter()
        .zip(&all)
        .map(|(&encoding, x)| Preview {
            encoding,
            sample: x.entries.get(pick).map_or_else(String::new, |e| {
                e.name.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()
            }),
        })
        .collect();
    Ok(Opened {
        encoding: a.encoding.name().to_lowercase(),
        items: a
            .entries
            .iter()
            .map(|e| Item {
                name: e.name.clone(),
                size: e.size,
                packed: e.packed,
                modified: e.modified.clone(),
                dir: e.is_dir,
                locked: e.encrypted,
            })
            .collect(),
        previews,
        hidden: a.hidden,
    })
}

#[derive(Serialize, Clone)]
struct Step {
    done: usize,
    total: usize,
    name: String,
}

fn reporter(app: AppHandle) -> impl FnMut(usize, usize, &str) {
    let mut last: Option<Instant> = None;
    move |done, total, name| {
        if last.map_or(true, |t| t.elapsed().as_millis() > 80) {
            last = Some(Instant::now());
            let _ = app.emit("progress", Step { done, total, name: name.to_string() });
        }
    }
}

#[derive(Serialize)]
struct Extracted {
    count: usize,
    dir: String,
}

/// `dest`가 없으면 알아서 풀기: 압축 파일 옆에, 필요하면 새 폴더를 만들어 푼다.
#[tauri::command(async)]
fn extract(
    app: AppHandle,
    path: String,
    encoding: Option<String>,
    password: Option<String>,
    indices: Option<Vec<usize>>,
    dest: Option<String>,
) -> Res<Extracted> {
    let mut a = open(&path, encoding.as_deref())?;
    let dir = match dest {
        Some(d) => PathBuf::from(d),
        None => {
            let p = Path::new(&path);
            let parent = p.parent().ok_or("폴더를 알 수 없습니다")?;
            let stem = p.file_stem().ok_or("파일 이름을 알 수 없습니다")?.to_string_lossy();
            a.smart_target(parent, &stem).map_err(msg)?
        }
    };
    let indices = indices.unwrap_or_else(|| (0..a.entries.len()).collect());
    let existed = dir.exists();
    let result = a.extract(&dir, &indices, password.as_deref().map(str::as_bytes), &mut reporter(app));
    if result.is_err() && !existed {
        let _ = std::fs::remove_dir(&dir); // 아무것도 못 풀었으면 만든 빈 폴더를 치운다
    }
    Ok(Extracted { count: result.map_err(msg)?, dir: dir.display().to_string() })
}

#[tauri::command(async)]
fn compress(app: AppHandle, sources: Vec<String>, out: String, level: i64, password: Option<String>) -> Res<String> {
    let sources: Vec<PathBuf> = sources.into_iter().map(PathBuf::from).collect();
    let made = engine::compress(&sources, Path::new(&out), level, password.as_deref(), &mut reporter(app)).map_err(msg)?;
    Ok(made.display().to_string())
}

#[tauri::command(async)]
fn default_output(sources: Vec<String>) -> Res<String> {
    let first = PathBuf::from(sources.first().ok_or("파일이 없습니다")?);
    let parent = first.parent().ok_or("폴더를 알 수 없습니다")?;
    let base = if sources.len() == 1 {
        first.file_stem()
    } else {
        parent.file_name()
    };
    let base = base.map_or_else(|| "압축".into(), |s| s.to_string_lossy().into_owned());
    let base: String = base.nfc().collect(); // 맥에서 온 분해형 이름은 합친다
    Ok(engine::unique_path(&parent.join(format!("{base}.zip"))).display().to_string())
}

#[tauri::command(async)]
fn pick_zip(app: AppHandle, window: tauri::Window) -> Option<String> {
    app.dialog().file().set_parent(&window).add_filter("ZIP 압축 파일", &["zip"]).blocking_pick_file().map(|p| p.to_string())
}

#[tauri::command(async)]
fn pick_folder(app: AppHandle, window: tauri::Window) -> Option<String> {
    app.dialog().file().set_parent(&window).blocking_pick_folder().map(|p| p.to_string())
}

#[tauri::command(async)]
fn pick_sources(app: AppHandle, window: tauri::Window, folder: bool) -> Vec<String> {
    let dialog = app.dialog().file().set_parent(&window);
    let picked = if folder { dialog.blocking_pick_folders() } else { dialog.blocking_pick_files() };
    picked.unwrap_or_default().into_iter().map(|p| p.to_string()).collect()
}

#[tauri::command]
fn launch_path() -> Option<String> {
    std::env::args().nth(1).filter(|p| Path::new(p).is_file())
}

/// 폴더만 연다. 파일 경로는 실행될 수 있어 거부한다.
#[tauri::command]
fn open_folder(path: String) -> Res<()> {
    if !Path::new(&path).is_dir() {
        return Err("폴더가 아닙니다".into());
    }
    opener::open(path).map_err(|e| e.to_string())
}

const RELEASES: &str = "https://github.com/debugginglife365/personal-modu-zip/releases";

#[derive(Serialize)]
struct Update {
    current: String,
    /// 새 버전이 없으면 None
    version: Option<String>,
    notes: String,
}

async fn find_update(app: &AppHandle) -> Res<Option<tauri_plugin_updater::Update>> {
    let fail = |e: tauri_plugin_updater::Error| format!("새 버전을 확인할 수 없습니다: {e}");
    let updater = app.updater_builder().timeout(std::time::Duration::from_secs(20)).build().map_err(fail)?;
    updater.check().await.map_err(fail)
}

#[tauri::command]
async fn update_check(app: AppHandle) -> Res<Update> {
    let found = find_update(&app).await?;
    Ok(Update {
        current: app.package_info().version.to_string(),
        version: found.as_ref().map(|u| u.version.clone()),
        notes: found.and_then(|u| u.body).unwrap_or_default(),
    })
}

/// 사용자가 "지금 업데이트"를 눌렀을 때만 부른다. 서명은 플러그인이 공개키로 확인한다.
#[tauri::command]
async fn update_install(app: AppHandle) -> Res<()> {
    let update = find_update(&app).await?.ok_or("새 버전이 없습니다")?;
    let (mut got, progress) = (0usize, app.clone());
    update
        .download_and_install(
            move |chunk, total| {
                got += chunk;
                let total = total.unwrap_or(0) as usize;
                let _ = progress.emit("progress", Step { done: got, total: total.max(got), name: "내려받는 중".into() });
            },
            || {},
        )
        .await
        .map_err(|e| format!("업데이트하지 못했습니다: {e}"))?;
    app.restart()
}

#[tauri::command]
fn app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
fn open_releases() -> Res<()> {
    opener::open(RELEASES).map_err(|e| e.to_string())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            open_zip, extract, compress, default_output, pick_zip, pick_folder, pick_sources, launch_path, open_folder,
            update_check, update_install, open_releases, app_version
        ])
        .run(tauri::generate_context!())
        .expect("실행 실패");
}
