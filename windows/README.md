# 윈도우에서 고치고 빌드하기

윈도우 10 (2004) 이상이나 윈도우 11 PC 에서 바로 고치고 빌드할 수 있습니다. 맥은 필요하지 않습니다. 쓰는 방법은 [처음 화면](../README.md)과 [README.txt](README.txt)에 있습니다.

## 준비 (처음 한 번)

1. **Visual Studio Build Tools:** [내려받기](https://visualstudio.microsoft.com/ko/visual-cpp-build-tools/)에서 설치하면서 **C++를 사용한 데스크톱 개발**을 고릅니다. Windows SDK 가 함께 설치됩니다.
2. **Rust:** [rustup.rs](https://rustup.rs)에서 설치합니다. 묻는 것은 기본값으로 두면 됩니다.
3. **Git:** [git-scm.com](https://git-scm.com/downloads/win)에서 설치합니다. 처음 화면의 **Code > Download ZIP** 으로 받으면 없어도 됩니다.

설치한 뒤에는 PowerShell 을 새로 엽니다. ARM 윈도우(패러렐즈 포함)에서는 이 명령도 한 번 실행합니다.

```powershell
rustup target add x86_64-pc-windows-msvc
```

## 빌드

```powershell
git clone https://github.com/wonhp1/chart-overlay.git
cd chart-overlay
powershell -ExecutionPolicy Bypass -File windows\build.ps1
.\build\windows\ChartOverlay\ChartOverlay.exe
```

- `-ExecutionPolicy Bypass`는 이 명령 한 번에만 쓰이고 PC 설정을 바꾸지 않습니다.
- `build\ChartOverlay-windows.zip`은 나눠 줄 묶음입니다.
- 앱이 켜져 있으면 파일을 바꿀 수 없습니다. 알림 영역의 아이콘에서 종료하고 다시 빌드해 주세요.
- 맥의 공유 폴더가 아니라 `C:` 드라이브에 받아야 오류가 적습니다.

## 어디를 고치나요

| 파일 | 내용 |
| --- | --- |
| `windows/src/ui.rs` | 조작 창, 메뉴, 단축키, 알림 영역 |
| `windows/src/capture.rs` | 화면 받기 |
| `windows/src/overlay.rs`, `windows/src/draw.rs` | 차트 위의 투명 창과 그리기 |
| `windows/src/mod.rs` | 설정 저장, AI 프로그램 찾기와 설치 |
| `windows/src/check.rs` | 점검하고 결과 저장 |
| `windows/app.ico`, `windows/app.manifest` | 아이콘과 실행 정보 |
| `../src/`, `../resources/prompt.md` | 맥과 함께 쓰는 코드와 분석 기준 |

고친 뒤에는 `cargo test --release`로 확인합니다. 맥에서 윈도우용을 만들 때는 `windows/build-on-mac.sh`를 씁니다.
