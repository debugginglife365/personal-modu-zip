//! 분할 ZIP. `.z01 + .zip`(ZIP 표준 방식)은 중앙 디렉터리의 (디스크 번호, 위치)를 바꿔 읽고 쓴다.
//! `.zip.001`은 단순히 자른 것이라 이어 붙여 읽는다.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use anyhow::{bail, ensure, Context, Result};

const SPAN_MARK: [u8; 4] = [0x50, 0x4b, 0x07, 0x08];

fn u16le(b: &[u8], o: usize) -> u64 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap()) as u64
}
fn u32le(b: &[u8], o: usize) -> u64 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as u64
}
fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

struct Directory {
    /// 중앙 디렉터리가 시작하는 (디스크, 그 디스크 안 위치)
    disk: u64,
    offset: u64,
    size: u64,
    entries: u64,
}

/// 마지막 조각 끝부분에서 ZIP의 끝 기록(EOCD, ZIP64 포함)을 읽는다.
fn read_end(last: &mut (impl Read + Seek)) -> Result<Directory> {
    let len = last.seek(SeekFrom::End(0))?;
    let take = len.min(65_557 + 20 + 56 + 1024);
    last.seek(SeekFrom::Start(len - take))?;
    let mut tail = vec![0; take as usize];
    last.read_exact(&mut tail)?;
    let at = (0..=tail.len().saturating_sub(22))
        .rev()
        .find(|&i| tail.get(i..i + 4) == Some(b"PK\x05\x06"))
        .context("ZIP 끝 기록이 없습니다")?;
    let e = &tail[at..];
    let mut dir = Directory { disk: u16le(e, 6), entries: u16le(e, 10), size: u32le(e, 12), offset: u32le(e, 16) };
    if at >= 20 && &tail[at - 20..at - 16] == b"PK\x06\x07" {
        let z = (0..at - 20)
            .rev()
            .find(|&i| tail.get(i..i + 4) == Some(b"PK\x06\x06") && i + 56 <= at - 20)
            .context("ZIP64 끝 기록이 없습니다")?;
        let r = &tail[z..];
        dir = Directory { disk: u32le(r, 20), entries: u64le(r, 32), size: u64le(r, 40), offset: u64le(r, 48) };
    }
    Ok(dir)
}

/// 중앙 디렉터리 항목 하나의 위치 정보
struct Central {
    disk: u64,
    offset: u64,
    /// 로컬 헤더 위치를 뺀 나머지 (extra에서 ZIP64 블록 제거)
    head: Vec<u8>,
    name: Vec<u8>,
    extra: Vec<u8>,
    comment: Vec<u8>,
    size: u64,
    packed: u64,
}

fn parse_central(cd: &[u8], entries: u64) -> Result<Vec<Central>> {
    let mut out = Vec::new();
    let mut p = 0;
    for _ in 0..entries {
        ensure!(cd.len() >= p + 46 && &cd[p..p + 4] == b"PK\x01\x02", "중앙 디렉터리가 손상됐습니다");
        let h = &cd[p..p + 46];
        let (n, x, c) = (u16le(h, 28) as usize, u16le(h, 30) as usize, u16le(h, 32) as usize);
        ensure!(cd.len() >= p + 46 + n + x + c, "중앙 디렉터리가 잘렸습니다");
        let (mut packed, mut size, mut disk, mut offset) = (u32le(h, 20), u32le(h, 24), u16le(h, 34), u32le(h, 42));
        let mut extra = Vec::new();
        let mut rest = &cd[p + 46 + n..p + 46 + n + x];
        while rest.len() >= 4 {
            let (id, l) = (u16le(rest, 0), u16le(rest, 2) as usize);
            ensure!(rest.len() >= 4 + l, "extra 필드가 잘렸습니다");
            if id == 1 {
                let mut f = &rest[4..4 + l];
                for v in [&mut size, &mut packed, &mut offset] {
                    if *v == 0xFFFF_FFFF {
                        ensure!(f.len() >= 8, "ZIP64 필드가 잘렸습니다");
                        *v = u64le(f, 0);
                        f = &f[8..];
                    }
                }
                if disk == 0xFFFF {
                    ensure!(f.len() >= 4, "ZIP64 필드가 잘렸습니다");
                    disk = u32le(f, 0);
                }
            } else {
                extra.extend_from_slice(&rest[..4 + l]);
            }
            rest = &rest[4 + l..];
        }
        out.push(Central {
            disk,
            offset,
            head: h.to_vec(),
            name: cd[p + 46..p + 46 + n].to_vec(),
            extra,
            comment: cd[p + 46 + n + x..p + 46 + n + x + c].to_vec(),
            size,
            packed,
        });
        p += 46 + n + x + c;
    }
    Ok(out)
}

fn clamp32(v: u64) -> [u8; 4] {
    (v.min(0xFFFF_FFFF) as u32).to_le_bytes()
}

fn write_central(items: &[Central]) -> Vec<u8> {
    let mut out = Vec::new();
    for e in items {
        let mut z64 = Vec::new();
        for v in [e.size, e.packed, e.offset] {
            if v >= 0xFFFF_FFFF {
                z64.extend(v.to_le_bytes());
            }
        }
        let extra_len = e.extra.len() + if z64.is_empty() { 0 } else { 4 + z64.len() };
        let mut h = e.head.clone();
        h[20..24].copy_from_slice(&clamp32(e.packed));
        h[24..28].copy_from_slice(&clamp32(e.size));
        h[30..32].copy_from_slice(&(extra_len as u16).to_le_bytes());
        h[34..36].copy_from_slice(&(e.disk as u16).to_le_bytes());
        h[42..46].copy_from_slice(&clamp32(e.offset));
        out.extend(h);
        out.extend(&e.name);
        if !z64.is_empty() {
            out.extend(1u16.to_le_bytes());
            out.extend((z64.len() as u16).to_le_bytes());
            out.extend(z64);
        }
        out.extend(&e.extra);
        out.extend(&e.comment);
    }
    out
}

/// 끝 기록. `disk`는 이 기록이 놓이는 디스크, `cd_at`은 중앙 디렉터리의 (디스크, 위치),
/// `here`는 ZIP64 끝 기록이 놓이는 위치.
fn write_end(disk: u64, cd_at: (u64, u64), size: u64, entries: u64, on_disk: u64, here: u64) -> Vec<u8> {
    let mut out = Vec::new();
    if entries >= 0xFFFF || size >= 0xFFFF_FFFF || cd_at.1 >= 0xFFFF_FFFF {
        out.extend(b"PK\x06\x06");
        out.extend(44u64.to_le_bytes());
        out.extend([45u16.to_le_bytes(), 45u16.to_le_bytes()].concat());
        out.extend((disk as u32).to_le_bytes());
        out.extend((cd_at.0 as u32).to_le_bytes());
        for v in [on_disk, entries, size, cd_at.1] {
            out.extend(v.to_le_bytes());
        }
        out.extend(b"PK\x06\x07");
        out.extend((disk as u32).to_le_bytes());
        out.extend(here.to_le_bytes());
        out.extend((disk as u32 + 1).to_le_bytes());
    }
    out.extend(b"PK\x05\x06");
    for v in [disk, cd_at.0, on_disk.min(0xFFFF), entries.min(0xFFFF)] {
        out.extend((v as u16).to_le_bytes());
    }
    out.extend(clamp32(size));
    out.extend(clamp32(cd_at.1));
    out.extend(0u16.to_le_bytes());
    out
}

/// 여러 조각 파일과 메모리의 꼬리를 하나의 파일처럼 읽는다.
pub struct Joined {
    parts: Vec<(File, u64, u64)>,
    tail: Vec<u8>,
    tail_at: u64,
    pos: u64,
}

impl Joined {
    fn new(paths: &[PathBuf], limit: Option<u64>, tail: Vec<u8>) -> Result<Self> {
        let mut parts = Vec::new();
        let mut at = 0;
        for p in paths {
            let f = File::open(p).with_context(|| format!("분할 파일을 열 수 없음: {}", p.display()))?;
            let mut len = f.metadata()?.len();
            if let Some(limit) = limit {
                len = len.min(limit.saturating_sub(at));
            }
            parts.push((f, at, len));
            at += len;
        }
        Ok(Self { parts, tail, tail_at: at, pos: 0 })
    }
}

impl Read for Joined {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.tail_at {
            let from = ((self.pos - self.tail_at) as usize).min(self.tail.len());
            let n = buf.len().min(self.tail.len() - from);
            buf[..n].copy_from_slice(&self.tail[from..from + n]);
            self.pos += n as u64;
            return Ok(n);
        }
        let pos = self.pos;
        let Some((f, start, len)) = self.parts.iter_mut().find(|p| pos < p.1 + p.2) else { return Ok(0) };
        f.seek(SeekFrom::Start(pos - *start))?;
        let max = buf.len().min((*start + *len - pos) as usize);
        let n = f.read(&mut buf[..max])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Joined {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let end = self.tail_at + self.tail.len() as u64;
        let next = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => end.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = next.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.pos)
    }
}

/// `name.z01`, `name.z02` … 마지막은 `name.zip`
fn z_volume(zip: &Path, n: u64) -> PathBuf {
    zip.with_extension(format!("z{n:02}"))
}

/// 고른 파일이 분할 ZIP이면 이어 붙인 읽기 장치를 돌려준다. 보통 ZIP이면 None.
pub fn open_split(path: &Path) -> Result<Option<Joined>> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    if name.ends_with(".zip.001") {
        let base = path.with_extension("");
        let parts: Vec<PathBuf> = (1..)
            .map(|n| PathBuf::from(format!("{}.{n:03}", base.display())))
            .take_while(|p| p.exists())
            .collect();
        return Ok(Some(Joined::new(&parts, None, Vec::new())?));
    }
    let zip = path.with_extension("zip");
    let z01 = z_volume(&zip, 1);
    if !z01.exists() {
        return Ok(None);
    }
    let mut last = File::open(&zip).context("분할 압축의 마지막 파일(.zip)이 없습니다")?;
    let dir = read_end(&mut last)?;
    let mut head = [0; 4];
    File::open(&z01)?.read_exact(&mut head)?;
    if head != SPAN_MARK {
        return Ok(None); // 이름만 같은 다른 파일
    }
    // 마지막 조각의 디스크 번호 = 앞 조각 수
    let len = last.seek(SeekFrom::End(0))?;
    let take = len.min(66_000);
    last.seek(SeekFrom::Start(len - take))?;
    let mut tail = vec![0; take as usize];
    last.read_exact(&mut tail)?;
    let at = (0..=tail.len() - 22).rev().find(|&i| &tail[i..i + 4] == b"PK\x05\x06").context("끝 기록 없음")?;
    let mut disks = u16le(&tail, at + 4);
    if disks == 0xFFFF {
        disks = (1..).take_while(|&n| z_volume(&zip, n).exists()).count() as u64;
    }
    let mut parts: Vec<PathBuf> = (1..=disks).map(|n| z_volume(&zip, n)).collect();
    parts.push(zip.clone());
    if let Some(missing) = parts.iter().find(|p| !p.exists()) {
        bail!("분할 파일이 없습니다: {}", missing.file_name().unwrap_or_default().to_string_lossy());
    }
    let lens: Vec<u64> = parts.iter().map(|p| Ok(fs::metadata(p)?.len())).collect::<Result<_>>()?;
    let base = |disk: u64| -> u64 { lens[..(disk as usize).min(lens.len())].iter().sum() };
    let cd_abs = base(dir.disk) + dir.offset;
    let mut whole = Joined::new(&parts, None, Vec::new())?;
    whole.seek(SeekFrom::Start(cd_abs))?;
    let mut cd = vec![0; dir.size as usize];
    whole.read_exact(&mut cd)?;
    let mut items = parse_central(&cd, dir.entries)?;
    for e in &mut items {
        e.offset += base(e.disk);
        e.disk = 0;
    }
    let mut new_tail = write_central(&items);
    let size = new_tail.len() as u64;
    new_tail.extend(write_end(0, (0, cd_abs), size, dir.entries, dir.entries, cd_abs + size));
    Ok(Some(Joined::new(&parts, Some(cd_abs), new_tail)?))
}

/// 만들어 둔 ZIP(`source`)을 `volume` 바이트 이하의 `.z01 … .zip`으로 나눠 `zip`에 쓴다.
/// 로컬 헤더는 조각 경계에 걸치지 않게 한다. 만든 파일 목록을 돌려준다.
pub fn split_zip(source: &Path, zip: &Path, volume: u64) -> Result<Vec<PathBuf>> {
    ensure!(volume >= 64 * 1024, "분할 크기는 64KB 이상이어야 합니다");
    let mut src = File::open(source)?;
    let dir = read_end(&mut src)?;
    src.seek(SeekFrom::Start(dir.offset))?;
    let mut cd = vec![0; dir.size as usize];
    src.read_exact(&mut cd)?;
    let mut items = parse_central(&cd, dir.entries)?;

    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&i| items[i].offset);
    let mut headers = Vec::new(); // (원본 시작, 끝)
    for &i in &order {
        let mut h = [0; 30];
        src.seek(SeekFrom::Start(items[i].offset))?;
        src.read_exact(&mut h)?;
        headers.push((items[i].offset, items[i].offset + 30 + u16le(&h, 26) + u16le(&h, 28)));
    }

    // 원본 위치로 조각 경계를 정한다. 첫 조각은 분할 표시 4바이트만큼 적게 담는다.
    let mut cuts = vec![0u64];
    let mut start = 0;
    let mut room = volume - 4;
    while dir.offset - start > room {
        let mut end = start + room;
        if let Some(&(h, _)) = headers.iter().find(|&&(h, e)| h < end && end < e) {
            end = h;
        }
        ensure!(end > start, "분할 크기가 너무 작습니다");
        cuts.push(end);
        start = end;
        room = volume;
    }
    // 중앙 디렉터리가 남은 칸에 안 들어가면 새 조각에 둔다
    let tail_need = cd.len() as u64 + 2048;
    let used = dir.offset - start + if cuts.len() == 1 { 4 } else { 0 };
    if used + tail_need > volume && dir.offset > start {
        cuts.push(dir.offset);
    }
    let last_disk = cuts.len() as u64 - 1;
    let paths: Vec<PathBuf> = (0..cuts.len() as u64)
        .map(|d| if d == last_disk { zip.to_path_buf() } else { z_volume(zip, d + 1) })
        .collect();

    let place = |offset: u64| -> (u64, u64) {
        let disk = cuts.iter().rposition(|&c| c <= offset).unwrap_or(0);
        (disk as u64, offset - cuts[disk] + if disk == 0 { 4 } else { 0 })
    };
    for e in &mut items {
        (e.disk, e.offset) = place(e.offset);
    }
    let cd_at = place(dir.offset);
    let on_last = items.iter().filter(|e| e.disk == last_disk).count() as u64;

    let mut made = Vec::new();
    let result = (|| -> Result<()> {
        src.seek(SeekFrom::Start(0))?;
        for (d, path) in paths.iter().enumerate() {
            let mut out = File::create_new(path).with_context(|| format!("만들 수 없음: {}", path.display()))?;
            made.push(path.clone());
            if d == 0 {
                out.write_all(&SPAN_MARK)?;
            }
            let end = cuts.get(d + 1).copied().unwrap_or(dir.offset);
            io::copy(&mut (&mut src).take(end - cuts[d]), &mut out)?;
            if d as u64 == last_disk {
                let bytes = write_central(&items);
                let size = bytes.len() as u64;
                out.write_all(&bytes)?;
                out.write_all(&write_end(last_disk, cd_at, size, dir.entries, on_last, cd_at.1 + size))?;
            }
        }
        Ok(())
    })();
    if let Err(e) = result {
        made.iter().for_each(|p| drop(fs::remove_file(p)));
        return Err(e);
    }
    Ok(paths)
}
