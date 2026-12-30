#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::time::Instant;

use encoding_rs::Encoding;
use engine::{Archive, Format, Options};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_updater::UpdaterExt;
use unicode_normalization::UnicodeNormalization;

type Res<T> = Result<T, String>;

const ENCODINGS: [&str; 5] = ["utf-8", "euc-kr", "shift_jis", "gbk", "big5"];

fn msg(e: anyhow::Error) -> String {
    let text = format!("{e:#}");
    if text.contains("암호가 필요") {
        "암호가 필요합니다".into()
    } else if text.to_lowercase().contains("password") || text.contains("암호가 맞지") {
        "암호가 맞지 않습니다".into()
    } else {
        text
    }
}

fn open(path: &str, encoding: Option<&str>, password: Option<&str>) -> Res<Archive> {
    let forced = encoding.and_then(|l| Encoding::for_label(l.as_bytes()));
    Archive::open_with(Path::new(path), forced, password).map_err(msg)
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
    kind: String,
    previews: Vec<Preview>,
}

#[tauri::command(async)]
fn open_zip(path: String, encoding: Option<String>, password: Option<String>) -> Res<Opened> {
    let a = open(&path, encoding.as_deref(), password.as_deref())?;
    // 인코딩마다 결과가 달라지는 첫 이름을 미리보기로 보여 준다
    let encodings: &[&str] = if a.kind == "ZIP" { &ENCODINGS } else { &[] };
    let all: Vec<Archive> = encodings.iter().map(|e| open(&path, Some(e), None)).collect::<Res<_>>()?;
    let pick = (0..a.entries.len())
        .find(|&i| all.iter().any(|x| x.entries[i].name != a.entries[i].name))
        .unwrap_or(0);
    let previews = encodings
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
        kind: a.kind.clone(),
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
    let mut a = open(&path, encoding.as_deref(), password.as_deref())?;
    let dir = match dest {
        Some(d) => PathBuf::from(d),
        None => {
            let p = Path::new(&path);
            let parent = p.parent().ok_or("폴더를 알 수 없습니다")?;
            let stem = archive_stem(p);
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

/// "자료.tar.gz", "자료.zip.001", "자료.part1.rar" → "자료"
fn archive_stem(path: &Path) -> String {
    let mut name: String = path.file_name().unwrap_or_default().to_string_lossy().nfc().collect();
    for _ in 0..2 {
        let Some((head, ext)) = name.rsplit_once('.') else { break };
        let known = ["zip", "7z", "rar", "tar", "gz", "tgz", "xz", "bz2", "001", "z01", "alz", "egg", "part1", "vol1"];
        if head.is_empty() || !known.contains(&ext.to_lowercase().as_str()) {
            break;
        }
        name = head.to_string();
    }
    name
}

/// 압축 파일 옆에 풀 때의 폴더. "여기에 풀기"는 그 폴더, "새 폴더에 풀기"는 겹치지 않는 새 폴더.
#[tauri::command]
fn target_dir(path: String, new_folder: bool) -> Res<String> {
    let p = Path::new(&path);
    let parent = p.parent().ok_or("폴더를 알 수 없습니다")?;
    let dir = if new_folder { engine::unique_path(&parent.join(archive_stem(p))) } else { parent.to_path_buf() };
    Ok(dir.display().to_string())
}

#[tauri::command(async)]
fn compress(
    app: AppHandle,
    sources: Vec<String>,
    out: String,
    format: String,
    level: i64,
    password: Option<String>,
    split_mb: Option<u64>,
) -> Res<String> {
    let format = match format.as_str() {
        "zip" => Format::Zip,
        "7z" => Format::SevenZ,
        "tar.gz" => Format::TarGz,
        _ => return Err("모르는 형식입니다".into()),
    };
    let sources: Vec<PathBuf> = sources.into_iter().map(PathBuf::from).collect();
    let split = split_mb.map(|m| m.saturating_mul(1024 * 1024));
    let options = Options { format, level, password: password.as_deref(), split };
    let made = engine::compress(&sources, Path::new(&out), &options, &mut reporter(app)).map_err(msg)?;
    Ok(made.display().to_string())
}

#[tauri::command(async)]
fn default_output(sources: Vec<String>, format: String) -> Res<String> {
    let first = PathBuf::from(sources.first().ok_or("파일이 없습니다")?);
    let parent = first.parent().ok_or("폴더를 알 수 없습니다")?;
    let base = if sources.len() > 1 {
        parent.file_name()
    } else if first.is_dir() {
        first.file_name()
    } else {
        first.file_stem()
    };
    let base = base.map_or_else(|| "압축".into(), |s| s.to_string_lossy().into_owned());
    let base: String = base.nfc().collect(); // 맥에서 온 분해형 이름은 합친다
    let format = if ["7z", "tar.gz"].contains(&format.as_str()) { format } else { "zip".into() };
    Ok(engine::unique_path(&parent.join(format!("{base}.{format}"))).display().to_string())
}

#[tauri::command(async)]
fn pick_zip(app: AppHandle, window: tauri::Window) -> Option<String> {
    app.dialog().file().set_parent(&window).add_filter("압축 파일", &["zip", "7z", "rar", "alz", "egg", "tar", "gz", "tgz", "xz", "bz2", "001", "z01", "cab", "iso"]).blocking_pick_file().map(|p| p.to_string())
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

/// 탐색기에서 넘어온 요청: (동작, 경로)
#[derive(Default)]
struct Launches(Mutex<Vec<(String, String)>>);

fn parse_launch(args: &[String]) -> Vec<(String, String)> {
    let action = match args.get(1).map(String::as_str) {
        Some(a @ ("--smart" | "--here" | "--folder" | "--compress" | "--pack")) => Some(a[2..].to_string()),
        _ => None,
    };
    let skip = if action.is_some() { 2 } else { 1 };
    args.iter()
        .skip(skip)
        .filter(|p| Path::new(p).exists())
        .map(|p| (action.clone().unwrap_or_else(|| "open".into()), p.clone()))
        .collect()
}

#[tauri::command]
fn take_launches(state: State<'_, Launches>) -> Vec<(String, String)> {
    state.0.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default()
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

/// 오류와 그 원인을 한 줄로 만든다("error sending request"만으로는 원인을 알 수 없다).
fn chain(e: &dyn std::error::Error) -> String {
    let mut s = e.to_string();
    let mut cur = e.source();
    while let Some(c) = cur {
        let t = c.to_string();
        if !s.contains(&t) {
            s = format!("{s} ← {t}");
        }
        cur = c.source();
    }
    s
}

async fn find_update(app: &AppHandle) -> Res<Option<tauri_plugin_updater::Update>> {
    // 회사망의 프록시(PAC·자동 감지)는 Windows에게 물어서 따른다. 없으면 시스템 설정을 그대로 쓴다.
    let plan = tauri::async_runtime::spawn_blocking(|| engine::netproxy::proxy_for_url(RELEASES)).await.unwrap_or_default();
    let fail = |e: tauri_plugin_updater::Error| {
        if cfg!(target_os = "linux") {
            format!("새 버전을 확인할 수 없습니다: {}", chain(&e))
        } else {
            format!("새 버전을 확인할 수 없습니다: {}\n({})", chain(&e), plan.note)
        }
    };
    let mut builder = app.updater_builder().timeout(std::time::Duration::from_secs(20));
    #[cfg(target_os = "linux")]
    {
        let endpoint = "https://github.com/debugginglife365/personal-modu-zip/releases/download/linux-update/latest-linux.json".parse::<tauri::Url>().map_err(|e| e.to_string())?;
        builder = builder.endpoints(vec![endpoint]).map_err(fail)?;
    }
    if let Some(px) = plan.proxy.as_deref().and_then(|p| p.parse::<tauri::Url>().ok()) {
        builder = builder.proxy(px);
    }
    builder.build().map_err(fail)?.check().await.map_err(fail)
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
        .map_err(|e| format!("업데이트하지 못했습니다: {}", chain(&e)))?;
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
    let first = parse_launch(&std::env::args().collect::<Vec<_>>());
    tauri::Builder::default()
        // 여러 파일을 고르면 탐색기가 파일마다 실행하므로 한 창에 모은다
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if let Ok(mut queue) = app.state::<Launches>().0.lock() {
                queue.extend(parse_launch(&args));
            }
            let _ = app.emit("launch", ());
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .manage(Launches(Mutex::new(first)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            open_zip, extract, compress, default_output, pick_zip, pick_folder, pick_sources, take_launches, target_dir, open_folder,
            update_check, update_install, open_releases, app_version
        ])
        .run(tauri::generate_context!())
        .expect("실행 실패");
}
