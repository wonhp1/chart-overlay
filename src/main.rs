#![cfg_attr(windows, windows_subsystem = "windows")]
mod ai; mod allow; mod board; mod core; mod engine; mod frame; mod geom; mod ops; mod panel; mod score; mod setup; mod stage; mod talk; mod track; mod watch;
#[cfg(target_os = "macos")] #[path = "../mac/src/mod.rs"] mod platform;
#[cfg(target_os = "macos")] mod lab;
#[cfg(windows)] #[path = "../windows/src/mod.rs"] mod platform;
use board::{Board, Step, Summary};
use engine::{Engine, Event, Mode};
use frame::Frame;
use platform::{draw::Canvas, on_main, overlay};
use std::{io::Write, sync::{Arc, mpsc}, time::Instant};

fn save(c: &Canvas, path: &str) {
    let mut v = c.buf.to_vec(); for p in v.chunks_exact_mut(4) { p.swap(0, 2); p[3] = 255 }
    let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path).unwrap()), c.w as u32, c.h as u32);
    e.set_color(png::ColorType::Rgba); e.write_header().unwrap().write_image_data(&v).unwrap();
}
fn mode(args: &[String]) -> Mode { if args.iter().any(|a| a == "--api") { Mode::Api(platform::settings::key().unwrap_or_default()) } else { Mode::Cli(args.iter().find_map(|a| ai::Ai::from(a.strip_prefix("--ai=")?)).unwrap_or(core::ai())) } }
/// 개발용: --model=이름 으로 모델을 정한다
fn named(m: &Mode) -> String { std::env::args().find_map(|a| Some(a.strip_prefix("--model=")?.to_string())).unwrap_or(core::model_of(if let Mode::Cli(a) = m { *a } else { ai::Ai::Claude })) }

/// 이미지를 한 번 분석한다. 앱과 똑같이 차트가 여러 개면 나눠서 분석하고, 받은 내용을 받은 시각과 함께 돌려준다.
fn ask(f: Arc<Frame>, m: Mode, warm: bool, b: &mut Board) -> (Vec<(f64, usize, Event)>, Result<Summary, String>) {
    let (tx, rx) = mpsc::channel(); let tx = std::sync::Mutex::new(tx);
    let e = Engine::new(named(&m), m, Arc::new(move |t, p, ev| { let _ = tx.lock().unwrap().send((t, p, ev)); }));
    if warm { e.warm(); std::thread::sleep(std::time::Duration::from_secs(3)) }
    let t = Instant::now(); let mut turn = e.analyze(b.begin(f, false, 0.0)); let mut log = vec![];
    let r = loop {
        let (n, p, ev) = rx.recv().unwrap(); if n != turn { continue }
        let s = t.elapsed().as_secs_f64(); log.push((s, p, ev.clone()));
        match b.event(p, ev, s) { Step::Go => {} Step::Launch(j) => turn = e.analyze(j), Step::Done(r) => break r }
    };
    e.close(); (log, r)
}

// 화면공유 없이 확인하는 개발용 명령
//   --render 입력.png 출력폴더 [--api] [--frames]   분석하고 진행 장면을 PNG 로 저장
//   --replay 입력.png 명령.txt 출력.png              받아 둔 명령을 그림으로만 저장 (AI 를 부르지 않음)
//   --diff a.png b.png                             두 화면의 달라진 비율
//   --steady 입력.png                              직전 목표가를 주며 이어서 4번 분석해 목표가가 유지되는지 확인
//   --attach 창번호 입력.png                        이미지를 분석해 그 창 위에 겹쳐 그림
//   --simulate 폴더 초                              a*.png 를 돌려 넣다가 b*.png 로 바꾸며 다시 분석하는 때를 확인 (맥)
//   --panel 출력폴더                                조작 창의 여러 모습을 PNG 로 저장
//   --lab [횟수]                                    정답을 아는 가상 시세로 가격 추적과 채점이 맞는지 확인 (맥)
//   --live 출력폴더 초 [모양번호]                   움직이는 가상 차트를 실제 AI 와 앱 판단에 넣고 알림과 채점을 확인 (맥)
//   --stages 입력.png                              AI 를 뺀 단계별 시간
fn main() {
    let args: Vec<String> = std::env::args().collect();
    match (args.get(1).map(String::as_str), args.get(2), args.get(3)) {
        (Some("--diff"), Some(a), Some(b)) => {
            // 뒤에 x,y,w,h (0..1) 를 붙이면 그 안쪽만 비교한다
            let r = args.get(4).map_or(vec![0.0, 0.0, 1.0, 1.0], |s| s.split(',').map(|v| v.parse().unwrap()).collect()); let r = geom::R { x: r[0], y: r[1], w: r[2], h: r[3] };
            let (a, b) = (Frame::load(a).digest(), Frame::load(b).digest()); println!("전환 {:.3} 밀림 {:.3}", frame::changed(&a, &b, &r), frame::drifted(&a, &b, &r));
        }
        (Some("--stages"), Some(a), _) => stages(a),
        (Some("--replay"), Some(a), Some(ops)) => {
            let f = Arc::new(Frame::load(a)); let text = std::fs::read_to_string(ops).expect("명령 파일");
            let c = replay(&f, &text); save(&c, args.get(4).map_or("replay.png", |s| s));
        }
        (Some("--render"), Some(a), Some(dir)) => {
            let f = Arc::new(Frame::load(a));
            let (log, r) = ask(f.clone(), mode(&args), true, &mut Board::new());
            let r = match r { Ok(r) => r, Err(e) => { println!("오류: {e}"); std::process::exit(1) } };
            // 받은 시각 그대로 다시 재생하며 장면을 남긴다
            let mut b = Board::new(); b.begin(f.clone(), false, 0.0);
            let mut c = Canvas::new(f.w, f.h, 1); let mut i = 0;
            let movie = args.iter().any(|a| a == "--frames"); let total = ((r.total + 3.0) * 30.0) as usize;
            for n in 0..total {
                let t = n as f64 / 30.0;
                while i < log.len() && log[i].0 <= t { b.event(log[i].1, log[i].2.clone(), log[i].0); i += 1 }
                if movie || n + 1 == total { c.buf.copy_from_slice(f.raw()); c.draw(&mut b, f.w as f64, f.h as f64, t); save(&c, &if movie { format!("{dir}/f{n:04}.png") } else { format!("{dir}/final.png") }) }
            }
            println!("차트 {}개, 명령 {}개, 첫 그림 {:.2}초, 전체 {:.2}초, 다 그려진 시각 {:.2}초", r.charts, r.count, r.first, r.total, b.drawn());
        }
        (Some("--steady"), Some(a), _) => {
            let f = Arc::new(Frame::load(a)); let mut b = Board::new();
            for _ in 0..4 { let (_, r) = ask(f.clone(), mode(&args), true, &mut b); println!("{a} {:.2}초 {:?}", r.unwrap().total, b.goals()) }
        }
        (Some("--attach"), Some(id), Some(p)) => {
            let id: i64 = id.parse().unwrap(); let f = Arc::new(Frame::load(p));
            platform::test_app(move || {
                overlay::attach(id); println!("overlay {}", overlay::number()); let _ = std::io::stdout().flush();
                let e = Engine::new(core::model(), Mode::Cli(core::ai()), Arc::new(move |_, p, ev| on_main(move || if let Step::Done(r) = core::board(|b| b.event(p, ev, core::now())) { println!("done {r:?}"); let _ = std::io::stdout().flush(); })));
                e.analyze(core::board(|b| b.begin(f, false, core::now()))); std::mem::forget(e);
            });
        }
        (Some("--panel"), Some(dir), _) => panels(dir),
        #[cfg(target_os = "macos")]
        (Some("--live"), Some(dir), Some(sec)) => lab::live(dir.clone(), sec.parse().unwrap(), args.get(4).map_or(1, |s| s.parse().unwrap())),
        // 조작 창 없이 설치 확인, 자동 설치, 로그인 확인을 앱과 똑같이 해 본다. 끝에 login 을 붙이면 로그인 단추까지 누른다.
        #[cfg(target_os = "macos")]
        (Some("--setup"), Some(sec), more) => { let (sec, login) = (sec.parse::<f64>().unwrap(), more.is_some()); platform::test_app(move || {
            panel::check(); let (was, hit) = (std::cell::Cell::new(None), std::cell::Cell::new(false));
            platform::ui::timer(0.2, move || {
                let s = panel::with(|p| (p.setup, p.plan, p.why.clone())); if was.replace(Some(s.0)) != Some(s.0) { println!("{:6.1}초  {s:?}", core::now()) }
                if login && s.0 == panel::Setup::NoLogin && !hit.replace(true) { panel::act(panel::Act::Login) }
                // CHART_PICK="gpt,3" 이면 3초에 GPT 로 바꾼다
                if let Some((k, t)) = std::env::var("CHART_PICK").ok().as_deref().and_then(|v| v.split_once(',')) && core::now() > t.parse().unwrap() && core::ai().key() != k { println!("{:6.1}초  {k} 고름", core::now()); core::set_ai(ai::Ai::from(k).unwrap()) }
                if core::now() > sec { core::quit(); std::process::exit(0) }
            });
        }) }
        #[cfg(target_os = "macos")]
        (Some("--lab"), n, _) => lab::run(n.map_or(4, |n| n.parse().unwrap())),
        #[cfg(target_os = "macos")]
        (Some("--simulate"), Some(dir), Some(sec)) => {
            let set = |k: &str| { let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path().to_string_lossy().into_owned()).filter(|p| p.rsplit('/').next().unwrap().starts_with(k)).collect(); v.sort(); v.iter().map(|p| Frame::load(p)).collect() };
            platform::simulate(set("a"), set("b"), sec.parse().unwrap());
        }
        // 오타 난 개발용 명령이 앱을 하나 더 켜지 않게 한다
        (Some(a), ..) if a.starts_with("--") => { eprintln!("모르는 명령이거나 인수가 모자랍니다: {a}"); std::process::exit(2) }
        _ => platform::ui::run(),
    }
    #[cfg(windows)] platform::leave();
}

/// 받아 둔 명령을 다 그린 마지막 장면
fn replay(f: &Arc<Frame>, text: &str) -> Canvas {
    let mut b = Board::new(); b.begin(f.clone(), false, 0.0);
    for l in text.lines() { b.event(0, Event::Line(l.into()), 0.1); }
    b.event(0, Event::Done(Ok(())), 1.0); let mut c = Canvas::new(f.w, f.h, 1); c.buf.copy_from_slice(f.raw()); c.draw(&mut b, f.w as f64, f.h as f64, 60.0); c
}

/// 조작 창을 상태마다 그려 본다. 기록은 보기용으로 지어낸 것이고 파일에 남기지 않는다.
fn panels(dir: &str) {
    use panel::Setup::*; use score::*;
    let shoot = |n: &str| { let (w, h) = panel::size(); let mut c = Canvas::new(w as usize, h as usize, 2); c.paint(|g| panel::draw(g, true)); save(&c, &format!("{dir}/panel-{n}.png")) };
    // 다른 AI 의 모습. 그리는 동안만 설정이 바뀐다
    let was = core::ai();      // 끝나면 쓰던 AI 로 되돌린다
    for a in ai::ALL { platform::settings::set("ai", a.key()); for (n, s) in [("installing", Installing), ("nocli", NoCli), ("nologin", NoLogin), ("signing", SigningIn), ("ready", Ready)] { panel::with(|p| { p.setup = s; p.plan = None }); shoot(&format!("{}-{n}", a.key())) } }
    platform::settings::set("ai", "claude");
    for (n, s) in [("checking", Checking), ("installing", Installing), ("nocli", NoCli), ("nologin", NoLogin), ("signing", SigningIn), ("nokey", NoKey), ("ready", Ready)] { panel::with(|p| { p.setup = s; p.plan = Some("Max") }); shoot(n) }
    panel::with(|p| { p.setup = NoCli; p.why = setup::explain("curl: (6)").into() }); shoot("nocli-net"); panel::with(|p| { p.setup = Ready; p.why.clear() });
    for (n, raw) in [("limit", "You've hit your session limit · resets 3:30pm (Asia/Seoul)"), ("offline", "io: dns error")] { let (_, a, b) = engine::explain(ai::Ai::Claude, raw); panel::trouble(&format!("{a} · 그림은 10:32 것"), &b); shoot(n) }
    panel::fine(); panel::say(""); for n in [allow::Need::Screen, allow::Need::Tool, allow::Need::Blocked] { panel::allow(n); shoot(&format!("allow-{n:?}")) } panel::with(|p| p.setup = NoCli); shoot("allow-nocli"); panel::with(|p| p.setup = Ready); panel::fine();
    panel::say("45,180 매수 신호"); shoot("trouble-signal"); panel::fine(); panel::say(""); panel::with(|p| p.open = true); shoot("empty");
    for i in 0..41usize {
        if i == 12 { shoot("few") }
        let s = Signal { skip: false, part: 0, name: ["보기 전자 1분", "보기 바이오 3분", "보기에너지솔루션 이름이 긴 종목 1분", ""][i * 7 % 4].into(), side: if i % 3 == 0 { Side::Sell } else { Side::Buy }, entry: 100.0, goal: 116.0, stop: 90.0, text: ["100", "116", "90"].map(String::from) };
        let e = [End::Win, End::Loss, End::Win, End::Loss, End::Unsure][i * 3 % 5]; core::book(|b| b.save(&Note { what: What::Done(e), sig: s, secs: 60.0, shot: None }, &format!("2026-12-{:02} {:02}:{:02}:00", 1 + i / 2, 9 + i % 6, i), "보기"));
        if i % 7 > 0 { core::book(|b| b.save(&Note { what: What::Done(if i % 3 == 0 { End::Loss } else { End::Win }), sig: Signal { skip: true, part: 0, name: String::new(), side: Side::Buy, entry: 100.0, goal: 104.0, stop: 90.0, text: Default::default() }, secs: 60.0, shot: None }, "2026-12-01 09:00:00", "보기")); }
    }
    for t in 0..3 { panel::with(|p| p.tab = t); shoot(&format!("records-{t}")) }
    platform::settings::set("ai", was.key());
}

fn stages(path: &str) {
    // 실제 앱이 다루는 크기(가로 1920)로 키운다
    let s = Frame::load(path); let (w, h) = (1920, 1920 * s.h / s.w); let src = s.raw(); let mut v = vec![0u8; w * h * 4];
    for y in 0..h { for x in 0..w { let (i, k) = ((y * w + x) * 4, (y * s.h / h * s.w + x * s.w / w) * 4); v[i..i + 4].copy_from_slice(&src[k..k + 4]) } }
    let f = if s.w == w { s } else { Frame { px: frame::Pixels::Memory(v), w, h, id: 0 } };
    fn time(n: &str, mut f: impl FnMut()) { let mut a: Vec<f64> = (0..40).map(|_| { let t = Instant::now(); f(); t.elapsed().as_secs_f64() * 1e3 }).collect(); a.sort_by(f64::total_cmp); println!("{n}: {:.2} ms", a[20]) }
    println!("PNG {} KB", f.png().len() / 1024);
    time("PNG 변환", || { std::hint::black_box(f.png()); });
    time("화면 전환 요약", || { std::hint::black_box(f.digest()); });
    let mut st = Board::new(); st.begin(Arc::new(Frame { px: frame::Pixels::Memory(vec![]), w: 1400, h: 840, id: 0 }), false, 0.0);
    for l in ["C up 16,100 1314,580 \"1분 고점 막힘", "R 118 440 1310 447,118 721,118 \"저항 72,400", "T 272,519 846,310 \"추세선", "U 118 72,400 1208,140 1235,112 1300,72 \"돌파"] { st.event(0, Event::Line(l.into()), 0.1); }
    let mut c = Canvas::new(1400, 840, 2); time("한 장면 그리기", || c.draw(&mut st, 1400.0, 840.0, 2.0));
}
