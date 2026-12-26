//! 한 화면에 있는 차트들. 차트가 하나면 화면 전체를 그대로 분석하고, 여러 개면 하나씩 잘라 동시에 분석해 각 차트 안에만 그린다.
//! 시간(now)과 받은 내용만으로 움직여서 화면 없이도 시험할 수 있다.
use crate::{engine::Event, frame::Frame, geom::R, ops::{Kind, Op, boxes, number}, platform::draw::Ctx, score::{Side, Signal}, stage::Stage};
use std::sync::Arc;

/// 한 번에 분석하는 차트 수. 더 많으면 큰 것부터 고른다.
pub const MAX: usize = 6;
const WHOLE: R = R { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };

/// AI 에게 보낼 그림 한 장과 직전 기준 가격
/// part 는 몇 번째 차트인지
pub struct Job { pub part: usize, pub frame: Arc<Frame>, pub hint: String }
pub enum Step { Go, Launch(Vec<Job>), Done(Result<Summary, String>) }
#[derive(Clone, Copy, Debug, Default)] pub struct Summary { pub charts: usize, pub count: u32, pub first: f64, pub total: f64 }

struct Pane { at: R, stage: Stage }
struct Part { w: f64, h: f64, done: bool, empty: bool }
/// finding: 화면 전체를 보내 놓고 차트가 하나인지 여러 개인지 아직 모르는 상태
struct Run { frame: Arc<Frame>, t0: f64, parts: Vec<Part>, found: Vec<R>, finding: bool, count: u32, first: f64, error: Option<String> }
/// shot: 마지막 분석에 보낸 화면
pub struct Board { panes: Vec<Pane>, layout: Vec<R>, run: Option<Run>, shot: Option<Arc<Frame>>, good: Vec<usize> }

/// 분석이 끝난 차트에서 가격을 따라가고 채점하는 데 필요한 것. 좌표는 화면 픽셀이다.
pub struct Plan { pub pane: (f64, f64, f64, f64), pub area: (f64, f64, f64, f64), pub now: f64, pub points: Vec<(f64, f64)>, pub signals: Vec<Signal> }

fn close(a: &R, b: &R) -> bool { (a.x - b.x).abs() < 0.02 && (a.y - b.y).abs() < 0.02 && (a.w - b.w).abs() < 0.03 && (a.h - b.h).abs() < 0.03 }

impl Board {
    pub fn new() -> Self { Board { panes: vec![Pane { at: WHOLE, stage: Stage::new() }], layout: vec![], run: None, shot: None, good: vec![] } }

    /// find: 차트 배치를 다시 찾는다. 배치가 그대로일 때는 찾는 시간을 아낀다.
    pub fn begin(&mut self, frame: Arc<Frame>, find: bool, now: f64) -> Vec<Job> {
        if find { self.layout.clear() } self.shot = Some(frame.clone());
        self.good.clear(); self.run = Some(Run { t0: now, parts: vec![], found: vec![], finding: false, count: 0, first: 0.0, error: None, frame });
        if self.layout.is_empty() {
            let light = self.run.as_ref().unwrap().frame.light(); for p in &mut self.panes { p.stage.begin(now); p.stage.set_light(light) }
            let r = self.run.as_mut().unwrap(); r.finding = true; r.parts = vec![Part { w: r.frame.w as f64, h: r.frame.h as f64, done: false, empty: false }];
            vec![Job { part: 0, frame: r.frame.clone(), hint: if self.panes.len() == 1 { hint(&self.panes[0].stage.goals()) } else { String::new() } }]
        } else { self.split(now) }
    }

    /// 배치는 그대로 두고 고른 차트만 다시 분석한다. 배치를 모르면(차트 하나) 전체를 분석한다.
    pub fn again(&mut self, frame: Arc<Frame>, which: &[usize], now: f64) -> Vec<Job> {
        if self.layout.is_empty() || self.layout.len() != self.panes.len() { return self.begin(frame, false, now) }
        self.shot = Some(frame.clone());
        self.good.clear(); self.run = Some(Run { t0: now, parts: vec![], found: vec![], finding: false, count: 0, first: 0.0, error: None, frame });
        for i in which { self.panes[*i].stage.begin(now) }
        self.jobs(which)
    }
    /// 고른 차트의 그림을 지우고, 분석 중이었으면 그 결과를 버린다. 이것으로 분석이 다 끝났으면 true
    pub fn drop_charts(&mut self, which: &[usize], now: f64) -> bool {
        for i in which { if let Some(p) = self.panes.get_mut(*i) { p.stage.end(now, false); p.stage.clear(now) } }
        let Some(r) = self.run.as_mut() else { return false };
        for i in which { if let Some(p) = r.parts.get_mut(*i) { p.done = true } }
        let over = r.parts.iter().all(|p| p.done); if over { self.run = None } over
    }
    pub fn len(&self) -> usize { self.panes.len() }
    /// 차트마다 캔들이 있는 자리 (창 전체를 1 로 본 좌표)
    pub fn areas(&self) -> Vec<Option<R>> { self.panes.iter().map(|p| p.stage.area().map(|a| R { x: p.at.x + a.x * p.at.w, y: p.at.y + a.y * p.at.h, w: a.w * p.at.w, h: a.h * p.at.h })).collect() }
    /// 매수·매도와 목표 가격. 결과가 달라졌는지 볼 때 쓴다.
    pub fn prices(&self, i: usize) -> Vec<String> { let mut v: Vec<String> = self.panes.get(i).map(|p| p.stage.goals().into_iter().map(|g| format!("{:?}{}", g.0, g.1)).collect()).unwrap_or_default(); v.sort(); v }

    /// 마지막 분석에서 성공한 차트들
    pub fn good(&self) -> &[usize] { &self.good }
    pub fn shot(&self) -> Option<Arc<Frame>> { self.shot.clone() }
    pub fn stage(&mut self, i: usize) -> Option<&mut Stage> { self.panes.get_mut(i).map(|p| &mut p.stage) }
    /// 가격을 따라가는 데 쓸 값. 가격이나 차트 자리를 모르면 없다.
    pub fn plan(&self, i: usize) -> Option<Plan> {
        let (p, f) = (self.panes.get(i)?, self.shot.as_ref()?); let (w, h) = (f.w as f64, f.h as f64); let s = &p.stage;
        let (px, py, pw, ph) = (p.at.x * w, p.at.y * h, p.at.w * w, p.at.h * h); let a = s.area()?; let y = |v: f64| py + v * ph;
        let goal = |k| s.find(k).and_then(|o| Some((number(&o.goal.as_ref()?.price)?, o.pts[0].1, o))); let line = |k| s.find(k).and_then(|o| { let e = o.entry.as_ref()?; Some((number(&e.price)?, e.y, o)) });
        let now = [Kind::GoalUp, Kind::GoalDown].into_iter().find_map(|k| Some(goal(k)?.2.goal.as_ref()?.now))?;
        let all = [line(Kind::Up), line(Kind::Down), line(Kind::StopUp), line(Kind::StopDown), goal(Kind::GoalUp), goal(Kind::GoalDown)];
        // 화면 밖 목표가는 끝에 붙여 그리므로 좌표를 맞추는 데 쓰지 않는다
        let points = all.iter().flatten().filter(|q| q.1 > 0.002 && q.1 < 0.998).map(|q| (q.0, y(q.1))).collect();
        let name = s.find(Kind::Name).map(|o| o.label.clone()).unwrap_or_default();
        let signals = [(Side::Buy, 0, 2, 4), (Side::Sell, 1, 3, 5)].into_iter().filter(|q| s.ratio(q.0).is_some()).filter_map(|(side, e, x, g)| {
            let (e, x, g) = (all[e]?, all[x]?, all[g]?); Some(Signal { skip: s.wait(side), part: i, name: name.clone(), side, entry: e.0, goal: g.0, stop: x.0, text: [e, g, x].map(|q| q.2.price().unwrap_or_default().to_string()) })
        }).collect();
        Some(Plan { pane: (px, py, pw, ph), area: (px + a.x * pw, py + a.y * ph, a.w * pw, a.h * ph), now, points, signals })
    }
    /// 차트 창의 위쪽 끝과 높이 (화면 픽셀)
    pub fn span(&self, i: usize, h: f64) -> (f64, f64) { self.panes.get(i).map_or((0.0, h), |p| (p.at.y * h, p.at.h * h)) }

    /// 배치대로 잘라 차트마다 하나씩 맡긴다
    fn split(&mut self, now: f64) -> Vec<Job> {
        self.arrange(self.layout.clone(), now);
        let all: Vec<usize> = (0..self.panes.len()).collect(); self.jobs(&all)
    }
    fn jobs(&mut self, which: &[usize]) -> Vec<Job> {
        let r = self.run.as_mut().unwrap(); r.finding = false; r.parts.clear();
        self.panes.iter_mut().enumerate().filter_map(|(part, p)| {
            let on = which.contains(&part); if !on { r.parts.push(Part { w: 1.0, h: 1.0, done: true, empty: true }); return None }
            let (w, h) = (r.frame.w as f64, r.frame.h as f64);
            let f = Arc::new(r.frame.crop((p.at.x * w).round() as usize, (p.at.y * h).round() as usize, (p.at.w * w).round() as usize, (p.at.h * h).round() as usize));
            r.parts.push(Part { w: f.w as f64, h: f.h as f64, done: false, empty: false }); p.stage.set_light(f.light());
            Some(Job { part, frame: f, hint: hint(&p.stage.goals()) })
        }).collect()
    }

    /// 자리가 같은 차트는 그림을 이어받고, 없어진 차트의 그림은 버린다
    fn arrange(&mut self, at: Vec<R>, now: f64) {
        let mut old = std::mem::take(&mut self.panes);
        self.panes = at.into_iter().map(|at| {
            let mut stage = old.iter().position(|p| close(&p.at, &at)).map_or_else(Stage::new, |i| old.swap_remove(i).stage);
            stage.begin(now); Pane { at, stage }
        }).collect();
    }

    pub fn event(&mut self, part: usize, e: Event, now: f64) -> Step {
        let Some(r) = self.run.as_mut() else { return Step::Go };
        if part >= r.parts.len() || r.parts[part].done { return Step::Go }
        match e {
            Event::Line(l) => {
                let p = &mut r.parts[part];
                if r.finding && let Some(b) = boxes(&l, p.w, p.h) { r.found.push(b); return Step::Go }
                let Some(op) = Op::parse(&l, p.w, p.h) else { return Step::Go };
                if !r.found.is_empty() { return Step::Go }      // 여러 개로 나누기로 했으면 섞여 온 그림은 쓰지 않는다
                if op.kind == Kind::None { p.empty = true; return Step::Go }
                r.count += 1; if r.count == 1 { r.first = now - r.t0 }
                // 전에는 여러 개였는데 이제 하나다
                if r.finding && !(self.panes.len() == 1 && close(&self.panes[0].at, &WHOLE)) { self.arrange(vec![WHOLE], now) }
                self.panes[part].stage.add(op, now);
            }
            Event::Done(d) => {
                if d.is_ok() { self.good.push(part) } else { self.good.retain(|p| *p != part) }
                r.parts[part].done = true;
                if r.finding && d.is_ok() && !r.found.is_empty() {
                    self.layout = tidy(std::mem::take(&mut r.found));
                    self.good.clear(); return Step::Launch(self.split(now));
                }
                let empty = r.parts[part].empty;
                if r.finding { for p in &mut self.panes { p.stage.end(now, d.is_ok()); } } else { self.panes[part].stage.end(now, d.is_ok()); }
                if let Err(m) = d { r.error = Some(m) }
                // 잘라 낸 자리에 차트가 없으면 배치가 바뀐 것이니 다음에는 다시 찾는다
                if empty { self.layout.clear() }
                if r.parts.iter().all(|p| p.done) {
                    let r = self.run.take().unwrap();
                    return Step::Done(match r.error { Some(m) => Err(m), None => Ok(Summary { charts: r.parts.iter().filter(|p| !p.empty).count(), count: r.count, first: r.first, total: now - r.t0 }) });
                }
            }
        }
        Step::Go
    }

    /// 분석을 멈추고 그림을 지운다. 배치도 잊는다.
    pub fn clear(&mut self, now: f64) { self.run = None; self.layout.clear(); for p in &mut self.panes { p.stage.end(now, false); p.stage.clear(now) } }
    pub fn animating(&self, now: f64) -> bool { self.panes.iter().any(|p| p.stage.animating(now)) }
    /// 마지막 선까지 다 그어지는 시각
    pub fn drawn(&self) -> f64 { self.panes.iter().map(|p| p.stage.drawn()).fold(0.0, f64::max) }
    pub fn goals(&self) -> Vec<Vec<(Kind, String)>> { self.panes.iter().map(|p| p.stage.goals()).collect() }

    pub fn draw(&mut self, c: Ctx, w: f64, h: f64, now: f64) {
        for p in &mut self.panes {
            let r = R { x: p.at.x * w, y: p.at.y * h, w: p.at.w * w, h: p.at.h * h };
            let k = (r.w / 800.0).min(r.h / 450.0).clamp(0.6, 1.0);      // 작은 차트에서는 글자와 표도 작게
            p.stage.set_small(r.w < 560.0 || r.h < 340.0);
            c.within(r, k, || p.stage.draw(c, r.w / k, r.h / k, now));
        }
    }
}

/// 너무 작거나 거의 겹치는 것을 빼고, 큰 것부터 고른 뒤 왼쪽 위부터 늘어놓는다
fn tidy(mut v: Vec<R>) -> Vec<R> {
    v.retain(|r| r.w > 0.08 && r.h > 0.08);
    v.sort_by(|a, b| (b.w * b.h).total_cmp(&(a.w * a.h)));
    let mut out: Vec<R> = vec![];
    for r in v {
        let over = |o: &R| { let (w, h) = ((r.x + r.w).min(o.x + o.w) - r.x.max(o.x), (r.y + r.h).min(o.y + o.h) - r.y.max(o.y)); w > 0.0 && h > 0.0 && w * h > 0.5 * r.w * r.h };
        if out.len() < MAX && !out.iter().any(over) { out.push(r) }
    }
    out.sort_by(|a, b| ((a.y * 20.0).round(), a.x).partial_cmp(&((b.y * 20.0).round(), b.x)).unwrap());
    if out.is_empty() { out.push(WHOLE) }
    out
}

/// 다시 볼 때마다 가격이 이유 없이 바뀌지 않게 직전 값을 알려 준다
fn hint(g: &[(Kind, String)]) -> String {
    if g.is_empty() { return String::new() }
    let v: Vec<String> = g.iter().map(|(k, p)| format!("{} {p}", match k { Kind::GoalUp => "H", Kind::GoalDown => "L", Kind::Up => "U", _ => "D" })).collect();
    format!(" 직전 기준 가격: {}. 이미 닿은 것만 새로 정하고 나머지는 그대로 쓴다. 따지지 말고 바로 답한다.", v.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn screen() -> Arc<Frame> { Arc::new(Frame::shrink(&vec![7u8; 1000 * 500 * 4], 4000, 1000, 500, 1920, 1)) }
    fn line(b: &mut Board, part: usize, s: &str, t: f64) { assert!(matches!(b.event(part, Event::Line(s.into()), t), Step::Go)) }
    fn price(b: &Board, i: usize, k: Kind) -> Option<String> { b.goals()[i].iter().find(|g| g.0 == k).map(|g| g.1.clone()) }
    fn two(b: &mut Board, t: f64) -> Vec<Job> {
        line(b, 0, "B 0,0 500,500", t); line(b, 0, "B 500,0 1000,500", t);
        match b.event(0, Event::Done(Ok(())), t) { Step::Launch(j) => j, _ => panic!("나누지 않음") }
    }

    #[test] fn one_chart_goes_straight_through() {
        let mut b = Board::new(); let j = b.begin(screen(), false, 1.0);
        assert_eq!((j.len(), j[0].frame.w, j[0].hint.as_str()), (1, 1000, ""));
        line(&mut b, 0, "U 100 45,170 900,250 950,100 \"a", 2.0);
        let Step::Done(Ok(s)) = b.event(0, Event::Done(Ok(())), 3.0) else { panic!() };
        assert_eq!((s.charts, s.count, s.total), (1, 1, 2.0)); assert_eq!(price(&b, 0, Kind::Up).unwrap(), "45,170");
        assert!(b.begin(screen(), false, 9.0)[0].hint.contains("U 45,170"));
    }
    #[test] fn charts_never_mix() {
        let mut b = Board::new(); b.begin(screen(), false, 1.0); let j = two(&mut b, 2.0);
        assert_eq!(j.iter().map(|j| (j.frame.w, j.frame.h)).collect::<Vec<_>>(), vec![(500, 500); 2]);
        line(&mut b, 1, "U 100 72,400 400,250 450,100 \"a", 3.0); line(&mut b, 0, "U 100 45,170 400,250 450,100 \"a", 3.1);
        assert!(matches!(b.event(0, Event::Done(Ok(())), 4.0), Step::Go));
        let Step::Done(Ok(s)) = b.event(1, Event::Done(Ok(())), 5.0) else { panic!() }; assert_eq!((s.charts, s.total), (2, 4.0));
        assert_eq!((price(&b, 0, Kind::Up).unwrap(), price(&b, 1, Kind::Up).unwrap()), ("45,170".into(), "72,400".into()));
        // 배치가 그대로면 찾는 단계 없이 바로 두 개를 맡기고, 직전 가격도 제 차트 것만 준다
        let j = b.begin(screen(), false, 20.0); assert_eq!(j.len(), 2); assert!(j[0].hint.contains("45,170") && !j[0].hint.contains("72,400") && j[1].hint.contains("72,400"));
    }
    #[test] fn one_failure_keeps_the_other_chart() {
        let mut b = Board::new(); b.begin(screen(), false, 1.0); two(&mut b, 2.0);
        line(&mut b, 0, "U 100 45,170 400,250 450,100 \"a", 3.0); b.event(0, Event::Done(Ok(())), 3.0);
        assert!(matches!(b.event(1, Event::Done(Err("끊김".into())), 4.0), Step::Done(Err(_)))); assert_eq!(price(&b, 0, Kind::Up).unwrap(), "45,170");
    }
    #[test] fn finding_again_keeps_or_drops_panes() {
        let mut b = Board::new(); b.begin(screen(), false, 1.0); two(&mut b, 2.0);
        for i in 0..2 { line(&mut b, i, &format!("U 100 {}5,170 400,250 450,100 \"a", i + 4), 3.0); b.event(i, Event::Done(Ok(())), 3.0); }
        assert_eq!(b.begin(screen(), true, 9.0).len(), 1); let j = two(&mut b, 10.0); assert!(j[1].hint.contains("55,170"));
        for i in 0..2 { b.event(i, Event::Done(Ok(())), 11.0); }
        // 이제 하나만 있다
        b.begin(screen(), true, 20.0); line(&mut b, 0, "R 100 50 900 \"저항", 21.0); b.event(0, Event::Done(Ok(())), 22.0); assert_eq!(b.goals().len(), 1);
    }
    #[test] fn empty_crop_means_layout_changed() {
        let mut b = Board::new(); b.begin(screen(), false, 1.0); two(&mut b, 2.0);
        line(&mut b, 0, "N \"차트 없음", 3.0); for i in 0..2 { b.event(i, Event::Done(Ok(())), 3.0); } assert_eq!(b.begin(screen(), false, 9.0).len(), 1);
    }
    #[test] fn only_chosen_charts_run_again() {
        let mut b = Board::new(); b.begin(screen(), false, 1.0); two(&mut b, 2.0);
        for i in 0..2 { line(&mut b, i, &format!("U 100 {}5,170 400,250 450,100 \"a", i + 4), 3.0); b.event(i, Event::Done(Ok(())), 3.0); }
        let j = b.again(screen(), &[1], 9.0); assert_eq!(j.iter().map(|j| j.part).collect::<Vec<_>>(), vec![1]);
        line(&mut b, 1, "U 90 66,000 400,250 450,80 \"a", 10.0);
        let Step::Done(Ok(s)) = b.event(1, Event::Done(Ok(())), 11.0) else { panic!() }; assert_eq!(s.charts, 1);
        assert_eq!((price(&b, 0, Kind::Up).unwrap(), price(&b, 1, Kind::Up).unwrap()), ("45,170".into(), "66,000".into()));
    }
    #[test] fn switched_chart_drops_its_late_result() {
        let mut b = Board::new(); b.begin(screen(), false, 1.0); two(&mut b, 2.0);
        assert!(!b.drop_charts(&[1], 2.5)); line(&mut b, 1, "U 100 72,400 400,250 450,100 \"a", 3.0);
        assert!(matches!(b.event(0, Event::Done(Ok(())), 4.0), Step::Done(Ok(_)))); assert!(b.goals()[1].is_empty());
        b.again(screen(), &[1], 5.0); assert!(b.drop_charts(&[1], 5.5));
    }
    #[test] fn tidy_drops_tiny_and_overlapping() {
        let r = |x, y, w, h| R { x, y, w, h };
        let v = tidy(vec![r(0.5, 0.0, 0.5, 0.5), r(0.0, 0.0, 0.5, 0.5), r(0.01, 0.01, 0.48, 0.48), r(0.0, 0.9, 0.05, 0.05), r(0.0, 0.5, 0.5, 0.5)]);
        assert_eq!(v.iter().map(|r| (r.x, r.y)).collect::<Vec<_>>(), vec![(0.0, 0.0), (0.5, 0.0), (0.0, 0.5)]);
        assert_eq!(tidy((0..9).map(|i| r(i as f64 * 0.1, 0.0, 0.1, 0.9)).collect()).len(), MAX);
    }
}
