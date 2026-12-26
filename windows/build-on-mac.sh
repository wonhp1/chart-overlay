#!/bin/zsh
# 맥에서 윈도우용 실행 파일을 만들어 build/ChartOverlay-windows.zip 으로 묶는다. 윈도우 PC 에서는 build.ps1 을 쓴다.
# 준비: brew install mingw-w64 && rustup target add x86_64-pc-windows-gnu
set -e
cd "${0:A:h}/.."
# 실행 파일에 이 컴퓨터의 계정 이름이 든 경로가 남지 않게 한다
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
# 링크 정보에 빌드 폴더 경로가 남아 이름이 없는 곳에서 빌드한다
export CARGO_TARGET_DIR=/private/tmp/chart-overlay-build
cargo build --release --target x86_64-pc-windows-gnu
D=build/windows/ChartOverlay
rm -rf $D; mkdir -p $D
cp $CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release/chart-overlay.exe $D/ChartOverlay.exe
# 메모장에서 바로 읽히게 바꾼다
for f in windows/README.txt LICENSE THIRD-PARTY-LICENSES.txt; do
  python3 -c "import sys;t=open(sys.argv[1],encoding='utf-8').read();open(sys.argv[2],'w',encoding='utf-8-sig',newline='\r\n').write(t)" $f $D/${${f:t}%.txt}.txt
done
rm -f build/ChartOverlay-windows.zip; (cd build/windows && zip -q -X -r ../ChartOverlay-windows.zip ChartOverlay)
echo "완료: $PWD/build/ChartOverlay-windows.zip"
