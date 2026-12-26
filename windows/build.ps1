# 윈도우 PC 에서 빌드해 build\ChartOverlay-windows.zip 으로 묶는다.
# 준비할 것은 windows\README.md 에 있다. 실행: powershell -ExecutionPolicy Bypass -File windows\build.ps1
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { Write-Host 'Rust 가 없습니다. https://rustup.rs 에서 설치한 뒤 PowerShell 을 새로 열어 주세요.'; exit 1 }

# 다른 PC 에 Visual C++ 실행 파일이 없어도 켜지게 하고, 실행 파일에 계정 이름이 든 경로가 남지 않게 한다.
# 값 사이를 0x1f 로 나누어 폴더 이름에 빈칸이 있어도 된다.
$env:CARGO_ENCODED_RUSTFLAGS = @('-Ctarget-feature=+crt-static', "--remap-path-prefix=$((Get-Location).Path)=/src", "--remap-path-prefix=$env:USERPROFILE=/build", '-Clink-arg=/PDBALTPATH:chart-overlay.pdb') -join [char]0x1f
cargo build --release --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { Write-Host '빌드하지 못했습니다. 위에 나온 오류를 확인해 주세요.'; exit 1 }

$out = 'build\windows\ChartOverlay'
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item $out -ItemType Directory -Force | Out-Null
Copy-Item 'target\x86_64-pc-windows-msvc\release\chart-overlay.exe' "$out\ChartOverlay.exe"
Copy-Item 'windows\README.txt' "$out\README.txt"
Copy-Item 'LICENSE' "$out\LICENSE.txt"
Copy-Item 'THIRD-PARTY-LICENSES.txt' $out
Compress-Archive -Path $out -DestinationPath 'build\ChartOverlay-windows.zip' -Force
Write-Host "완료: $((Get-Location).Path)\$out\ChartOverlay.exe"
