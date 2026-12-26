//! 점검: 이 PC 에서 무엇이 되고 안 되는지 바탕 화면에 글과 그림으로 남긴다. 실제 윈도우에서만 확인할 수 있는 것을 모았다.
use super::{capture, on_main, overlay, process, ui};
use crate::{ask, board::Board, core, engine::Mode, frame::Frame, replay};
use std::{os::windows::process::CommandExt, cell::RefCell, path::PathBuf, sync::{Arc, Mutex}, time::Instant};

const CHART: &[u8] = include_bytes!("../../test/long.png");
const OPS: &str = include_str!("../../test/long.txt");
thread_local! { static LOG: RefCell<Vec<String>> = const { RefCell::new(vec![]) }; }
/// 조작 창에 보인 상태 글을 최근 것만 모아 둔다. 창 제목이나 화면 내용은 남기지 않는다.
pub fn note(s: &str) { LOG.with_borrow_mut(|l| { l.push(format!("{:.1}초 {s}", core::now())); if l.len() > 30 { l.remove(0); } }) }

pub fn run() {
    let head = format!("상태 기록:\n  {}\n그림 창 오류 번호: {:#x}\n공유 중: {}\n", LOG.with_borrow(|l| l.join("\n  ")), overlay::last_error(), core::sharing());
    ui::show(); ui::say("점검 중 (10초쯤 걸립니다)");
    std::thread::spawn(move || {
        let r = report();
        let dir = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default(); let desk = [dir.join("Desktop"), dir.join(r"OneDrive\Desktop"), dir.join(r"OneDrive\바탕 화면"), dir.clone()].into_iter().find(|d| d.is_dir()).unwrap_or(dir);
        let p = desk.join("차트오버레이-점검.txt"); let ok = std::fs::write(&p, format!("\u{feff}{r}{head}").replace('\n', "\r\n")).is_ok();
        if ok { let _ = std::process::Command::new("notepad.exe").arg(&p).spawn(); }
        on_main(move || ui::say(if ok { "점검 결과를 바탕 화면에 저장했습니다" } else { "점검 결과를 저장하지 못했습니다. 바탕 화면 권한을 확인해 주세요" }));
    });
}

fn report() -> String {
    let mut o = format!("차트 오버레이 {} 점검\n", env!("CARGO_PKG_VERSION"));
    let mut add = |n: &str, r: Result<String, String>| o += &match r { Ok(s) => format!("[됨] {n}: {s}\n"), Err(s) => format!("[안 됨] {n}: {s}\n") };
    let ver = std::process::Command::new("cmd").args(["/c", "ver"]).creation_flags(0x0800_0000).output().map(|x| String::from_utf8_lossy(&x.stdout).trim().to_string()); add("윈도우", ver.map_err(|e| e.to_string()));
    let tmp = std::env::temp_dir().join("chart-overlay-check.png"); let _ = std::fs::write(&tmp, CHART); let f = Arc::new(Frame::load(&tmp.to_string_lossy()));
    let t = Instant::now(); let c = replay(&f, OPS); let n = c.buf.chunks_exact(4).zip(f.raw().chunks_exact(4)).filter(|(a, b)| a[..3] != b[..3]).count(); drop(c);
    add("그림 그리기", if n > 20_000 { Ok(format!("{n}점, {:.0}ms", t.elapsed().as_secs_f64() * 1e3)) } else { Err(format!("바뀐 점이 {n}개뿐")) });
    add("화면 캡처 지원", windows::Graphics::Capture::GraphicsCaptureSession::IsSupported().map_err(|e| e.message()).and_then(|b| if b { Ok("지원".into()) } else { Err("이 윈도우 버전은 지원하지 않음".into()) }));
    // 앱 자신의 조작 창을 3초 동안 받아 본다. 다른 창의 내용은 보지 않는다.
    let got = Mutex::new((0, 0, 0)); let t = Instant::now(); let me = ui::window();
    let r = capture::capture(me, &|| t.elapsed().as_secs() < 3 && got.lock().unwrap().0 == 0, || {}, |f| { let mut g = got.lock().unwrap(); *g = (g.0 + 1, f.w, f.h) });
    let g = *got.lock().unwrap(); add("화면 캡처 시험", match r { Err(e) => Err(format!("{} ({:#x})", e.message(), e.code().0)), Ok(()) if g.0 == 0 => Err("3초 동안 화면이 오지 않음".into()), Ok(()) => Ok(format!("{}x{}, {:.0}ms", g.1, g.2, t.elapsed().as_secs_f64() * 1e3)) });
    if core::uses_api() { add("연결 방식", Ok("API 키 (요금이 나가므로 분석 시험은 하지 않음)".into())); return o }
    let ai = core::ai(); let cli = process::find_cli(ai);
    add(ai.tool(), cli.clone().map(|p| if p.ends_with(".cmd") { "찾음 (npm 설치)".into() } else { "찾음".into() }).ok_or("찾지 못함. 조작 창의 다시 설치를 눌러 주세요".into()));
    let login = cli.is_some() && ai.logged_in().0; if cli.is_some() { add("로그인", if login { Ok("되어 있음".into()) } else { Err("조작 창의 로그인 버튼을 눌러 주세요".into()) }) }
    if login { match ask(f, Mode::Cli(ai), true, &mut Board::new()).1 { Ok(s) => add("분석", if s.count == 0 { Err("명령이 오지 않음".into()) } else { Ok(format!("명령 {}개, 첫 줄 {:.2}초, 전체 {:.2}초", s.count, s.first, s.total)) }), Err(e) => add("분석", Err(e)) } }
    if let Ok(c) = std::fs::read_to_string(super::settings::dir().join("crash.txt")) { o += &format!("지난번 갑자기 꺼진 이유: {c}\n") }
    o
}
