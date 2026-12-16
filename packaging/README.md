# Packages

`.github/workflows/build.yml` builds them all on GitHub: open Actions, pick
Build and press Run workflow, or push a tag such as `v0.1.0` (it must match
the version in `Cargo.toml`) to also make a release with every file.
SPEC section 2, Packaging, says what each package contains.

Each Linux build is one script, run as root from the repository's top
folder inside that distribution's container. To build one on your PC:

```
podman run --rm -v "$PWD:/w:Z" -w /w fedora:45 packaging/fedora/build.sh
podman run --rm -v "$PWD:/w:Z" -w /w archlinux packaging/arch/build.sh
podman run --rm -v "$PWD:/w:Z" -w /w debian:trixie packaging/debian/build.sh
podman run --rm -v "$PWD:/w:Z" -w /w ubuntu:22.04 packaging/appimage/build.sh
```

The package lands in `dist/`. The container's build writes `target/`, so
run `cargo clean` before building on your PC again.

Windows: `pwsh packaging/windows/build.ps1` on a PC with Rust, Visual
Studio's C++ tools, CMake, LLVM and Inno Setup 6.

| File | What it is |
|---|---|
| `karaoke-star.desktop`, `icons/` | The menu entry and icon (rendered from `design/icon/`) |
| `install-linux.sh` | Lays out the installed files, for every Linux package |
| `apt-deps.sh` | What Debian and Ubuntu need to build SDL from source |
| `rustup.sh`, `version.sh` | Rust in a container; the version from `Cargo.toml` |
