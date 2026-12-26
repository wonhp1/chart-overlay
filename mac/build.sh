#!/bin/zsh
# 맥 앱을 빌드해 build/ChartOverlay.app 과 나눠 줄 build/ChartOverlay-mac.zip 을 만든다.
set -e
cd "${0:A:h}/.."
# 실행 파일에 이 컴퓨터의 계정 이름이 든 경로가 남지 않게 한다
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
cargo build --release
NEW=build/next/ChartOverlay.app
mkdir -p $NEW/Contents/MacOS $NEW/Contents/Resources
cp target/release/chart-overlay $NEW/Contents/MacOS/ChartOverlay
cp mac/Info.plist $NEW/Contents/
cp LICENSE THIRD-PARTY-LICENSES.txt $NEW/Contents/Resources/
# 나눠 줄 묶음. 개발용 인증서에는 이름이 들어 있으므로 여기에는 쓰지 않고 이름 없는 임시 서명만 한다.
D=build/mac/ChartOverlay; rm -rf $D; mkdir -p $D
ditto --norsrc --noextattr $NEW $D/ChartOverlay.app; codesign --force --sign - $D/ChartOverlay.app
cp mac/README.txt LICENSE THIRD-PARTY-LICENSES.txt $D/
rm -f build/ChartOverlay-mac.zip; ditto --norsrc --noextattr -c -k --keepParent $D build/ChartOverlay-mac.zip
# 이 맥에서 쓸 앱. 서명 인증서가 있으면 쓰고, 없으면 임시 서명한다.
ID=$(security find-identity -v -p codesigning | awk '/Apple Development/{print $2; exit}')
codesign --force --sign "${ID:--}" $NEW 2>/dev/null || codesign --force --sign - $NEW
# 켜져 있는 앱의 파일을 바꾸거나 옮기면 화면공유가 되지 않는다. 앱을 종료한 뒤에만 바꿔 넣는다.
if pgrep -qf "$PWD/build/ChartOverlay.app/Contents/MacOS/ChartOverlay"; then
  echo "묶음은 만들었지만, 앱이 켜져 있어 바꾸지 않았습니다. 앱을 종료하고 다시 실행해 주세요. 새 버전: $PWD/$NEW"; exit 1
fi
[ -e build/ChartOverlay.app ] && mkdir -p build/old && mv build/ChartOverlay.app build/old/ChartOverlay-$(date +%m%d-%H%M%S).app
mv $NEW build/ChartOverlay.app
echo "완료: $PWD/build/ChartOverlay.app"
