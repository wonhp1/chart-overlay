//! 매수·매도 신호를 지켜보다 돌파를 알리고, 목표가와 손절가 가운데 어디에 먼저 닿았는지 채점한다.
//! 가격을 놓친 사이에 무슨 일이 있었는지 모르면 맞음도 틀림도 아닌 "확인 못 함"으로 남긴다.
use crate::ops::reward;
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::Write, path::PathBuf};

/// 가격을 이보다 오래(초) 놓치면 그사이 결과를 믿지 않는다
const LOST: f64 = 3.0;
/// 선을 넘은 상태가 이만큼(초) 이어져야 넘은 것으로 본다. 화면이 갱신되다 튄 값을 거른다.
const HOLD: f64 = 0.25;

#[derive(Clone, Copy, PartialEq, Eq, Debug)] pub enum Side { Buy, Sell }
impl Side { pub fn sign(self) -> f64 { if self == Side::Buy { 1.0 } else { -1.0 } } pub fn name(self) -> &'static str { if self == Side::Buy { "매수" } else { "매도" } } }

/// skip: 손익비가 기준보다 작아 들어가지 않는 쪽(회색). 따로 채점해 거른 것이 도움이 됐는지 본다.
#[derive(Clone, Debug, PartialEq)]
pub struct Signal { pub skip: bool, pub part: usize, pub name: String, pub side: Side, pub entry: f64, pub goal: f64, pub stop: f64, pub text: [String; 3] }
impl Signal { pub fn rr(&self) -> f64 { reward(self.entry, self.goal, self.stop).unwrap_or(0.0) }
    /// 손익비 기준만 바뀌었을 뿐 같은 신호인지
    fn same(&self, o: &Signal) -> bool { Signal { skip: o.skip, ..self.clone() } == *o }
}

#[derive(Clone, Copy, PartialEq, Debug)] pub enum End { Win, Loss, Unsure }
#[derive(Clone, Copy, PartialEq, Debug)] pub enum What { Broke, Done(End), Passed(bool) }
#[derive(Clone, Debug)] pub struct Note { pub what: What, pub sig: Signal, pub secs: f64, pub shot: Option<String> }

/// 막 지켜보기 시작한 신호
fn live(sig: Signal) -> Live { Live { sig, open: None, over: None, under: None, ready: false, was: false, close: [false; 2], shot: None } }
struct Live { sig: Signal, open: Option<f64>, over: Option<f64>, under: Option<f64>, ready: bool, was: bool, close: [bool; 2], shot: Option<String> }

#[derive(Clone, Debug, PartialEq)] pub struct Row { pub skip: bool, pub at: String, pub name: String, pub side: Side, pub end: End, pub rr: f64, pub entry: String, pub hour: u32 }
#[derive(Clone, Copy, Default, Debug, PartialEq)] pub struct Tally { pub win: u32, pub loss: u32, pub unsure: u32, pub gain: f64 }
impl Tally {
    fn add(&mut self, r: &Row) { match r.end { End::Win => { self.win += 1; self.gain += r.rr } End::Loss => { self.loss += 1; self.gain -= 1.0 } End::Unsure => self.unsure += 1 } }
    pub fn n(&self) -> u32 { self.win + self.loss }
    /// 확인 못 한 것이 많으면(다섯에 하나 이상) 그것이 모두 틀렸을 때와 모두 맞았을 때의 비율. 놓치는 일은 맞고 틀림에 고르게 생기지 않는다.
    pub fn range(&self) -> Option<(f64, f64)> { let all = (self.n() + self.unsure) as f64; (self.unsure as f64 >= all * 0.2 && all > 0.0).then(|| (self.win as f64 / all, (self.win + self.unsure) as f64 / all)) }
    pub fn rate(&self) -> Option<f64> { (self.n() > 0).then(|| self.win as f64 / self.n() as f64) }
    /// 한 번에 평균 몇 배를 벌거나 잃었는지. 손절 한 번이 -1 이다.
    pub fn mean(&self) -> f64 { self.gain / self.n().max(1) as f64 }
}

/// 차트마다 마지막 가격과 그 시각, 요즘 한 번에 움직인 폭
#[derive(Clone, Copy)] struct Pace { p: f64, t: f64, jump: f64 }

pub struct Book { live: Vec<Live>, blind: BTreeMap<usize, f64>, pace: BTreeMap<usize, Pace>, rows: Vec<Row>, dir: Option<PathBuf>, done: Vec<Signal>, held: Vec<Signal> }

impl Book {
    /// dir 이 없으면 파일에 남기지 않는다 (개발용 시험)
    pub fn new(dir: Option<PathBuf>) -> Self {
        let rows = dir.as_ref().and_then(|d| std::fs::read(d.join("records.jsonl")).ok()).map(|t| t.split(|c| *c == b'\n').filter_map(|l| row(std::str::from_utf8(l).ok()?)).collect()).unwrap_or_default();
        Book { live: vec![], blind: BTreeMap::new(), pace: BTreeMap::new(), rows, dir, done: vec![], held: vec![] }
    }

    /// 새 분석에서 나온 신호. 아직 진입하지 않은 옛 신호는 바꾸고, 진입한 것은 끝날 때까지 처음 값으로 지켜본다.
    pub fn arm(&mut self, part: usize, sigs: Vec<Signal>) { self.done.retain(|s| s.part != part); self.rearm(part, sigs) }
    /// 같은 분석에서 다시 고를 때. 이미 결과가 난 신호는 빼서 두 번 세지 않는다.
    pub fn rearm(&mut self, part: usize, mut sigs: Vec<Signal>) {
        // 진입해 있는 쪽의 새 신호는 들고 있다가 결과가 난 뒤에 지켜본다. 화면에도 그동안은 진입한 신호의 선만 보인다.
        sigs.retain(|s| !self.done.iter().any(|d| d.same(s))); self.held.retain(|s| s.part != part);
        let (wait, sigs): (Vec<Signal>, Vec<Signal>) = sigs.into_iter().partition(|s| self.busy(s)); self.held.extend(wait);
        self.live.retain(|l| l.sig.part != part || l.open.is_some() || sigs.contains(&l.sig));
        for s in sigs { if !self.live.iter().any(|l| l.sig.part == part && l.sig.side == s.side && (l.sig == s || l.open.is_some() && l.sig.skip == s.skip && l.sig.entry == s.entry)) { self.live.push(live(s)) } }
    }

    /// 같은 쪽에 진입해 있는 신호가 있는지. 회색 쪽이 채점 중인 것은 새 신호를 막지 않는다.
    fn busy(&self, s: &Signal) -> bool { self.live.iter().any(|l| l.open.is_some() && !l.sig.skip && l.sig.part == s.part && l.sig.side == s.side) }
    /// 결과가 난 쪽에 들고 있던 새 신호를 지켜보기 시작한다
    fn release(&mut self, ended: &[Note]) {
        if !ended.iter().any(|n| matches!(n.what, What::Done(_))) { return }
        let (stay, go): (Vec<Signal>, Vec<Signal>) = std::mem::take(&mut self.held).into_iter().partition(|s| self.busy(s)); self.held = stay;
        let go: Vec<Signal> = go.into_iter().filter(|s| !self.done.iter().any(|d| d.same(s))).collect(); self.live.extend(go.into_iter().map(live))
    }
    /// 가격을 하나 읽을 때마다. grain 은 화면 한 점에 해당하는 가격이라 그보다 작은 차이는 믿지 않는다.
    pub fn step(&mut self, part: usize, price: Option<f64>, grain: f64, now: f64) -> Vec<Note> {
        let mut out = vec![];
        let Some(p) = price else {
            let from = *self.blind.entry(part).or_insert(now);
            if now - from > LOST { return self.lose(part, now) }
            return out;
        };
        self.blind.remove(&part);
        // 잠깐 못 본 사이 닿았을 수도 있는 거리. 요즘 움직인 폭으로 어림한다.
        let last = self.pace.get(&part).copied().unwrap_or(Pace { p, t: now, jump: 0.0 }); let gap = now - last.t; let d = (p - last.p).abs();
        let reach = if gap > 0.4 { 2.0 * last.jump.max(1.5 * grain) * (gap / 0.15).sqrt() + d } else { 0.0 };
        self.pace.insert(part, Pace { p, t: now, jump: (last.jump * 0.97).max(if gap > 0.4 { 0.0 } else { d }) });
        // 부르는 쪽이 멈춰 있었던 것(절전 등)도 놓친 것이다
        if gap > LOST { out.extend(self.lose(part, now)) }
        // 회색 쪽도 한 번에 하나만 채점한다. 매수·매도와 같은 잣대로 견주기 위해서다.
        let full: Vec<Side> = self.crossed(part).iter().map(|s| s.side).collect();
        let done = &mut self.done;
        self.live.retain_mut(|l| {
            if l.sig.part != part { return true }
            // 지켜보던 선을 못 본 사이 넘었으면 채점은 못 해도 넘었다고는 알린다 (Passed(true))
            // 진입 전에 잠깐이라도 놓쳤으면 처음부터 다시 지켜본다. 그사이 넘었으면 버린다.
            if gap > 0.4 && l.open.is_none() { l.ready = false; l.over = None }
            if gap > 1.0 && l.open.is_some() { l.close = [true; 2] }
            if reach > 0.0 && l.open.is_some() { for (i, line) in [l.sig.stop, l.sig.goal].into_iter().enumerate() { if (p - line).abs().min((last.p - line).abs()) <= reach { l.close[i] = true } } }
            let (k, s) = (l.sig.side.sign(), &l.sig); let past = |line: f64, by: f64| k * (p - line) >= by;
            let Some(since) = l.open else {
                if !l.ready { if past(s.entry, 0.0) {
                        // 선에 닿기만 한 것은 넘은 것이 아니다. 지켜보던 신호는 평소와 같은 폭과 시간을 채워야 넘은 것으로 본다.
                        if !past(s.entry, grain) { l.over = None; return true } if l.was && now - *l.over.get_or_insert(now) < HOLD { return true }
                        out.push(Note { what: What::Passed(l.was), sig: s.clone(), secs: 0.0, shot: None }); return false
                    }
                    l.over = None; l.ready = true; l.was = true; return true }       // 보여 줄 때 이미 넘어가 있던 신호는 세지 않는다
                if !past(s.entry, grain) { l.over = None; return true }
                let from = *l.over.get_or_insert(now); if now - from < HOLD { return true }
                if past(s.goal, 0.0) || s.skip && full.contains(&s.side) { done.push(s.clone()); out.push(Note { what: What::Passed(true), sig: s.clone(), secs: 0.0, shot: None }); return false }         // 한 번에 목표까지 건너뛰면 따라 들어갈 수 없다
                l.open = Some(now); l.over = None; out.push(Note { what: What::Broke, sig: s.clone(), secs: 0.0, shot: None }); return true
            };
            // 한 점 안쪽으로 스친 것은 닿았는지 알 수 없다. 스친 뒤 반대쪽에서 끝나면 확인 못 한 것으로 둔다.
            let (hit, won) = (!past(s.stop, -grain), past(s.goal, grain));
            if !hit && !past(s.stop, grain) { l.close[0] = true } if !won && past(s.goal, -grain) { l.close[1] = true }
            // 넘었다가 바로 되돌아온 것도 진짜였는지 잘못 읽은 것인지 알 수 없다
            if !hit && l.under.take().is_some() { l.close[0] = true } if !won && l.over.take().is_some() { l.close[1] = true }
            let end = if hit { if now - *l.under.get_or_insert(now) < HOLD { return true } if l.close[1] { End::Unsure } else { End::Loss } } else if won { if now - *l.over.get_or_insert(now) < HOLD { return true } if l.close[0] { End::Unsure } else { End::Win } } else { return true };
            done.push(s.clone()); out.push(Note { what: What::Done(end), sig: s.clone(), secs: now - since, shot: l.shot.take() }); false
        });
        self.release(&out); out
    }

    /// 결과를 알 수 없게 된 차트. 종목이 바뀌었거나, 공유가 끝났거나, 가격을 오래 놓쳤다.
    pub fn lose(&mut self, part: usize, now: f64) -> Vec<Note> {
        let mut out = vec![];
        self.live.retain_mut(|l| { if l.sig.part != part { return true } l.ready = false; l.over = None; l.under = None; let Some(t) = l.open else { return true }; out.push(Note { what: What::Done(End::Unsure), sig: l.sig.clone(), secs: now - t, shot: l.shot.take() }); false });
        self.release(&out); out
    }
    pub fn drop_part(&mut self, part: usize, now: f64) -> Vec<Note> { self.held.retain(|s| s.part != part); let v = self.lose(part, now); self.live.retain(|l| l.sig.part != part); self.blind.remove(&part); self.pace.remove(&part); v }
    pub fn drop_all(&mut self, now: f64) -> Vec<Note> { let mut p: Vec<usize> = self.live.iter().map(|l| l.sig.part).collect(); p.dedup(); let v = p.into_iter().flat_map(|p| self.drop_part(p, now)).collect(); self.blind.clear(); v }

    pub fn open(&self, part: usize) -> Vec<&Signal> { self.live.iter().filter(|l| l.sig.part == part && l.open.is_some() && !l.sig.skip).map(|l| &l.sig).collect() }
    /// 이미 넘어서 채점하고 있는 회색 쪽
    pub fn crossed(&self, part: usize) -> Vec<&Signal> { self.live.iter().filter(|l| l.sig.part == part && l.open.is_some() && l.sig.skip).map(|l| &l.sig).collect() }
    pub fn watching(&self) -> usize { self.live.iter().filter(|l| !l.sig.skip).count() }

    /// 진입한 순간의 차트 그림. 결과 기록에 파일 이름이 남는다.
    pub fn shot(&mut self, sig: &Signal, clock: &str) -> Option<PathBuf> {
        let d = self.dir.as_ref()?.join("shots"); std::fs::create_dir_all(&d).ok()?;
        let n = format!("{}-{}{}.png", clock.replace(['-', ':'], "").replace(' ', "-"), if sig.side == Side::Buy { "buy" } else { "sell" }, sig.part);
        if let Some(l) = self.live.iter_mut().find(|l| l.sig == *sig) { l.shot = Some(n.clone()) }
        // 오래된 그림부터 지워 300장까지만 둔다
        if let Ok(r) = std::fs::read_dir(&d) { let mut v: Vec<_> = r.filter_map(|e| Some(e.ok()?.path())).filter(|p| p.extension().is_some_and(|e| e == "png")).collect(); v.sort(); for p in v.iter().take(v.len().saturating_sub(299)) { let _ = std::fs::remove_file(p); } }
        Some(d.join(n))
    }

    /// clock 은 "2026-12-25 19:41:05" 같은 이곳 시각
    pub fn save(&mut self, n: &Note, clock: &str, model: &str) -> bool {
        let What::Done(e) = n.what else { return true }; let s = &n.sig;
        let v = json!({"at": clock, "name": s.name, "side": if s.side == Side::Buy { "buy" } else { "sell" }, "entry": s.text[0], "goal": s.text[1], "stop": s.text[2], "rr": (s.rr() * 100.0).round() / 100.0,
            "result": match e { End::Win => "win", End::Loss => "loss", End::Unsure => "unsure" }, "skip": s.skip, "secs": n.secs.round(), "shot": n.shot, "model": model}).to_string();
        self.rows.extend(row(&v));
        let Some(d) = &self.dir else { return true };
        std::fs::create_dir_all(d).and_then(|_| {
            // 지난번에 쓰다 꺼져 줄이 끝나지 않았으면 새 줄에서 시작한다
            let p = d.join("records.jsonl"); let cut = std::fs::read(&p).is_ok_and(|b| b.last().is_some_and(|c| *c != b'\n'));
            std::fs::OpenOptions::new().create(true).append(true).open(p)?.write_all(format!("{}{v}\n", if cut { "\n" } else { "" }).as_bytes())
        }).is_ok()
    }
    /// 기록과 그림을 모두 지운다
    pub fn erase(&mut self) -> bool {
        let Some(d) = &self.dir else { self.rows.clear(); return true }; let f = d.join("records.jsonl");
        if f.exists() && std::fs::remove_file(&f).is_err() { return false }
        self.rows.clear(); let mut ok = true;
        if let Ok(r) = std::fs::read_dir(d.join("shots")) { for e in r.flatten() { if e.path().extension().is_some_and(|x| x == "png") { ok &= std::fs::remove_file(e.path()).is_ok() } } } ok
    }
    pub fn rows(&self) -> &[Row] { &self.rows }
    pub fn by_side(&self) -> [Tally; 2] { let mut t = [Tally::default(); 2]; for r in self.real() { t[r.side as usize].add(r) } t }
    pub fn total(&self) -> Tally { let mut t = Tally::default(); for r in self.real() { t.add(r) } t }
    /// 손익비로 거른 자리의 성적. 목표가 가까워 맞는 비율은 높게 나오니 평균으로 견준다.
    pub fn skipped(&self) -> Tally { let mut t = Tally::default(); for r in self.rows.iter().filter(|r| r.skip && !fake(&r.name)) { t.add(r) } t }
    /// 시험용 가상 차트와 손익비로 거른 자리는 성적에 넣지 않는다
    fn real(&self) -> impl Iterator<Item = &Row> { self.rows.iter().filter(|r| !r.skip && !fake(&r.name)) }
    pub fn by_name(&self) -> Vec<(String, Tally)> { self.group(|r| if r.name.is_empty() { "이름 모름".into() } else { r.name.clone() }, true) }
    pub fn by_hour(&self) -> Vec<(String, Tally)> { self.group(|r| format!("{:02}시", r.hour), false) }
    fn group(&self, key: impl Fn(&Row) -> String, big: bool) -> Vec<(String, Tally)> {
        let mut m = BTreeMap::<String, Tally>::new(); for r in self.real() { m.entry(key(r)).or_default().add(r) }
        let mut v: Vec<_> = m.into_iter().collect(); if big { v.sort_by_key(|x| std::cmp::Reverse(x.1.n())) } v
    }
}
pub fn fake(name: &str) -> bool { name.contains("가상종목") }

fn row(l: &str) -> Option<Row> {
    let v: Value = serde_json::from_str(l).ok()?; let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    let end = match v["result"].as_str()? { "win" => End::Win, "loss" => End::Loss, _ => End::Unsure };
    Some(Row { skip: v["skip"] == true, hour: s("at").get(11..13)?.parse().ok()?, at: s("at"), name: s("name"), side: if v["side"] == "sell" { Side::Sell } else { Side::Buy }, end, rr: v["rr"].as_f64()?, entry: s("entry") })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sig(side: Side, e: f64, g: f64, s: f64) -> Signal { Signal { skip: false, part: 0, name: "시험".into(), side, entry: e, goal: g, stop: s, text: [e, g, s].map(|v| v.to_string()) } }
    /// 0.15초마다 가격을 하나씩 넣는다. NaN 은 읽지 못한 것
    fn run(b: &mut Book, t0: f64, v: &[f64]) -> Vec<What> { v.iter().enumerate().flat_map(|(i, p)| b.step(0, (!p.is_nan()).then_some(*p), 1.0, t0 + i as f64 * 0.15)).map(|n| n.what).filter(|w| !matches!(w, What::Passed(_))).collect() }
    fn book(s: Signal) -> Book { let mut b = Book::new(None); b.arm(0, vec![s]); b }
    const X: f64 = f64::NAN;

    #[test] fn target_first_is_a_win() { assert_eq!(run(&mut book(sig(Side::Buy, 100.0, 120.0, 90.0)), 0.0, &[95.0, 102.0, 102.0, 103.0, 110.0, 121.0, 122.0, 122.0]), vec![What::Broke, What::Done(End::Win)]) }
    #[test] fn stop_first_is_a_loss_even_if_target_follows() { assert_eq!(run(&mut book(sig(Side::Sell, 100.0, 80.0, 110.0)), 0.0, &[105.0, 98.0, 98.0, 97.0, 112.0, 112.0, 112.0, 70.0, 70.0, 70.0]), vec![What::Broke, What::Done(End::Loss)]) }
    #[test] fn grazing_a_line_is_unsure() {
        assert_eq!(run(&mut book(sig(Side::Buy, 100.0, 120.0, 90.0)), 0.0, &[95.0, 102.0, 102.0, 102.0, 90.5, 121.0, 121.0, 121.0]), vec![What::Broke, What::Done(End::Unsure)]);
        assert_eq!(run(&mut book(sig(Side::Buy, 100.0, 120.0, 90.0)), 0.0, &[95.0, 102.0, 102.0, 102.0, 119.5, 85.0, 85.0, 85.0]), vec![What::Broke, What::Done(End::Unsure)]);
    }
    #[test] fn a_blink_is_not_a_breakout() { assert!(run(&mut book(sig(Side::Buy, 100.0, 120.0, 90.0)), 0.0, &[95.0, 105.0, 95.0, 105.0, 95.0, 100.5, 100.5, 100.5, 100.5]).is_empty()) }
    #[test] fn already_past_is_not_counted() { let mut b = book(sig(Side::Buy, 100.0, 120.0, 90.0)); assert!(run(&mut b, 0.0, &[105.0, 106.0, 107.0, 121.0, 121.0, 121.0]).is_empty()); assert_eq!(b.watching(), 0) }
    #[test] fn jumping_to_target_is_not_counted() { assert!(run(&mut book(sig(Side::Buy, 100.0, 120.0, 90.0)), 0.0, &[95.0, 125.0, 125.0, 125.0, 125.0]).is_empty()) }
    #[test] fn losing_sight_is_never_a_win() {
        let mut b = book(sig(Side::Buy, 100.0, 120.0, 90.0)); let mut v = vec![95.0, 102.0, 102.0, 102.0]; v.extend([X; 25]); v.extend([125.0; 5]);
        assert_eq!(run(&mut b, 0.0, &v), vec![What::Broke, What::Done(End::Unsure)]);
        // 되돌아왔을 때 목표를 넘어 있어도, 놓친 사이 손절에 닿았을 수 있다
        let mut b = book(sig(Side::Buy, 100.0, 120.0, 90.0)); let mut v = vec![99.0, 101.5, 101.5, 101.5]; v.extend([X; 17]); v.extend([101.5, 105.0, 110.0, 115.0, 121.5, 121.5, 121.5]); assert_eq!(run(&mut b, 0.0, &v), vec![What::Broke, What::Done(End::Unsure)]);
        // 부르는 쪽이 멈춰 있던 것도 놓친 것이다
        let mut b = book(sig(Side::Buy, 100.0, 120.0, 90.0)); run(&mut b, 0.0, &[99.0, 101.5, 101.5, 101.5]); assert_eq!(run(&mut b, 3600.0, &[122.0; 4]), vec![What::Done(End::Unsure)]);
        // 잠깐 놓친 것은 이어 본다
        let mut b = book(sig(Side::Buy, 100.0, 120.0, 90.0)); assert_eq!(run(&mut b, 0.0, &[99.0, 101.5, 101.5, 101.5, X, X, 102.0, 105.0, 108.0, 111.0, 114.0, 117.0, 120.0, 122.0, 122.0, 122.0]), vec![What::Broke, What::Done(End::Win)]);
    }
    #[test] fn a_touch_that_did_not_hold_is_unsure() {
        assert_eq!(run(&mut book(sig(Side::Buy, 100.0, 120.0, 90.0)), 0.0, &[99.0, 102.0, 102.0, 102.0, 125.0, 110.0, 85.0, 85.0, 85.0]), vec![What::Broke, What::Done(End::Unsure)]);
        assert_eq!(run(&mut book(sig(Side::Buy, 100.0, 120.0, 90.0)), 0.0, &[99.0, 102.0, 102.0, 102.0, 85.0, 110.0, 125.0, 125.0, 125.0]), vec![What::Broke, What::Done(End::Unsure)]);
    }
    #[test] fn entry_missed_in_a_short_gap_is_dropped() { assert!(run(&mut book(sig(Side::Buy, 100.0, 120.0, 90.0)), 0.0, &[99.0, 99.0, X, X, X, X, 118.0, 118.0, 118.0, 122.0, 122.0, 122.0]).is_empty()) }
    #[test] fn finished_signal_is_not_watched_again() { let s = sig(Side::Buy, 100.0, 120.0, 90.0); let mut b = book(s.clone()); run(&mut b, 0.0, &[99.0, 102.0, 102.0, 102.0, 85.0, 85.0, 85.0]); b.rearm(0, vec![s.clone()]); assert_eq!(b.watching(), 0); b.arm(0, vec![s]); assert_eq!(b.watching(), 1) }
    #[test] fn a_broken_line_loses_only_itself() {
        let d = std::env::temp_dir().join(format!("chart-score-broken-{}", std::process::id())); let _ = std::fs::create_dir_all(&d); let mut b = Book::new(Some(d.clone()));
        let n = Note { what: What::Done(End::Win), sig: sig(Side::Buy, 100.0, 120.0, 90.0), secs: 3.0, shot: None }; b.save(&n, "2026-12-25 09:41:05", "m");
        let mut f = std::fs::OpenOptions::new().append(true).open(d.join("records.jsonl")).unwrap(); f.write_all(&[0xff, 0xfe, b'{']).unwrap(); b.save(&n, "2026-12-25 09:42:05", "m"); assert_eq!(Book::new(Some(d.clone())).rows().len(), 2); b.erase();
    }
    #[test] fn breakout_while_blind_is_dropped() { let mut b = book(sig(Side::Buy, 100.0, 120.0, 90.0)); let mut v = vec![95.0]; v.extend([X; 25]); v.extend([110.0; 5]); assert!(run(&mut b, 0.0, &v).is_empty()) }
    #[test] fn new_analysis_replaces_only_waiting_signals() {
        let (a, c) = (sig(Side::Buy, 100.0, 120.0, 90.0), sig(Side::Buy, 105.0, 125.0, 95.0)); let mut b = book(a.clone()); b.arm(0, vec![c.clone()]); assert_eq!(b.live.len(), 1); assert_eq!(b.live[0].sig, c);
        // 진입한 쪽은 새 신호를 받지 않는다. 화면에 없는 선에서 울리지 않게 한다.
        run(&mut b, 0.0, &[95.0, 107.0, 107.0, 107.0]); b.arm(0, vec![a, sig(Side::Sell, 90.0, 80.0, 95.0)]); assert_eq!(b.open(0), vec![&c]); assert_eq!(b.live.len(), 2);
        assert_eq!(b.drop_all(9.0).len(), 1); assert!(b.live.is_empty());
    }
    #[test] fn touching_after_a_gap_keeps_watching() { assert_eq!(run(&mut book(sig(Side::Buy, 100.0, 120.0, 90.0)), 0.0, &[99.0, 99.0, X, X, X, X, 100.0, 99.0, 102.0, 102.0, 102.0]), vec![What::Broke]) }
    #[test] fn new_line_is_watched_after_the_open_one_ends() {
        let mut b = book(sig(Side::Buy, 100.0, 120.0, 90.0)); run(&mut b, 0.0, &[95.0, 102.0, 102.0, 102.0]); b.arm(0, vec![sig(Side::Buy, 95.0, 115.0, 85.0)]); assert_eq!(b.watching(), 1);
        assert_eq!(run(&mut b, 0.6, &[98.0, 88.0, 88.0, 88.0, 90.0, 97.0, 97.0, 97.0]), vec![What::Done(End::Loss), What::Broke]);
    }
    #[test] fn crossing_while_hidden_is_told_but_not_scored() {
        let mut b = book(sig(Side::Buy, 100.0, 120.0, 90.0)); let mut v = vec![99.0, 99.0]; v.extend([X; 5]); v.extend([103.0; 3]);
        let n: Vec<What> = v.iter().enumerate().flat_map(|(i, p)| b.step(0, (!p.is_nan()).then_some(*p), 1.0, i as f64 * 0.15)).map(|n| n.what).collect(); assert_eq!(n, vec![What::Passed(true)]); assert_eq!(b.watching(), 0);
    }
    #[test] fn skipped_side_never_blocks_a_real_signal() {
        let gray = |e, g, s| Signal { skip: true, ..sig(Side::Buy, e, g, s) }; let mut b = book(gray(100.0, 120.0, 70.0));
        assert_eq!(run(&mut b, 0.0, &[95.0, 102.0, 102.0, 102.0]), vec![What::Broke]); assert!(b.open(0).is_empty() && b.crossed(0).len() == 1 && b.watching() == 0);
        // 채점하는 동안 나온 진짜 신호는 바로 지켜보고, 둘이 따로 끝난다
        b.arm(0, vec![sig(Side::Buy, 105.0, 130.0, 95.0)]); assert_eq!(b.watching(), 1);
        assert_eq!(run(&mut b, 0.6, &[103.0, 107.0, 107.0, 107.0, 121.5, 121.5, 121.5, 131.5, 131.5, 131.5]), vec![What::Broke, What::Done(End::Win), What::Done(End::Win)]);
    }
    #[test] fn skipped_side_is_scored_one_at_a_time() {
        let gray = |e, g, s| Signal { skip: true, ..sig(Side::Buy, e, g, s) }; let mut b = book(gray(100.0, 120.0, 70.0)); run(&mut b, 0.0, &[95.0, 102.0, 102.0, 102.0]); b.arm(0, vec![gray(105.0, 125.0, 75.0)]);
        assert!(run(&mut b, 0.6, &[103.0, 107.0, 107.0, 107.0]).is_empty(), "넘은 것은 알리되 겹쳐 채점하지 않는다"); assert_eq!((b.crossed(0).len(), b.live.len()), (1, 1));
        // 진짜 신호에 진입해 있으면 회색 쪽은 기다린다
        let mut b = book(sig(Side::Buy, 100.0, 120.0, 90.0)); run(&mut b, 0.0, &[95.0, 102.0, 102.0, 102.0]); b.arm(0, vec![gray(105.0, 125.0, 75.0)]); assert_eq!((b.live.len(), b.held.len()), (1, 1));
    }
    #[test] fn changing_the_limit_never_counts_twice() {
        let s = sig(Side::Buy, 100.0, 120.0, 90.0); let mut b = book(s.clone()); run(&mut b, 0.0, &[99.0, 102.0, 102.0, 102.0, 85.0, 85.0, 85.0]); b.rearm(0, vec![Signal { skip: true, ..s.clone() }]); assert!(b.live.is_empty());
        // 진입해 있는 동안 기준을 바꿔도 끝난 뒤 다시 지켜보지 않는다
        let mut b = book(s.clone()); run(&mut b, 0.0, &[99.0, 102.0, 102.0, 102.0]); b.rearm(0, vec![Signal { skip: true, ..s }]); assert_eq!(run(&mut b, 0.6, &[85.0, 85.0, 85.0, 95.0, 102.0, 102.0, 102.0]), vec![What::Done(End::Loss)]);
    }
    #[test] fn skipped_side_is_kept_out_of_the_rate() {
        let mut b = Book::new(None); for skip in [true, true, false] { b.save(&Note { what: What::Done(End::Win), sig: Signal { skip, ..sig(Side::Buy, 100.0, 110.0, 80.0) }, secs: 1.0, shot: None }, "2026-12-25 09:41:05", "m"); }
        assert_eq!((b.total().n(), b.skipped().n(), b.skipped().mean()), (1, 2, 0.5)); assert!(!row(r#"{"at":"2026-12-25 09:41:05","name":"","side":"buy","entry":"1","rr":2.0,"result":"win"}"#).unwrap().skip, "이전 판의 기록");
    }
    #[test] fn many_unsure_widen_the_range() { assert_eq!(Tally { win: 5, loss: 3, unsure: 2, gain: 0.0 }.range(), Some((0.5, 0.7))); assert_eq!(Tally { win: 50, loss: 40, unsure: 5, gain: 0.0 }.range(), None) }
    #[test] fn tally_and_records() {
        let d = std::env::temp_dir().join(format!("chart-score-test-{}", std::process::id())); let mut b = Book::new(Some(d.clone())); b.erase();
        let mut add = |name: &str, e: End, at: &str| { let mut s = sig(Side::Buy, 100.0, 120.0, 90.0); s.name = name.into(); assert!(b.save(&Note { what: What::Done(e), sig: s, secs: 3.0, shot: None }, at, "m")) };
        add("가", End::Win, "2026-12-25 09:41:05"); add("가", End::Loss, "2026-12-25 09:51:05"); add("나", End::Unsure, "2026-12-25 10:41:05"); add("가상종목 A 1분", End::Win, "2026-12-25 10:41:05");
        for b in [&b, &Book::new(Some(d.clone()))] {
            let t = b.total(); assert_eq!((t.win, t.loss, t.unsure), (1, 1, 1), "확인 못 한 것과 가상 차트는 적중률에 들지 않는다"); assert_eq!((t.rate(), t.mean()), (Some(0.5), 0.5));
            assert_eq!(b.by_name()[0].0, "가"); assert_eq!(b.by_hour().iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["09시", "10시"]); assert_eq!(b.rows().len(), 4);
        }
        assert!(b.erase() && Book::new(Some(d)).rows().is_empty());
    }
}
