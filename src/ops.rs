//! AI 가 한 줄에 하나씩 내보내는 그리기 명령. 형식은 resources/prompt.md 에 있다.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Chart, Resist, Support, Trend, Zone, Pattern, Mark, Up, Down, GoalUp, GoalDown, StopUp, StopDown, Name, None }

pub type Pt = (f64, f64);

/// 좌표는 0..1 로 정규화해 보관한다.
#[derive(Clone, Debug)]
pub struct Op { pub kind: Kind, pub sub: String, pub pts: Vec<Pt>, pub touch: Vec<Pt>, pub label: String, pub goal: Option<Goal>, pub entry: Option<Entry> }

/// 매수·매도 기준선. 축이 안 보이는 차트에서는 가격이 빈다.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry { pub y: f64, pub price: String }

/// 목표 가격 표시. rate 는 지금 가격과의 차이(%)로, AI 계산을 믿지 않고 앱이 구한다. now 는 AI 가 읽은 지금 가격이다.
#[derive(Clone, Debug, PartialEq)]
pub struct Goal { pub price: String, pub rate: f64, pub now: f64 }

/// 축에 적힌 가격을 숫자로. 쉼표를 빼고 읽는다.
pub fn number(s: &str) -> Option<f64> { s.replace(',', "").parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0) }

/// 진입가에서 목표가와 손절가까지의 거리 비율. 목표나 손절이 거꾸로 놓였으면 없다.
pub fn reward(entry: f64, goal: f64, stop: f64) -> Option<f64> {
    let (win, lose) = (goal - entry, entry - stop);
    (win * lose > 0.0).then(|| win / lose)
}

/// 차트가 여러 개일 때 오는 위치 줄 `B x1,y1 x2,y2`
pub fn boxes(line: &str, w: f64, h: f64) -> Option<crate::geom::R> {
    let v: Vec<f64> = line.trim().strip_prefix("B ")?.split([' ', ',']).filter(|s| !s.is_empty()).map(|s| s.parse().ok()).collect::<Option<_>>()?;
    let [a, b, c, d] = v[..] else { return None };
    let (x, y, x2, y2) = ((a / w).clamp(0.0, 1.0), (b / h).clamp(0.0, 1.0), (c / w).clamp(0.0, 1.0), (d / h).clamp(0.0, 1.0));
    (x2 > x && y2 > y).then_some(crate::geom::R { x, y, w: x2 - x, h: y2 - y })
}

impl Op {
    /// 형식이 어긋난 줄은 None 으로 버린다.
    pub fn parse(line: &str, w: f64, h: f64) -> Option<Op> {
        let (head, label) = line.trim().split_once('"').unwrap_or((line.trim(), ""));
        let label: String = label.trim_end_matches('"').trim().chars().take(24).collect();
        let mut f = head.split_whitespace();
        let code = f.next()?;
        let rest: Vec<&str> = f.collect();
        let fx = |v: f64| (v / w).clamp(0.0, 1.0);
        let fy = |v: f64| (v / h).clamp(0.0, 1.0);
        let num = |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite());
        let pts: Vec<Pt> = rest.iter().filter_map(|s| s.split_once(',')).filter_map(|(x, y)| Some((fx(num(x)?), fy(num(y)?)))).collect();
        let word = || rest.first().filter(|s| s.chars().all(|c| c.is_ascii_lowercase())).map(|s| s.to_string()).unwrap_or_default();
        let is_box = |p: &[Pt]| p.len() == 2 && p[1].0 > p[0].0 && p[1].1 > p[0].1;
        let mut op = Op { kind: Kind::None, sub: String::new(), pts: vec![], touch: vec![], label, goal: None, entry: None };
        match code {
            "N" => {}
            "I" if !op.label.is_empty() => op.kind = Kind::Name,
            "C" | "Z" if is_box(&pts) => { op.kind = if code == "C" { Kind::Chart } else { Kind::Zone }; op.sub = word(); op.pts = pts }
            "R" | "S" if rest.len() >= 3 => {
                let (mut y, mut a, b) = (fy(num(rest[0])?), fx(num(rest[1])?), fx(num(rest[2])?));
                // 가끔 y 자리에 x 를 적는다. 닿은 점들이 서로 맞으면 그 높이를 믿는다.
                let (lo, hi) = pts.iter().fold((1.0, 0.0), |(l, h): (f64, f64), p| (l.min(p.1), h.max(p.1)));
                if pts.len() >= 2 && hi - lo < 0.01 && !(lo - 0.02..=hi + 0.02).contains(&y) { y = (lo + hi) / 2.0; a = pts[0].0 }
                if b <= a { return None }
                op.kind = if code == "R" { Kind::Resist } else { Kind::Support };
                op.pts = vec![(a, y), (b, y)];
                // 선 높이와 동떨어진 점은 잘못 짚은 것이다
                op.touch = pts.into_iter().filter(|p| (p.1 - y).abs() < 0.015).map(|p| (p.0, y)).collect();
            }
            "T" if pts.len() >= 2 && (pts[0].0 - pts[pts.len() - 1].0).abs() > 0.001 => {
                op.kind = Kind::Trend; op.pts = vec![pts[0], pts[pts.len() - 1]];    // 닿은 점을 여럿 보내면 양 끝만 잇는다
                if op.pts[0].0 > op.pts[1].0 { op.pts.reverse() }
            }
            "P" if pts.len() >= 2 => { op.kind = Kind::Pattern; op.pts = pts }
            "U" | "D" if rest.len() >= 4 => {
                let y = fy(num(rest[0])?);
                let price = if number(rest[1]).is_some() { rest[1].to_string() } else { String::new() };
                let path: Vec<Pt> = rest[2..].iter().filter_map(|s| s.split_once(',')).filter_map(|(a, b)| Some((fx(num(a)?), fy(num(b)?)))).collect();
                if path.len() < 2 { return None }
                // 기준선이 지금 가격의 반대쪽에 있으면 매수와 매도가 뒤바뀌므로 버린다
                let up = code == "U"; let now = path[0].1;
                if (up && y > now + 0.004) || (!up && y < now - 0.004) { return None }
                op.kind = if up { Kind::Up } else { Kind::Down }; op.pts = path; op.entry = Some(Entry { y, price });
            }
            "E" | "F" if rest.len() >= 2 => {
                op.kind = if code == "E" { Kind::StopUp } else { Kind::StopDown };
                let y = fy(num(rest[0])?); number(rest[1])?;
                op.pts = vec![(1.0, y)]; op.entry = Some(Entry { y, price: rest[1].to_string() });
            }
            "M" if pts.len() == 1 => { op.kind = Kind::Mark; op.sub = word(); op.pts = pts }
            "H" | "L" if rest.len() >= 3 => {
                let (y, goal, cur) = (fy(num(rest[0])?), number(rest[1])?, number(rest[2])?);
                let up = code == "H";
                // 방향이 거꾸로인 목표가는 버린다
                if (goal > cur) != up || goal == cur { return None }
                op.kind = if up { Kind::GoalUp } else { Kind::GoalDown };
                op.pts = vec![(1.0, y)];
                op.goal = Some(Goal { price: rest[1].into(), rate: (goal / cur - 1.0) * 100.0, now: cur });
            }
            _ => return None,
        }
        Some(op)
    }

    /// 다음 분석에 이어 줄 가격
    pub fn price(&self) -> Option<&str> { self.goal.as_ref().map(|g| &g.price).or(self.entry.as_ref().map(|e| &e.price)).map(String::as_str).filter(|p| !p.is_empty()) }

    /// 다시 분석했을 때 같은 도형으로 볼지. 같으면 새로 긋지 않고 자리만 맞춘다.
    pub fn same(&self, o: &Op) -> bool {
        const NEAR: f64 = 0.015;
        self.kind == o.kind && match self.kind {
            Kind::Chart | Kind::Up | Kind::Down | Kind::GoalUp | Kind::GoalDown | Kind::StopUp | Kind::StopDown | Kind::Name => true,
            Kind::Resist | Kind::Support => (self.pts[0].1 - o.pts[0].1).abs() < NEAR,
            _ => self.sub == o.sub && self.pts.len() == o.pts.len()
                && self.pts.iter().zip(&o.pts).all(|(a, b)| (a.0 - b.0).abs() < NEAR * 1.5 && (a.1 - b.1).abs() < NEAR),
        }
    }
}

/// 명령 한 줄의 좌표에만 배율을 곱한다. 가격과 이름표는 그대로 둔다.
pub fn rescale(line: &str, kx: f64, ky: f64, digits: usize) -> String {
    let (head, label) = line.split_once('"').map_or((line, None), |(a, b)| (a, Some(b)));
    let one = |s: &str, k: f64| s.parse::<f64>().map_or(s.to_string(), |v| format!("{:.digits$}", v * k)); let pair = |s: &str| s.split_once(',').map_or(s.to_string(), |(x, y)| format!("{},{}", one(x, kx), one(y, ky)));
    let mut f = head.split_whitespace(); let Some(code) = f.next() else { return line.into() }; let mut out = vec![code.to_string()];
    for (i, t) in f.enumerate() { out.push(match (code, i) {
        ("C" | "Z" | "T" | "P" | "M" | "B", _) => pair(t),
        ("R" | "S" | "U" | "D" | "H" | "L" | "E" | "F", 0) => one(t, ky),
        ("R" | "S", 1 | 2) => one(t, kx), ("R" | "S", _) => pair(t),
        ("U" | "D", 2..) => pair(t),
        _ => t.to_string(),
    }) }
    match label { Some(l) => format!("{} \"{l}", out.join(" ")), None => out.join(" ") }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(s: &str) -> Option<Op> { Op::parse(s, 1000.0, 500.0) }

    #[test] fn reads_every_command() {
        for (s, k, n) in [("C up 10,10 900,400 \"1분 상승", Kind::Chart, 2), ("R 100 50 900 60,100 70,101 \"저항 72,400", Kind::Resist, 2),
            ("S 100 50 900 \"지지", Kind::Support, 2), ("T 500,100 100,300 \"추세", Kind::Trend, 2), ("Z range 1,1 5,5 \"횡보", Kind::Zone, 2),
            ("P 1,1 2,2 3,3 \"삼각형", Kind::Pattern, 3), ("M volume 5,5 \"급증", Kind::Mark, 1), ("U 60 45,170 1,100 3,50 \"돌파", Kind::Up, 2),
            ("D 200 44,500 1,100 3,250 \"이탈", Kind::Down, 2), ("N \"차트를 찾지 못함", Kind::None, 0)] {
            let o = p(s).expect(s); assert_eq!((o.kind, o.pts.len()), (k, n), "{s}"); assert!(!o.label.is_empty());
        }
    }
    #[test] fn label_keeps_commas_and_touch_is_separate() {
        let o = p("R 100 50 900 60,100 \"저항 72,400").unwrap();
        assert_eq!((o.label.as_str(), o.touch.len()), ("저항 72,400", 1));
    }
    #[test] fn level_follows_its_touches() {
        let o = p("S 322 568 900 322,400 671,400 \"지지").unwrap();
        assert_eq!((o.pts[0], o.pts[1]), ((0.322, 0.8), (0.9, 0.8)));
    }
    #[test] fn goal_has_price_and_rate() {
        let o = p("H 50 45,690 45,000 \"횡보폭만큼").unwrap(); let g = o.goal.unwrap();
        assert_eq!((o.kind, o.pts[0], g.price.as_str()), (Kind::GoalUp, (1.0, 0.1), "45,690")); assert!((g.rate - 1.5333).abs() < 0.001);
        assert!(p("L 400 1.0815 1.0823 \"직전 저점").unwrap().goal.unwrap().rate < 0.0);
    }
    #[test] fn entry_has_line_and_price() {
        let o = p("U 60 45,170 900,100 950,50 \"저항 돌파").unwrap();
        assert_eq!(o.entry, Some(Entry { y: 0.12, price: "45,170".into() })); assert_eq!(o.pts, vec![(0.9, 0.2), (0.95, 0.1)]);
        assert_eq!(p("D 200 - 900,100 950,250 \"지지 이탈").unwrap().entry.unwrap().price, "");
    }
    #[test] fn stop_and_name() {
        let o = p("E 250 44,900 \"눌림 저점").unwrap(); assert_eq!((o.kind, o.entry.unwrap().y), (Kind::StopUp, 0.5)); assert!(p("F 250 - \"x").is_none());
        let o = p("I \"삼성전자 1분").unwrap(); assert_eq!((o.kind, o.label.as_str()), (Kind::Name, "삼성전자 1분")); assert!(p("I \"").is_none());
    }
    #[test] fn reward_needs_goal_and_stop_on_both_sides() {
        assert_eq!(reward(100.0, 120.0, 90.0), Some(2.0)); assert_eq!(reward(100.0, 90.0, 104.0), Some(2.5));
        assert_eq!(reward(100.0, 120.0, 105.0), None); assert_eq!(reward(100.0, 100.0, 90.0), None);
    }
    #[test] fn entry_on_wrong_side_is_dropped() { for s in ["U 200 1,000 900,100 950,50 \"x", "D 50 1,000 900,100 950,250 \"x"] { assert!(p(s).is_none(), "{s}") } }
    #[test] fn goal_on_wrong_side_is_dropped() { for s in ["H 50 44,000 45,000 \"x", "L 50 46,000 45,000 \"x", "H 50 - - \"x", "H 50 45,000 45,000 \"x"] { assert!(p(s).is_none(), "{s}") } }
    #[test] fn rescale_leaves_prices_alone() {
        let r = |s| rescale(s, 2.0, 0.5, 0);
        assert_eq!(r("U 200 45,170 100,40 110,20 \"돌파 45,170"), "U 100 45,170 200,20 220,10 \"돌파 45,170"); assert_eq!(r("R 100 10 90 10,100 50,100 \"저항"), "R 50 20 180 20,50 100,50 \"저항");
        assert_eq!(r("H 100 46,000 44,950 \"a"), "H 50 46,000 44,950 \"a"); assert_eq!(r("E 100 45,010 \"a"), "E 50 45,010 \"a"); assert_eq!(r("C up 10,100 90,400 \"a"), "C up 20,50 180,200 \"a");
        assert_eq!(r("B 0,0 500,1000"), "B 0,0 1000,500"); assert_eq!(r("I \"삼성 1분"), "I \"삼성 1분"); assert_eq!(r(""), "");
    }
    #[test] fn trend_runs_left_to_right() { let o = p("T 500,100 100,300 \"a").unwrap(); assert!(o.pts[0].0 < o.pts[1].0); assert_eq!(p("T 1,9 2,8 3,7 \"a").unwrap().pts.len(), 2) }
    #[test] fn rejects_broken_lines() {
        for s in ["", "설명입니다", "```", "R 100 900 50 \"x", "C up 10,10 \"x", "Z range 5,5 1,1 \"x", "T 1,1 \"x", "M volume \"x", "R a b c \"x", "R nan 1 2 \"x"] { assert!(p(s).is_none(), "{s}") }
    }
    #[test] fn clamps_outside_points() { assert_eq!(p("P 2000,-5 3,2 \"x").unwrap().pts[0], (1.0, 0.0)) }
}
