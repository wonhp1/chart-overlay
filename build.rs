// 윈도우 실행 파일에 아이콘과 실행 정보(고해상도 화면, 새 버튼 모양)를 넣는다.
fn main() {
    println!("cargo:rerun-if-changed=build.rs"); for f in ["app.rc", "app.ico", "app.manifest"] { println!("cargo:rerun-if-changed=windows/{f}") }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") { return }
    embed_resource::compile("windows/app.rc", embed_resource::NONE).manifest_required().expect("아이콘과 실행 정보를 넣지 못했습니다. 윈도우에서는 Windows SDK, 맥에서는 mingw-w64 가 필요합니다");
}
