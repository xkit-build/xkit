# A release of the xkit just built, laid out like github.com/xkit-build/xkit/releases below <directory>, for the
# install scripts and `xkit self update` against this machine: latest/download/ with the archive of this system,
# SHA256SUMS and manifest.json.
#   python3 releases-here.py <binary> <target> <directory>
import hashlib
import json
import pathlib
import subprocess
import sys
import tarfile
import zipfile

binary, target, directory = pathlib.Path(sys.argv[1]), sys.argv[2], pathlib.Path(sys.argv[3])
version = subprocess.run([str(binary), "--version"], capture_output=True, text=True, check=True).stdout.split()[1]
out = directory / "latest" / "download"
out.mkdir(parents=True, exist_ok=True)
name = f"xkit-{target}"

if "windows" in target:
    archive = out / f"{name}.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as zip_file:
        zip_file.write(binary, f"{name}/xkit.exe")
else:
    archive = out / f"{name}.tar.gz"
    with tarfile.open(archive, "w:gz") as tar, open(binary, "rb") as content:
        info = tar.gettarinfo(str(binary), arcname=f"{name}/xkit")
        info.mode = 0o755
        tar.addfile(info, content)

digest = hashlib.sha256(archive.read_bytes()).hexdigest()
(out / "SHA256SUMS").write_text(f"{digest}  {archive.name}\n")
manifest = {
    "schema": 1,
    "version": version,
    "date": "",
    "changes": [],
    "targets": {target: {"archive": archive.name, "sha256": digest, "size": archive.stat().st_size}},
}
(out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
