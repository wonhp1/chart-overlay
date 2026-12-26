//! 언제 어느 차트를 다시 분석할지 정한다. 창 전체가 아니라 각 차트의 캔들 영역만 비교해, 호가나 관심종목 숫자가 움직이는 데는 반응하지 않는다.
use crate::{frame::{Digest, changed, drifted, slid}, geom::R};

/// 1초쯤 사이에 이만큼 달라지면 종목이나 시간 단위를 바꾼 것으로 본다. 가상 차트에서 전환은 0.22 이상, 십자선과 말풍선은 0.03 이었다.
const SCENE: f64 = 0.12;
/// 마지막 분석 때와 이만큼 달라지면 새 봉이 쌓여 밀린 것으로 본다. 봉 240개 차트에서 새 봉 3개쯤이다.
const DRIFT: f64 = 0.055;
/// 창 전체가 이만큼 달라지면 배치가 바뀐 것으로 보고 차트를 다시 찾는다
const LAYOUT: f64 = 0.30;
const WHOLE: R = R { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
/// 밀려서 다시 분석할 때의 간격(초). 결과가 그대로면 두 배씩 늘린다.
const GAP: f64 = 15.0;
const GAP_MAX: f64 = 120.0;
/// 화면이 바뀐 뒤 잠잠해지기를 기다리는 시간(초). 짧은 동안 계속 바뀌면 길게 기다린다.
const SETTLE: f64 = 0.3;
const SETTLE_BUSY: f64 = 3.0;

#[derive(PartialEq, Debug)]
pub enum Look { Same, Scene(Vec<usize>), Layout }

struct Eye { seen: Option<Digest>, base: Option<(Digest, f64)>, moved: bool, settle: Option<f64>, scene: f64, last: f64, gap: f64, prices: Vec<String>, running: bool }
impl Eye { fn new() -> Self { Eye { seen: None, base: None, moved: false, settle: None, scene: -100.0, last: -100.0, gap: GAP, prices: vec![], running: false } } }

pub struct Watch { eyes: Vec<Eye>, whole: Option<(Digest, f64)>, settle: Option<f64>, scene: f64 }

fn wait(now: f64, before: f64) -> f64 { now + if now - before < 10.0 { SETTLE_BUSY } else { SETTLE } }

impl Watch {
    pub fn new() -> Self { Watch { eyes: vec![], whole: None, settle: None, scene: -100.0 } }
    /// 처음부터 다시 본다. at 이 있으면 그때 차트를 다시 찾는다.
    pub fn reset(&mut self, at: Option<f64>) { self.eyes.clear(); self.whole = None; self.settle = at }

    /// 새 화면이 왔을 때. areas 는 차트마다 캔들이 있는 자리이고, 아직 모르는 차트는 비교하지 않는다.
    pub fn look(&mut self, d: &Digest, areas: &[Option<R>], now: f64) -> Look {
        if self.whole.as_ref().is_some_and(|w| changed(d, &w.0, &WHOLE) > LAYOUT) { return self.layout(d, now) }
        if self.whole.as_ref().is_none_or(|w| now - w.1 > 1.0) { self.whole = Some((d.clone(), now)) }
        self.eyes.resize_with(areas.len(), Eye::new);
        let mut hit = vec![];
        for (i, (e, r)) in self.eyes.iter_mut().zip(areas).enumerate() {
            let Some(r) = r else { continue };
            if e.seen.as_ref().is_some_and(|s| drifted(d, s, r) > DRIFT) { e.moved = true }
            match &e.base {
                // 봉이 굵으면 새 봉 하나에도 많이 달라진다. 옆으로 밀린 것뿐이면 그림을 지우지 않는다.
                Some((b, _)) if changed(d, b, r) > SCENE && slid(d, b, r) => { e.moved = true; e.base = Some((d.clone(), now)) }
                Some((b, _)) if changed(d, b, r) > SCENE => {
                    e.settle = Some(wait(now, e.scene)); e.scene = now; e.base = Some((d.clone(), now));
                    e.seen = None; e.moved = false; e.gap = GAP; e.prices.clear(); e.running = false; hit.push(i);
                }
                Some((_, at)) if now - at <= 1.0 => {}
                _ => e.base = Some((d.clone(), now)),
            }
        }
        // 하나뿐이거나 절반 넘게 한꺼번에 바뀌면 배치부터 다시 본다
        if hit.is_empty() { Look::Same } else if areas.len() == 1 || hit.len() * 2 > areas.len() { self.layout(d, now) } else { Look::Scene(hit) }
    }
    /// 가격 축만 늘거나 옮겨진 것인지. 옛 그림을 새 축에 맞춰 옮겼을 때 거의 같으면 같은 종목이다. 그러면 지우지 않고 이어서 본다.
    pub fn rescaled(&mut self, i: usize, d: &Digest, r: &R, k: f64, t: f64, now: f64) -> bool {
        let Some(e) = self.eyes.get_mut(i) else { return false }; let Some((b, _)) = &e.base else { return false }; let w = b.warp(k, t);
        if changed(d, &w, r) > SCENE && !slid(d, &w, r) { return false }
        e.base = Some((d.clone(), now)); e.moved = true; self.whole = Some((d.clone(), now)); true
    }
    fn layout(&mut self, d: &Digest, now: f64) -> Look {
        let at = wait(now, self.scene); self.reset(Some(at)); self.scene = now; self.whole = Some((d.clone(), now)); Look::Layout
    }

    /// 차트를 다시 찾아 전부 분석할 때가 됐는지
    pub fn find_due(&self, now: f64) -> bool { self.settle.is_some_and(|t| now >= t) }
    /// 그림이 어긋났을 수 있으니 간격이 지나는 대로 다시 분석한다
    pub fn nudge(&mut self, i: usize) { if let Some(e) = self.eyes.get_mut(i) { e.moved = true } }
    /// 실패한 차트를 at 에 다시 분석한다. 하나뿐이거나 아직 나누지 못했으면 처음부터 다시 한다.
    pub fn retry(&mut self, which: &[usize], at: f64) { if self.eyes.len() <= 1 || which.len() >= self.eyes.len() { self.settle = Some(at) } for i in which { if let Some(e) = self.eyes.get_mut(*i) { e.settle = Some(at); e.running = false } } }
    pub fn waiting(&self) -> bool { self.settle.is_some() }
    /// 지금 다시 분석할 차트들. drift 가 거짓이면 종목이 바뀐 것만 고른다.
    pub fn due(&self, now: f64, drift: bool) -> Vec<usize> {
        self.eyes.iter().enumerate().filter(|(_, e)| match e.settle { Some(t) => now >= t, None => drift && e.moved && now - e.last >= e.gap }).map(|x| x.0).collect()
    }
    /// which 가 None 이면 전부
    pub fn began(&mut self, which: Option<&[usize]>, n: usize, d: &Digest, now: f64) {
        self.settle = None; self.eyes.resize_with(n, Eye::new);
        for (i, e) in self.eyes.iter_mut().enumerate() { if which.is_none_or(|w| w.contains(&i)) { e.seen = Some(d.clone()); e.base = Some((d.clone(), now)); e.moved = false; e.settle = None; e.last = now; e.running = true } }
    }
    /// 이번에 분석을 맡긴 차트인지
    pub fn running(&self, i: usize) -> bool { self.eyes.get(i).is_some_and(|e| e.running) }
    /// 분석이 끝났을 때. 기준 가격이 그대로면 다음 분석을 늦추고, 달라졌으면 처음 간격으로 돌아간다.
    pub fn ended(&mut self, i: usize, prices: Vec<String>) {
        let Some(e) = self.eyes.get_mut(i) else { return }; e.running = false;
        e.gap = if !prices.is_empty() && prices == e.prices { (e.gap * 2.0).min(GAP_MAX) } else { GAP }; e.prices = prices;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Frame;
    const W: usize = 1280; const H: usize = 640;
    const A: R = R { x: 0.0, y: 0.0, w: 0.4, h: 0.5 };
    const B: R = R { x: 0.4, y: 0.0, w: 0.4, h: 0.5 };
    const C: R = R { x: 0.0, y: 0.5, w: 0.4, h: 0.5 };
    /// 차트 세 개와 오른쪽에 숫자가 계속 바뀌는 호가창. s 는 차트마다 (모양, 밀린 봉 수)
    fn screen(s: [(usize, usize); 3], quote: usize) -> Digest {
        let mut v = vec![20u8; W * H * 4];
        let mut fill = |x: usize, y: usize, w: usize, h: usize| for yy in y..(y + h).min(H) { for xx in x..(x + w).min(W) { let i = (yy * W + xx) * 4; v[i..i + 3].fill(220) } };
        for ((kind, shift), r) in s.into_iter().zip([A, B, C]) {
            let (x, y) = ((r.x * W as f64) as usize, (r.y * H as f64) as usize);
            for n in 0..50 { let k = (n + shift) as f64 * [0.15, 0.4, 0.05][kind]; fill(x + 6 + n * 10, y + (150.0 + 110.0 * (k + kind as f64 * 2.0).sin()) as usize, 7, 26) }
        }
        for n in 0..20 { fill(1060, n * 32 + 4, 20 + (n * 37 + quote * 53) % 180, 20) }
        Frame::shrink(&v, W * 4, W, H, 1920, 0).digest()
    }
    fn known() -> [Option<R>; 3] { [Some(A), Some(B), Some(C)] }
    fn started(s: [(usize, usize); 3]) -> Watch { let d = screen(s, 0); let mut w = Watch::new(); w.began(None, 3, &d, 0.0); assert_eq!(w.look(&d, &known(), 0.0), Look::Same); w }

    #[test] fn moving_quotes_do_nothing() {
        let s = [(0, 0), (1, 0), (2, 0)]; let mut w = started(s);
        for i in 1..600 { let t = i as f64 * 0.2; assert_eq!(w.look(&screen(s, i), &known(), t), Look::Same); assert!(w.due(t, true).is_empty() && !w.find_due(t)) }
    }
    #[test] fn switching_one_symbol_touches_only_that_chart() {
        let mut w = started([(0, 0), (1, 0), (2, 0)]); let n = screen([(0, 0), (2, 9), (2, 0)], 1);
        assert_eq!(w.look(&n, &known(), 5.0), Look::Scene(vec![1])); assert!(w.due(5.1, true).is_empty()); assert_eq!(w.due(5.4, false), vec![1]);
        w.began(Some(&[1]), 3, &n, 5.4); assert!(w.due(60.0, true).is_empty());
    }
    #[test] fn changing_everything_finds_charts_again() {
        let mut w = started([(0, 0), (1, 0), (2, 0)]);
        assert_eq!(w.look(&screen([(1, 5), (2, 9), (0, 7)], 1), &known(), 5.0), Look::Layout); assert!(!w.find_due(5.1) && w.find_due(5.4));
    }
    #[test] fn new_candles_wait_for_the_gap_and_back_off() {
        let mut w = started([(0, 0), (1, 0), (2, 0)]); let p = || vec!["100".to_string()];
        // 봉이 하나씩 쌓이는 첫 차트만 다시 분석하고, 결과가 그대로면 간격이 15, 30, 60, 120, 120초로 늘어난다
        let (mut at, mut last, mut t) = (vec![], 0.0, 0.0); w.ended(0, p());
        while t < 600.0 {
            t += 0.5; let d = screen([(0, (t / 5.0) as usize), (1, 0), (2, 0)], 0); assert_eq!(w.look(&d, &known(), t), Look::Same);
            let due = w.due(t, true); if !due.is_empty() { assert_eq!(due, vec![0]); at.push(t - last); last = t; w.began(Some(&due), 3, &d, t); w.ended(0, p()) }
        }
        assert_eq!(&at[..5], &[15.0, 30.0, 60.0, 120.0, 120.0]);
        w.ended(0, vec!["200".into()]); assert_eq!(w.eyes[0].gap, GAP);
    }
    #[test] fn unknown_areas_are_compared_once_known() {
        let d = screen([(0, 0), (1, 0), (2, 0)], 0); let mut w = Watch::new(); w.began(None, 3, &d, 0.0);
        // 자리를 모르는 동안 종목이 바뀌면, 자리를 알게 된 순간 알아챈다
        let n = screen([(0, 0), (2, 9), (2, 0)], 5); for i in 1..10 { assert_eq!(w.look(&n, &[None; 3], i as f64 * 0.3), Look::Same) }
        assert_eq!(w.look(&n, &known(), 3.0), Look::Scene(vec![1]));
    }
    #[test] fn axis_rescale_is_not_a_new_symbol() {
        let r = R { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
        let chart = |k: f64, t: f64, sym: f64| { let mut v = vec![20u8; W * H * 4]; for n in 0..80 { let y = (0.5 + 0.3 * (n as f64 * 0.13 * sym).sin()) * k + t; for yy in (y * H as f64) as usize..((y + 0.05 * k) * H as f64) as usize { for xx in n * 15..n * 15 + 10 { let i = (yy * W + xx) * 4; v[i..i + 3].fill(220) } } } Frame::shrink(&v, W * 4, W, H, 1920, 0).digest() };
        let a = chart(1.0, 0.0, 1.0); let mut w = Watch::new(); w.began(None, 1, &a, 0.0);
        assert!(w.rescaled(0, &chart(0.8, 0.15, 1.0), &r, 0.8, 0.15, 5.0)); assert_eq!(w.look(&chart(0.8, 0.15, 1.0), &[Some(r)], 5.1), Look::Same);
        assert!(!w.rescaled(0, &chart(0.8, 0.15, 2.3), &r, 1.0, 0.0, 6.0)); assert_eq!(w.look(&chart(0.8, 0.15, 2.3), &[Some(r)], 6.1), Look::Layout);
    }
    #[test] fn flickering_screen_waits_longer() {
        let (a, b) = ([(0, 0), (1, 0), (2, 0)], [(0, 0), (2, 9), (2, 0)]); let mut w = started(a);
        assert_eq!(w.look(&screen(b, 0), &known(), 5.0), Look::Scene(vec![1])); assert_eq!(w.look(&screen(a, 0), &known(), 6.0), Look::Scene(vec![1]));
        assert!(w.due(8.0, true).is_empty()); assert_eq!(w.due(9.1, true), vec![1]);
    }
}
