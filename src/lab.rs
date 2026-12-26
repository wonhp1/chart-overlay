//! 개발용: 정답을 아는 가상 시세를 그려 가격 추적과 채점이 맞는지 잰다. AI 는 부르지 않는다. 여기서 나온 적중률은 아무 뜻이 없다.
use crate::{frame::Frame, geom::{Face, P, R, Rgb}, platform::draw::{Canvas, text_size}, score::{Book, End, Side, Signal, What}, track::{Read, Start, Track}};

struct Dice(u64);
impl Dice { fn next(&mut self) -> f64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; (self.0 >> 11) as f64 / (1u64 << 53) as f64 } fn bell(&mut self) -> f64 { (0..6).map(|_| self.next()).sum::<f64>() - 3.0 } }

#[derive(Clone, Copy)] struct Bar { o: f64, h: f64, l: f64, c: f64 }
#[derive(Clone, Copy)] struct Look { bg: Rgb, text: Rgb, up: Rgb, dn: Rgb, cross: Rgb, book: bool, extra: u8, unit: f64, zoom: f64 }
const W: f64 = 1200.0; const H: f64 = 700.0; const AREA: (f64, f64, f64, f64) = (20.0, 50.0, 900.0, 520.0);

fn comma(v: f64, unit: f64) -> String {
    if unit < 1.0 { return format!("{v:.2}") }
    let s = format!("{v:.0}"); let mut o = String::new(); for (i, c) in s.chars().enumerate() { if i > 0 && (s.len() - i) % 3 == 0 { o.push(',') } o.push(c) } o
}
struct Scale { hi: f64, lo: f64 } impl Scale { fn y(&self, p: f64) -> f64 { AREA.1 + (self.hi - p) / (self.hi - self.lo) * AREA.3 } }

fn paint(c: &mut Canvas, bars: &[Bar], s: &Scale, k: &Look, cross: Option<(f64, f64)>, mean: f64, order: f64, d: &mut Dice) {
    c.buf.fill(255);
    c.paint(|g| {
        g.pill(R { x: 0.0, y: 0.0, w: W, h: H }, 0.0, k.bg, 1.0); let ax = AREA.0 + AREA.2;
        let raw = (s.hi - s.lo) / 9.0; let e = 10f64.powf(raw.log10().floor()); let step = [1.0, 2.0, 5.0, 10.0].map(|m| m * e).into_iter().find(|v| *v >= raw).unwrap();
        let mut p = (s.lo / step).ceil() * step;
        while p < s.hi { let y = s.y(p); g.pill(R { x: AREA.0, y: y.round(), w: AREA.2, h: 1.0 }, 0.0, k.text, 0.12); let t = comma(p, k.unit); let z = text_size(&t, Face::Body); g.text(&t, ax + 10.0, (y - z.1 / 2.0).round(), Face::Body, k.text); p += step }
        let w = AREA.2 / (bars.len() as f64 + 6.0);
        for (i, b) in bars.iter().enumerate() { let (x, col) = (AREA.0 + w * (i as f64 + 0.5), if b.c >= b.o { k.up } else { k.dn }); let (t, u) = (s.y(b.o.max(b.c)), s.y(b.o.min(b.c))); g.pill(R { x: x - 0.5, y: s.y(b.h), w: 1.0, h: s.y(b.l) - s.y(b.h) }, 0.0, col, 1.0); g.pill(R { x: x - w * 0.35, y: t, w: w * 0.7, h: (u - t).max(1.0) }, 0.0, col, 1.0) }
        // 겹친 반투명 거래량과 이동평균선 세 개
        if k.extra & 2 != 0 { for (i, b) in bars.iter().enumerate() { let t = 30.0 + 90.0 * (((b.h - b.l) / (s.hi - s.lo) * 9.0) + 0.3 * ((i * 37 % 11) as f64 / 11.0)).min(1.0); g.pill(R { x: AREA.0 + w * (i as f64 + 0.15), y: AREA.1 + AREA.3 - t, w: w * 0.7, h: t }, 0.0, if b.c >= b.o { k.up } else { k.dn }, 0.5) } }
        if k.extra & 1 != 0 { for (n, c) in [(5usize, (0.95, 0.35, 0.55)), (20, (0.98, 0.75, 0.2)), (60, (0.3, 0.8, 0.5))] { let p: Vec<P> = (n - 1..bars.len()).map(|i| P { x: AREA.0 + w * (i as f64 + 0.5), y: s.y(bars[i + 1 - n..=i].iter().map(|b| b.c).sum::<f64>() / n as f64) }).collect(); g.line(&p, c, 1.0, 1.5, &[]) } }
        let b = bars.last().unwrap(); let y = s.y(b.c).round(); let col = if b.c >= b.o { k.up } else { k.dn };
        let tag = |y: f64, t: &str, col: Rgb| { g.pill(R { x: ax + 2.0, y: y - 10.0, w: 74.0, h: 20.0 }, 2.0, col, 1.0); let z = text_size(t, Face::Body); g.text(t, ax + 10.0, y - z.1 / 2.0, Face::Body, (1.0, 1.0, 1.0)) };
        // 봉과 같은 색의 평균단가 상자
        if mean > s.lo && mean < s.hi { tag(s.y(mean).round(), &comma(mean, k.unit), k.up) }
        if order > s.lo && order < s.hi { tag(s.y(order).round(), &comma(order, k.unit), k.dn) }     // 끌어 옮기는 주문선
        tag(y, &comma(b.c, k.unit), col);
        if let Some((x, y)) = cross { g.line(&[P { x: AREA.0, y }, P { x: ax, y }], k.text, 0.6, 1.0, &[4.0, 4.0]); g.line(&[P { x, y: AREA.1 }, P { x, y: AREA.1 + AREA.3 }], k.text, 0.6, 1.0, &[4.0, 4.0]); tag(y.round(), &comma(s.hi - (y - AREA.1) / AREA.3 * (s.hi - s.lo), k.unit), k.cross) }
        if k.book { for i in 0..22 { let y = 30.0 + i as f64 * 29.0; g.pill(R { x: ax + 84.0, y, w: 40.0 + 130.0 * d.next(), h: 24.0 }, 0.0, if i < 11 { k.dn } else { k.up }, 0.5) } }
    });
}

pub fn run(rounds: usize) {
    let dark = ((0.075, 0.09, 0.13), (0.6, 0.64, 0.7)); let light = ((1.0, 1.0, 1.0), (0.33, 0.33, 0.36));
    let (red, blue, green) = ((0.94, 0.32, 0.31), (0.18, 0.5, 0.97), (0.05, 0.6, 0.5));
    let looks = [("어두움", Look { bg: dark.0, text: dark.1, up: red, dn: blue, cross: (0.3, 0.33, 0.4), book: false, extra: 0, unit: 10.0, zoom: 1.0 }), ("호가창", Look { bg: dark.0, text: dark.1, up: red, dn: blue, cross: (0.3, 0.33, 0.4), book: true, extra: 0, unit: 10.0, zoom: 1.0 }),
        ("밝음", Look { bg: light.0, text: light.1, up: red, dn: blue, cross: (0.2, 0.2, 0.25), book: true, extra: 0, unit: 10.0, zoom: 1.0 }), ("이평선", Look { bg: dark.0, text: dark.1, up: red, dn: blue, cross: (0.3, 0.33, 0.4), book: true, extra: 1, unit: 10.0, zoom: 1.0 }), ("거래량", Look { bg: dark.0, text: dark.1, up: green, dn: red, cross: (0.3, 0.33, 0.4), book: false, extra: 2, unit: 10.0, zoom: 1.0 }), ("둘다", Look { bg: light.0, text: light.1, up: red, dn: blue, cross: (0.2, 0.2, 0.25), book: true, extra: 3, unit: 10.0, zoom: 0.9 }),
        ("큰수", Look { bg: dark.0, text: dark.1, up: red, dn: blue, cross: (0.3, 0.33, 0.4), book: true, extra: 0, unit: 1000.0, zoom: 1.0 }), ("축소", Look { bg: dark.0, text: dark.1, up: green, dn: red, cross: (0.3, 0.33, 0.4), book: true, extra: 0, unit: 0.05, zoom: 0.83 })];
    let mut sum = [0usize; 15];
    for (name, k) in looks {
        let mut n = [0usize; 15]; let mut worst = 0.0f64; let mut real = [0u32; 2];   // 맞음맞음, 틀림틀림, 맞음인데틀림, 틀림인데맞음, 확인못함, 읽음, 못읽음, 잠금실패, 큰오차
        for round in 0..rounds {
            let mut d = Dice(0x9E37_79B9 + round as u64 * 7919 + name.len() as u64 * 31); for _ in 0..9 { d.next(); }
            let base = if k.unit < 1.0 { 180.0 } else { 4500.0 * k.unit }; let vol = if k.unit < 1.0 { 0.10 } else { 2.4 * k.unit }; let q = |v: f64| (v / k.unit).round() * k.unit;
            let mut p = base; let mut bars: Vec<Bar> = vec![];
            for _ in 0..90 { let o = p; let (mut h, mut l) = (p, p); for _ in 0..12 { p = q(p + d.bell() * vol); h = h.max(p); l = l.min(p) } bars.push(Bar { o, h, l, c: p }) }
            let fit = |b: &[Bar]| { let (h, l) = b.iter().fold((0.0f64, f64::MAX), |a, b| (a.0.max(b.h), a.1.min(b.l))); let m = (h - l) * 0.1; Scale { hi: h + m, lo: l - m } };
            let mut s = fit(&bars); let mut c = Canvas::new(W as usize, H as usize, 1); let mut track: Option<Track> = None; let mut book = Book::new(None); let mut ask = 0.0; let mut truth: Vec<(Signal, Option<bool>, bool)> = vec![]; let mut ended: Vec<(Signal, Option<bool>, bool)> = vec![]; let mut cross: Option<(f64, f64)> = None; let mean = if round % 2 == 0 { q(p + vol * 12.0 * d.bell()) } else { 0.0 }; let mut order = 0.0; let mut miss: Vec<(Signal, u32, bool, u32)> = vec![]; let mut past = std::collections::VecDeque::new(); let mut plan: Option<(f64, Frame, Vec<f64>, Vec<(f64, f64)>, f64)> = None;
            for i in 0..900 {
                let t = i as f64 * 0.15; p = q(p + d.bell() * vol * if d.next() < 0.004 { 25.0 } else if round % 5 == 4 && i % 40 < 20 { 0.0 } else { 1.0 });     // 가끔 크게 뛰거나 잠깐 멈춘다
                if round % 3 == 1 { if d.next() < 0.01 { order = if order == 0.0 { p + vol * 14.0 } else { 0.0 } } else if order > 0.0 && i % 60 < 30 { order = q(order + d.bell() * vol * 1.5) } }
                if i % 16 == 15 { bars.remove(0); bars.push(Bar { o: p, h: p, l: p, c: p }) } let b = bars.last_mut().unwrap(); b.c = p; b.h = b.h.max(p); b.l = b.l.min(p);
                let f = fit(&bars); if f.hi > s.hi + (s.hi - s.lo) * 0.0 && b_out(&bars, &s) || i % 200 == 199 { s = f }
                if std::env::var("CALM").is_ok() { cross = None } else if d.next() < 0.03 { cross = if d.next() < 0.5 { None } else { Some((AREA.0 + d.next() * AREA.2, AREA.1 + d.next() * AREA.3)) } }
                if d.next() < 0.006 && std::env::var("CALM").is_err() { cross = Some((AREA.0 + d.next() * AREA.2, s.y(p) + d.bell() * 8.0)) }     // 십자선이 현재가 상자를 덮는다
                if let Some((x, y)) = &mut cross { *x = (*x + d.bell() * 20.0).clamp(AREA.0, AREA.0 + AREA.2); *y = (*y + d.bell() * 14.0).clamp(AREA.1, AREA.1 + AREA.3) }
                paint(&mut c, &bars, &s, &k, cross, mean, order, &mut d);
                let f = Frame::shrink(&c.buf, W as usize * 4, W as usize, H as usize, (W * k.zoom) as usize, i as u64);
                // 정답: 신호마다 목표와 손절 가운데 어디에 먼저 닿았는지
                for q in &mut truth { let g = q.0.side.sign(); if q.2 && q.1.is_none() { if g * (p - q.0.stop) <= 0.0 { q.1 = Some(false) } else if g * (p - q.0.goal) >= 0.0 { q.1 = Some(true) } } }
                past.push_back(p); if past.len() > 12 { past.pop_front(); }
                if plan.is_none() && t >= ask && (track.is_none() || i % 140 == 0) {
                    let r = (s.hi - s.lo) * 0.06; let (up, dn) = (q(p + r * (0.6 + d.next())), q(p - r * (0.6 + d.next()))); let (rg, rs) = (r * (1.0 + d.next()), r * (0.8 + d.next() * 0.7));
                    let v = [up, dn, q(up + rg), q(dn - rg), q(up - rs), q(dn + rs)]; let z = k.zoom; let pt: Vec<(f64, f64)> = v.iter().map(|v| (*v, s.y(*v) * z + d.bell() * 0.5)).filter(|q| q.1 > 2.0 && q.1 < (AREA.1 + AREA.3) * z).collect();
                    // AI 는 현재가를 가끔 한두 틱 틀리게 읽고, 답은 4초 뒤에 온다
                    let saw = if d.next() < 0.2 { q(p + k.unit * if d.next() < 0.5 { 1.0 } else { -2.0 }) } else { p }; plan = Some((t + 4.0, f.crop(0, 0, f.w, f.h), v.to_vec(), pt, saw));
                }
                if plan.as_ref().is_some_and(|q| t >= q.0) {
                    let (_, shot, v, pt, saw) = plan.take().unwrap(); let z = k.zoom; ask = t + 5.0;
                    match Track::lock(&shot, &Start { pane: (0.0, 0.0, f.w as f64, f.h as f64), area: (AREA.0 * z, AREA.1 * z, AREA.2 * z, AREA.3 * z), now: saw, points: &pt }) {
                        Ok(k) => { n[9] += 1; track = Some(k); let m = |side, e: usize, g: usize, x: usize| Signal { skip: false, part: 0, name: String::new(), side, entry: v[e], goal: v[g], stop: v[x], text: Default::default() }; let sig = vec![m(Side::Buy, 0, 2, 4), m(Side::Sell, 1, 3, 5)]; ended.extend(truth.extract_if(.., |q| q.1.is_some() && !book.open(0).contains(&&q.0))); truth.retain(|q| q.2); truth.extend(sig.iter().map(|s| (s.clone(), None, false))); let busy: Vec<Side> = book.open(0).iter().map(|s| s.side).collect(); miss.clear(); miss.extend(sig.iter().filter(|s| !busy.contains(&s.side)).map(|s| (s.clone(), 0, false, 0))); book.arm(0, sig) }
                        Err(e) => { n[7] += 1; book.arm(0, vec![]); if std::env::var("LAB").is_ok() { println!("  잠금 실패 {name} {round} {i}: {e}") } }
                    }
                }
                let read = track.as_mut().map(|t| (t.read(&f), t.grain()));
                let (v, grain) = match read { Some((Read::Price(v), g)) => { let e = 1.6 * (v - p).abs() / g; worst = worst.max(e); if e > 2.5 { n[8] += 1; if let Ok(dir) = std::env::var("LAB") { if n[8] <= 3 { std::fs::write(format!("{dir}/err-{name}-{}.png", n[8]), f.png()).unwrap() } println!("  큰 오차 {name} {round} {i}: {e:.1}px") } } n[5] += 1; (Some(v), g) } Some((b, g)) => { n[6] += 1; if b == Read::Blind(crate::track::Blind::Axis) { track = None } (None, g) } None => { n[6] += 1; (None, 1.0) } };
                let notes = book.step(0, v, grain, t);
                // 놓친 알림: 처음에 선 안쪽에 있던 가격이 3픽셀 넘게 넘어 0.6초 머물렀는데 1.5초가 지나도 아무 말이 없는 것
                let px = (s.hi - s.lo) / AREA.3; for m in &mut miss { let g = m.0.side.sign(); if let Some(w) = notes.iter().find(|n| n.sig == m.0) { if w.what == What::Passed(true) { n[14] += 1 } m.1 = 1000 } if m.1 >= 1000 { continue }
                    if g * (p - m.0.entry) <= 0.0 { m.2 = true; m.1 = 0 } else if m.2 && g * (p - m.0.entry) > 3.0 * px { m.1 += 1 } if m.1 == 4 { n[12] += 1 } if m.1 == 14 { n[13] += 1; m.1 = 1000; if std::env::var("LAB").is_ok() { println!("  놓친 알림 {name} {round} {i} 읽음 {v:?} 실제 {p}") } } }
                for note in notes {
                    // 정답도 앱이 진입으로 본 순간부터 센다
                    if note.what == What::Broke { n[10] += 1; let g = note.sig.side.sign(); if !past.iter().any(|v| g * (v - note.sig.entry) > 0.0) { n[11] += 1; if std::env::var("LAB").is_ok() { println!("  가짜 알림 {name} {round} {i} {:?} 최근 {past:?}", note.sig) } } if let Some(q) = truth.iter_mut().rev().find(|q| q.0 == note.sig) { q.2 = true } continue }
                    let What::Done(e) = note.what else { continue }; let want = truth.iter().chain(&ended).rev().find(|q| q.0 == note.sig && q.2).and_then(|q| q.1);
                    let k = match (e, want) { (End::Win, Some(true)) => 0, (End::Loss, Some(false)) => 1, (End::Win, _) => 2, (End::Loss, _) => 3, _ => 4 }; n[k] += 1;
                    if k == 2 && std::env::var("LAB").is_ok() { println!("  잘못된 맞음 {name} {round} {i} {:?} 정답 {want:?}", note.sig) }
                }
            }
            for q in truth.iter().chain(&ended).filter(|q| q.2) { if let Some(w) = q.1 { real[!w as usize] += 1 } }
        }
        println!("  {name}: 채점한 것의 맞음 {:.0}% · 진입한 모든 신호의 정답 맞음 {:.0}% ({}건)", 100.0 * n[0] as f64 / (n[0] + n[1]).max(1) as f64, 100.0 * real[0] as f64 / (real[0] + real[1]).max(1) as f64, real[0] + real[1]);
        println!("{name}: 맞음을 맞음 {} · 틀림을 틀림 {} · 틀림을 맞음 {} · 맞음을 틀림 {} · 확인 못 함 {} | 가격 읽음 {:.1}% 큰 오차 {} 최대 {worst:.1}px 잠금 실패 {}/{} | 돌파 알림 {} 가운데 가짜 {} · 늦은 알림 {} · 놓친 알림 {}", n[0], n[1], n[2], n[3], n[4], 100.0 * n[5] as f64 / (n[5] + n[6]) as f64, n[8], n[7], n[7] + n[9], n[10], n[11], n[14], n[13]);
        for i in 0..15 { sum[i] += n[i] }
    }
    println!("합계: 채점 {}건 가운데 틀림을 맞음으로 센 것 {}건, 맞음을 틀림으로 센 것 {}건, 확인 못 함 {}건 · 돌파 알림 {}건 가운데 가짜 {}건 · 늦은 알림 {}건 · 놓친 알림 {}건", sum[0] + sum[1] + sum[2] + sum[3], sum[2], sum[3], sum[4], sum[10], sum[11], sum[14], sum[13]);
}
/// 움직이는 가상 차트를 실제 앱의 판단에 그대로 넣는다. AI 도 실제로 부른다. 돌파나 결과가 나온 순간의 화면을 dir 에 남긴다.
pub fn live(dir: String, sec: f64, seed: u64) {
    use crate::{core, platform::{capture, ui}}; use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    let app = NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap()); app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    core::start(); core::started(0); let t0 = core::now();
    struct Sim { d: Dice, p: f64, bars: Vec<Bar>, s: Scale, c: Canvas, n: usize, shots: usize, was: String }
    let k = Look { bg: (0.075, 0.09, 0.13), text: (0.6, 0.64, 0.7), up: (0.94, 0.32, 0.31), dn: (0.18, 0.5, 0.97), cross: (0.3, 0.33, 0.4), book: true, extra: 0, unit: 10.0, zoom: 1.0 };
    let fit = |b: &[Bar]| { let (h, l) = b.iter().fold((0.0f64, f64::MAX), |a, b| (a.0.max(b.h), a.1.min(b.l))); let m = (h - l) * 0.1; Scale { hi: h + m, lo: l - m } };
    let mut d = Dice(seed * 7919 + 3); for _ in 0..9 { d.next(); } let mut p = 45000.0; let mut bars = vec![];
    for _ in 0..90 { let o = p; let (mut h, mut l) = (p, p); for _ in 0..12 { p = ((p + d.bell() * 24.0) / 10.0).round() * 10.0; h = f64::max(h, p); l = f64::min(l, p) } bars.push(Bar { o, h, l, c: p }) }
    let s = fit(&bars); let sim = std::cell::RefCell::new(Sim { d, p, bars, s, c: Canvas::new(W as usize, H as usize, 1), n: 0, shots: 0, was: String::new() });
    ui::timer(0.2, move || {
        let m = &mut *sim.borrow_mut(); let t = core::now() - t0; m.n += 1;
        if t > sec { println!("{t:6.1}초  끝 {:?}", core::book(|b| b.total())); core::quit(); std::process::exit(0) }
        m.p = ((m.p + m.d.bell() * 14.0) / 10.0).round() * 10.0; let p = m.p;
        if m.n % 25 == 24 { m.bars.remove(0); m.bars.push(Bar { o: p, h: p, l: p, c: p }) } let b = m.bars.last_mut().unwrap(); b.c = p; b.h = b.h.max(p); b.l = b.l.min(p);
        if b_out(&m.bars, &m.s) { m.s = fit(&m.bars); println!("{t:6.1}초  (가격 축이 바뀜)") }
        paint(&mut m.c, &m.bars, &m.s, &k, None, 0.0, 0.0, &mut m.d); let f = Frame::shrink(&m.c.buf, W as usize * 4, W as usize, H as usize, 1920, 0); capture::inject(f.crop(0, 0, f.w, f.h));
        // 상태가 바뀐 뒤 조금 있다가 그림까지 얹은 화면을 남긴다
        let now = format!("{:?}", core::book(|b| (b.open(0).len(), b.crossed(0).len(), b.rows().len()))); if now != m.was || m.n % 100 == 60 { m.was = now; m.shots += 1; let mut c = Canvas::new(W as usize, H as usize, 1); c.buf.copy_from_slice(f.raw()); core::board(|b| c.draw(b, W, H, core::now() + 0.4)); crate::save(&c, &format!("{dir}/live-{:03}.png", m.shots)); println!("{t:6.1}초  현재 {p:.0} · 추적 {:?} · 진입·회색·기록 {} · 그림 {}", core::tracking(), m.was, m.shots) }
    });
    ui::timer(1.0 / 60.0, core::step); app.run();
}
fn b_out(b: &[Bar], s: &Scale) -> bool { b.iter().any(|b| b.h > s.hi || b.l < s.lo) }
