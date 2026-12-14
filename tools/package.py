"""Build and package a native Open5250 release with Python 3.11+."""
import hashlib
import os
from pathlib import Path
import subprocess
import tomllib
import zipfile


def main():
    root = Path(__file__).resolve().parents[1]
    os.chdir(root)
    with open("Cargo.toml", "rb") as file:
        version = tomllib.load(file)["workspace"]["package"]["version"]
    if os.getenv("GITHUB_REF_TYPE") == "tag" and os.getenv("GITHUB_REF_NAME") != f"v{version}":
        raise SystemExit("Tag does not match Cargo.toml")
    notices = Path("THIRD-PARTY.txt")
    if not notices.exists() or "winit " not in notices.read_text(encoding="utf-8"):
        raise SystemExit("Generate THIRD-PARTY.txt with cargo-about before packaging")
    paths = [root, Path(os.getenv("CARGO_HOME", Path.home() / ".cargo")).resolve(), Path.home()]
    env = os.environ.copy()
    # Do not include local checkout and registry paths in Rust diagnostic strings.
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(
        f"--remap-path-prefix={path}=/{alias}"
        for path, alias in zip(reversed(paths), ["home", "cargo", "open5250"])
    )
    subprocess.run(["cargo", "build", "--release", "--locked", "-p", "open5250",
                    "--target-dir", "target"], env=env, check=True)
    binary = Path("target/release") / ("open5250.exe" if os.name == "nt" else "open5250")
    reported = subprocess.check_output([str(binary), "--version"], text=True).strip()
    if reported != f"open5250 {version}":
        raise SystemExit(f"Unexpected version {reported}")
    data = binary.read_bytes()
    if any(os.fsencode(path) in data for path in paths):
        raise SystemExit("Found local path in executable")
    target = subprocess.check_output(["rustc", "-vV"], text=True).split("host: ")[1].splitlines()[0]
    name = f"open5250-{version}-{target}"
    out = Path("dist")
    out.mkdir(exist_ok=True)
    archive = out / f"{name}.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as package:
        for path in [binary, notices, Path("LICENSE"), Path("README.md"), Path("SECURITY.md"),
                     Path("crates/afterglow/LICENSE-APACHE"),
                     Path("crates/client/assets/fonts/OFL-IBM-Plex.txt")]:
            package.write(path, f"{name}/{path.name}")
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    archive.with_suffix(".zip.sha256").write_text(f"{digest}  {archive.name}\n", encoding="ascii")
    print(archive)


if __name__ == "__main__":
    main()
