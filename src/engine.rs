//! AI 연결. 공식 CLI 와 Claude Messages API 를 지원하고, 응답을 줄 단위로 바로 넘긴다.
use crate::{ai::Ai, allow::{self, Need}, board::Job, frame::Frame, platform::process, talk::{Got, Guard, Worker, claude, pixels, words}};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use serde_json::{Value, json};
use std::{io::{BufRead, BufReader, Read}, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering}}, thread, time::Duration};

pub const PROMPT: &str = include_str!("../resources/prompt.md");
const EFFORT: &str = "low";
/// 답을 기다리는 가장 긴 시간(초)
const WAIT: u64 = 60;

#[derive(Clone, Debug)] pub enum Event { Line(String), Done(Result<(), String>) }
/// (몇 번째 분석인지, 그중 몇 번째 차트인지, 내용)
pub type Sink = Arc<dyn Fn(u64, usize, Event) + Send + Sync>;

#[derive(Clone)]
pub enum Mode { Cli(Ai), Api(String) }

struct Shared { model: String, mode: Mode, ready: Mutex<Vec<Worker>>, warming: AtomicBool, want: AtomicUsize, pids: Mutex<Vec<u32>>, turn: AtomicU64, sink: Sink }
pub struct Engine(Arc<Shared>);

/// 분석이 안 된 까닭과 할 일. 받은 오류 글은 영어이고 길어서 그대로 보여 주지 않는다.
#[derive(Clone, Copy, PartialEq, Debug)] pub enum Trouble { Login, Limit, Key, Credit, Offline, Missing, Broken, Model, Allow(Need), Other }
pub fn explain(ai: Ai, raw: &str) -> (Trouble, String, String) {
    let l = raw.to_lowercase(); let has = |k: &[&str]| k.iter().any(|k| l.contains(k)); let s = |a: &str, b: &str| (a.to_string(), b.to_string());
    let (t, (a, b)) = if has(&["찾지 못했습니다"]) { (Trouble::Missing, (format!("{} 프로그램을 찾지 못했습니다", ai.tool()), "설치한 뒤 다시 확인을 눌러 주세요".into())) }
        else if has(&["invalid x-api-key", "invalid api key", "api 401", "api 403"]) { (Trouble::Key, s("API 키가 맞지 않습니다", "API 키 넣기를 눌러 다시 넣어 주세요")) }
        else if let Some(n) = allow::find(raw) { (Trouble::Allow(n), n.brief(ai)) }
        else if has(&["not logged in", "/login", "oauth", "authentication", "unauthorized", "sign in", "log in"]) { (Trouble::Login, (format!("{} 로그인이 필요합니다", ai.account()), "로그인한 뒤 다시 확인을 눌러 주세요".into())) }
        else if has(&["credit balance", "billing"]) { (Trouble::Credit, s("API 잔액이 부족합니다", "Claude Console에서 잔액을 채워 주세요")) }
        else if has(&["model is not", "model not", "invalid model", "unknown model", "not supported when using", "unavailable for your account", "not available for your"]) { (Trouble::Model, s("이 계정에서 쓸 수 없는 모델입니다", "점 세 개 메뉴에서 다른 모델을 골라 주세요")) }
        else if has(&["limit", "api 429", "overloaded", "api 529", "quota", "resource_exhausted", "resource exhausted", "at capacity"]) {
            let at = l.find("reset").or(l.find("try again at")).and_then(|i| raw.get(i..)).and_then(when);
            (Trouble::Limit, (format!("{} {}", ai.name(), if has(&["overloaded", "api 529", "at capacity"]) { "쪽이 잠시 붐빕니다" } else { "사용 한도에 도달했습니다" }), at.map_or("잠시 뒤 지금 분석을 눌러 주세요".into(), |t| format!("풀리는 때: {t}"))))
        }
        else if has(&["dns", "connect", "network", "timeout", "timed out", "io:", "연결이 끊김"]) { (Trouble::Offline, (format!("{}에 연결하지 못했습니다", ai.name()), "인터넷 연결을 확인해 주세요".into())) }
        else if has(&["시간 초과"]) { (Trouble::Offline, (format!("{} 답이 오지 않습니다", ai.name()), "인터넷 연결을 확인하고 지금 분석을 눌러 주세요".into())) }
        else if has(&["도중에 끝났습니다", "max_tokens", "중단됨"]) { (Trouble::Broken, s("분석이 도중에 끊겼습니다", "지금 분석을 다시 눌러 주세요")) }
        else { (Trouble::Other, s("분석하지 못했습니다", "지금 분석을 다시 눌러 주세요")) };
    (t, a, b)
}

/// "resets Dec 28 at 3:30pm (Asia/Seoul)" 에서 풀리는 때를 우리말로. 모르는 모양이면 없다.
fn when(s: &str) -> Option<String> {
    const M: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let l = s.split('(').next()?.to_lowercase(); let w: Vec<&str> = l.split([' ', ',', '·']).filter(|x| !x.is_empty()).collect(); let mut out = vec![];
    for (i, t) in w.iter().enumerate() {
        if let Some(m) = M.iter().position(|m| t.len() <= 9 && t.starts_with(m)) && let Some(d) = w.get(i + 1).and_then(|d| d.parse::<u32>().ok()) { out.push(format!("{}월 {d}일", m + 1)) }
        for (e, k) in [("am", "오전"), ("pm", "오후")] { if let Some(n) = t.strip_suffix(e) && n.starts_with(|c: char| c.is_ascii_digit()) { out.push(format!("{k} {n}{}", if n.contains(':') { "" } else { "시" })) } }
    }
    (!out.is_empty()).then(|| out.join(" "))
}

/// 조각으로 오는 글자를 줄 단위로 끊는다
#[derive(Default)] struct Lines(String);
impl Lines {
    fn add(&mut self, s: &str, mut f: impl FnMut(String)) { self.0.push_str(s); while let Some(i) = self.0.find('\n') { let l: String = self.0.drain(..=i).collect(); if !l.trim().is_empty() { f(l.trim().into()) } } }
    fn flush(&mut self, f: impl FnOnce(String)) { let l = std::mem::take(&mut self.0); if !l.trim().is_empty() { f(l.trim().into()) } }
}

impl Shared {
    /// 다음 분석에 쓸 프로그램을 띄워 둔다. 준비에 1~2초 걸리는 AI 도 있어, 그동안 다른 일을 막지 않게 잠그지 않고 띄운다.
    fn warm(&self) {
        let Mode::Cli(ai) = self.mode else { return }; if self.warming.swap(true, Ordering::SeqCst) { return }
        // 차트가 여러 개면 그 수만큼 준비해 둔다
        while { let mut r = self.ready.lock().unwrap(); r.retain_mut(|w| w.fresh()); r.len() < self.want.load(Ordering::SeqCst) } {
            let Ok(w) = Worker::new(ai, &self.model) else { break };
            let mut r = self.ready.lock().unwrap(); if r.len() < self.want.load(Ordering::SeqCst) { r.push(w) } else { drop(r); drop(w) }
        }
        self.warming.store(false, Ordering::SeqCst);
    }
    fn live(&self, turn: u64) -> bool { self.turn.load(Ordering::SeqCst) == turn }
    fn send(&self, turn: u64, part: usize, e: Event) { if cfg!(debug_assertions) && std::env::var_os("CHART_LOG").is_some() { eprintln!("{turn}/{part} {e:?}") } if self.live(turn) { (self.sink)(turn, part, e) } }

    fn cli(&self, ai: Ai, turn: u64, part: usize, f: &Frame, hint: &str) -> Result<(), String> {
        let spare = { let mut r = self.ready.lock().unwrap(); r.retain_mut(|w| w.fresh()); r.pop() };
        let mut w = match spare { Some(w) => w, None => Worker::new(ai, &self.model)? };
        let pid = w.pid(); self.pids.lock().unwrap().push(pid);
        // 답이 오지 않으면 끄고 다음 분석을 할 수 있게 한다
        let guard = Guard::new(pid, WAIT);
        let r = (|| {
            if !self.live(turn) { return Ok(()) }
            w.ask(&BASE64_STANDARD.encode(f.png()), &words(ai, f.w, f.h, hint))?;
            let mut text = Lines::default(); let send = |x| self.send(turn, part, Event::Line(pixels(ai, x, f.w, f.h)));
            loop { match w.next()? { Got::Text(t) => text.add(&t, send), Got::Break => text.flush(send), Got::End(r) => { text.flush(send); return r } _ => {} } }
        })();
        // pid 를 먼저 비운다. 끝난 뒤 다시 쓰인 번호를 끄는 일이 없게 한다.
        self.pids.lock().unwrap().retain(|p| *p != pid);
        if guard.done() && r.is_err() { return Err("시간 초과".into()) }
        r
    }

    fn api(&self, turn: u64, part: usize, f: &Frame, hint: &str, key: &str) -> Result<(), String> {
        // CHART_API_BASE 는 모의 서버로 시험할 때만 쓴다
        let base = std::env::var("CHART_API_BASE").unwrap_or("https://api.anthropic.com".into());
        let body = json!({"model": self.model, "max_tokens": 16000, "stream": true, "fallbacks": "default", "output_config": {"effort": EFFORT},
            "system": [{"type": "text", "text": PROMPT, "cache_control": {"type": "ephemeral"}}], "messages": [{"role": "user", "content": claude(&BASE64_STANDARD.encode(f.png()), &words(Ai::Claude, f.w, f.h, hint))}]}).to_string();
        let mut r = agent().post(format!("{base}/v1/messages")).header("content-type", "application/json").header("x-api-key", key)
            .header("anthropic-version", "2026-10-21").header("anthropic-beta", "server-side-fallback-2026-07-01").send(body).map_err(|e| e.to_string())?;
        if r.status() != 200 {
            let (code, mut s) = (r.status().as_u16(), String::new()); let _ = r.body_mut().as_reader().take(4000).read_to_string(&mut s);
            let j: Value = serde_json::from_str(&s).unwrap_or_default();
            return Err(format!("API {code}: {}", short(j["error"]["message"].as_str().unwrap_or(""))));
        }
        let mut text = Lines::default();
        for l in BufReader::new(r.body_mut().as_reader()).lines() {
            if !self.live(turn) { return Ok(()) }
            let l = l.map_err(|e| e.to_string())?;
            let Some(j) = l.strip_prefix("data:").and_then(|d| serde_json::from_str::<Value>(d).ok()) else { continue };
            if let Some(t) = j["delta"]["text"].as_str() { text.add(t, |x| self.send(turn, part, Event::Line(x))) }
            if let Some(s) = j["delta"]["stop_reason"].as_str() && s != "end_turn" { return Err(format!("응답이 중단됨: {s}")) }
            if let Some(m) = j["error"]["message"].as_str() { return Err(short(m)) }
            if j["type"] == "message_stop" { text.flush(|x| self.send(turn, part, Event::Line(x))); return Ok(()) }
        }
        Err("응답이 끝나기 전에 연결이 끊김".into())
    }
}

/// 연결을 계속 열어 두어 매번 새로 접속하는 시간을 없앤다
fn agent() -> &'static ureq::Agent {
    static A: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    A.get_or_init(|| ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(60))).tls_config(process::tls()).build().into())
}
fn short(s: &str) -> String { s.chars().take(120).collect() }
impl Engine {
    pub fn new(model: String, mode: Mode, sink: Sink) -> Self { Engine(Arc::new(Shared { model, mode, ready: Mutex::default(), warming: AtomicBool::new(false), want: AtomicUsize::new(1), pids: Mutex::default(), turn: AtomicU64::new(0), sink })) }
    /// 실행 준비 시간을 없애려고 다음 분석용 프로세스를 미리 띄워 둔다
    pub fn warm(&self) { let s = self.0.clone(); thread::spawn(move || s.warm()); }
    pub fn cancel(&self) {
        self.0.turn.fetch_add(1, Ordering::SeqCst);
        for p in self.0.pids.lock().unwrap().drain(..) { process::kill(p) }
    }
    /// 맡긴 그림을 모두 동시에 분석한다. 앞선 분석은 멈춘다.
    pub fn analyze(&self, jobs: Vec<Job>) -> u64 {
        self.cancel();
        let turn = self.0.turn.load(Ordering::SeqCst); self.0.want.store(jobs.len().max(1), Ordering::SeqCst);
        for j in jobs {
            let (s, part) = (self.0.clone(), j.part);
            thread::spawn(move || {
                let r = match &s.mode { Mode::Cli(ai) => s.cli(*ai, turn, part, &j.frame, &j.hint), Mode::Api(k) => s.api(turn, part, &j.frame, &j.hint, k) };
                s.send(turn, part, Event::Done(r));
                s.warm();
            });
        }
        turn
    }
    pub fn close(&self) { self.cancel(); self.0.want.store(0, Ordering::SeqCst); self.0.ready.lock().unwrap().clear() }
}

#[cfg(test)]
mod tests {
    use super::*; use Ai::Claude as C;
    #[test] fn errors_become_plain_korean() {
        for (raw, t) in [("Not logged in · Please run /login in Claude Code", Trouble::Login), ("You've hit your session limit · resets 3:30pm (Asia/Seoul)", Trouble::Limit), ("API 401: invalid x-api-key", Trouble::Key), ("API 429: rate limit", Trouble::Limit),
            ("API 400: Your credit balance is too low", Trouble::Credit), ("io: failed to lookup address information: dns", Trouble::Offline), ("claude 명령을 찾지 못했습니다", Trouble::Missing), ("응답이 중단됨: max_tokens", Trouble::Broken), ("claude 가 도중에 끝났습니다", Trouble::Broken), ("API 404: model", Trouble::Other), (allow::REFUSED, Trouble::Allow(Need::Tool)), ("API 403: permission_denied", Trouble::Key)] { assert_eq!(explain(C, raw).0, t, "{raw}") }
        for (raw, t) in [("The 'gpt-6.3-astra' model is not supported when using Codex with a ChatGPT account.", Trouble::Model), ("You've hit your usage limit. Upgrade to Pro or try again at 3:30 PM.", Trouble::Limit), ("RESOURCE_EXHAUSTED: quota exceeded", Trouble::Limit), ("Authentication required", Trouble::Login), ("codex 명령을 찾지 못했습니다", Trouble::Missing), ("agy 가 도중에 끝났습니다", Trouble::Broken)] { let r = explain(Ai::Gpt, raw); assert_eq!(r.0, t, "{raw}"); assert!(!r.1.contains("Claude")) }
        assert_eq!(explain(C, "You've hit your session limit · resets 3:30pm (Asia/Seoul)").2, "풀리는 때: 오후 3:30"); assert_eq!(when("resets Dec 28 at 3pm (Asia/Seoul)").unwrap(), "12월 28일 오후 3시"); assert!(when("reset soon").is_none());
    }
}
