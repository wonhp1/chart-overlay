//! 조작 창. 두 운영체제가 같은 그림을 쓰고, 창을 띄우고 누른 자리를 알려 주는 일만 platform 이 한다.
use crate::{ai::{self, Ai}, allow::{self, Need}, core::{self, AUTO}, geom::{Face, INK, P, R, Rgb, WHITE}, platform::{draw::{Ctx, text_size}, process, settings, ui}, score::{End, Side, Tally}, setup::{self, Work}};
use std::cell::RefCell;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act { Share, Analyze, Auto, Menu, Records, Close, Tab(u8), Folder, Erase, Guide, Again, Key, Cli, Install, Login, Reopen, Stop, Allow, Pick(Ai) }
/// 분석에 쓸 Claude 연결이 준비됐는지
#[derive(Clone, Copy, PartialEq, Debug)] pub enum Setup { Checking, Ready, Installing, NoCli, NoLogin, SigningIn, NoKey }

pub struct Panel { pub open: bool, pub tab: u8, pub status: String, more: String, trouble: Option<(String, String)>, need: Option<Need>, again: bool, pub setup: Setup, pub plan: Option<&'static str>, pub why: String, tried: Vec<Ai>, reopen: bool, secs: u64, hover: Option<Act>, spots: Vec<(R, Act)> }
thread_local! { static ME: RefCell<Panel> = const { RefCell::new(Panel { open: false, tab: 0, status: String::new(), more: String::new(), trouble: None, need: None, again: false, setup: Setup::Checking, plan: None, why: String::new(), tried: vec![], reopen: false, secs: 0, hover: None, spots: vec![] }) }; }
pub fn with<T>(f: impl FnOnce(&mut Panel) -> T) -> T { ME.with_borrow_mut(f) }

pub const W: f64 = 336.0;
const PAD: f64 = 18.0; /// AI 를 고르는 줄의 높이. 그 아래는 모두 이만큼 내려간다.
pub const UP: f64 = 36.0; const SHORT: f64 = 216.0 + UP; const LONG: f64 = 650.0 + UP; const ROWS: usize = 7;
const SOFT: Rgb = (0.60, 0.63, 0.69); const LINE: Rgb = (1.0, 1.0, 1.0); const GOOD: Rgb = (0.20, 0.74, 0.60); const WARN: Rgb = (0.98, 0.80, 0.27);
const RED: Rgb = (1.0, 0.45, 0.48); const BLUE: Rgb = (0.45, 0.68, 1.0);

pub fn refresh() { ui::redraw() }
pub fn say(s: &str) { with(|p| { p.status = s.into(); p.more.clear() }); refresh() }
/// 안 된 까닭과 할 일을 두 줄로 보여 준다
pub fn fail(title: &str, what: &str) { ui::say(title); with(|p| { p.more = what.into() }); refresh() }
/// 새 분석이 안 되는 상태. 알림이 와도 지우지 않고, 다음 분석이 성공할 때까지 남긴다.
pub fn trouble(title: &str, what: &str) { ui::say(title); with(|p| p.trouble = Some((title.into(), what.into()))); refresh() }
pub fn fine() { with(|p| { p.trouble = None; p.need = None }); refresh() }
/// 권한 허용이 필요하다고 알리고, 방법을 볼 수 있는 단추를 둔다
pub fn allow(n: Need) { let (a, b) = n.brief(core::ai()); trouble(&a, &b); need(n) }
pub fn need(n: Need) { with(|p| p.need = Some(n)); refresh() }
/// 메뉴에서 여는 전체 안내
pub fn permissions() { if ui::confirm("권한 허용 방법", &allow::overview(core::ai()), "확인", false) {} }
/// 분석이 성공했다
pub fn good() { with(|p| { p.trouble = None; p.need = None; p.setup = Setup::Ready; p.again = false }); refresh() }
pub fn need_login() { with(|p| p.setup = Setup::NoLogin); refresh() }
pub fn bad_key() { with(|p| { p.setup = Setup::NoKey; p.again = true }); refresh() }
pub fn size() -> (f64, f64) { with(|p| (W, if p.open { LONG } else { SHORT })) }

/// 막혀 있던 연결이 풀렸을 때만 실패 표시를 지우고 다시 분석한다. 분석이 실패해 확인한 것이면 그대로 두어 재시도 간격을 지킨다.
fn set(s: Setup) { let back = with(|p| { let old = std::mem::replace(&mut p.setup, s); let b = s == Setup::Ready && (p.again || !matches!(old, Setup::Ready | Setup::Checking)); if s == Setup::Ready { p.again = false; p.why.clear() } b }); refresh(); if back { fine(); say(&format!("{} 연결됐습니다", core::ai().account())); core::resume() } }
/// 연결을 확인한다. 로그인 확인은 1초쯤 걸려 따로 한다.
pub fn check() {
    if core::uses_api() { return set(if settings::key().is_some() { Setup::Ready } else { Setup::NoKey }) }
    // 설치하거나 로그인하는 중이면 그 일이 끝난 뒤에 다시 확인한다
    if let Some((w, _)) = setup::doing() { return set(if w == Work::Install { Setup::Installing } else { Setup::SigningIn }) }
    // 없으면 켤 때마다 한 번은 알아서 설치한다
    let ai = core::ai(); if process::find_cli(ai).is_none() { return if with(|p| !p.tried.contains(&ai)) { install() } else { set(Setup::NoCli) } }
    // 확인하는 동안에도 막혔던 상태는 기억해 둔다
    if with(|p| p.setup == Setup::Ready) { set(Setup::Checking) }
    std::thread::spawn(move || { let (ok, plan) = ai.logged_in(); crate::platform::on_main(move || if core::ai() == ai && !core::uses_api() && setup::doing().is_none() { with(|p| p.plan = plan); set(if ok { Setup::Ready } else { Setup::NoLogin }) }) });
}

/// AI 를 바꾼 뒤에는 앞의 AI 에서 나온 상태를 지운다
pub fn switched() { with(|p| { p.setup = Setup::Checking; p.plan = None; p.why.clear(); p.again = false; p.reopen = false }); fine() }
fn install() {
    let ai = core::ai(); with(|p| { p.tried.retain(|a| *a != ai); p.tried.push(ai); p.why.clear(); p.need = None; p.again = false });
    if setup::start(ai, Work::Install, move |e| {
        // 그사이 다른 AI 로 바꿨으면 다음에 고를 때 다시 설치한다
        if core::ai() != ai { with(|p| p.tried.retain(|a| *a != ai)); return check() }
        let why = match &e { setup::End::Done => "설치했지만 찾지 못했습니다. 다시 설치해 주세요.", setup::End::Stopped => "설치를 멈췄습니다.", setup::End::Late => "너무 오래 걸려 멈췄습니다. 다시 눌러 주세요.", setup::End::Failed(m) => { ui::log(&hide_home(m)); blocked(m).unwrap_or_else(|| setup::explain(m)) } };
        with(|p| p.why = if process::find_cli(ai).is_some() { String::new() } else { why.into() }); if process::find_cli(ai).is_some() { core::renew() } check()
    }) { set(Setup::Installing) } else { check() }
}
fn login() {
    let ai = core::ai(); with(|p| { p.why.clear(); p.need = None; p.again = false; p.reopen = false });
    if setup::start(ai, Work::Login, move |e| {
        if core::ai() != ai { return check() }
        if with(|p| std::mem::take(&mut p.reopen)) && e == setup::End::Stopped { return login() }
        let why = match &e { setup::End::Done => "", setup::End::Stopped => "로그인을 멈췄습니다.", setup::End::Late => "시간이 지나 닫았습니다. 다시 눌러 주세요.", setup::End::Failed(m) => { ui::log(&hide_home(m)); blocked(m).unwrap_or("로그인하지 못했습니다. 다시 눌러 주세요.") } };
        with(|p| p.why = why.into()); if e == setup::End::Done { core::renew() } check()
    }) { set(Setup::SigningIn) } else { check() }
}
/// 설치나 로그인이 권한 때문에 막혔으면 방법을 볼 수 있게 한다
fn blocked(raw: &str) -> Option<&'static str> { let n = allow::find(raw)?; with(|p| p.need = Some(n)); Some("권한이 막혀 있습니다. 허용 방법을 눌러 주세요.") }
/// 점검 결과에 계정 이름이 남지 않게 한다
fn hide_home(s: &str) -> String { let h = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default(); if h.is_empty() { s.into() } else { s.replace(&h, "~") } }
/// 기다리는 동안 지난 시간을 1초마다 고친다
pub fn tick() { if let Some((_, s)) = setup::doing() && with(|p| std::mem::replace(&mut p.secs, s) != s) { refresh() } }

/// 창 안의 자리에 무엇이 있는지. 없으면 창을 끌어 옮기는 자리다.
pub fn hit(x: f64, y: f64) -> Option<Act> { with(|p| p.spots.iter().rev().find(|(r, _)| x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h).map(|s| s.1)) }
/// 마우스가 올라간 자리를 밝힌다
pub fn hover(at: Option<(f64, f64)>) { let a = at.and_then(|(x, y)| hit(x, y)); if with(|p| std::mem::replace(&mut p.hover, a) != a) { refresh() } }

pub fn act(a: Act) {
    match a {
        Act::Share => core::share(), Act::Analyze => core::analyze(), Act::Auto => ui::auto_menu(), Act::Menu => ui::main_menu(), Act::Close => ui::hide(),
        Act::Records => { with(|p| p.open = !p.open); refresh() }
        Act::Tab(t) => { with(|p| p.tab = t); refresh() }
        Act::Folder => { let d = settings::dir().join("shots"); let _ = std::fs::create_dir_all(&d); ui::open(&d.to_string_lossy()) }
        Act::Erase => if ui::confirm("채점 기록과 저장한 차트 그림을 모두 지울까요?", "지우면 되돌릴 수 없습니다.", "지우기", true) { if core::book(|b| b.erase()) { say("기록을 지웠습니다") } else { fail("기록을 다 지우지 못했습니다", "그림을 연 프로그램을 닫고 다시 눌러 주세요") } },
        Act::Guide => ui::open(core::ai().guide()),
        Act::Allow => { let ai = core::ai(); let Some(n) = with(|p| p.need) else { return permissions() }; let (yes, to) = n.place(ai); if ui::confirm(&n.brief(ai).0, &n.steps(ai), yes, false) && let Some(u) = to { ui::open(u) } }
        Act::Pick(a) => core::set_ai(a), Act::Install => install(), Act::Login => login(), Act::Stop => setup::stop(),
        Act::Reopen => { with(|p| p.reopen = true); setup::stop() }
        Act::Again => { with(|p| p.again = true); check(); core::renew() }
        Act::Key => if core::uses_api() { ui::ask_key() } else { core::set_api(true) },
        Act::Cli => core::set_api(false),
    }
}

fn cut(s: &str, f: Face, w: f64) -> String {
    if text_size(s, f).0 <= w { return s.into() }
    let mut t: Vec<char> = s.chars().collect(); while !t.is_empty() && text_size(&format!("{}…", t.iter().collect::<String>()), f).0 > w { t.pop(); } format!("{}…", t.into_iter().collect::<String>())
}

struct Pen<'a> { c: Ctx, hover: Option<Act>, spots: &'a mut Vec<(R, Act)> }
impl Pen<'_> {
    fn text(&self, s: &str, x: f64, y: f64, f: Face, c: Rgb) { self.c.text(s, x, y, f, c) }
    fn right(&self, s: &str, x: f64, y: f64, f: Face, c: Rgb) { self.c.text(s, x - text_size(s, f).0, y, f, c) }
    fn button(&mut self, r: R, t: &str, a: Act, main: bool) {
        let on = self.hover == Some(a); let z = text_size(t, Face::Title);
        self.c.pill(r, 9.0, if main { (0.95, 0.96, 0.98) } else { LINE }, if main { if on { 1.0 } else { 0.92 } } else if on { 0.17 } else { 0.10 });
        self.text(t, r.x + (r.w - z.0) / 2.0, r.y + (r.h - z.1) / 2.0, Face::Title, if main { INK } else { WHITE }); self.spots.push((r, a));
    }
    fn small(&mut self, r: R, t: &str, a: Act, lit: bool) {
        let z = text_size(t, Face::Label); self.c.pill(r, 7.0, LINE, if lit { 0.16 } else if self.hover == Some(a) { 0.11 } else { 0.06 });
        self.text(t, r.x + (r.w - z.0) / 2.0, r.y + (r.h - z.1) / 2.0, Face::Label, if lit { WHITE } else { (0.82, 0.84, 0.88) }); self.spots.push((r, a));
    }
    fn rule(&self, y: f64) { self.c.pill(R { x: PAD, y, w: W - 2.0 * PAD, h: 1.0 }, 0.0, LINE, 0.09) }
}

/// round: 창 모서리를 직접 둥글게 그릴지. 윈도우는 운영체제가 해 준다.
pub fn draw(c: Ctx, round: bool) {
    let (_, h) = size(); let (sharing, busy, track) = (core::sharing(), core::busy(), core::tracking());
    with(|p| {
        let (hover, status, setup, open, tab) = (p.hover, p.status.clone(), p.setup, p.open, p.tab); p.spots.clear();
        let mut g = Pen { c, hover, spots: &mut p.spots }; let full = R { x: 0.0, y: 0.0, w: W, h };
        if round { c.pill(full, 14.0, INK, 1.0); c.edge(R { x: 0.5, y: 0.5, w: W - 1.0, h: h - 1.0 }, 13.5, LINE, 0.14, 1.0) } else { c.pill(full, 0.0, INK, 1.0) }
        g.text("차트 오버레이", PAD, 15.0, Face::Title, SOFT);
        for (x, a) in [(W - 36.0, Act::Close), (W - 64.0, Act::Menu)] {
            let r = R { x, y: 11.0, w: 24.0, h: 24.0 }; if hover == Some(a) { c.pill(r, 7.0, LINE, 0.12) } let (mx, my) = (x + 12.0, 23.0);
            if a == Act::Menu { for d in [-5.0, 0.0, 5.0] { c.disc(P { x: mx + d, y: my }, 1.4, SOFT, 1.0) } } else { for k in [1.0, -1.0] { c.line(&[P { x: mx - 4.0, y: my - 4.0 * k }, P { x: mx + 4.0, y: my + 4.0 * k }], SOFT, 1.0, 1.4, &[]) } }
            g.spots.push((r, a));
        }
        // 분석할 AI 를 고른다
        let ai = core::ai(); let w = (W - 2.0 * PAD - 12.0) / 3.0; for (i, a) in ai::ALL.into_iter().enumerate() { g.small(R { x: PAD + i as f64 * (w + 6.0), y: 44.0, w, h: 28.0 }, a.name(), Act::Pick(a), a == ai) }
        // 제목 옆에 연결 상태를 늘 보여 준다
        let (dot, t) = match setup { Setup::Checking => (SOFT, "연결 확인 중".into()), Setup::Ready if core::uses_api() => (GOOD, "API 키 사용 중".into()), Setup::Ready => (GOOD, format!("{} 연결됨{}", ai.account(), p.plan.map_or(String::new(), |n| format!(" · {n}")))), Setup::Installing => (WARN, "설치 중".into()), Setup::SigningIn => (WARN, "로그인 기다리는 중".into()), Setup::NoCli => (WARN, format!("{} 없음", ai.tool())), Setup::NoLogin => (WARN, "로그인 안 됨".into()), Setup::NoKey => (WARN, "API 키 없음".into()) };
        let x = W - 74.0 - text_size(&t, Face::Note).0; g.text(&t, x, 17.0, Face::Note, SOFT); c.disc(P { x: x - 8.0, y: 23.0 }, 3.0, dot, 1.0);
        let time = || { let s = setup::doing().map_or(0, |d| d.1); format!("{}:{:02}", s / 60, s % 60) };
        let last = if sharing { ("공유 중지", Act::Share) } else { ("API 키 쓰기", Act::Key) }; let keyed = ai == Ai::Claude || sharing;
        let need: Option<(String, String, Vec<(&str, Act)>)> = match setup {
            Setup::Ready | Setup::Checking => None,
            Setup::Installing => Some((format!("{} 설치하는 중", ai.tool()), format!("약 {}MB를 받아 몇 분 걸릴 수 있습니다 · {}", ai.size(), time()), vec![("설치 멈추기", Act::Stop), last])),
            Setup::NoCli => Some((format!("{} 프로그램이 없습니다", ai.tool()), if p.why.is_empty() { "다시 설치를 누르면 알아서 설치합니다.".into() } else { p.why.clone() }, vec![("다시 설치", Act::Install), ("설치 방법", Act::Guide), last])),
            Setup::NoLogin => Some((if p.again { "아직 로그인되지 않았습니다".into() } else { format!("{} 계정으로 로그인해 주세요", ai.account()) }, if p.why.is_empty() { format!("누르면 브라우저에 {} 로그인 화면이 열립니다.", ai.account()) } else { p.why.clone() }, vec![("로그인", Act::Login), ("다시 확인", Act::Again), last])),
            Setup::SigningIn => Some(("브라우저에서 로그인해 주세요".into(), format!("끝나면 저절로 연결됩니다 · {}", time()), vec![("다시 열기", Act::Reopen), ("취소", Act::Stop)])),
            Setup::NoKey => Some((if p.again { "API 키가 맞지 않습니다" } else { "API 키를 넣어 주세요" }.into(), "쓴 만큼 API 요금이 나갑니다.".into(), vec![("API 키 넣기", Act::Key), ("구독으로 쓰기", Act::Cli)])),
        };
        let wide = W - 2.0 * PAD;
        // GPT 와 제미나이에는 API 키 방식이 없다
        let allow = p.need.is_some();
        let need = need.map(|(t, d, mut b)| { if !keyed { b.retain(|x| x.1 != Act::Key) } if allow { for x in &mut b { if matches!(x.1, Act::Guide | Act::Again) { *x = ("허용 방법", Act::Allow) } } } (t, d, b) });
        if let Some((t, d, b)) = need {
            c.disc(P { x: PAD + 4.0, y: 58.0 + UP }, 4.0, WARN, 1.0); g.text(&cut(&t, Face::Title, wide - 16.0), PAD + 16.0, 50.0 + UP, Face::Title, WHITE); g.text(&cut(&d, Face::Note, wide - 16.0), PAD + 16.0, 70.0 + UP, Face::Note, SOFT);
            // 기다리는 동안에는 누를 것이 급하지 않아 밝은 단추를 두지 않는다
            let calm = matches!(setup, Setup::Installing | Setup::SigningIn); let n = b.len() as f64; let w = (wide - 8.0 * (n - 1.0)) / n;
            for (i, (t, a)) in b.into_iter().enumerate() { g.button(R { x: PAD + i as f64 * (w + 8.0), y: 94.0 + UP, w, h: 36.0 }, t, a, i == 0 && !calm) }
        } else {
            let (dot, note) = match (sharing, &track) {
                _ if p.trouble.as_ref().is_some_and(|t| t.0 != status) => (WARN, p.trouble.as_ref().unwrap().0.clone()),
                _ if p.trouble.is_some() => (WARN, p.trouble.as_ref().unwrap().1.clone()),
                _ if !p.more.is_empty() => (WARN, p.more.clone()),
                _ if setup == Setup::Checking && p.again => (SOFT, "연결을 확인하는 중".to_string()),
                (false, _) => (SOFT, "차트가 있는 창을 고르면 바로 분석합니다".to_string()),
                (true, Ok(_)) if core::book(|b| b.watching()) == 0 => (GOOD, "현재가를 따라가는 중 · 지금은 기다리는 신호가 없습니다".into()),
                (true, Ok(_)) => (GOOD, "현재가를 따라가는 중 · 돌파하면 알려 드립니다".into()),
                (true, Err(_)) if busy => (WARN, "첫 분석이 끝나면 현재가를 따라갑니다".into()),
                (true, Err(w)) => (WARN, format!("알림과 채점 쉬는 중{}", if w.is_empty() { String::new() } else { format!(" · {w}") })),
            };
            let s = if status.is_empty() { "준비됐습니다" } else { &status };
            c.disc(P { x: PAD + 4.0, y: 58.0 + UP }, 4.0, dot, 1.0); g.text(&cut(s, Face::Title, wide - 16.0), PAD + 16.0, 50.0 + UP, Face::Title, WHITE); g.text(&cut(&note, Face::Note, wide - 16.0), PAD + 16.0, 70.0 + UP, Face::Note, SOFT);
            if allow { let b: &[(&str, Act)] = if sharing { &[("허용 방법", Act::Allow), ("지금 분석", Act::Analyze), ("공유 중지", Act::Share)] } else { &[("허용 방법", Act::Allow), ("화면공유 시작", Act::Share)] }; let n = b.len() as f64; let w = (wide - 8.0 * (n - 1.0)) / n; for (i, (t, a)) in b.iter().enumerate() { g.button(R { x: PAD + i as f64 * (w + 8.0), y: 94.0 + UP, w, h: 36.0 }, t, *a, i == 0) } }
            else if sharing { let w = (wide - 8.0) / 2.0; g.button(R { x: PAD, y: 94.0 + UP, w, h: 36.0 }, if busy { "분석 중" } else { "지금 분석" }, Act::Analyze, true); g.button(R { x: PAD + w + 8.0, y: 94.0 + UP, w, h: 36.0 }, "공유 중지", Act::Share, false) }
            else { g.button(R { x: PAD, y: 94.0 + UP, w: wide, h: 36.0 }, "화면공유 시작", Act::Share, true) }
        }
        let auto = core::auto(); let t = format!("{}  ▾", AUTO.iter().find(|a| a.1 == auto).map_or("화면 바뀔 때만", |a| a.0)); let z = text_size(&t, Face::Label);
        g.text("다시 분석", PAD, 146.0 + UP, Face::Body, SOFT); g.small(R { x: W - PAD - z.0 - 20.0, y: 141.0 + UP, w: z.0 + 20.0, h: 25.0 }, &t, Act::Auto, false);
        g.rule(174.0 + UP);
        let total = core::book(|b| b.total()); let row = R { x: 8.0, y: 180.0 + UP, w: W - 16.0, h: 30.0 }; if hover == Some(Act::Records) { c.pill(row, 8.0, LINE, 0.07) } g.spots.push((row, Act::Records));
        g.text("적중률", PAD, 187.0 + UP, Face::Body, SOFT); let sum = if total.n() == 0 { "아직 채점한 신호가 없습니다".into() } else if total.n() < ENOUGH { format!("{}건 중 {}건 맞음", total.n(), total.win) } else { format!("{:.0}%  ({}건 중 {}건)", total.rate().unwrap() * 100.0, total.n(), total.win) };
        g.right(&format!("{sum}  {}", if open { "▴" } else { "▾" }), W - PAD, 187.0 + UP, Face::Body, WHITE);
        if open { records(&mut g, &total, tab) }
    })
}

/// 이보다 적으면 우연과 가릴 수 없어 비율을 쓰지 않는다. 묶음별로는 조금 낮춘다.
const ENOUGH: u32 = 30; const SOME: u32 = 15;

/// 적중률 아래의 안내. 창 너비(W - 2 * PAD)를 넘지 않아야 한다. 윈도우 글꼴이 맥보다 넓다.
const FOOT: [&str; 3] = ["목표가가 먼저면 맞음, 손절가가 먼저면 틀림입니다.", "매도는 하락 쪽 신호이고, 수수료와 체결 차이는 뺐습니다.", "실제 수익이 아니며 앞으로의 결과를 보장하지 않습니다."];

fn records(g: &mut Pen, t: &Tally, tab: u8) {
    g.rule(216.0 + UP);
    let few = t.n() < ENOUGH; let big = if t.n() == 0 { "–".into() } else if few { format!("{}건 중 {}건", t.n(), t.win) } else { format!("{:.0}%", t.rate().unwrap() * 100.0) };
    let z = text_size(&big, Face::Big); g.text(&big, PAD, 228.0 + UP, Face::Big, WHITE);
    let hint = if t.n() == 0 { "신호의 결과가 정해지면 쌓입니다".into() } else if few { "아직 적어서 우연일 수 있습니다".into() } else { format!("손절 폭을 1로 볼 때 평균 {:+.2}", t.mean()) }; g.right(&cut(&hint, Face::Note, W - 2.0 * PAD - z.0 - 12.0), W - PAD, 237.0 + UP, Face::Note, SOFT);
    if t.n() + t.unsure == 0 { g.text("맞음과 틀림을 매수와 매도로 나누어 셉니다", PAD, 262.0 + UP, Face::Label, SOFT) } else {
    let [b, s] = core::book(|b| b.by_side()); g.text(&format!("매수 {}건 중 {}건 맞음 · 매도 {}건 중 {}건 맞음", b.n(), b.win, s.n(), s.win), PAD, 262.0 + UP, Face::Label, (0.88, 0.90, 0.93));
    let (m, col) = match t.range() { Some((a, b)) if !few => (format!("확인 못 함 {}건까지 치면 {:.0}~{:.0}% 사이입니다", t.unsure, a * 100.0, b * 100.0), WARN), _ => (format!("확인 못 함 {}건은 적중률에서 뺐습니다", t.unsure), SOFT) };
    g.text(&m, PAD, 279.0 + UP, Face::Note, col);
    }
    // 거른 자리는 목표가 가까워 맞는 비율이 높게 나온다. 비율 대신 평균을 적어 위의 평균과 견주게 한다.
    let k = core::book(|b| b.skipped()); let m = if k.n() + k.unsure == 0 { "손익비로 거른 회색 쪽도 따로 채점합니다".into() } else if k.n() < ENOUGH { format!("거른 회색 쪽 {}건 · {ENOUGH}건부터 평균을 보여 드립니다", k.n()) } else { format!("거른 회색 쪽 {}건 평균 {:+.2} · 확인 못 함 {}건 제외", k.n(), k.mean(), k.unsure) };
    g.text(&cut(&m, Face::Note, W - 2.0 * PAD), PAD, 296.0 + UP, Face::Note, SOFT);
    let w = (W - 2.0 * PAD - 12.0) / 3.0; for (i, n) in ["최근", "종목별", "시간대별"].iter().enumerate() { g.small(R { x: PAD + i as f64 * (w + 6.0), y: 322.0 + UP, w, h: 26.0 }, n, Act::Tab(i as u8), tab == i as u8) }
    let mut y = 358.0 + UP; const STEP: f64 = 25.0;
    if tab == 0 {
        for r in core::book(|b| b.rows().iter().rev().filter(|r| !r.skip).take(ROWS).cloned().collect::<Vec<_>>()) {
            let (m, col) = match r.end { End::Win => ("맞음", GOOD), End::Loss => ("틀림", WHITE), End::Unsure => ("확인 못 함", SOFT) };
            g.text(r.at.get(5..16).unwrap_or(""), PAD, y, Face::Note, SOFT); g.text(r.side.name(), PAD + 74.0, y, Face::Label, if r.side == Side::Buy { RED } else { BLUE });
            let name = if crate::score::fake(&r.name) { "가상 차트 (제외)" } else if r.name.is_empty() { "이름 모름" } else { &r.name };
            g.text(&cut(name, Face::Label, 122.0), PAD + 106.0, y, Face::Label, (0.88, 0.90, 0.93)); g.right(m, W - PAD, y, Face::Label, col); y += STEP;
        }
    } else {
        let v = core::book(|b| if tab == 1 { b.by_name() } else { b.by_hour() });
        for (n, t) in v.iter().take(ROWS) {
            g.text(&cut(n, Face::Label, 120.0), PAD, y, Face::Label, (0.88, 0.90, 0.93));
            if t.n() >= SOME { g.c.pill(R { x: PAD + 130.0, y: y + 5.0, w: 70.0, h: 5.0 }, 2.5, LINE, 0.12) } if let Some(r) = t.rate() && r > 0.0 && t.n() >= SOME { g.c.pill(R { x: PAD + 130.0, y: y + 5.0, w: (70.0 * r).max(5.0), h: 5.0 }, 2.5, GOOD, 1.0) }
            g.right(&t.rate().map_or(format!("확인 못 함 {}", t.unsure), |r| if t.n() < SOME { format!("{}건 중 {}건", t.n(), t.win) } else { format!("{:.0}%  {}/{}", r * 100.0, t.win, t.n()) }), W - PAD, y, Face::Label, if t.n() < SOME { SOFT } else { WHITE }); y += STEP;
        }
        if v.len() > ROWS { g.text(&format!("외 {}개", v.len() - ROWS), PAD, y - 4.0, Face::Note, SOFT) }
    }
    if y == 358.0 + UP { let s = "아직 기록이 없습니다"; g.text(s, (W - text_size(s, Face::Label).0) / 2.0, 428.0 + UP, Face::Label, SOFT) }
    for (i, t) in FOOT.iter().enumerate() { g.text(t, PAD, 544.0 + UP + 15.0 * i as f64, Face::Note, SOFT) }
    let w = (W - 2.0 * PAD - 8.0) / 2.0; g.small(R { x: PAD, y: 606.0 + UP, w, h: 28.0 }, "신호 순간 차트 보기", Act::Folder, false); g.small(R { x: PAD + w + 8.0, y: 606.0 + UP, w, h: 28.0 }, "기록 지우기", Act::Erase, false);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn notes_fit_the_window() { for t in FOOT { let w = text_size(t, Face::Note).0; assert!(w <= W - 2.0 * PAD, "{t}: {w:.0}") } }
}
