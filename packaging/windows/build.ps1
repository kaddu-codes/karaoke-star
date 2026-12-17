# Builds the Windows zip and installer, from the repository's top folder:
#   pwsh packaging/windows/build.ps1
# On a GitHub Windows runner, or a PC with Rust (MSVC), Visual Studio's C++
# tools, CMake, LLVM and Inno Setup 6. Both land in dist/.
# SDL 3 is built in. FFmpeg comes from BtbN's LGPL builds and its DLLs
# travel next to the program.
$ErrorActionPreference = 'Stop'
# BtbN rebuilds daily and deletes old builds, so this takes the newest 9.1.
$build = 'ffmpeg-n9.1-latest-win64-lgpl-shared-9.1'

$work = Join-Path ([System.IO.Path]::GetTempPath()) "karaoke-star-build"
New-Item -ItemType Directory -Force $work | Out-Null
$zip = Join-Path $work "$build.zip"
Invoke-WebRequest -UseBasicParsing -OutFile $zip `
    -Uri "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/$build.zip"
Expand-Archive -Force $zip -DestinationPath $work
$ffmpeg = Join-Path $work $build

$env:FFMPEG_DIR = $ffmpeg
if (-not $env:LIBCLANG_PATH) { $env:LIBCLANG_PATH = 'C:\Program Files\LLVM\bin' }
# The C runtime goes inside the program, so a fresh Windows needs no
# Visual C++ redistributable. FFmpeg's DLLs don't use it.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release --locked --features bundled-sdl
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"$' |
    Select-Object -First 1).Matches[0].Groups[1].Value
$out = 'dist\Karaoke Star'
Remove-Item -Recurse -Force $out -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$out\licenses\fonts", "$out\licenses\ffmpeg", "$out\licenses\fluent-emoji" | Out-Null
Copy-Item target\release\karaoke-star.exe $out
foreach ($name in 'avcodec', 'avformat', 'avutil', 'swresample', 'swscale') {
    Copy-Item "$ffmpeg\bin\$name-*.dll" $out
}
Copy-Item packaging\icons\karaoke-star.ico $out
Copy-Item LICENSE, CREDITS.md, packaging\third-party-licenses.txt "$out\licenses"
Copy-Item assets\fonts\*-OFL.txt "$out\licenses\fonts"
Copy-Item assets\avatars\LICENSE "$out\licenses\fluent-emoji"
Copy-Item "$ffmpeg\LICENSE.txt" "$out\licenses\ffmpeg"

Compress-Archive -Force -Path $out -DestinationPath "dist\Karaoke_Star-$version-windows-x64.zip"

$iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
if (-not (Test-Path $iscc)) {
    choco install innosetup --no-progress -y
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
& $iscc "/DVersion=$version" packaging\windows\karaoke-star.iss
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
