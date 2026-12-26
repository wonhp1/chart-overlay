//! 차트 위에 그려지는 그림 전체. 시간(now)만 넣으면 그 순간의 장면을 그린다.
//! 커서가 도형을 직접 긋는 연출은 swarm-cursors 에서 착안했고, 코드는 새로 썼다.
use crate::geom::{Face, INK, P, R, Rgb, WHITE};
use crate::platform::draw::{Ctx, text_size};
use crate::ops::{Kind, Op, Pt, number, reward};
use crate::score::Side;
use std::sync::atomic::{AtomicU32, Ordering};

struct Shape { op: Op, start: f64, dur: f64, stale: bool, die: Option<f64> }
struct Move { t0: f64, t1: f64, from: Pt, pts: Vec<Pt>, travel: bool }
struct Agent { name: &'static str, color: Rgb, pos: Pt, moves: Vec<Move>, free: f64 }
/// 돌파나 결과를 잠깐 크게 알리는 띠
struct Flash { text: String, side: Option<Side>, t: f64 }
/// 진입해서 결과를 기다리는 신호. (높이, 가격 글자)를 진입, 목표, 손절 순서로 둔다.
#[derive(Clone, Debug, PartialEq)] pub struct Open { pub side: Side, pub at: [(f64, String); 3] }

pub struct Stage { shapes: Vec<Shape>, agents: Vec<Agent>, running: bool, ended: f64, began: f64, area: (f64, f64, f64, f64), known: bool, held: Vec<Op>, flash: Option<Flash>, open: Vec<Open>, light: bool, slide: (f64, f64), edge: Option<f64>, passed: [Option<bool>; 2], small: bool }

/// 손익비가 이보다 작으면 관망으로 표시한다 (100 배 한 값)
pub static MIN_RR: AtomicU32 = AtomicU32::new(100);
pub fn min_rr() -> f64 { MIN_RR.load(Ordering::Relaxed) as f64 / 100.0 }

// 색 하나에 뜻 하나. 빨강과 파랑은 매수·매도에만 쓴다.
const RED: Rgb = (0.96, 0.29, 0.33);        // 매수
const BLUE: Rgb = (0.25, 0.56, 1.0);        // 매도
const YELLOW: Rgb = (0.98, 0.80, 0.27);     // 목표가 (긴 점선)
const GREEN: Rgb = (0.20, 0.74, 0.60);      // 지지·저항
const VIOLET: Rgb = (0.66, 0.55, 0.96);     // 추세·패턴
const GRAY: Rgb = (0.70, 0.73, 0.78);       // 구간, 거래량 같은 참고 표시와 예상 경로, 관망
const STOP: Rgb = WHITE;                    // 손절가 (흰 짧은 점선)
// 표는 흰 글자가 잘 읽히게 어두운 색을 쓴다
const BUY: Rgb = (0.79, 0.15, 0.20);
const SELL: Rgb = (0.12, 0.36, 0.80);
const FADE: f64 = 0.3;
const FLASH: f64 = 6.0;

/// 흰 바탕에서는 흰색과 옅은 회색이 묻혀 어두운 색으로 바꾼다
fn on_light(c: Rgb) -> Rgb { if c == STOP { (0.10, 0.11, 0.14) } else if c == GRAY { (0.42, 0.45, 0.50) } else { c } }
fn color(op: &Op) -> Rgb {
    match op.kind {
        Kind::Up => RED,
        Kind::Down => BLUE,
        Kind::GoalUp | Kind::GoalDown => YELLOW,
        Kind::StopUp | Kind::StopDown => STOP,
        Kind::Resist | Kind::Support => GREEN,
        Kind::Trend | Kind::Pattern => VIOLET,
        _ => GRAY,
    }
}
fn is_stop(op: &Op) -> bool { matches!(op.kind, Kind::StopUp | Kind::StopDown) }
fn is_entry(op: &Op) -> bool { matches!(op.kind, Kind::Up | Kind::Down) }
fn ease(t: f64) -> f64 { 1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3) }
fn dist(a: Pt, b: Pt) -> f64 { (a.0 - b.0).hypot(a.1 - b.1) }
fn lerp(a: Pt, b: Pt, k: f64) -> Pt { (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k) }

/// 꺾은선의 앞쪽 p 비율만큼
fn along(pts: &[Pt], p: f64) -> Vec<Pt> {
    let total: f64 = pts.windows(2).map(|w| dist(w[0], w[1])).sum();
    if p >= 1.0 || total == 0.0 { return pts.to_vec() }
    let (mut left, mut out) = (total * p.max(0.0), vec![pts[0]]);
    for w in pts.windows(2) {
        let s = dist(w[0], w[1]);
        if left >= s { out.push(w[1]); left -= s } else { out.push(lerp(w[0], w[1], left / s)); break }
    }
    out
}

impl Stage {
    pub fn new() -> Self {
        let a = |name, color, pos| Agent { name, color, pos, moves: vec![], free: 0.0 };
        Stage { shapes: vec![], running: false, ended: -10.0, began: 0.0, area: (0.12, 0.15, 0.82, 0.70), held: vec![], known: false, flash: None, open: vec![], light: false, slide: (1.0, 0.0), edge: None, passed: [None; 2], small: false,
            agents: vec![a("지지·저항", GREEN, (0.3, 0.3)), a("추세", VIOLET, (0.5, 0.6)), a("신호", GRAY, (0.65, 0.35)), a("목표가", YELLOW, (0.8, 0.5)), a("매수", RED, (0.8, 0.4)), a("매도", BLUE, (0.8, 0.6))] }
    }

    pub fn begin(&mut self, now: f64) {
        self.running = true; self.began = now; self.held.clear(); self.slide = (1.0, 0.0);
        for s in &mut self.shapes { if s.die.is_none() { s.stale = true } }
        for a in &mut self.agents { a.moves.clear(); a.free = now }
    }

    pub fn add(&mut self, mut op: Op, now: f64) {
        // 분석하는 동안 가격 축이 움직였으면 AI 가 본 옛 자리를 새 자리로 옮긴다
        if self.slide != (1.0, 0.0) && !matches!(op.kind, Kind::Chart | Kind::Name) { let (k, t) = self.slide; let f = |v: f64| if v <= 0.0 || v >= 1.0 { v } else { (v * k + t).clamp(0.0, 1.0) }; for p in op.pts.iter_mut().chain(&mut op.touch) { p.1 = f(p.1) } if let Some(e) = &mut op.entry { e.y = f(e.y) } }
        // 매수·매도와 손절가는 먼저 받아도 들고 있다가 나머지가 다 그려진 뒤 마지막에 긋는다
        if op.entry.is_some() { self.held.push(op) } else { self.put(op, now, now) }
    }

    /// after 전에는 긋기 시작하지 않는다
    fn put(&mut self, op: Op, now: f64, after: f64) {
        let who = match op.kind { Kind::None => return, Kind::Trend | Kind::Pattern => 1, Kind::Mark => 2, Kind::GoalUp | Kind::GoalDown => 3, Kind::Up | Kind::StopUp => 4, Kind::Down | Kind::StopDown => 5, _ => 0 };
        let mut op = op;
        // 목표가와 손절가 선은 차트 오른쪽 여백에서 시작해 화면 끝까지 간다
        if op.goal.is_some() || is_stop(&op) { let y = op.pts[0].1; op.pts = vec![(self.across(if is_stop(&op) { 0.8 } else { 0.72 }), y), (self.right(), y)] }
        if op.kind == Kind::Chart { self.known = true; self.area = (op.pts[0].0, op.pts[0].1, op.pts[1].0, op.pts[1].1) }
        if let Some(s) = self.shapes.iter_mut().find(|s| s.stale && s.op.same(&op)) { s.op = op; s.stale = false; return }
        // 영역과 이름은 커서를 쓰지 않는다. 첫 지지·저항선이 그만큼 빨리 나온다.
        if matches!(op.kind, Kind::Chart | Kind::Name) { self.shapes.push(Shape { op, start: now, dur: 0.15, stale: false, die: None }); return }
        let track = if op.kind == Kind::Mark { vec![op.pts[0]; 2] } else if is_entry(&op) { let y = op.entry.as_ref().unwrap().y; vec![(self.entry_from(), y), (self.right(), y)] } else { op.pts.clone() };
        let t0 = after.max(self.agents[who].free);
        let from = self.position(who, t0);
        let hurry = 1.0 / (1.0 + 3.0 * (t0 - after));     // 밀리면 빨리 긋는다
        let travel = (0.07 + 0.11 * dist(track[0], from).min(1.0)) * hurry;
        let dur = if op.kind == Kind::Mark { 0.15 } else { 0.22 } * hurry;
        let a = &mut self.agents[who];
        a.moves.push(Move { t0, t1: t0 + travel, from, pts: vec![from, track[0]], travel: true });
        a.pos = *track.last().unwrap(); a.free = t0 + travel + dur;
        a.moves.push(Move { t0: t0 + travel, t1: a.free, from: track[0], pts: track, travel: false });
        self.shapes.push(Shape { op, start: t0 + travel, dur, stale: false, die: None });
    }

    /// 다음 분석에 이어 줄 가격. 손절가는 새 봉을 보고 매번 다시 정한다.
    pub fn goals(&self) -> Vec<(Kind, String)> {
        self.live().filter(|o| !is_stop(o)).filter_map(|o| o.price().map(|p| (o.kind, p.to_string()))).collect()
    }
    fn live(&self) -> impl Iterator<Item = &Op> { self.shapes.iter().filter(|s| s.die.is_none()).map(|s| &s.op) }
    pub fn find(&self, k: Kind) -> Option<&Op> { self.live().find(|o| o.kind == k) }

    /// 진입가, 목표가, 손절가로 구한 손익비. 가격이 안 보이는 차트는 높이로 잰다.
    pub fn ratio(&self, side: Side) -> Option<f64> {
        let (e, g, s) = if side == Side::Buy { (Kind::Up, Kind::GoalUp, Kind::StopUp) } else { (Kind::Down, Kind::GoalDown, Kind::StopDown) };
        let (e, g, s) = (self.find(e)?.entry.as_ref()?, self.find(g)?, self.find(s)?.entry.as_ref()?);
        match (number(&e.price), number(&g.goal.as_ref()?.price), number(&s.price)) { (Some(e), Some(g), Some(s)) => reward(e, g, s), _ => reward(e.y, g.pts[0].1, s.y) }
    }
    /// 목표가와 손절가가 다 있는데 손익비가 기준보다 작으면 들어가지 않는 자리다
    pub fn wait(&self, side: Side) -> bool { self.ratio(side).is_some_and(|r| r < min_rr()) }

    /// 실패했을 때는 이전 그림을 그대로 둔다. 마지막 선까지 다 그어지는 시각을 돌려준다.
    pub fn end(&mut self, now: f64, ok: bool) -> f64 {
        self.running = false; if ok { self.passed = [None; 2] }
        let mut held = std::mem::take(&mut self.held); held.sort_by_key(|o| is_entry(o));     // 손절가 다음에 매수·매도
        for stops in [true, false] {
            let after = self.agents.iter().map(|a| a.free).fold(now, f64::max);
            for op in held.iter().filter(|o| is_stop(o) == stops) { if ok { self.put(op.clone(), now, after) } }
        }
        self.ended = self.agents.iter().map(|a| a.free).fold(now, f64::max);
        for s in &mut self.shapes { if s.stale { if ok { s.die = Some(now) } s.stale = false } }
        self.ended
    }

    pub fn clear(&mut self, now: f64) { self.known = false; self.edge = None; self.passed = [None; 2]; self.flash = None; self.open.clear(); for s in &mut self.shapes { if s.die.is_none() { s.die = Some(now); s.stale = false } } }

    /// 돌파나 결과를 알린다. side 가 있으면 매수·매도 색으로 화면 테두리까지 밝힌다.
    pub fn flash(&mut self, text: String, side: Option<Side>, now: f64) { self.flash = Some(Flash { text, side, t: now }) }
    /// 진입한 뒤 결과를 기다리는 신호
    pub fn set_open(&mut self, v: Vec<Open>) { self.open = v }
    /// 이미 넘어갔거나(거짓) 신호가 끝난(참) 쪽
    pub fn set_passed(&mut self, side: Side, over: bool) { self.passed[side as usize] = Some(over) }
    /// 지금 그려진 그쪽 선이 이 가격인지
    pub fn shows(&self, side: Side, price: &str) -> bool { self.find(if side == Side::Buy { Kind::Up } else { Kind::Down }).and_then(|o| o.price()) == Some(price) }
    pub fn set_small(&mut self, on: bool) { self.small = on }
    pub fn set_light(&mut self, on: bool) { self.light = on }
    fn is_open(&self, side: Side) -> bool { self.open.iter().any(|o| o.side == side) }
    /// 가격 축이 움직였을 때 그림을 새 자리로 옮긴다. at 은 가격을, y 는 높이를 새 높이로 바꾼다.
    pub fn remap(&mut self, at: impl Fn(f64) -> f64, y: impl Fn(f64) -> f64) {
        let fit = |v: f64| v.clamp(0.0, 1.0);
        for o in &mut self.open { for q in &mut o.at { q.0 = fit(number(&q.1).map_or_else(|| y(q.0), &at)) } }
        let (t, k) = (y(0.0), y(1.0) - y(0.0)); self.slide = (self.slide.0 * k, self.slide.1 * k + t);
        for op in self.shapes.iter_mut().map(|s| &mut s.op).chain(&mut self.held) {
            if matches!(op.kind, Kind::Chart | Kind::Name) { continue }
            for p in op.pts.iter_mut().chain(&mut op.touch) { p.1 = fit(y(p.1)) }
            if let Some(e) = &mut op.entry { e.y = fit(number(&e.price).map_or_else(|| y(e.y), &at)); let v = e.y; if is_stop(op) { for p in &mut op.pts { p.1 = v } } }
            if let Some(v) = op.goal.as_ref().and_then(|g| number(&g.price)) { for p in &mut op.pts { p.1 = fit(at(v)) } }
        }
    }

    /// 캔들이 그려진 자리. 아직 분석 결과를 받지 못했으면 모른다.
    pub fn area(&self) -> Option<R> { let a = self.area; self.known.then_some(R { x: a.0, y: a.1, w: a.2 - a.0, h: a.3 - a.1 }) }
    /// 마지막 선까지 다 그어지는 시각
    pub fn drawn(&self) -> f64 { self.ended }

    pub fn animating(&self, now: f64) -> bool {
        self.running || now < self.ended + 0.8 || self.flash.as_ref().is_some_and(|f| now < f.t + FLASH + 0.2) || self.shapes.iter().any(|s| s.die.is_some() || now < s.start + s.dur + 0.3)
    }

    fn position(&self, i: usize, t: f64) -> Pt {
        let a = &self.agents[i];
        let Some(m) = a.moves.iter().rev().find(|m| m.t0 <= t).filter(|m| t <= m.t1) else { return a.pos };
        let p = ease((t - m.t0) / (m.t1 - m.t0).max(0.001));
        if !m.travel { return *along(&m.pts, p).last().unwrap() }
        let (f, q, u) = (m.from, m.pts[1], 1.0 - p);    // 살짝 휘어서 이동한다
        let c = ((f.0 + q.0) / 2.0 - (q.1 - f.1) * 0.15, (f.1 + q.1) / 2.0 + (q.0 - f.0) * 0.15);
        (u * u * f.0 + 2.0 * u * p * c.0 + p * p * q.0, u * u * f.1 + 2.0 * u * p * c.1 + p * p * q.1)
    }

    /// 선과 표가 끝나는 가로 위치. 가격 축의 숫자와 현재가, 그 옆의 호가창은 가리지 않는다.
    fn right(&self) -> f64 { self.edge.unwrap_or(if self.known { self.area.2 } else { 1.0 }) }
    /// 가격 축이 시작되는 가로 위치. 현재가 상자를 찾은 뒤에 안다.
    pub fn set_edge(&mut self, x: f64) { if x > self.across(0.6) && x <= 1.0 { self.edge = Some(x) } }
    /// 표가 끝나는 가로 위치. 가격이 선을 넘는 순간을 가리지 않게 마지막 봉 왼쪽에 둔다.
    fn shelf(&self) -> f64 { let last = [Kind::Up, Kind::Down].into_iter().find_map(|k| Some(self.find(k)?.pts[0].0)).unwrap_or(1.0); if last > self.across(0.5) { self.right().min(last) } else { self.right() } }
    fn across(&self, k: f64) -> f64 { self.area.0 + (self.area.2 - self.area.0) * k }
    /// 매수·매도 선이 시작되는 가로 위치
    fn entry_from(&self) -> f64 { self.across(0.6) }
    fn side(op: &Op) -> Option<Side> { match op.kind { Kind::Up | Kind::StopUp => Some(Side::Buy), Kind::Down | Kind::StopDown => Some(Side::Sell), _ => None } }
    /// 목표가까지 넣어 어느 쪽 신호에 딸린 것인지
    fn part(op: &Op) -> Option<Side> { match op.kind { Kind::GoalUp => Some(Side::Buy), Kind::GoalDown => Some(Side::Sell), _ => Self::side(op) } }

    /// 신호가 끝났거나, 손익비는 좋은데 이미 넘어가 늦은 쪽. 목표가와 손절가를 뺀다.
    fn bare(&self, op: &Op) -> bool { Self::part(op).is_some_and(|s| self.passed[s as usize].is_some_and(|over| over || !self.wait(s))) }

    /// 왼쪽 위 원점 좌표계에 그린다
    pub fn draw(&mut self, c: Ctx, w: f64, h: f64, now: f64) {
        self.shapes.retain(|s| s.die.is_none_or(|d| now <= d + FADE));
        c.setup();
        let to = |p: Pt| P { x: p.0 * w, y: p.1 * h };
        let fade = |s: &Shape| s.die.map_or(1.0, |d| (1.0 - (now - d) / FADE).max(0.0));
        let waits = [Side::Buy, Side::Sell].map(|s| self.wait(s) || self.passed[s as usize].is_some());
        let wait = |op: &Op| Self::part(op).is_some_and(|s| waits[s as usize]);
        let small = self.small;      // 작은 차트에는 꼭 필요한 것만 쓴다
        if self.running { self.scan(c, w, h, now) }
        // 매수·매도가 늘 맨 위에 오게 나머지를 먼저 그린다. 회색 쪽은 그보다도 먼저 그려 진한 쪽 선을 덮지 않는다.
        let live = || self.shapes.iter().filter(|s| !is_entry(&s.op) && wait(&s.op)).chain(self.shapes.iter().filter(|s| !is_entry(&s.op) && !wait(&s.op))).chain(self.shapes.iter().filter(|s| is_entry(&s.op))).filter(|s| now >= s.start && !((is_stop(&s.op) || s.op.goal.is_some()) && self.bare(&s.op)) && !Self::part(&s.op).is_some_and(|x| self.is_open(x))).map(|s| (s, ease((now - s.start) / s.dur)));
        // 지지·저항이 매수·매도나 목표가와 같은 가격이면 겹치는 부분은 긋지 않는다. 색이 섞이면 헷갈린다.
        let over: Vec<Pt> = live().filter_map(|(s, _)| if is_entry(&s.op) { s.op.entry.as_ref().map(|e| (self.entry_from(), e.y)) } else if s.op.goal.is_some() || is_stop(&s.op) { Some(s.op.pts[0]) } else { None }).collect();
        let cut = |op: &Op| if matches!(op.kind, Kind::Resist | Kind::Support) { over.iter().filter(|o| (o.1 - op.pts[0].1).abs() < 0.006).map(|o| o.0).fold(9.0, f64::min) } else { 9.0 };
        for (s, p) in live() {
            // 배경 설명은 흐리게 두어 매수·매도와 목표가가 먼저 보이게 한다
            let quiet = match s.op.kind { Kind::Trend | Kind::Pattern | Kind::Zone | Kind::Mark => 0.7, Kind::Resist | Kind::Support => 0.8, _ => 1.0 };
            c.layer(fade(s) * quiet, || self.shape(c, &s.op, p, &to, cut(&s.op), wait(&s.op)))
        }
        // 이름표는 선 위에 모아 그리고, 겹치면 비켜 놓는다. 매수·매도와 목표가 표가 자리를 먼저 잡는다.
        let mut taken = vec![];
        let notes = [Side::Buy, Side::Sell].map(|s| if small { String::new() } else { self.note(s) });
        let tags = tags(live().filter(|(s, p)| *p > 0.2 && !wait(&s.op)).map(|(s, p)| (&s.op, ((p - 0.2) / 0.5).min(1.0) * fade(s))), (self.shelf() * w - 6.0, h), &notes);
        // 진행 중인 신호의 표는 매수·매도 표에 덮이지 않게 그 자리를 피해 놓는다
        taken.extend(tags.iter().map(|t| t.r)); self.holding(c, w, h, &mut taken);
        for t in &tags { t.link(c) } for t in &tags { t.draw(c) }
        for rank in [true, false] {
            if !rank {     // 진한 쪽 손절가까지 자리를 잡은 다음에 회색 쪽을 놓는다
                let mut v: Vec<_> = live().filter(|(s, p)| *p > 0.3 && wait(&s.op)).map(|(s, _)| (&s.op, fade(s))).collect(); v.sort_by_key(|o| !is_entry(o.0));
                self.aside(c, w, h, &mut taken, &v); self.rest(c, w, h, now, &mut taken);
            }
            for (s, p) in live() { if is_stop(&s.op) == rank && !(is_stop(&s.op) && wait(&s.op)) && !(small && !is_stop(&s.op)) && p > 0.35 && !s.op.label.is_empty() && s.op.goal.is_none() && !is_entry(&s.op) && s.op.kind != Kind::Name && cut(&s.op) > s.op.pts[0].0 { label(c, &s.op, ((p - 0.35) / 0.4).min(1.0), fade(s), &to, (w, h), &mut taken, self.light) } }
        }
        // 커서는 제 선을 긋는 동안에만 보인다
        for (i, a) in self.agents.iter().enumerate() {
            let Some(from) = a.moves.first().map(|m| m.t0) else { continue }; if now < from { continue }
            let gone = if self.running { a.free + 0.25 } else { a.free.max(self.ended - 0.2) };
            let k = ((now - from) / 0.12).min(1.0) * (1.0 - (now - gone) / 0.35).clamp(0.0, 1.0);
            // 회색 쪽을 긋는 커서에 매수·매도 색과 이름을 쓰지 않는다
            let (name, col) = if i == 4 && self.wait(Side::Buy) || i == 5 && self.wait(Side::Sell) { ("참고", GRAY) } else { (a.name, a.color) };
            if k > 0.0 { cursor(c, to(self.position(i, now)), name, col, k) }
        }
        self.alarm(c, w, h, now, &taken);
    }

    /// 답을 기다리는 동안 차트를 훑고 지나가는 옅은 빛
    fn scan(&self, c: Ctx, w: f64, h: f64, now: f64) {
        let a = self.area; let k = ((now - self.began) / 1.6).fract(); let (x0, x1) = (a.0 * w, a.2 * w); let head = x0 + (x1 - x0 + 90.0) * k;
        for i in 0..15 { let x = head - 6.0 * i as f64; if x >= x0 && x + 6.0 <= x1 { c.pill(R { x, y: a.1 * h, w: 6.0, h: (a.3 - a.1) * h }, 0.0, GRAY, 0.11 * (1.0 - i as f64 / 15.0) * ((now - self.began) / 0.3).min(1.0)) } }
    }

    /// 매수·매도 표의 둘째 줄
    fn note(&self, side: Side) -> String {
        let stop = self.find(if side == Side::Buy { Kind::StopUp } else { Kind::StopDown }).and_then(|o| o.price()).unwrap_or_default();
        match self.ratio(side) {
            Some(r) if !stop.is_empty() => format!("손절 {stop} · 손익비 {:.1}", low(r)),
            Some(r) => format!("손익비 {:.1}", low(r)),
            None => String::new(),
        }
    }

    /// 선 왼쪽 끝에 붙는 한 줄 이름표. 선 높이를 지키고 가로로만 비킨다.
    fn chip(&self, c: Ctx, (w, h): (f64, f64), taken: &mut Vec<R>, (from, y): (f64, f64), t: &str, f: Face, (fill, bar, ink): (Rgb, Option<Rgb>, Rgb)) {
        let (a, y) = (self.across(from) * w, y * h); let z = text_size(t, f); let left = if bar.is_some() { 15.0 } else { 12.0 }; let (tw, th) = (z.0 + left + 11.0, z.1 + 9.0);
        let at = |k: usize| R { x: (a - tw - 6.0 - 24.0 * k as f64).max(4.0), y: (y - th / 2.0).clamp(4.0, (h - th - 4.0).max(4.0)), w: tw, h: th };
        let r = (0..20).map(at).find(|r| !taken.iter().any(|q| q.hits(r, 2.0))).unwrap_or(at(0));
        // 자리를 비켜 선에서 떨어졌으면 다른 표를 지나지 않게 끊어 가며 이어 준다
        if a - r.x - tw > 10.0 {
            let mut v: Vec<(f64, f64)> = taken.iter().filter(|q| q.y - 2.0 < y && y < q.y + q.h + 2.0 && q.x + q.w > r.x + tw && q.x < a).map(|q| (q.x - 3.0, q.x + q.w + 3.0)).collect(); v.push((a, a)); v.sort_by(|p, q| p.0.total_cmp(&q.0));
            let mut x = r.x + tw; for (p, q) in v { if p > x { c.line(&[P { x, y }, P { x: p, y }], if self.light { on_light(GRAY) } else { GRAY }, 0.6, 1.0, &[]) } x = x.max(q) }
        }
        shadow(c, r, 7.0); c.pill(r, 7.0, fill, 1.0); if let Some(b) = bar { c.pill(R { x: r.x + 6.0, y: r.y + 6.0, w: 3.0, h: r.h - 12.0 }, 1.5, b, 1.0) }
        c.text(t, r.x + left, r.y + (th - z.1) / 2.0, f, ink); taken.push(r);
    }
    /// 진입한 신호의 진입, 목표, 손절 선. 결과가 날 때까지 처음 값으로 남긴다. 표는 마지막 봉을 가리지 않게 선 왼쪽 끝에 둔다.
    fn holding(&self, c: Ctx, w: f64, h: f64, taken: &mut Vec<R>) {
        let stop = if self.light { on_light(STOP) } else { STOP };
        for o in &self.open {
            let (col, fill, mark) = if o.side == Side::Buy { (RED, BUY, "▲") } else { (BLUE, SELL, "▼") }; let name = o.side.name();
            let line = |from: f64, y: f64, col: Rgb, a: f64, wide: f64, dash: &[f64]| c.line(&[P { x: self.across(from) * w, y: y * h }, P { x: self.right() * w, y: y * h }], col, a, wide, dash);
            line(0.72, o.at[1].0, YELLOW, 1.0, 2.0, &[9.0, 7.0]); line(0.8, o.at[2].0, stop, 1.0, 1.8, &[2.0, 5.0]); line(0.6, o.at[0].0, col, 0.22, 8.0, &[]); line(0.6, o.at[0].0, col, 1.0, 3.0, &[]);
            self.chip(c, (w, h), taken, (0.6, o.at[0].0), &format!("{mark} {name} 진행 중 · {}", o.at[0].1), Face::Price, (fill, None, WHITE));
            self.chip(c, (w, h), taken, (0.72, o.at[1].0), &format!("{name} 목표 {}", o.at[1].1), Face::Price, (INK, Some(YELLOW), WHITE));
            self.chip(c, (w, h), taken, (0.8, o.at[2].0), &format!("{name} 손절 {}", o.at[2].1), Face::Price, (INK, Some(STOP), WHITE));
        }
    }
    /// 나온 신호가 모두 손익비 기준에 못 미치면 들어갈 자리가 없는 것이다
    fn resting(&self) -> bool {
        let all = [(Side::Buy, Kind::Up), (Side::Sell, Kind::Down)].map(|(s, k)| self.find(k).map(|_| self.wait(s)));
        self.open.is_empty() && all.iter().flatten().count() > 0 && all.iter().flatten().all(|w| *w)
    }
    /// 가운데에 크게 적는 관망. 두 기준선 사이에 두고 다른 표와 겹치면 위아래로 비킨다.
    fn rest(&self, c: Ctx, w: f64, h: f64, now: f64, taken: &mut Vec<R>) {
        if !self.resting() || now < self.ended { return }
        let y: Vec<f64> = [Kind::Up, Kind::Down].iter().filter_map(|k| Some(self.find(*k)?.entry.as_ref()?.y * h)).collect(); let mid = y.iter().sum::<f64>() / y.len().max(1) as f64;
        let (big, more) = ("관망", if self.small { String::new() } else { format!("{}손익비 {} 미만", if y.len() > 1 { "양쪽 모두 " } else { "" }, min_rr()) });
        let (a, b) = (text_size(big, Face::Big), if more.is_empty() { (0.0, 0.0) } else { text_size(&more, Face::Note) }); let (bw, bh) = (a.0.max(b.0) + 36.0, a.1 + b.1 + if more.is_empty() { 14.0 } else { 18.0 });
        let at = |k: usize| { let d = 14.0 * ((k + 1) / 2) as f64 * if k % 2 == 1 { -1.0 } else { 1.0 }; R { x: (self.across(0.5) * w - bw / 2.0).max(4.0), y: (mid - bh / 2.0 + d).clamp(4.0, (h - bh - 4.0).max(4.0)), w: bw, h: bh } };
        let r = (0..40).map(at).find(|r| !taken.iter().any(|t| t.hits(r, 4.0))).unwrap_or(at(0)); taken.push(r);
        c.layer(ease((now - self.ended) / 0.4), || {
            shadow(c, r, 11.0); c.pill(r, 11.0, INK, 0.90); c.edge(r, 11.0, GRAY, 0.55, 1.2);
            c.text(big, r.x + (bw - a.0) / 2.0, r.y + 7.0, Face::Big, WHITE); if !more.is_empty() { c.text(&more, r.x + (bw - b.0) / 2.0, r.y + 9.0 + a.1, Face::Note, GRAY) }
        });
    }
    /// 손익비가 나쁘거나 이미 넘어간 쪽. 들어갈 자리가 아니니 매수·매도라는 말 없이 최근 봉을 가리지 않게 작게 적는다. 목표가와 손절가도 회색으로 자리와 가격을 알린다.
    fn aside(&self, c: Ctx, w: f64, h: f64, taken: &mut Vec<R>, ops: &[(&Op, f64)]) {
        for (op, alpha) in ops {
            let Some(side) = Self::part(op) else { continue }; let up = side == Side::Buy; let gone = self.passed[side as usize];
            let (from, t) = if let (true, Some(e)) = (is_entry(op), &op.entry) {
                    let at = if e.price.is_empty() { if up { "저항선" } else { "지지선" } } else { &e.price };
                    (0.6, if let Some(over) = gone { format!("{at} {}", if over { "신호 끝남" } else { "이미 넘음" }) } else { format!("{at} {}{}", if up { "돌파 시 상승 주의" } else { "이탈 시 하락 주의" }, self.ratio(side).map_or(String::new(), |r| format!(" · 손익비 {:.1}", low(r)))) })
                } else {
                    let from = (op.pts[0].0 - self.area.0) / (self.area.2 - self.area.0).max(0.01); let way = if up { "상승" } else { "하락" };
                    let y = op.pts[0].1; let out = if y <= 0.003 { " · 화면 위쪽" } else if y >= 0.997 { " · 화면 아래쪽" } else { "" };
                    (from, if let Some(g) = &op.goal { format!("{way} 목표 {}{}{out}", g.price, if self.small { String::new() } else { format!("  {:+.2}%", g.rate) }) } else { format!("{way} 쪽 손절 {}{out}", op.price().unwrap_or_default()) })
                };
            let y = op.entry.as_ref().map_or(op.pts[0].1, |e| e.y);
            c.layer(*alpha, || self.chip(c, (w, h), taken, (from, y), &t, Face::Label, (INK, Some(GRAY), (0.80, 0.82, 0.86))));
        }
    }

    /// 돌파한 순간 차트 테두리와 가운데 위 띠로 알린다
    fn alarm(&self, c: Ctx, w: f64, h: f64, now: f64, taken: &[R]) {
        let Some(f) = &self.flash else { return }; let t = now - f.t; if !(0.0..FLASH).contains(&t) { return }
        let a = (t / 0.15).min(1.0) * ((FLASH - t) / 0.4).min(1.0);
        if let Some(s) = f.side && t < 2.4 {
            let k = (0.5 + 0.5 * (t * std::f64::consts::TAU / 0.8).cos()) * ((2.4 - t) / 0.4).min(1.0); let col = if s == Side::Buy { RED } else { BLUE };
            for (d, a, n) in [(1.5, 1.0, 3.0), (5.0, 0.22, 4.0), (9.0, 0.08, 4.0)] { c.edge(R { x: d, y: d, w: w - 2.0 * d, h: h - 2.0 * d }, 8.0, col, k * a, n) }
        }
        // 다른 표를 덮지 않는 높이를 위에서부터 찾는다
        let s = text_size(&f.text, Face::Entry); let at = |k: usize| R { x: ((self.area.0 + self.area.2) / 2.0 * w - s.0 / 2.0 - 18.0).max(6.0), y: self.area.1 * h + 10.0 + 28.0 * k as f64, w: s.0 + 36.0, h: 40.0 };
        let mut r = (0..8).map(at).find(|r| !taken.iter().any(|t| t.hits(r, 4.0))).unwrap_or(at(0)); r.y -= 8.0 * (1.0 - ease(t / 0.2));
        c.layer(a, || {
            shadow(c, r, 10.0); c.pill(r, 10.0, match f.side { Some(Side::Buy) => BUY, Some(Side::Sell) => SELL, None => INK }, 1.0); if f.side.is_none() { c.edge(r, 10.0, GRAY, 0.5, 1.0) }
            c.text(&f.text, r.x + 18.0, r.y + (40.0 - s.1) / 2.0, Face::Entry, WHITE);
        });
    }

    fn shape(&self, c: Ctx, op: &Op, p: f64, to: &dyn Fn(Pt) -> P, cut: f64, wait: bool) {
        let col = if wait { GRAY } else { color(op) }; let col = if self.light { on_light(col) } else { col }; let gray = if self.light { on_light(GRAY) } else { GRAY };
        let pts: Vec<P> = along(&op.pts, p).into_iter().map(to).collect();
        let end = to((self.right(), 0.0)).x; let reach = |v: &[P]| { let mut v = v.to_vec(); if p >= 1.0 && let Some(q) = v.last_mut() { q.x = end } v };
        let dot = |q: P, r: f64| { c.disc(q, r + 0.8, INK, 0.8); c.ring(q, r, col, 1.0, 1.4) };
        match op.kind {
            Kind::None | Kind::Chart | Kind::Name => {}
            Kind::Resist | Kind::Support => {
                let head = pts.last().unwrap().x;
                let (a, b) = (pts[0], P { x: head.min(to((cut, 0.0)).x), y: pts[0].y });
                if b.x > a.x { c.line(&[a, b], col, 1.0, 1.4, &[]) }
                for t in op.touch.iter().map(|t| to(*t)) { if t.x <= head { dot(t, 3.2) } }
            }
            Kind::Trend => {
                c.line(&pts, col, 1.0, 1.6, &[]);
                for q in &op.pts { if p >= 1.0 { dot(to(*q), 3.0) } }
                // 최근까지 이어진 추세만 차트 오른쪽 끝까지 점선으로 연장. 지난 구간까지 늘리면 화면이 어지럽다.
                if p >= 1.0 && op.pts[1].0 > self.across(0.7) {
                    let (a, b, z) = (op.pts[0], op.pts[1], self.area);
                    let k = (b.1 - a.1) / (b.0 - a.0);
                    let (mut x, mut y) = (z.2, b.1 + k * (z.2 - b.0));
                    if y < z.1 || y > z.3 { y = y.clamp(z.1.min(z.3), z.3); x = b.0 + (y - b.1) / k }
                    if x > b.0 { c.line(&[to(b), to((x, y))], col, 0.7, 1.2, &[2.0, 5.0]) }
                }
            }
            Kind::Zone => { let (a, b) = (to(op.pts[0]), to(op.pts[1])); let r = R { x: a.x, y: a.y, w: (b.x - a.x) * p, h: (b.y - a.y).max(1.0) }; c.pill(r, 4.0_f64.min(r.w / 2.0).min(r.h / 2.0), col, 0.13) }
            Kind::Pattern => { c.line(&pts, col, 0.9, 1.3, &[]); for q in &pts[..pts.len() - (p < 1.0) as usize] { dot(*q, 2.4) } }
            Kind::Mark => { let (q, r) = (to(op.pts[0]), 11.0 + 14.0 * (1.0 - p)); c.ring(q, r, INK, 0.4, 3.0); c.ring(q, r, col, 1.0, 1.4) }
            Kind::GoalUp | Kind::GoalDown => c.line(&reach(&pts), col, 1.0, if wait { 1.3 } else { 2.0 }, &[9.0, 7.0]),
            Kind::StopUp | Kind::StopDown => c.line(&reach(&pts), col, 0.95, if wait { 1.3 } else { 1.6 }, &[2.0, 5.0]),
            Kind::Up | Kind::Down => {
                if let Some(e) = &op.entry {    // 매수·매도 기준선
                    let (a, b) = (to((self.entry_from(), e.y)), to((self.right(), e.y)));
                    let line = [a, P { x: a.x + (b.x - a.x) * p, y: a.y }];
                    if !wait { c.line(&line, col, 0.22, 8.0, &[]) }
                    c.line(&line, col, 1.0, if wait { 1.2 } else { 3.0 }, &[]);
                }
                if wait { return }
                // 예상 경로도 가격 축 앞에서 끝나게 가로로 줄인다
                let (x0, end) = (op.pts[0].0, op.pts.iter().map(|q| q.0).fold(0.0, f64::max)); let k = if end > self.right() && end > x0 { ((self.right() - x0) / (end - x0)).clamp(0.0, 1.0) } else { 1.0 };
                let pts: Vec<P> = along(&op.pts.iter().map(|q| (x0 + (q.0 - x0) * k, q.1)).collect::<Vec<_>>(), p).into_iter().map(to).collect();
                if (self.right() - x0) * (to((1.0, 0.0)).x - to((0.0, 0.0)).x) < 24.0 { return }     // 마지막 봉이 축에 붙어 있으면 그릴 자리가 없다
                c.line(&pts, gray, 0.75, 1.3, &[2.0, 5.0]);
                if let [.., b, e] = pts[..] {
                    let a = (e.y - b.y).atan2(e.x - b.x);
                    let w = |d: f64| P { x: e.x - 8.0 * (a + d).cos(), y: e.y - 8.0 * (a + d).sin() };
                    c.line(&[w(-0.5), e, w(0.5)], gray, 0.75, 1.3, &[]);
                }
            }
        }
    }
}

/// 0.98 이 1.0 으로 보이지 않게 내림한다
fn low(r: f64) -> f64 { (r * 10.0 + 1e-6).floor() / 10.0 }
fn shadow(c: Ctx, r: R, rad: f64) { for i in 1..4 { let d = i as f64; c.pill(R { x: r.x - d, y: r.y - d + 2.0, w: r.w + 2.0 * d, h: r.h + 2.0 * d }, rad + d, (0.0, 0.0, 0.0), 0.10) } }

fn label(c: Ctx, op: &Op, p: f64, alpha: f64, to: &dyn Fn(Pt) -> P, size: (f64, f64), taken: &mut Vec<R>, light: bool) {
    let text = match op.kind { Kind::StopUp => format!("매수 손절 {}", op.price().unwrap_or_default()), Kind::StopDown => format!("매도 손절 {}", op.price().unwrap_or_default()), _ => op.label.clone() };
    let ts = text_size(&text, Face::Label);
    let (w, h) = (ts.0 + 20.0, 20.0);
    let (a, z) = (to(op.pts[0]), to(*op.pts.last().unwrap()));
    let (x, y) = match op.kind {
        Kind::Chart => (a.x + 8.0, a.y + 6.0),
        Kind::Resist => (a.x, a.y - h - 6.0),
        Kind::Support => (a.x, a.y + 6.0),
        Kind::Trend => ((a.x + z.x) / 2.0 + 10.0, (a.y + z.y) / 2.0 + 10.0),
        Kind::Zone => (a.x + 5.0, a.y + 5.0),
        Kind::Pattern => (a.x, to((0.0, op.pts.iter().map(|q| q.1).fold(0.0, f64::max))).y + 10.0),
        Kind::Mark => (a.x - w - 18.0, a.y - h / 2.0),
        Kind::StopUp | Kind::StopDown => (a.x - w - 6.0, a.y - h / 2.0),
        _ => return,
    };
    let fit = |x: f64, y: f64| R { x: x.min(size.0 - w - 4.0).max(4.0), y: y.min(size.1 - h - 4.0).max(4.0), w, h };
    let dir = if op.kind == Kind::Resist { -1.0 } else { 1.0 };
    // 가격이 있는 선의 이름은 제 선 높이를 지키고 가로로만 비킨다. 나머지는 두 칸까지 비켜 보고 자리가 없으면 쓰지 않는다.
    let free = |r: &R| !taken.iter().any(|t| t.hits(r, 3.0));
    let level = matches!(op.kind, Kind::Resist | Kind::Support);
    let r = if level { let Some(r) = (0..10).map(|k| fit(x + k as f64 * 24.0, y)).find(free) else { return }; r } else if is_stop(op) { (0..20).map(|k| fit(x - k as f64 * 24.0, y)).find(free).unwrap_or(fit(x, y)) }
        else { let Some(r) = (0..5).map(|k| fit(x, y + ((k + 1) / 2) as f64 * (h + 4.0) * if k % 2 == 1 { dir } else { -dir })).find(free) else { return }; r };
    if is_stop(op) && a.x - r.x - w > 10.0 { c.layer(alpha, || c.line(&[P { x: r.x + w, y: a.y }, a], if light { on_light(STOP) } else { STOP }, 0.95, 1.6, &[2.0, 5.0])) }
    taken.push(r);
    c.layer(alpha, || {
        c.pill(r, 5.0, INK, 0.86);
        c.pill(R { x: r.x + 6.0, y: r.y + 5.0, w: 2.5, h: h - 10.0 }, 1.2, color(op), 1.0);
        let n = ((text.chars().count() as f64 * p).ceil() as usize).max(1);
        c.text(&text.chars().take(n).collect::<String>(), r.x + 13.0, r.y + (h - ts.1) / 2.0, Face::Label, (0.93, 0.94, 0.96));
    });
}

/// 오른쪽에 세로로 쌓는 표. 색을 꽉 채운 것이 매수·매도, 어두운 바탕에 노란 막대가 목표가, 회색이 들어가지 않는 쪽이다.
struct Tag { side: bool, r: R, line: f64, col: Rgb, edge: Rgb, head: String, note: String, entry: bool, alpha: f64 }

/// 위에서부터 상승 목표, 매수, 매도, 하락 목표 순서를 지키며 겹치지 않게 놓는다
fn tags<'a>(ops: impl Iterator<Item = (&'a Op, f64)>, size: (f64, f64), notes: &[String; 2]) -> Vec<Tag> {
    let mut v: Vec<(usize, Tag)> = vec![];
    for (op, alpha) in ops {
        let (rank, up) = match op.kind { Kind::GoalUp => (0, true), Kind::Up => (1, true), Kind::Down => (2, false), Kind::GoalDown => (3, false), _ => continue };
        let (y, head, note) = if let Some(e) = &op.entry {
            let at = if e.price.is_empty() { if up { "저항선" } else { "지지선" } } else { &e.price };
            (e.y * size.1, if up { format!("▲ {at} 돌파 시 매수") } else { format!("▼ {at} 이탈 시 매도") }, notes[!up as usize].clone())
        } else if let Some(g) = &op.goal {
            let y = op.pts[0].1 * size.1;
            let out = if y < 2.0 { " · 화면 위쪽" } else if y > size.1 - 2.0 { " · 화면 아래쪽" } else { "" };
            (y, format!("{} 목표 {}  {:+.2}%", if up { "상승" } else { "하락" }, g.price, g.rate), format!("{}{out}", op.label))
        } else { continue };
        let entry = op.entry.is_some(); let big = entry;
        let (a, b) = (text_size(&head, if big { Face::Entry } else { Face::Price }), if note.is_empty() { (0.0, 0.0) } else { text_size(&note, Face::Note) });
        let (w, h) = (a.0.max(b.0) + 26.0, a.1 + b.1 + if note.is_empty() { 14.0 } else { 15.0 });
        let r = R { x: (size.0 - w - 4.0).max(4.0), y: if up { y - h - 5.0 } else { y + 5.0 }, w, h };
        v.push((rank, Tag { side: false, r, line: y, col: if up { BUY } else { SELL }, edge: color(op), head, note, entry, alpha }));
    }
    v.sort_by_key(|t| t.0);
    const GAP: f64 = 5.0;
    let at = |v: &Vec<(usize, Tag)>, k: usize| v.iter().position(|t| t.0 == k);
    // 매수·매도는 제 선 옆을 지키고 목표가가 바깥으로 비킨다. 바깥에 세로 자리가 없으면 왼쪽에 나란히 놓는다.
    for (goal, entry, up) in [(0, 1, true), (3, 2, false)] {
        let (Some(g), Some(e)) = (at(&v, goal), at(&v, entry)) else { continue }; let (er, gr, line) = (v[e].1.r, v[g].1.r, v[g].1.line);
        let y = if up { gr.y.min(er.y - GAP - gr.h) } else { gr.y.max(er.y + er.h + GAP) };
        if y >= 4.0 && y + gr.h <= size.1 - 4.0 { v[g].1.r.y = y } else { let t = &mut v[g].1; t.side = true; t.r.x = (er.x - gr.w - 6.0).max(4.0); t.r.y = (if up { line + 5.0 } else { line - gr.h - 5.0 }).clamp(4.0, (size.1 - 4.0 - gr.h).max(4.0)) }
    }
    // 화면 밖으로 나가면 안쪽으로 밀고, 서로 겹치면 순서대로 민다
    let mut top = 4.0; for (_, t) in v.iter_mut().filter(|t| !t.1.side) { t.r.y = t.r.y.max(top); top = t.r.y + t.r.h + GAP }
    let mut end = size.1 - 4.0; for (_, t) in v.iter_mut().rev().filter(|t| !t.1.side) { t.r.y = t.r.y.min(end - t.r.h); end = t.r.y - GAP }
    v.into_iter().map(|t| t.1).collect()
}

impl Tag {
    /// 자리를 비켜 선에서 떨어졌으면 이어 주는 선을 긋는다. 다른 표의 글자를 지나지 않게 표보다 먼저 그린다.
    fn link(&self, c: Ctx) {
        let r = self.r; let near = if self.line < r.y { r.y } else if self.line > r.y + r.h { r.y + r.h } else { self.line };
        if (near - self.line).abs() > 8.0 { c.layer(self.alpha, || c.line(&[P { x: r.x + 12.0, y: self.line }, P { x: r.x + 12.0, y: near }], self.edge, 0.9, 1.4, &[])) }
    }
    fn draw(&self, c: Ctx) {
        let (r, big) = (self.r, self.entry);
        c.layer(self.alpha, || {
            shadow(c, r, 8.0);
            if big { c.pill(r, 8.0, self.col, 1.0) } else { c.pill(r, 8.0, INK, 0.95); c.edge(r, 8.0, self.edge, 0.35, 1.0); c.pill(R { x: r.x + 6.0, y: r.y + 8.0, w: 3.0, h: r.h - 16.0 }, 1.5, self.edge, 1.0) }
            let f = if big { Face::Entry } else { Face::Price };
            let a = text_size(&self.head, f); let x = r.x + if big { 13.0 } else { 16.0 };
            c.text(&self.head, x, r.y + 7.0, f, WHITE);
            if !self.note.is_empty() { c.text(&self.note, x, r.y + 8.0 + a.1, Face::Note, if big { (1.0, 0.92, 0.93) } else { (0.70, 0.73, 0.78) }) }
        });
    }
}

fn cursor(c: Ctx, p: P, name: &str, col: Rgb, alpha: f64) {
    c.layer(alpha, || {
        c.shift(p.x, p.y);
        c.poly(&[P { x: 0.0, y: 0.0 }, P { x: 4.0, y: 14.0 }, P { x: 7.0, y: 8.0 }, P { x: 13.5, y: 5.5 }], col);
        let s = text_size(name, Face::Name);
        c.pill(R { x: 11.0, y: 13.0, w: s.0 + 12.0, h: 17.0 }, 6.0, col, 1.0);
        c.text(name, 17.0, 21.5 - s.1 / 2.0, Face::Name, INK);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lay(lines: &[&str], h: f64) -> Vec<Tag> {
        let ops: Vec<Op> = lines.iter().map(|l| Op::parse(l, 1000.0, h).expect(l)).map(|mut o| { if o.goal.is_some() { o.pts.push((1.0, o.pts[0].1)) } o }).collect();
        let v = tags(ops.iter().map(|o| (o, 1.0)), (1000.0, h), &["손절 1 · 손익비 2.0".into(), "손절 1 · 손익비 2.0".into()]);
        assert_eq!(v.len(), 4);
        for t in &v { assert!(t.r.y >= 3.9 && t.r.y + t.r.h <= h - 3.9, "화면 밖: {} {:?}", t.head, t.r) }
        for (i, a) in v.iter().enumerate() { for b in &v[i + 1..] { assert!(!a.r.hits(&b.r, 0.0), "겹침: {} {:?} / {} {:?}", a.head, a.r, b.head, b.r) } }
        assert!(v[0].head.starts_with("상승 목표") && v[1].head.ends_with("돌파 시 매수") && v[2].head.ends_with("이탈 시 매도") && v[3].head.starts_with("하락 목표"));
        v
    }
    #[test] fn tags_never_overlap() {
        // 넉넉한 경우, 네 선이 몰린 경우, 위쪽 끝, 아래쪽 끝
        lay(&["U 200 45,170 900,250 950,100 \"a", "D 300 44,500 900,250 950,400 \"a", "H 100 46,100 44,950 \"a", "L 400 44,150 44,950 \"a"], 600.0);
        lay(&["U 248 45,170 900,250 950,246 \"a", "D 252 44,500 900,250 950,254 \"a", "H 246 46,100 44,950 \"a", "L 254 44,150 44,950 \"a"], 600.0);
        lay(&["U 8 45,170 900,12 950,0 \"a", "D 20 44,500 900,12 950,30 \"a", "H 0 46,100 44,950 \"a", "L 30 44,150 44,950 \"a"], 600.0);
        lay(&["U 580 45,170 900,585 950,570 \"a", "D 592 44,500 900,585 950,600 \"a", "H 570 46,100 44,950 \"a", "L 600 44,150 44,950 \"a"], 600.0);
    }
    /// 창이 최소화되거나 아주 작아지는 순간에도 꺼지지 않아야 한다
    #[test] fn tiny_window_never_panics() {
        let mut s = Stage::new(); s.begin(1.0);
        for l in ["C up 100,50 950,550 \"a", "U 200 45,170 900,250 950,100 \"a", "D 300 44,500 900,250 950,400 \"a", "H 100 46,100 44,950 \"a", "L 400 44,150 44,950 \"a", "E 250 45,000 \"a", "F 200 45,000 \"a"] { s.add(Op::parse(l, 1000.0, 600.0).unwrap(), 1.1) }
        s.end(2.0, true); s.flash("알림".into(), Some(Side::Buy), 60.0);
        for (w, h) in [(1usize, 1usize), (292, 39), (160, 28), (39, 292), (400, 60)] { let mut c = crate::platform::draw::Canvas::new(w, h, 1); c.paint(|g| s.draw(g, w as f64 / 0.6, h as f64 / 0.6, 60.5)) }
    }
    #[test] fn entries_are_drawn_last() {
        let mut s = Stage::new(); s.begin(10.0);
        for (i, l) in ["U 200 45,170 900,250 950,100 \"a", "D 300 44,500 900,250 950,400 \"a", "H 100 46,100 44,950 \"a", "R 200 100 900 \"a", "T 100,300 500,200 \"a", "S 300 100 900 \"a"].iter().enumerate() { s.add(Op::parse(l, 1000.0, 600.0).unwrap(), 11.0 + i as f64 * 0.1) }
        assert!(s.shapes.iter().all(|x| x.op.entry.is_none()), "끝나기 전에 매수·매도가 나옴");
        s.end(11.6, true);
        let others = s.shapes.iter().filter(|x| x.op.entry.is_none()).map(|x| x.start + x.dur).fold(0.0, f64::max);
        let entries: Vec<f64> = s.shapes.iter().filter(|x| x.op.entry.is_some()).map(|x| x.start).collect();
        assert_eq!(entries.len(), 2); assert!(entries.iter().all(|t| *t >= others));
        // 실패한 분석의 매수·매도는 쓰지 않고, 다시 분석하는 동안에는 이전 것을 그대로 둔다
        s.begin(20.0); s.add(Op::parse("U 150 45,900 900,250 950,100 \"a", 1000.0, 600.0).unwrap(), 21.0); s.end(22.0, false);
        assert_eq!(s.goals().iter().find(|g| g.0 == Kind::Up).unwrap().1, "45,170");
    }
    #[test] fn poor_reward_becomes_wait() {
        let mut s = Stage::new(); s.begin(1.0);
        for l in ["U 200 100 900,250 950,100 \"a", "D 300 90 900,250 950,400 \"a", "H 100 120 95 \"a", "L 400 80 95 \"a", "E 250 95 \"a", "F 100 110 \"a"] { s.add(Op::parse(l, 1000.0, 600.0).unwrap(), 1.1) }
        s.end(2.0, true); assert_eq!((s.ratio(Side::Buy), s.ratio(Side::Sell)), (Some(4.0), Some(0.5))); assert!(!s.wait(Side::Buy) && s.wait(Side::Sell)); assert_eq!((low(0.98), low(2.0), low(1.1)), (0.9, 2.0, 1.1));
        assert!(!s.resting()); MIN_RR.store(500, Ordering::Relaxed); let r = s.resting(); MIN_RR.store(100, Ordering::Relaxed); assert!(r, "둘 다 기준에 못 미치면 관망");
        // 손절가는 매수·매도보다 먼저, 나머지보다는 뒤에 나온다
        let at = |k: Kind| s.shapes.iter().find(|x| x.op.kind == k).unwrap().start; assert!(at(Kind::GoalUp) < at(Kind::StopUp) && at(Kind::StopUp) < at(Kind::Up));
        // 가격 축이 움직이면 가격을 아는 선은 새 가격 자리로 간다
        s.remap(|p| p / 200.0, |y| y / 2.0); assert_eq!((s.find(Kind::Up).unwrap().entry.as_ref().unwrap().y, s.find(Kind::GoalUp).unwrap().pts[1].1), (0.5, 0.6));
    }
    #[test] fn poor_side_keeps_goal_and_stop_until_over() {
        let mut s = Stage::new(); s.begin(1.0);
        for l in ["U 200 100 900,250 950,100 \"a", "D 300 90 900,250 950,400 \"a", "H 100 120 95 \"a", "L 400 80 95 \"a", "E 250 95 \"a", "F 100 110 \"a"] { s.add(Op::parse(l, 1000.0, 600.0).unwrap(), 1.1) }
        s.end(2.0, true); let bare = |s: &Stage| [Kind::GoalUp, Kind::StopUp, Kind::GoalDown, Kind::StopDown].map(|k| s.bare(s.find(k).unwrap()));
        assert_eq!(bare(&s), [false; 4]);                                       // 손익비가 나쁜 매도 쪽도 그대로 보인다
        s.set_passed(Side::Buy, false); s.set_passed(Side::Sell, false); assert_eq!(bare(&s), [true, true, false, false]);   // 넘은 뒤에도 나쁜 쪽은 남는다
        s.set_passed(Side::Sell, true); assert_eq!(bare(&s), [true; 4]);
    }
    #[test] fn axis_moving_during_analysis_moves_later_lines_too() {
        let mut s = Stage::new(); s.begin(1.0); s.add(Op::parse("U 200 100 900,250 950,100 \"a", 1000.0, 600.0).unwrap(), 1.1); s.remap(|p| p / 400.0, |y| y * 0.5 + 0.1);
        s.add(Op::parse("R 300 100 900 \"a", 1000.0, 600.0).unwrap(), 1.2); s.end(2.0, true);
        assert_eq!(s.find(Kind::Up).unwrap().entry.as_ref().unwrap().y, 0.25); assert!((s.find(Kind::Resist).unwrap().pts[0].1 - 0.35).abs() < 1e-9);
    }
    #[test] fn red_and_blue_mean_only_buy_and_sell() {
        for l in ["C up 10,10 900,400 \"a", "C down 10,10 900,400 \"a", "R 100 50 900 \"a", "S 100 50 900 \"a", "T 1,9 500,5 \"a", "Z supply 1,1 500,500 \"a", "Z demand 1,1 500,500 \"a", "P 1,1 200,200 \"a", "M volume 5,5 \"a", "H 50 200 100 \"a", "L 50 50 100 \"a", "E 50 200 \"a", "F 50 200 \"a"] {
            let c = color(&Op::parse(l, 1000.0, 600.0).unwrap()); assert!(c != RED && c != BLUE, "{l}");
        }
    }
    #[test] fn entry_stays_next_to_its_line() {
        let v = lay(&["U 200 45,170 900,250 950,100 \"a", "D 300 44,500 900,250 950,400 \"a", "H 195 46,100 44,950 \"a", "L 305 44,150 44,950 \"a"], 600.0);
        assert!((v[1].r.y + v[1].r.h - 195.0).abs() < 0.1 && (v[2].r.y - 305.0).abs() < 0.1);
    }
}
