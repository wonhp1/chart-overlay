//! 가격 축에 붙은 "현재가 상자"를 화면에서 직접 따라가 지금 가격을 구한다. AI 를 부르지 않아 화면이 바뀌는 즉시 알 수 있다.
//! 확실할 때만 값을 내고, 조금이라도 헷갈리면 모른다고 한다. 알림과 채점이 이 값에 기대기 때문이다.
use crate::frame::Frame;

type C3 = [u8; 3];
fn near(a: C3, b: C3, by: i32) -> bool { a.iter().zip(&b).all(|(a, b)| (*a as i32 - *b as i32).abs() <= by) }
fn vivid(c: C3) -> bool { c.iter().max().unwrap() - c.iter().min().unwrap() > 60 }

/// 화면의 한 조각 (BGR)
struct Strip { w: usize, h: usize, px: Vec<C3>, bg: C3 }
impl Strip {
    fn cut(f: &Frame, x: usize, y: usize, w: usize, h: usize) -> Option<Strip> {
        if w < 4 || h < 4 || x + w > f.w || y + h > f.h { return None }
        let px: Vec<C3> = f.crop(x, y, w, h).raw().chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect();
        let bg = common(px.iter().copied())?; Some(Strip { w, h, px, bg })
    }
    fn row(&self, y: usize) -> &[C3] { &self.px[y * self.w..(y + 1) * self.w] }
    /// 줄마다 바탕색이 아닌 점의 비율
    fn ink(&self, y: usize) -> f64 { self.row(y).iter().filter(|c| !near(**c, self.bg, 14)).count() as f64 / self.w as f64 }
    /// 양 끝까지 색이 찬 줄이 이어진 곳이 상자다. 상자 속 글자는 바탕과 같은 색일 수 있다. (위쪽, 높이)
    fn boxes(&self) -> Vec<(usize, usize)> {
        let on = |y: usize| { let r = self.row(y); let on = |c: &C3| !near(*c, self.bg, 24); r[..3].iter().all(on) && r[self.w - 3..].iter().all(on) && self.ink(y) > 0.35 };
        // 다른 색 상자가 겹치면 거기서 나눈다. 반쯤 가려진 상자는 높이가 달라 쓰이지 않는다.
        let mut v = vec![]; for (top, h) in runs(self.h, on) { let mut from = top; for y in top + 1..=top + h { if y == top + h || !near(self.row(y)[1], self.row(from)[1], 40) { v.push((from, y - from)); from = y } } } v
    }
    fn fill(&self, b: (usize, usize)) -> Option<C3> { common(self.px[b.0 * self.w..(b.0 + b.1) * self.w].iter().copied().filter(|c| !near(*c, self.bg, 24))) }
    /// 상자 안 첫 글자 줄의 가운데 높이. 남은 시간을 아랫줄에 함께 적는 상자에서도 가격은 첫 줄이다.
    fn text(&self, b: (usize, usize), fill: C3) -> Option<f64> {
        let ink = |y: usize| self.row(b.0 + y).iter().filter(|c| !near(**c, fill, 50)).count() * 50 > self.w;
        runs(b.1, ink).into_iter().find(|r| r.1 >= 5 && r.0 >= 1).map(|r| (b.0 + r.0) as f64 + r.1 as f64 / 2.0)
    }
    /// 눈금 숫자가 적힌 줄 묶음
    fn ticks(&self) -> Vec<Tick> {
        let bx = self.boxes(); let off = |y: usize| bx.iter().any(|b| y + 2 >= b.0 && y < b.0 + b.1 + 2);
        runs(self.h, |y| !off(y) && self.ink(y) > 0.02).into_iter().filter(|r| (5..=28).contains(&r.1) && !(r.0..r.0 + r.1).any(|y| off(y + 1) || off(y.saturating_sub(1))))
            .map(|(top, h)| Tick { y: top as f64 + h as f64 / 2.0, price: 0.0, h, w: self.w, ink: self.px[top * self.w..(top + h) * self.w].iter().map(|c| c.iter().zip(&self.bg).map(|(a, b)| a.abs_diff(*b)).max().unwrap()).collect() })
            .filter(|t| t.ink.iter().filter(|v| **v > 40).count() >= 12).collect()
    }
}
fn runs(n: usize, on: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
    let (mut v, mut from) = (vec![], None);
    for y in 0..=n { let o = y < n && on(y); match (o, from) { (true, None) => from = Some(y), (false, Some(f)) => { v.push((f, y - f)); from = None } _ => {} } }
    v
}
/// 가장 많은 색
fn common(px: impl Iterator<Item = C3>) -> Option<C3> {
    let mut m = std::collections::HashMap::<C3, (u32, [u32; 3])>::new();
    for c in px { let e = m.entry(c.map(|v| v >> 4)).or_default(); e.0 += 1; for k in 0..3 { e.1[k] += c[k] as u32 } }
    m.into_values().max_by_key(|e| (e.0, e.1)).map(|(n, s)| s.map(|v| (v / n) as u8))
}

/// 눈금 숫자 하나의 모양과 그 가격
#[derive(Clone)] struct Tick { y: f64, price: f64, h: usize, w: usize, ink: Vec<u8> }
impl Tick {
    /// 글자 하나 너비의 칸마다 견줘 가장 크게 다른 정도
    fn clash(&self, o: &Tick, s: f64, at: &impl Fn(&Tick, usize, f64) -> f64) -> f64 {
        let (rows, cell) = (self.h.max(o.h), (self.h as f64 * 0.6).round().max(4.0) as usize); let col = |x: usize| (0..rows).fold((0.0, 0.0), |q, y| { let (a, b) = (at(self, x, y as f64), at(o, x, y as f64 + s)); (q.0 + (a - b).abs(), q.1 + a + b) });
        let v: Vec<(f64, f64)> = (0..self.w).map(col).collect(); let full = v.iter().map(|q| q.1).sum::<f64>() / v.iter().filter(|q| q.1 > 1.0).count().max(1) as f64 * cell as f64;
        v.windows(cell.min(self.w)).map(|w| w.iter().fold((0.0, 0.0), |q, c| (q.0 + c.0, q.1 + c.1))).filter(|q| q.1 > full * 0.5).map(|q| q.0 / q.1).fold(0.0, f64::max)
    }
    /// 0 이면 같은 숫자. 세로로 한 점 안쪽의 어긋남은 맞춰 가며 본다.
    fn differ(&self, o: &Tick) -> f64 { let (mean, worst) = self.gap(o); mean.max(worst * 0.3) }
    /// (전체 평균, 가장 다른 글자 칸)
    fn gap(&self, o: &Tick) -> (f64, f64) {
        if self.w != o.w || self.h.abs_diff(o.h) > 1 { return (1.0, 1.0) } let mut worst = 1.0;
        let at = |t: &Tick, x: usize, y: f64| { let f = y.floor(); let g = |y: f64| if y < 0.0 || y >= t.h as f64 { 0.0 } else { t.ink[y as usize * t.w + x] as f64 }; g(f) * (1.0 - (y - f)) + g(f + 1.0) * (y - f) };
        let rows = self.h.max(o.h); let mut best = f64::MAX;
        for k in -4..=4 {
            let s = k as f64 * 0.25; let (mut d, mut n) = (0.0, 1.0);
            for y in 0..rows { for x in 0..self.w { let (a, b) = (at(self, x, y as f64), at(o, x, y as f64 + s)); d += (a - b).abs(); n += a + b } }
            if d / n < best { best = d / n; worst = self.clash(o, s, &at) }
        }
        (best, worst)
    }
}

/// y = a + b * 가격
#[derive(Clone, Copy, Debug)] pub struct Map { a: f64, b: f64 }
impl Map {
    pub fn y(&self, p: f64) -> f64 { self.a + self.b * p }
    pub fn price(&self, y: f64) -> f64 { (y - self.a) / self.b }
    fn fit(v: &[(f64, f64)]) -> Option<Map> {
        let n = v.len() as f64; let (mp, my) = (v.iter().map(|q| q.0).sum::<f64>() / n, v.iter().map(|q| q.1).sum::<f64>() / n);
        let (sxy, sxx) = v.iter().fold((0.0, 0.0), |s, q| (s.0 + (q.0 - mp) * (q.1 - my), s.1 + (q.0 - mp).powi(2)));
        if v.len() < 2 || sxx <= 0.0 { return None }
        let b = sxy / sxx; (b < 0.0).then_some(Map { a: my - b * mp, b })
    }
    fn miss(&self, v: &[(f64, f64)]) -> f64 { v.iter().map(|q| (self.y(q.0) - q.1).abs()).fold(0.0, f64::max) }
}

/// 가격 축 숫자는 1, 2, 2.5, 5 에 10 을 곱해 나간 간격으로 놓인다. 읽은 가격이 그 간격에 맞으면 정확한 값으로 고친다.
fn snap(p: &mut [f64]) -> bool {
    if p.len() < 3 { return false }
    let mut s: Vec<f64> = p.to_vec(); s.sort_by(f64::total_cmp); let mut d: Vec<f64> = s.windows(2).map(|w| w[1] - w[0]).collect(); d.sort_by(f64::total_cmp); let d = d[d.len() / 2];
    if d <= 0.0 { return false }
    let e = 10f64.powf(d.log10().floor());
    let Some(step) = [1.0, 2.0, 2.5, 4.0, 5.0, 10.0].map(|k| k * e).into_iter().find(|k| (k / d - 1.0).abs() < 0.06) else { return false };
    if p.iter().any(|v| ((v / step).round() * step - v).abs() > step * 0.2) { return false }
    for v in p { *v = (*v / step).round() * step } true
}

/// 가격을 따라가려면 필요한 것. 좌표는 모두 받은 화면의 픽셀이다.
pub struct Start<'a> { pub pane: (f64, f64, f64, f64), pub area: (f64, f64, f64, f64), pub now: f64, pub points: &'a [(f64, f64)] }

#[derive(Clone, Copy, PartialEq, Debug)] pub enum Blind { Label, Axis }
#[derive(Clone, Copy, PartialEq, Debug)] pub enum Read { Price(f64), Blind(Blind) }

pub struct Track { x: usize, y: usize, w: usize, h: usize, tall: usize, off: f64, colors: Vec<C3>, ticks: Vec<Tick>, book: Vec<Tick>, exact: bool, map: Map, last: f64, moved: Option<Map>, spare: f64, decoys: Vec<f64>, field: (usize, usize), bars: Vec<C3>, wide: usize, up: Option<usize>, vote: (usize, u32), far: (f64, u32, u32) }
/// 마지막 봉에서 현재가가 있을 수 있는 높이. sure 는 어느 쪽 끝이 종가인지 아는 것.
#[derive(Clone, Copy, Debug)] struct Tip { y: f64, sure: bool, top: Option<bool>, color: usize }

impl Track {
    pub fn lock(f: &Frame, s: &Start) -> Result<Track, &'static str> {
        // 가격이 봉 영역 밖으로 나가도 따라가게 위아래를 넉넉히 본다. 아래에 붙은 거래량 축이 섞여 실패하면 줄인다.
        let far = s.area.3 * 0.15; Self::fit(f, s, far, far).or_else(|_| Self::fit(f, s, far, 14.0)).or_else(|_| Self::fit(f, s, 14.0, 14.0))
    }
    fn fit(f: &Frame, s: &Start, up: f64, down: f64) -> Result<Track, &'static str> {
        const NO_LABEL: &str = "현재가가 색 상자로 보여야 합니다"; const NO_AXIS: &str = "가격 축 숫자가 보여야 합니다";
        // AI 가 읽은 가격과 높이가 한 직선 위에 있어야 믿는다
        let first = Map::fit(s.points).ok_or(NO_AXIS)?; let slack = (s.area.3 * 0.008).max(3.0);
        if s.points.len() < 3 || first.miss(s.points) > slack { return Err(NO_AXIS) }
        // 현재가 상자: 지금 가격 높이에서 바탕과 다른 색으로 꽉 찬 자리. 오른쪽 축을 먼저 보고 없으면 왼쪽을 본다.
        let ny = first.y(s.now); let right = s.area.0 + s.area.2; let far = (s.pane.2 * 0.18).max(60.0);
        let found = [(right - 6.0, (right + far).min(s.pane.0 + s.pane.2)), ((s.area.0 - far).max(s.pane.0), s.area.0 + 6.0)].into_iter().find_map(|(x0, x1)| Self::label(f, x0, x1, ny, s));
        let (x, w) = found.ok_or(NO_LABEL)?;
        let y = (s.area.1 - up).max(s.pane.1) as usize; let h = ((s.area.1 + s.area.3 + down).min(s.pane.1 + s.pane.3) as usize).min(f.h) - y;
        let strip = Strip::cut(f, x, y, w, h).ok_or(NO_LABEL)?;
        let at = ny - y as f64;
        let b = strip.boxes().into_iter().find(|b| (8..=70).contains(&b.1) && at > b.0 as f64 - 3.0 && at < (b.0 + b.1) as f64 + 3.0).ok_or(NO_LABEL)?;
        let color = strip.fill(b).ok_or(NO_LABEL)?;
        // 상자 색은 오르내릴 때 봉 색을 따라 바뀐다. 그 밖의 색(십자선 상자 등)은 현재가로 치지 않는다.
        let seen = candles(f, s.area); let mut colors = vec![color];
        if vivid(color) { colors.extend(seen) } else if !seen.is_empty() { return Err(NO_LABEL) }
        let mut ticks = strip.ticks(); if ticks.len() < 3 { return Err(NO_AXIS) }
        // 눈금마다 가격을 매기고, 반듯한 숫자에 맞으면 그 값으로 좌표를 다시 맞춘다
        let mut p: Vec<f64> = ticks.iter().map(|t| first.price(t.y + y as f64)).collect(); let exact = snap(&mut p);
        for (t, p) in ticks.iter_mut().zip(p) { t.price = p }
        let v: Vec<(f64, f64)> = ticks.iter().map(|t| (t.price, t.y + y as f64)).collect(); let map = Map::fit(&v).ok_or(NO_AXIS)?;
        if map.miss(&v) > 2.0 || map.miss(s.points) > slack + 2.0 { return Err(NO_AXIS) }
        // 상자 안 가격 글자의 높이를 기준으로 삼는다. AI 가 현재가를 한두 틱 틀리게 읽어도 좌표에는 섞이지 않는다.
        let mid = |b: &(usize, usize)| (y + b.0) as f64 + b.1 as f64 / 2.0; let text = strip.text(b, color).ok_or(NO_LABEL)? + y as f64;
        if (text - map.y(s.now)).abs() > 5.0 { return Err(NO_LABEL) }
        let off = mid(&b) - text; let spare = if exact { 0.4 } else { 1.2 };
        // 봉과 같은 색의 다른 상자(평균단가, 전일 종가 등)의 자리를 외워 둔다. 봉과 견줄 수 없을 때만 쓴다.
        let decoys = strip.boxes().iter().filter(|q| **q != b && strip.fill(**q).is_some_and(|c| colors.iter().any(|k| near(c, *k, 30)))).map(|q| map.price(mid(q))).collect();
        let bars = if vivid(color) { candles(f, s.area) } else { vec![] };
        let field = ((s.area.0 + s.area.2 * 0.6) as usize, if x as f64 > s.area.0 + s.area.2 * 0.6 { x.saturating_sub(8) } else { right as usize });
        let wide = body(f, field, (y, h), &bars);
        Ok(Track { wide, up: None, vote: (0, 0), far: (0.0, 0, 0), bars, field, spare, decoys, x, y, w, h, tall: b.1, off, colors, book: ticks.clone(), ticks, exact, map, last: mid(&b), moved: None })
    }

    /// 상자의 가로 범위
    fn label(f: &Frame, x0: f64, x1: f64, ny: f64, s: &Start) -> Option<(usize, usize)> {
        let (x0, x1) = (x0.max(0.0) as usize, (x1.max(0.0) as usize).min(f.w)); let top = (ny - 70.0).max(s.pane.1) as usize; let end = ((ny + 70.0).min(s.pane.1 + s.pane.3) as usize).min(f.h);
        if x1 <= x0 + 20 || end <= top + 30 { return None }
        let z = Strip::cut(f, x0, top, x1 - x0, end - top)?;
        let rows = (ny as usize).saturating_sub(top + 4)..(ny as usize + 5 - top).min(z.h); if rows.len() < 6 { return None }
        let wide = (ny as usize).saturating_sub(top + 7)..(ny as usize + 8 - top).min(z.h);
        // 바탕색은 축이 있는 차트 바로 옆에서 고른다
        let right = x0 as f64 > s.area.0 + s.area.2 / 2.0; let side = |x: usize| if right { x < 90 } else { x + 90 > z.w };
        let bg = common((0..z.h).flat_map(|y| z.row(y).iter().copied().enumerate()).filter(|(x, _)| side(*x)).map(|q| q.1))?;
        // 옆에 호가창이 붙어 있으면 그쪽 색이 더 넓다. 색마다 찾아 차트에 가장 가까운 상자를 고른다.
        let (mut skip, mut best): (Vec<C3>, Option<(usize, usize)>) = (vec![bg], None);
        for _ in 0..5 {
            let Some(c) = common(rows.clone().flat_map(|y| z.row(y).iter().copied()).filter(|c| !skip.iter().any(|k| near(*c, *k, 24)))) else { break }; skip.push(c);
            // 글자에 가린 세로줄도 글자 위아래로 상자 색이 보인다
            let on = |x: usize| wide.clone().filter(|y| near(z.row(*y)[x], c, 20)).count() >= 2;
            let (mut from, mut gap) = (None::<usize>, 0);
            for x in 0..=z.w { if x < z.w && on(x) { from.get_or_insert(x); gap = 0 } else { gap += 1; if gap > 3 || x == z.w { if let Some(a) = from.take() {
                let n = (x + 1).saturating_sub(gap + a); let far = |q: (usize, usize)| if right { q.0 } else { z.w - q.0 - q.1 };
                if n >= 24 && best.is_none_or(|b| far((a, n)) < far(b)) { best = Some((a, n)) }
            } } } }
        }
        // 둥근 모서리와 화살촉을 피해 안쪽만 쓴다
        best.map(|b| (x0 + b.0 + 4, b.1 - 8))
    }

    /// 지금 가격. 눈금이 움직였으면 좌표를 스스로 다시 맞춘다.
    pub fn read(&mut self, f: &Frame) -> Read {
        let Some(s) = Strip::cut(f, self.x, self.y, self.w, self.h) else { return Read::Blind(Blind::Axis) };
        if !self.axis(&s) { return Read::Blind(Blind::Axis) }
        let mid = |b: &(usize, usize)| (self.y + b.0) as f64 + b.1 as f64 / 2.0;
        let v: Vec<f64> = s.boxes().iter().filter(|b| b.1.abs_diff(self.tall) <= 2 && s.fill(**b).is_some_and(|c| self.colors.iter().any(|k| near(c, *k, 30)))).map(mid).collect();
        // 현재가는 늘 마지막 봉의 종가 쪽 끝에 있다. 평균단가나 주문선 상자는 그렇지 않다.
        let tips = self.tips(f); let tall = self.tall as f64; let (last, off, map, decoys) = (self.last, self.off, self.map, self.decoys.clone()); let close = move |y: f64| (y - last).abs() <= 1.5 * tall;
        let hit = |y: f64| tips.iter().copied().filter(|t| (y - off - t.y).abs() <= 3.0).max_by_key(|t| t.sure);
        let sure: Vec<f64> = v.iter().copied().filter(|y| hit(*y).is_some_and(|t| t.sure || close(*y))).collect();
        // 어느 끝이 종가인지 아직 모르는데 양 끝에 상자가 하나씩 있으면 가릴 수 없다
        if self.up.is_none() && v.iter().filter(|y| hit(**y).is_some()).count() > 1 { return Read::Blind(Blind::Label) }
        let known = |y: f64| decoys.iter().any(|p| (map.y(*p) + off - y).abs() < 4.0);
        let (y, firm) = match (&sure[..], &v[..]) {
            // 봉과 맞더라도 멀리 뛰었으면 두 번 이어서 맞아야 믿는다
            ([y], _) if close(*y) || self.again(*y, 2, 0) => (*y, true),
            ([_], _) => return Read::Blind(Blind::Label),
            // 선이나 거래량에 묻혀 봉을 못 찾았다. 상자가 하나뿐이고 이어지는 자리면 믿고, 뛰었으면 1초쯤 머물며 움직이기도 해야 믿는다.
            ([], [y]) if tips.is_empty() && !known(*y) && (close(*y) || self.again(*y, 7, 1)) => (*y, false),
            _ => return Read::Blind(Blind::Label),
        };
        if firm {
            // 어느 색이 오르는 봉인지는 확실히 읽은 것에서 배운다
            if self.up.is_none() && v.len() == 1 && let Some(t) = hit(y) && let Some(top) = t.top {
                let u = if top { t.color } else { 1 - t.color }; self.vote = if self.vote.0 == u { (u, self.vote.1 + 1) } else { (u, 1) }; if self.vote.1 >= 4 { self.up = Some(u) }
            }
            for q in v { if (q - y).abs() > tall * 0.6 { let p = self.map.price(q - self.off); if !known(q) { self.decoys.push(p); if self.decoys.len() > 16 { self.decoys.remove(0); } } } }
        }
        self.far = (0.0, 0, 0); self.last = y; Read::Price(self.map.price(y - self.off))
    }
    /// 새 자리 언저리에서 n 번 넘게 보였고 그동안 moves 번 넘게 움직였는지
    fn again(&mut self, y: f64, n: u32, moves: u32) -> bool {
        let (at, c, m) = self.far; self.far = if c > 0 && (y - at).abs() < 1.5 * self.tall as f64 { (y, c + 1, m + ((y - at).abs() > 0.8) as u32) } else { (y, 1, 0) }; self.far.1 >= n && self.far.2 >= moves
    }

    /// 마지막 봉에서 종가일 수 있는 높이들. 봉을 못 찾으면 비어 있다.
    fn tips(&self, f: &Frame) -> Vec<Tip> {
        if self.bars.len() < 2 || self.wide == 0 || self.field.1 <= self.field.0 + 8 { return vec![] }
        let Some(s) = Strip::cut(f, self.field.0, self.y, self.field.1 - self.field.0, self.h) else { return vec![] };
        // 바탕에서 봉 색 쪽으로 얼마나 갔는지. 다른 색 선은 빠지고, 반투명 거래량은 절반쯤에 머문다.
        let ink: Vec<Option<(usize, f64)>> = s.px.iter().map(|c| blend(*c, s.bg, &self.bars)).collect(); let at = |x: usize, y: usize| ink[y * s.w + x];
        let full = |x: usize, y: usize| at(x, y).is_some_and(|q| q.1 > 0.8); let w = self.wide.min(s.w);
        // 축까지 가로로 긋는 현재가 선과 주문선은 봉이 아니다
        let line: Vec<bool> = (0..s.h).map(|y| (s.w - 16.min(s.w)..s.w).filter(|x| at(*x, y).is_some()).count() >= 4).collect();
        // 얇은 봉: 봉 너비만큼만 칠해진 한두 줄
        let thin = |x: usize, y: usize| !line[y] && at(x, y).is_some() && x + 1 >= w && (x + 1 - w..=x).all(|k| at(k, y).is_some()) && (y < 3 || at(x, y - 3).is_none()) && (y + 3 >= s.h || at(x, y + 3).is_none());
        let Some(end) = (0..s.w).rev().find(|x| runs(s.h, |y| full(*x, y) && !line[y]).into_iter().any(|r| r.1 >= 4) || (0..s.h).any(|y| thin(*x, y))) else { return vec![] };
        let cols = (end + 1).saturating_sub(w)..=end; let n = cols.clone().count();
        let cover = |y: usize, any: bool| cols.clone().filter(|x| if any { at(*x, y).is_some() } else { full(*x, y) }).count() * 10 >= n * 6;
        let mut out = vec![];
        // 이동평균선이 몸통을 가로지른 한두 줄은 이어 본다
        let mut v: Vec<(usize, usize)> = vec![]; for q in runs(s.h, |y| cover(y, false)) { match v.last_mut() { Some(l) if q.0 - (l.0 + l.1) <= 3 => l.1 = q.0 + q.1 - l.0, _ => v.push(q) } }
        for (top, h) in v {
            if (top..top + h).all(|y| line[y]) { continue }
            let mut c = [0usize; 2]; for y in top..top + h { for x in cols.clone() { if let Some(q) = at(x, y) { c[q.0] += 1 } } } let color = (c[1] > c[0]) as usize; let (a, b) = ((self.y + top) as f64, (self.y + top + h) as f64);
            if h <= 3 { out.push(Tip { y: (a + b) / 2.0, sure: true, top: None, color }) }
            else if let Some(u) = self.up { out.push(Tip { y: if color == u { a } else { b }, sure: true, top: None, color }) }
            else { let far = h >= 9; out.push(Tip { y: a, sure: false, top: far.then_some(true), color }); out.push(Tip { y: b, sure: false, top: far.then_some(false), color }) }
        }
        if out.is_empty() { for (top, h) in runs(s.h, |y| !line[y] && cover(y, true)) { if h <= 2 { out.push(Tip { y: (self.y + top) as f64 + h as f64 / 2.0, sure: true, top: None, color: 0 }) } } }
        out
    }

    /// 눈금이 그대로인지 보고, 움직였으면 같은 숫자끼리 짝지어 새 좌표를 구한다
    fn axis(&mut self, s: &Strip) -> bool {
        let now = s.ticks();
        let (mut same, mut all) = (0, 0);
        let bx = s.boxes();
        for t in &self.ticks {
            if bx.iter().any(|b| (t.y - b.0 as f64 - b.1 as f64 / 2.0).abs() < (b.1 + t.h) as f64 / 2.0 + 3.0) { continue }     // 상자에 가린 눈금
            all += 1; if now.iter().any(|n| (n.y - t.y).abs() <= 0.5 && { let g = n.gap(t); g.0 < 0.12 && g.1 < 0.12 }) { same += 1 }
        }
        if all >= 2 && same * 10 >= all * 7 { return true }
        // 숫자 모양이 같은 것끼리 짝짓는다. 비슷한 숫자가 둘이면 버린다.
        let mut pair: Vec<(f64, f64)> = vec![];
        for n in &now {
            let mut d: Vec<(f64, f64)> = self.book.iter().map(|t| (n.differ(t), t.price)).collect(); d.sort_by(|a, b| a.0.total_cmp(&b.0));
            if let Some(a) = d.first() && a.0 < 0.25 && d.get(1).is_none_or(|b| b.0 > a.0 * 1.4 + 0.015) { pair.push((a.1, n.y + self.y as f64)) }
        }
        if pair.len() < 3 { return false }
        let mut best: Vec<(f64, f64)> = vec![];
        for i in 0..pair.len() { for j in i + 1..pair.len() { if let Some(m) = Map::fit(&[pair[i], pair[j]]) { let v: Vec<_> = pair.iter().copied().filter(|q| (m.y(q.0) - q.1).abs() <= 1.3).collect(); if v.len() > best.len() { best = v } } } }
        if best.len() < 3 || best.len() * 10 < pair.len() * 7 { return false }
        let Some(m) = Map::fit(&best) else { return false }; if m.miss(&best) > 1.3 { return false }
        let mut ticks = now; let mut p: Vec<f64> = ticks.iter().map(|t| m.price(t.y + self.y as f64)).collect();
        // 처음에 반듯한 숫자였으면 새 눈금도 그래야 한다. 아니면 잘못 짝지은 것이다.
        if self.exact && !snap(&mut p) { return false }
        for (t, p) in ticks.iter_mut().zip(p) { t.price = p; if !self.book.iter().any(|b| (b.price - t.price).abs() * self.map.b.abs() < 2.0) { self.book.push(t.clone()) } }
        if self.book.len() > 80 { self.book.drain(..20); }
        let v: Vec<_> = ticks.iter().map(|t| (t.price, t.y + self.y as f64)).collect(); let Some(m) = Map::fit(&v) else { return false }; if m.miss(&v) > 2.0 { return false }
        self.last += m.y(self.map.price(self.last)) - self.last; self.moved.get_or_insert(self.map); self.map = m; self.ticks = ticks; true
    }

    /// 화면으로 가려낼 수 있는 가장 작은 가격 차이. 읽은 값은 1.6 픽셀까지 어긋날 수 있다.
    pub fn grain(&self) -> f64 { (1.6 + self.spare) / self.map.b.abs() }
    /// 새 분석이 읽은 가격과 높이가 지금 좌표와 맞는지
    pub fn agrees(&self, v: &[(f64, f64)]) -> bool { v.len() >= 3 && self.map.miss(v) < 6.0 }
    /// 현재가 상자의 왼쪽과 오른쪽 끝 (화면 픽셀)
    pub fn sides(&self) -> (f64, f64) { (self.x as f64 - 4.0, (self.x + self.w) as f64 + 4.0) }
    /// 가격이 놓이는 높이 (화면 픽셀)
    pub fn y(&self, p: f64) -> f64 { self.map.y(p) }
    /// 마지막으로 물어본 뒤 눈금이 움직였으면 (전 좌표, 새 좌표)
    pub fn shifted(&mut self) -> Option<(Map, Map)> { self.moved.take().map(|m| (m, self.map)) }
}

/// 바탕과 봉 색을 섞은 색이면 (어느 봉 색인지, 얼마나 진한지)
fn blend(c: C3, bg: C3, bars: &[C3]) -> Option<(usize, f64)> {
    if near(c, bg, 14) { return None }
    let d = |a: C3, b: C3| [0, 1, 2].map(|k| a[k] as f64 - b[k] as f64); let v = d(c, bg);
    bars.iter().enumerate().filter_map(|(i, b)| { let u = d(*b, bg); let uu: f64 = u.iter().map(|x| x * x).sum(); let t = v.iter().zip(&u).map(|(a, b)| a * b).sum::<f64>() / uu; let miss: f64 = v.iter().zip(&u).map(|(a, b)| (a - t * b).powi(2)).sum::<f64>().sqrt(); (t > 0.3 && t < 1.15 && miss < 26.0).then_some((i, t.min(1.0), miss)) }).min_by(|a, b| a.2.total_cmp(&b.2)).map(|q| (q.0, q.1))
}
/// 봉 몸통의 너비. 가로로 이어진 봉 색의 길이 가운데 가장 흔한 것
fn body(f: &Frame, field: (usize, usize), (y, h): (usize, usize), bars: &[C3]) -> usize {
    if bars.len() < 2 || field.1 <= field.0 + 8 { return 0 } let Some(s) = Strip::cut(f, field.0, y, field.1 - field.0, h) else { return 0 };
    let mut n = [0u32; 64]; for y in 0..s.h { for r in runs(s.w, |x| bars.iter().any(|b| near(s.px[y * s.w + x], *b, 40))) { if (2..64).contains(&r.1) { n[r.1] += 1 } } }
    let k = (2..64).max_by_key(|k| n[*k]).unwrap(); if n[k] < 12 { 0 } else { k }
}
/// 차트 안에서 가장 많이 쓰인 뚜렷한 색 두 가지 (오른 봉과 내린 봉)
fn candles(f: &Frame, a: (f64, f64, f64, f64)) -> Vec<C3> {
    let Some(s) = Strip::cut(f, a.0 as usize, a.1 as usize, (a.2 as usize).min(f.w - a.0 as usize), (a.3 as usize).min(f.h - a.1 as usize)) else { return vec![] };
    // 겹쳐 그린 반투명 거래량은 봉보다 넓을 수 있다. 다른 색을 바탕과 섞은 색이면 봉 색이 아니다.
    let mut px: Vec<C3> = s.px.iter().copied().step_by(3).filter(|c| vivid(*c)).collect(); let all = px.len(); let mut v: Vec<(C3, usize)> = vec![];
    while v.len() < 10 && let Some(c) = common(px.iter().copied()) { let n = px.len(); px.retain(|p| !near(*p, c, 24)); let k = n - px.len(); if k == 0 || k * 200 < all { break } v.push((c, k)) }
    let solid: Vec<C3> = v.iter().filter(|q| !v.iter().any(|b| b.0 != q.0 && blend(q.0, s.bg, &[b.0]).is_some_and(|t| t.1 < 0.85))).map(|q| q.0).collect();
    let Some(one) = solid.first().copied() else { return vec![] }; let mut out = vec![one]; out.extend(solid.into_iter().find(|c| !near(*c, one, 60))); out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn prices_snap_to_round_steps() {
        let mut p = vec![45198.7, 45399.2, 45601.0, 45799.4]; assert!(snap(&mut p)); assert_eq!(p, vec![45200.0, 45400.0, 45600.0, 45800.0]);
        assert!(!snap(&mut [45270.0, 45470.0, 45670.0, 45870.0])); assert!(!snap(&mut [100.0, 137.0, 174.0, 211.0]));
    }
    #[test] fn map_fits_a_line() { let m = Map::fit(&[(100.0, 300.0), (200.0, 200.0), (300.0, 100.0)]).unwrap(); assert!((m.y(150.0) - 250.0).abs() < 1e-9 && (m.price(250.0) - 150.0).abs() < 1e-9); assert!(Map::fit(&[(1.0, 1.0), (2.0, 2.0)]).is_none()) }
}
