#!/usr/bin/env python3
"""Windows 빌드에 들어가는 Rust 라이브러리의 라이선스 전문을 THIRD_PARTY_LICENSES.txt 로 모은다."""
import json, pathlib, subprocess, os, sys

root = pathlib.Path(__file__).resolve().parent.parent
cargo = os.path.expanduser("~/.cargo/bin/cargo")
target = sys.argv[1] if len(sys.argv) > 1 else "x86_64-pc-windows-msvc"
meta = json.loads(subprocess.check_output(
    [cargo, "metadata", "--format-version", "1", "--filter-platform", target], cwd=root))
used = {n["id"] for n in meta["resolve"]["nodes"]}
out = ["모두의 ZIP - 제3자 라이브러리 라이선스\n"]
for p in sorted(meta["packages"], key=lambda p: (p["name"], p["version"])):
    if p["id"] not in used or p["source"] is None:
        continue
    out.append(f"\n{'=' * 70}\n{p['name']} {p['version']} - {p['license'] or p['license_file']}\n{p.get('repository') or ''}\n")
    for f in sorted(pathlib.Path(p["manifest_path"]).parent.iterdir()):
        if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")):
            out.append(f"\n--- {f.name} ---\n" + f.read_text(errors="replace"))
(root / "THIRD_PARTY_LICENSES.txt").write_text("".join(out))
