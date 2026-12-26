# 맥에서 고치고 빌드하기

macOS 15.2 이상, Apple 칩 맥이 필요합니다. 쓰는 방법은 [처음 화면](../README.md)과 [README.txt](README.txt)에 있습니다.

## 준비

```bash
xcode-select --install
```

[rustup.rs](https://rustup.rs)에서 Rust 를 설치합니다.

## 빌드

```bash
git clone https://github.com/wonhp1/chart-overlay.git
cd chart-overlay
./mac/build.sh
open build/ChartOverlay.app
```

- `build/ChartOverlay.app`은 직접 쓸 앱, `build/ChartOverlay-mac.zip`은 나눠 줄 묶음입니다.
- 앱이 켜져 있으면 파일을 바꾸지 않습니다. 종료하고 다시 실행해 주세요.
- 다시 빌드하면 서명이 달라져 macOS 가 키체인 접근을 다시 물을 수 있습니다.

## 어디를 고치나요

| 파일 | 내용 |
| --- | --- |
| `mac/src/ui.rs` | 조작 창, 메뉴, 단축키 |
| `mac/src/capture.rs` | 화면공유 |
| `mac/src/overlay.rs`, `mac/src/draw.rs` | 차트 위의 투명 창과 그리기 |
| `mac/src/mod.rs` | 설정 저장, AI 프로그램 찾기와 설치 |
| `../src/`, `../resources/prompt.md` | 윈도우와 함께 쓰는 코드와 분석 기준 |

고친 뒤에는 `cargo test --release`로 확인합니다.
