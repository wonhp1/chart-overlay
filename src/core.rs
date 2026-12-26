//! 언제 분석하고 언제 지울지 정하는 부분. 두 운영체제가 같이 쓰고, 화면에 손대는 일은 platform 에 맡긴다.
use crate::{ai::Ai, allow::Need, board::{Board, Step}, engine::{Engine, Event, Mode, Trouble, explain}, frame::{Digest, Frame}, panel, platform::{self, capture, draw::Canvas, on_main, overlay, settings, ui}, score::{Book, End, Note, Side, What}, stage::{MIN_RR, Open}, track::{Blind, Read, Start, Track}, watch::{Look, Watch}};
use std::{cell::{Cell, RefCell}, collections::BTreeMap, sync::{Arc, OnceLock, atomic::Ordering}, time::Instant};

/// 0 은 화면이 바뀔 때만, -1 은 수동, 나머지는 초 단위 간격
pub const AUTO: [(&str, i64); 6] = [("화면 바뀔 때만", 0), ("수동", -1), ("자동 5초", 5), ("자동 15초", 15), ("자동 30초", 30), ("자동 1분", 60)];
/// 이 손익비보다 작으면 관망
pub const RATIO: [(&str, u32); 3] = [("1 미만이면 관망", 100), ("1.5 미만이면 관망", 150), ("2 미만이면 관망", 200)];
/// 화면을 비교하는 간격(초)
const LOOK: f64 = 0.15;

pub fn now() -> f64 { static T: OnceLock<Instant> = OnceLock::new(); T.get_or_init(Instant::now).elapsed().as_secs_f64() + 1.0 }
pub fn ai() -> Ai { settings::get("ai").and_then(|k| Ai::from(&k)).unwrap_or(Ai::Claude) }
fn slot(a: Ai) -> String { if a == Ai::Claude { "model".into() } else { format!("model-{}", a.key()) } }
/// 고른 AI 의 모델. AI 마다 따로 기억한다.
pub fn model() -> String { model_of(ai()) }
pub fn model_of(a: Ai) -> String { settings::get(&slot(a)).filter(|m| a.models().iter().any(|x| x.1 == m)).unwrap_or(a.models()[0].1.into()) }
/// 공유하는 중에 처음 쓰는 AI 로 바꾸면, 그 회사로 화면을 보내도 되는지 먼저 묻는다
pub fn set_ai(a: Ai) {
    if a == ai() || sharing() && !agree(a) { return }
    settings::set("ai", a.key()); crate::setup::stop(); panel::switched(); reload(); panel::check();
}
/// 무엇이 밖으로 나가는지와 참고용이라는 것을 AI 마다 처음 한 번 알린다
fn agree(a: Ai) -> bool {
    let k = if a == Ai::Claude { "agreed".into() } else { format!("agreed-{}", a.key()) }; if settings::get(&k).is_some() { return true }
    let ok = ui::confirm("시작하기 전에 확인해 주세요", &format!("공유를 멈출 때까지, 화면이 바뀔 때마다 고른 창 전체가 분석을 위해 {} 계좌번호나 잔고가 보이는 창은 고르지 마세요.\n\n신호가 나온 순간의 차트 그림은 이 컴퓨터에 300장까지 저장됩니다.\n\n매수·매도 표시는 AI가 차트를 읽은 참고값이며 틀릴 수 있습니다. 이 앱은 주문을 넣지 않고, 매매 결과는 본인 책임입니다.", a.notice()), "확인했습니다", false);
    if ok { settings::set(&k, "1") } ok
}
/// API 키 방식은 Claude 에만 있다
pub fn uses_api() -> bool { ai() == Ai::Claude && settings::get("mode").as_deref() == Some("api") }
pub fn auto() -> i64 { settings::get("auto").and_then(|s| s.parse().ok()).unwrap_or(0) }
pub fn set_auto(v: i64) { settings::set("auto", &v.to_string()); panel::refresh() }
pub fn ratio() -> u32 { settings::get("ratio").and_then(|s| s.parse().ok()).filter(|v| RATIO.iter().any(|r| r.1 == *v)).unwrap_or(100) }
/// 바꾼 기준은 이미 그려진 표에도 바로 쓰고, 지켜보던 신호는 다시 고른다
pub fn set_ratio(v: u32) { settings::set("ratio", &v.to_string()); MIN_RR.store(v, Ordering::Relaxed); overlay::refresh(); CORE.with(|c| c.rearm()) }
pub fn sound() -> bool { settings::get("sound").as_deref() != Some("off") }
/// 손익비가 나쁜 회색 선을 넘을 때도 알릴지. 처음에는 꺼 둔다.
pub fn gray() -> bool { settings::get("gray").as_deref() == Some("on") }
pub fn set_gray(on: bool) { settings::set("gray", if on { "on" } else { "off" }) }
pub fn set_sound(on: bool) { settings::set("sound", if on { "on" } else { "off" }) }

#[derive(Default)]
struct Core {
    engine: RefCell<Option<Engine>>, sharing: Cell<bool>, turn: Cell<Option<u64>>, last: Cell<f64>, last_id: Cell<u64>, warmed: Cell<f64>,
    fresh: RefCell<Option<Digest>>, looked: Cell<f64>, sent: RefCell<Option<Digest>>,
    /// 차트마다 가격을 따라가는 눈과 마지막으로 읽은 값
    tracks: RefCell<BTreeMap<usize, (Track, Option<f64>)>>, seen: Cell<u64>, had: Cell<bool>, since: Cell<f64>, fails: Cell<u32>, rest: Cell<f64>, stale: Cell<u64>, good: RefCell<String>, why: Cell<&'static str>,
}
thread_local! {
    static CORE: Core = Core::default();
    static BOARD: RefCell<Board> = RefCell::new(Board::new());
    static WATCH: RefCell<Watch> = RefCell::new(Watch::new());
    static BOOK: RefCell<Book> = RefCell::new(Book::new(None));
}
pub fn board<T>(f: impl FnOnce(&mut Board) -> T) -> T { BOARD.with_borrow_mut(f) }

pub fn book<T>(f: impl FnOnce(&mut Book) -> T) -> T { BOOK.with_borrow_mut(f) }
fn watch<T>(f: impl FnOnce(&mut Watch) -> T) -> T { WATCH.with_borrow_mut(f) }

// 아래 함수는 모두 메인 스레드에서만 부른다
pub fn start() { MIN_RR.store(ratio(), Ordering::Relaxed); CORE.with(|c| { *c.engine.borrow_mut() = make_engine(); if c.engine.borrow().is_none() { ui::say("API 키를 먼저 넣어 주세요") } }) }
/// 채점 기록을 파일에서 읽고 이어서 쓴다. 개발용 명령에서는 부르지 않아 시험 결과가 섞이지 않는다.
pub fn open_records() { crate::talk::sweep(); BOOK.set(Book::new(Some(settings::dir()))) }
/// 가격을 따라가고 있는지. 못 하고 있으면 까닭을 돌려준다.
pub fn tracking() -> Result<usize, &'static str> { CORE.with(|c| { let n = c.tracks.borrow().values().filter(|t| t.1.is_some()).count(); if n > 0 { Ok(n) } else { Err(c.why.get()) } }) }
pub fn busy() -> bool { CORE.with(|c| c.turn.get().is_some()) }
pub fn quit() { crate::setup::stop(); capture::stop(); CORE.with(|c| c.forget()); CORE.with(|c| if let Some(e) = &*c.engine.borrow() { e.close() }); crate::talk::sweep() }
pub fn sharing() -> bool { CORE.with(|c| c.sharing.get()) }
pub fn started(id: i64) { CORE.with(|c| c.started(id)) }
pub fn stopped(m: Option<String>) { CORE.with(|c| c.stopped(m)) }
/// 권한이 없어 공유가 끝났다
pub fn denied(n: Need) { stopped(None); panel::allow(n) }
pub fn frame(d: Digest) { CORE.with(|c| c.frame(d)) }
pub fn step() { panel::tick(); CORE.with(|c| c.step()) }
/// 사람이 직접 눌렀을 때. 차트 배치도 다시 찾는다.
pub fn analyze() { CORE.with(|c| { if c.turn.get().is_some() { if now() - c.last.get() < 2.0 { return } c.turn.set(None) } c.rest.set(0.0); c.analyze(None, true) }) }
pub fn toggle() { overlay::hide(!overlay::hidden()) }
pub fn share() {
    if sharing() { capture::stop(); stopped(None); return }
    if !agree(ai()) { ui::say("확인하지 않아 공유를 시작하지 않았습니다"); return }
    capture::pick()
}
pub fn reload() { CORE.with(|c| c.reload()) }
pub fn set_model(i: usize) { settings::set(&slot(ai()), ai().models()[i].1); reload() }
/// 키가 없으면 먼저 묻고, 키를 넣은 뒤에만 API 방식으로 바꾼다. 취소하면 쓰던 방식이 그대로다.
pub fn set_api(on: bool) { if on && settings::key().is_none() { ui::ask_key(); return } if on { settings::set("ai", Ai::Claude.key()) } settings::set("mode", if on { "api" } else { "cli" }); panel::check(); reload() }
pub fn save_key(k: &str) { let k = k.trim(); let ok = settings::save_key(k); if ok && !k.is_empty() { settings::set("ai", Ai::Claude.key()); settings::set("mode", "api") } panel::check(); reload(); if !ok { ui::say("키를 저장하지 못했습니다") } }

impl Core {
    fn started(&self, id: i64) {
        self.forget(); self.sharing.set(true); self.since.set(now()); self.fails.set(0); self.rest.set(0.0); self.good.replace(String::new()); panel::fine(); self.last.set(0.0); self.last_id.set(0); self.fresh.replace(None); watch(|w| w.reset(None));
        board(|b| b.clear(now()));
        overlay::hide(false); overlay::attach(id); ui::sharing(true); ui::say("화면을 받는 중");
    }
    fn stopped(&self, m: Option<String>) {
        self.forget(); self.sharing.set(false); self.abort(); panel::fine(); overlay::detach(); ui::sharing(false); ui::say(m.as_deref().unwrap_or("공유가 끝났습니다"));
    }

    fn frame(&self, d: Digest) { if self.sharing.get() { self.fresh.replace(Some(d)); } }

    /// 바뀐 곳을 찾아 옛 그림을 바로 지운다. 다시 분석하는 것은 잠잠해진 뒤 step 이 한다.
    fn look(&self, d: Digest, t: f64) {
        let areas = board(|b| b.areas());
        match watch(|w| w.look(&d, &areas, t)) {
            Look::Same => {}
            Look::Layout => { self.forget(); self.abort(); ui::say("화면이 바뀌었습니다") }
            Look::Scene(v) => { for i in &v { self.lost(*i, t) } if board(|b| b.drop_charts(&v, t)) { self.turn.set(None) } overlay::refresh(); ui::say("바뀐 차트를 다시 봅니다") }
        }
    }

    /// 초당 60번쯤 부른다
    fn step(&self) {
        if let Some(z) = overlay::step() && self.sharing.get() {
            capture::resize(z); self.fresh.replace(None); self.forget();
            if self.last.get() > 0.0 { self.abort(); watch(|w| w.reset(Some(now() + 0.5))) }
        }
        if !self.sharing.get() { return }
        let (t, s) = (now(), auto());
        if self.last.get() == 0.0 {
            if capture::latest().is_some() { self.analyze(None, false) } else if t - self.since.get() > 5.0 { self.since.set(f64::MAX); panel::fail("화면이 오지 않습니다", "창이 최소화되어 있지 않은지 확인해 주세요") }
            return
        }
        // 가격을 먼저 읽되, 종목이 바뀐 화면인지 확인한 뒤에만 채점에 쓴다
        if t - self.looked.get() >= LOOK { self.looked.set(t); let kept = self.read(t); if let Some(d) = self.fresh.take() && !kept { self.look(d, t) } self.follow(t) }
        // 실패가 이어지면 점점 뜸하게 다시 해 본다
        if self.turn.get().is_some() || t < self.rest.get() || s < 0 || overlay::hidden() || capture::latest().is_none() { return }
        if watch(|w| w.waiting()) { if watch(|w| w.find_due(t)) { self.analyze(None, false) } return }
        if t - self.warmed.get() > 60.0 { self.warmed.set(t); if let Some(e) = &*self.engine.borrow() { e.warm() } }
        // 종목이 바뀐 차트와, 새 봉이 쌓여 밀린 차트만 다시 분석한다
        let due = watch(|w| w.due(t, s == 0)); if !due.is_empty() { self.analyze(Some(due), false); return }
        // 그사이 화면이 그대로면 다시 묻지 않는다
        if s > 0 && t - self.last.get() >= s as f64 && capture::latest().is_some_and(|f| f.id != self.last_id.get()) { self.analyze(None, false) }
    }

    /// 분석이 끝난 차트의 현재가 표시를 찾아 따라가기 시작하고, 나온 신호를 지켜본다
    fn lock(&self, ran: &[usize]) {
        let Some(f) = board(|b| b.shot()) else { return };
        for &i in ran {
            let Some(p) = board(|b| b.plan(i)) else { self.why.set("가격 축 숫자가 보여야 합니다"); book(|b| b.arm(i, vec![])); continue };
            match Track::lock(&f, &Start { pane: p.pane, area: p.area, now: p.now, points: &p.points }) {
                Ok(k) => { if k.sides().0 > p.area.0 + p.area.2 * 0.6 { let x = (k.sides().0 - 3.0 - p.pane.0) / p.pane.2; board(|b| if let Some(s) = b.stage(i) { s.set_edge(x) }) } self.tracks.borrow_mut().insert(i, (k, None)); book(|b| b.arm(i, p.signals)); self.show_open(i) }
                // 새로 맞추지 못했으면 옛 신호만 정리하고, 이미 진입한 것은 전에 맞춘 눈으로 계속 본다
                Err(m) => {
                    self.why.set(m); let ok = self.tracks.borrow().get(&i).is_some_and(|k| k.0.agrees(&p.points));
                    book(|b| b.arm(i, if ok { p.signals } else { vec![] })); self.show_open(i)
                }
            }
        }
        self.seen.set(0); self.read(now()); self.follow(now()); panel::refresh();
    }
    /// 관망 기준이 바뀌면 지켜볼 신호를 다시 고른다
    fn rearm(&self) { for i in self.tracks.borrow().keys() { if let Some(p) = board(|b| b.plan(*i)) { book(|b| b.rearm(*i, p.signals)) } } }

    /// 새 화면마다 가격을 읽는다. AI 를 부르지 않는다. 축만 움직인 것이면 그림을 옮기고 참을 돌려준다.
    fn read(&self, t: f64) -> bool {
        let Some(f) = capture::latest() else { return false }; let there = overlay::present(); let mut kept = false;
        // 가려졌다 다시 보일 때 남아 있던 옛 화면은 읽지 않는다
        if !there { self.stale.set(f.id) } let old = self.stale.get() == f.id; let fresh = self.seen.replace(f.id) != f.id;
        for (i, (k, last)) in self.tracks.borrow_mut().iter_mut() {
            // 창이 최소화되면 화면이 멈춘 채로 오지 않는다. 그동안의 가격은 모르는 것으로 친다.
            if !there || old { *last = None; self.why.set("창이 보이지 않음"); continue }
            if !fresh && last.is_some() { continue }
            match k.read(&f) { Read::Price(p) => *last = Some(p), Read::Blind(b) => { *last = None; self.why.set(if b == Blind::Axis { "가격 축이 바뀌어 다시 맞추는 중" } else { "현재가 표시가 가려짐" }); if b == Blind::Axis { watch(|w| w.nudge(*i)) } } }
            if let Some((old, new)) = k.shifted() {
                let h = f.h as f64; let (py, ph) = board(|b| b.span(*i, h)); let to = |y: f64| new.y(old.price(y * h)) / h; let (t0, k0) = (to(0.0), to(1.0) - to(0.0));
                let same = board(|b| b.areas()).get(*i).copied().flatten().is_some_and(|r| watch(|w| w.rescaled(*i, &f.digest(), &r, k0, t0, t)));
                if same { kept = true; board(|b| if let Some(s) = b.stage(*i) { s.remap(|p| (new.y(p) - py) / ph, |y| (to((y * ph + py) / h) * h - py) / ph) }); overlay::refresh() } else { *last = None }
            }
        }
        kept
    }
    /// 읽은 가격으로 돌파를 알리고 채점한다
    fn follow(&self, t: f64) {
        let mut notes = vec![]; for (i, (k, last)) in self.tracks.borrow().iter() { notes.extend(book(|b| b.step(*i, *last, k.grain(), t))) }
        for n in notes { self.tell(n, t) }
        if self.had.replace(tracking().is_ok()) != tracking().is_ok() { panel::refresh() }
    }

    /// 돌파와 결과를 화면과 소리로 알리고 기록한다
    fn tell(&self, n: Note, t: f64) {
        let (i, s) = (n.sig.part, n.sig.side); let clock = platform::clock();
        if n.sig.skip { return self.tell_gray(n, t, &clock) }
        // 이미 넘어간 선은 조건 표를 거두고, 다음 분석을 기다린다고 알린다
        // 진입해 있는 동안 새 분석이 다른 선을 냈으면 그 선은 이제부터 지켜본다
        if n.what != What::Broke { let over = matches!(n.what, What::Done(_)); board(|b| if let Some(g) = b.stage(i) && g.shows(s, &n.sig.text[0]) { g.set_passed(s, over) }); if auto() >= 0 { watch(|w| w.nudge(i)) } }
        match n.what {
            What::Passed(false) => {}
            What::Passed(true) => {
                let m = format!("{} 이미 {} · 채점 안 함", n.sig.text[0], if s == Side::Buy { "돌파" } else { "이탈" }); board(|b| if let Some(g) = b.stage(i) { g.flash(m.clone(), None, t) }); if sound() { ui::tick() } ui::say(&m)
            }
            What::Broke => {
                let up = s == Side::Buy; board(|b| if let Some(g) = b.stage(i) { g.flash(format!("{} {} · {} 신호", n.sig.text[0], if up { "돌파" } else { "이탈" }, s.name()), Some(s), t) });
                if sound() { ui::ring(up) }
                ui::say(&format!("{} {} 신호", n.sig.text[0], s.name()));
                self.show_open(i);
                if let (Some(p), Some(f)) = (book(|b| b.shot(&n.sig, &clock)), capture::latest()) { self.keep(i, f, p, t) }
            }
            What::Done(e) => {
                let m = match e { End::Win => format!("{} 목표가 {} 도달", s.name(), n.sig.text[1]), End::Loss => format!("{} 손절가 {} 도달", s.name(), n.sig.text[2]), End::Unsure => format!("{} 결과를 확인하지 못함", s.name()) };
                if e != End::Unsure { board(|b| if let Some(g) = b.stage(i) { g.flash(m.clone(), None, t) }) }
                if !book(|b| b.save(&n, &clock, &model())) { ui::say("기록을 저장하지 못했습니다") } else { ui::say(&m) }
                self.show_open(i); panel::refresh();
            }
        }
        overlay::refresh();
    }
    /// 회색 쪽은 조용히 채점만 한다. 알림을 켜 두었으면 띠와 짧은 소리로만 알리고 매수·매도 색은 쓰지 않는다.
    fn tell_gray(&self, n: Note, t: f64, clock: &str) {
        let (i, s) = (n.sig.part, n.sig.side); let up = s == Side::Buy;
        if matches!(n.what, What::Done(_)) { if !book(|b| b.save(&n, clock, &model())) { ui::say("기록을 저장하지 못했습니다") } panel::refresh(); return }
        board(|b| if let Some(g) = b.stage(i) && g.shows(s, &n.sig.text[0]) { g.set_passed(s, false) });
        if n.what != What::Passed(false) {
            if auto() >= 0 { watch(|w| w.nudge(i)) }
            if gray() { let m = format!("{} {} · 진입 자리 아님", n.sig.text[0], if up { "돌파, 상승 주의" } else { "이탈, 하락 주의" }); board(|b| if let Some(g) = b.stage(i) { g.flash(m.clone(), None, t) }); if sound() { ui::tick() } ui::say(&m) }
        }
        overlay::refresh();
    }
    fn show_open(&self, i: usize) {
        // 채점하고 있는 회색 선이 새 분석에도 그대로 나왔으면 이미 넘은 것으로 적는다
        for (s, p) in book(|b| b.crossed(i).into_iter().map(|s| (s.side, s.text[0].clone())).collect::<Vec<_>>()) { board(|b| if let Some(g) = b.stage(i) && g.shows(s, &p) { g.set_passed(s, false) }) }
        let Some(h) = capture::latest().map(|f| f.h as f64) else { return }; let (py, ph) = board(|b| b.span(i, h));
        let v = self.tracks.borrow().get(&i).map(|(k, _)| { let y = |p: f64| ((k.y(p) - py) / ph).clamp(0.0, 1.0); book(|b| b.open(i).into_iter().map(|s| Open { side: s.side, at: [(y(s.entry), s.text[0].clone()), (y(s.goal), s.text[1].clone()), (y(s.stop), s.text[2].clone())] }).collect()) }).unwrap_or_default();
        board(|b| if let Some(g) = b.stage(i) { g.set_open(v) })
    }
    /// 신호가 나온 순간의 차트를 그림과 함께 남긴다. 계좌 같은 다른 정보가 들어가지 않게 차트와 가격 축만 자른다.
    fn keep(&self, i: usize, f: Arc<Frame>, to: std::path::PathBuf, t: f64) {
        let Some(p) = board(|b| b.plan(i)) else { return };
        let mut c = Canvas::new(f.w, f.h, 1); let raw = f.crop(0, 0, f.w, f.h); c.buf.copy_from_slice(raw.raw()); board(|b| c.draw(b, f.w as f64, f.h as f64, t + 1.0));
        let (x, y) = (p.area.0.max(0.0) as usize, (p.area.1 - 10.0).max(0.0) as usize); let w = (p.area.2 + (p.pane.2 * 0.1).max(80.0)).min(p.pane.0 + p.pane.2 - p.area.0) as usize;
        let cut = Frame::shrink(&c.buf, f.w * 4, f.w, f.h, usize::MAX, 0).crop(x, y, w, p.area.3 as usize + 20);
        std::thread::spawn(move || { let _ = std::fs::write(to, cut.png()); });
    }
    /// 더는 가격을 따라갈 수 없는 차트. 진입했던 신호는 확인 못 한 것으로 남긴다.
    fn lost(&self, i: usize, t: f64) { self.tracks.borrow_mut().remove(&i); for n in book(|b| b.drop_part(i, t)) { self.tell(n, t) } }
    fn forget(&self) { self.tracks.borrow_mut().clear(); let t = now(); for n in book(|b| b.drop_all(t)) { self.tell(n, t) } }

    fn abort(&self) {
        if self.turn.take().is_some() && let Some(e) = &*self.engine.borrow() { e.cancel() }
        board(|b| b.clear(now())); overlay::refresh();
    }

    /// which 가 없으면 모든 차트. find 면 차트 배치부터 다시 찾는다.
    fn analyze(&self, which: Option<Vec<usize>>, find: bool) {
        if !self.sharing.get() || self.turn.get().is_some() { return }
        let Some(f) = capture::latest() else { ui::say("화면을 받는 중"); return };
        let e = self.engine.borrow();
        let Some(e) = &*e else { self.last.set(now()); ui::say("API 키를 먼저 넣어 주세요"); return };
        if overlay::hidden() { overlay::hide(false) }
        let (t, d) = (now(), f.digest());
        self.last.set(t); self.last_id.set(f.id);
        ui::say("분석 중");
        let jobs = board(|b| match &which { Some(w) => b.again(f, w, t), None => b.begin(f, find, t) });
        watch(|w| w.began(which.as_deref(), board(|b| b.len()), &d, t)); self.sent.replace(Some(d));
        self.turn.set(Some(e.analyze(jobs)));
    }

    fn event(&self, turn: u64, part: usize, e: Event) {
        if self.turn.get() != Some(turn) { return }
        match board(|b| b.event(part, e, now())) {
            Step::Go => {}
            Step::Launch(jobs) => {
                self.forget();
                ui::say(&format!("차트 {}개 분석 중", jobs.len()));
                // 차트를 찾는 데 쓴 그 화면을 기준으로 삼는다
                if let Some(d) = &*self.sent.borrow() { watch(|w| w.began(None, board(|b| b.len()), d, now())) }
                if let Some(e) = &*self.engine.borrow() { self.turn.set(Some(e.analyze(jobs))) }
            }
            Step::Done(r) => {
                self.turn.set(None);
                let good = board(|b| b.good().to_vec()); let mut ran = vec![];
                if r.is_ok() { self.fails.set(0); self.rest.set(0.0); self.good.replace(platform::clock()[11..16].to_string()); panel::good(); }
                let mut bad = vec![]; for i in 0..board(|b| b.len()) { if watch(|w| w.running(i)) { if !good.contains(&i) { bad.push(i); continue } ran.push(i); let p = board(|b| b.prices(i)); watch(|w| w.ended(i, p)) } }
                self.lock(&ran);
                match r {
                    Err(m) => {
                        let (k, a, mut b) = explain(ai(), &m); let n = self.fails.get() + 1; if k == Trouble::Broken && n >= 3 { b = format!("{} 프로그램을 최신 버전으로 올려 주세요", ai().tool()) } self.fails.set(n); self.rest.set(now() + if k == Trouble::Limit { 600.0 } else { (5.0 * 2f64.powi(n.min(6) as i32)).min(300.0) });
                        let old = self.good.borrow(); ui::log(&m); panel::trouble(&if old.is_empty() { a } else { format!("{a} · 그림은 {old} 것") }, &b);
                        let at = self.rest.get(); watch(|w| w.retry(&bad, at));
                        match k { Trouble::Login if !uses_api() => panel::need_login(), Trouble::Missing | Trouble::Broken if !uses_api() => panel::check(), Trouble::Key => panel::bad_key(), Trouble::Allow(n) => panel::need(n), _ => {} }
                    }
                    Ok(s) if s.charts == 0 => ui::say("차트를 찾지 못했습니다"),
                    Ok(s) if s.count == 0 => ui::say("그릴 내용을 받지 못했습니다"),
                    Ok(s) if s.charts > 1 => ui::say(&format!("차트 {}개 분석 완료 · {:.1}초", s.charts, s.total)),
                    Ok(s) => ui::say(&format!("분석 완료 · {:.1}초", s.total)),
                }
            }
        }
    }

    fn reload(&self) {
        self.rest.set(0.0); self.fails.set(0);
        self.forget(); self.abort();
        if let Some(e) = self.engine.take() { e.close() }
        *self.engine.borrow_mut() = make_engine();
        ui::say(if self.engine.borrow().is_some() { "설정을 바꿨습니다" } else { "API 키를 먼저 넣어 주세요" });
        if self.sharing.get() { watch(|w| w.reset(Some(now()))) }
    }
}

/// 연결을 다시 준비한다. 설정을 바꾼 것이 아니라 알리지 않는다.
/// 막혔던 연결이 풀리면 기다리지 않고 바로 다시 분석한다
pub fn resume() { CORE.with(|c| { c.rest.set(0.0); c.fails.set(0); if c.sharing.get() && c.turn.get().is_none() && auto() >= 0 { watch(|w| w.reset(Some(now()))) } }) }
pub fn renew() { CORE.with(|c| { if c.turn.get().is_none() { if let Some(e) = c.engine.take() { e.close() } *c.engine.borrow_mut() = make_engine(); c.rest.set(0.0) } }) }
fn make_engine() -> Option<Engine> {
    let mode = if uses_api() { Mode::Api(settings::key()?) } else { Mode::Cli(ai()) };
    let e = Engine::new(model(), mode, Arc::new(|t, p, e| on_main(move || CORE.with(|c| c.event(t, p, e)))));
    e.warm(); Some(e)
}
