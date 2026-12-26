//! CLI 마다 다른 말투. 프로그램을 미리 띄워 준비시키고, 그림을 보내고, 오는 답을 같은 모양으로 바꾼다.
//! Claude 는 `claude -p`, GPT 는 `codex app-server`, 제미나이는 `agy acp` 로 부른다. 뒤의 둘도 각 회사가 다른 프로그램에서 부르라고 만든 공식 방식이다.
use crate::{ai::{Ai, clean}, allow::REFUSED, engine::PROMPT, ops::rescale, platform::process};
use serde_json::{Value, json};
use std::{io::{BufRead, BufReader, Write}, path::PathBuf, process::{Child, ChildStdin, ChildStdout, Command, Stdio}, sync::{Arc, atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering}}, thread, time::{Duration, Instant}};

const EFFORT: &str = "low";
/// 준비가 끝나기를 기다리는 가장 긴 시간(초)
const READY: u64 = 25;

#[derive(Debug, PartialEq)] pub enum Got { Text(String), Break, End(Result<(), String>), Reply(Value), Nothing }

pub struct Worker { ai: Ai, child: Child, input: ChildStdin, out: BufReader<ChildStdout>, born: Instant, id: String, home: Option<PathBuf>, /** 도구를 쓰게 해 달라고 했는지 */ asked: bool, /** 답을 한 글자라도 했는지 */ spoke: bool }
impl Drop for Worker { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); if let Some(h) = &self.home { let _ = std::fs::remove_dir_all(h); } } }

/// 제미나이는 좌표를 0~1000 으로 나타내도록 배워서, 픽셀로 달라고 하면 선 높이가 크게 어긋난다. 지시문의 예시까지 0~1000 으로 바꿔 준다.
fn gemini_prompt() -> &'static str {
    static P: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    P.get_or_init(|| PROMPT.replace(PIXELS, "좌표는 이미지의 가로와 세로를 각각 0~1000 으로 나눈 정수이고 원점은 왼쪽 위다. x 는 1000 이 오른쪽 끝, y 는 1000 이 맨 아래다.")
        .lines().map(|l| if l.contains('"') && l.as_bytes().get(1) == Some(&b' ') && l.as_bytes()[0].is_ascii_uppercase() { rescale(l, 1000.0 / 1400.0, 1000.0 / 840.0, 0) } else { l.into() }).collect::<Vec<_>>().join("\n"))
}
const PIXELS: &str = "좌표는 받은 이미지의 픽셀 절대 좌표 정수이고 원점은 왼쪽 위다.";
/// 받은 줄의 좌표를 그림의 픽셀로 바꾼다
pub fn pixels(ai: Ai, line: String, w: usize, h: usize) -> String { if ai == Ai::Gemini { rescale(&line, w as f64 / 1000.0, h as f64 / 1000.0, 1) } else { line } }
pub fn words(ai: Ai, w: usize, h: usize, hint: &str) -> String { if ai == Ai::Gemini { format!("지금 화면을 분석해 그려라.{hint}") } else { format!("이미지 크기 {w}x{h}. 지금 화면을 분석해 그려라.{hint}") } }

/// 정한 시간이 지나면 프로그램을 끈다. 답이 오지 않아 영영 멈추는 일이 없게 한다.
pub struct Guard(Arc<AtomicUsize>);
impl Guard {
    pub fn new(pid: u32, secs: u64) -> Self {
        let s = Arc::new(AtomicUsize::new(0)); let g = Guard(s.clone());
        thread::spawn(move || { for _ in 0..secs * 2 { thread::sleep(Duration::from_millis(500)); if s.load(Ordering::SeqCst) != 0 { return } } if s.compare_exchange(0, 2, Ordering::SeqCst, Ordering::SeqCst).is_ok() { process::kill(pid) } }); g
    }
    /// 끝났다고 알린다. 시간이 지나 껐으면 true.
    pub fn done(&self) -> bool { self.0.swap(1, Ordering::SeqCst) == 2 }
}
impl Drop for Guard { fn drop(&mut self) { let _ = self.0.compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst); } }

/// 제미나이 CLI 는 대화와 그림을 디스크에 남긴다. 따로 둔 임시 폴더에 쓰게 하고 끝나면 지운다.
fn rooms() -> PathBuf { std::env::temp_dir().join("ChartOverlay-gemini") }
/// 지난번에 갑자기 꺼져 남은 것을 지운다. 앱을 켤 때 한 번만 부른다.
pub fn sweep() { let _ = std::fs::remove_dir_all(rooms()); }

impl Worker {
    pub fn pid(&self) -> u32 { self.child.id() }
    pub fn fresh(&mut self) -> bool { self.born.elapsed() < Duration::from_secs(600) && matches!(self.child.try_wait(), Ok(None)) }

    pub fn new(ai: Ai, model: &str) -> Result<Self, String> {
        // 로그인 정보를 원래 폴더에서만 찾는 컴퓨터에서는 따로 둔 폴더를 쓰지 않는다
        static SHARED: AtomicBool = AtomicBool::new(false);
        let shared = SHARED.load(Ordering::SeqCst); let r = Self::open(ai, model, shared);
        if ai == Ai::Gemini && !shared && let Err(e) = &r && crate::engine::explain(ai, e).0 == crate::engine::Trouble::Login && let Ok(w) = Self::open(ai, model, true) { SHARED.store(true, Ordering::SeqCst); return Ok(w) }
        r
    }
    fn open(ai: Ai, model: &str, shared: bool) -> Result<Self, String> {
        static N: AtomicU64 = AtomicU64::new(0);
        let cli = process::find_cli(ai).ok_or_else(|| format!("{} 명령을 찾지 못했습니다", ai.program()))?;
        let mut c = Command::new(cli); let mut home = None; let mut cwd = std::env::temp_dir();
        clean(&mut c);
        match ai {
            Ai::Claude => {
                // safe-mode: 개인 설정·훅·MCP 를 빼서 빠르게 뜨게 한다. tools "": 파일이나 명령에 손대지 못하게 한다.
                c.args(["-p", "--safe-mode", "--strict-mcp-config", "--tools", "", "--no-session-persistence", "--model", model, "--effort", EFFORT,
                    "--input-format", "stream-json", "--output-format", "stream-json", "--include-partial-messages", "--verbose"]);
                process::prepare(&mut c, PROMPT)?;
            }
            Ai::Gpt => {
                // 명령 실행과 검색, 개인 훅과 플러그인을 끈다
                c.arg("app-server"); for k in ["features.shell_tool=false", "features.unified_exec=false", "features.hooks=false", "features.plugins=false", "features.apps=false", "web_search='disabled'", "project_doc_max_bytes=0"] { c.args(["-c", k]); }
                process::quiet(&mut c);
            }
            Ai::Gemini => {
                let h = rooms().join(format!("{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst))); cwd = h.join("work"); std::fs::create_dir_all(&cwd).map_err(|e| format!("임시 폴더에 쓸 수 없습니다: {e}"))?;
                c.args(["acp", "--disable-telemetry"]); if !cfg!(windows) { c.arg("--sandbox"); }      // 터미널 사용을 한 번 더 막는다. 윈도우에서는 시험하지 못해 붙이지 않는다.
                if !shared { c.arg("--gemini-dir").arg(h.join("data")); } process::quiet(&mut c); home = Some(h);
            }
        }
        let mut child = c.current_dir(&cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| { if let Some(h) = &home { let _ = std::fs::remove_dir_all(h); } e.to_string() })?;
        let mut w = Worker { ai, input: child.stdin.take().unwrap(), out: BufReader::new(child.stdout.take().unwrap()), child, born: Instant::now(), id: String::new(), home, asked: false, spoke: false };
        if ai != Ai::Claude { let g = Guard::new(w.pid(), READY); let r = w.greet(model, &cwd.to_string_lossy()); if g.done() { return Err("시간 초과".into()) } r? }
        Ok(w)
    }

    fn write(&mut self, v: &Value) -> Result<(), String> { let mut s = v.to_string(); s.push('\n'); self.input.write_all(s.as_bytes()).and_then(|_| self.input.flush()).map_err(|e| e.to_string()) }
    fn line(&mut self) -> Result<Value, String> {
        let mut b = vec![];
        loop { b.clear(); if self.out.read_until(b'\n', &mut b).map_err(|e| e.to_string())? == 0 { return Err(format!("{} 가 도중에 끝났습니다", self.ai.program())) } if let Ok(v) = serde_json::from_slice(&b) { return Ok(v) } }
    }
    /// 물어보고 그 답이 올 때까지 기다린다
    fn call(&mut self, id: u32, method: &str, params: Value) -> Result<Value, String> {
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        loop { let v = self.line()?; if v["method"].is_null() && v["id"] == id { return if v["error"].is_object() { Err(fault(&v["error"])) } else { Ok(v["result"].clone()) } } if let Some(r) = refuse(&v) { self.write(&r)? } }
    }
    /// 그림을 받을 준비까지 끝낸다
    fn greet(&mut self, model: &str, cwd: &str) -> Result<(), String> {
        let v = env!("CARGO_PKG_VERSION");
        if self.ai == Ai::Gpt {
            self.call(1, "initialize", json!({"clientInfo": {"name": "chart_overlay", "title": "Chart Overlay", "version": v}}))?; self.write(&json!({"method": "initialized"}))?;
            let a = self.call(2, "account/read", json!({}))?; if a["account"].is_null() && a["requiresOpenaiAuth"] == true { return Err("not logged in".into()) }
            let r = self.call(3, "thread/start", json!({"model": model, "ephemeral": true, "sandbox": "read-only", "approvalPolicy": "never", "baseInstructions": PROMPT, "cwd": cwd}))?;
            self.id = r["thread"]["id"].as_str().ok_or("thread 가 없습니다")?.into();
        } else {
            self.call(1, "initialize", json!({"protocolVersion": 1, "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false}, "clientInfo": {"name": "chart-overlay", "version": v}}))?;
            let r = self.call(2, "session/new", json!({"cwd": cwd, "mcpServers": []}))?; self.id = r["sessionId"].as_str().ok_or("session 이 없습니다")?.into();
            self.call(3, "session/set_model", json!({"sessionId": self.id, "modelId": model}))?;
        }
        Ok(())
    }

    /// png 는 base64 로 바꾼 그림
    pub fn ask(&mut self, png: &str, text: &str) -> Result<(), String> {
        let m = match self.ai {
            Ai::Claude => json!({"type": "user", "message": {"role": "user", "content": claude(png, text)}}),
            Ai::Gpt => json!({"id": 9, "method": "turn/start", "params": {"threadId": self.id, "effort": EFFORT, "input": [{"type": "image", "url": format!("data:image/png;base64,{png}")}, {"type": "text", "text": text}]}}),
            Ai::Gemini => json!({"jsonrpc": "2.0", "id": 9, "method": "session/prompt", "params": {"sessionId": self.id, "prompt": [{"type": "text", "text": gemini_prompt()}, {"type": "image", "mimeType": "image/png", "data": png}, {"type": "text", "text": format!("{text}\n도구를 쓰지 말고 위에서 정한 명령 줄만 답하라.")}]}}),
        };
        self.write(&m)
    }
    pub fn next(&mut self) -> Result<Got, String> { let v = self.line()?; let g = read(self.ai, &v);
        match &g { Got::Reply(r) => { self.asked |= wants(&v); self.write(r)?; return Ok(Got::Nothing) } Got::Text(_) => self.spoke = true, _ => {} }
        Ok(ending(g, self.asked, self.spoke))
    }
}

pub fn claude(png: &str, text: &str) -> Value { json!([{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": png}}, {"type": "text", "text": text}]) }
fn fault(e: &Value) -> String { let s = e["message"].as_str().unwrap_or("분석 실패"); let d = e["data"].as_str().or(e["data"]["message"].as_str()).or(e["additionalDetails"].as_str()).unwrap_or(""); format!("{s} {d}").trim().chars().take(200).collect() }
/// CLI 가 권한이나 도구를 물으면 모두 거절한다
fn refuse(v: &Value) -> Option<Value> {
    if v["id"].is_null() { return None } let m = v["method"].as_str()?;
    Some(if m == "session/request_permission" { json!({"jsonrpc": "2.0", "id": v["id"], "result": {"outcome": {"outcome": "cancelled"}}}) } else { json!({"jsonrpc": "2.0", "id": v["id"], "error": {"code": -32601, "message": "not supported"}}) })
}

/// 파일이나 명령을 쓰게 해 달라는 요청인지
fn wants(v: &Value) -> bool { v["method"].as_str().is_some_and(|m| { let m = m.to_lowercase(); m.contains("permission") || m.contains("approval") }) }
/// 거절한 탓에 분석이 끝나지 않았으면 그 까닭으로 알린다
fn ending(g: Got, asked: bool, spoke: bool) -> Got { match g { Got::End(r) if asked && (r.is_err() || !spoke) => Got::End(Err(REFUSED.into())), g => g } }

fn read(ai: Ai, v: &Value) -> Got {
    if ai != Ai::Claude && let Some(r) = refuse(v) { return Got::Reply(r) }
    let text = |t: &Value| t.as_str().map_or(Got::Nothing, |t| Got::Text(t.into()));
    match ai {
        Ai::Claude if v["type"] == "result" => Got::End(if v["is_error"] == true { Err(v["result"].as_str().unwrap_or("분석 실패").chars().take(120).collect()) } else { Ok(()) }),
        Ai::Claude => text(&v["event"]["delta"]["text"]),
        Ai::Gpt => match v["method"].as_str() {
            Some("item/agentMessage/delta") => text(&v["params"]["delta"]),
            Some("item/completed") if v["params"]["item"]["type"] == "agentMessage" => Got::Break,
            Some("error") if v["params"]["willRetry"] != true => Got::End(Err(fault(&v["params"]["error"]))),
            Some("turn/completed") => { let t = &v["params"]["turn"]; Got::End(if t["status"] == "completed" { Ok(()) } else { Err(if t["error"].is_object() { fault(&t["error"]) } else { "응답이 중단됨".into() }) }) }
            None if v["id"] == 9 && v["error"].is_object() => Got::End(Err(fault(&v["error"]))),
            _ => Got::Nothing,
        },
        Ai::Gemini => match v["method"].as_str() {
            Some("session/update") => match v["params"]["update"]["sessionUpdate"].as_str() { Some("agent_message_chunk") => text(&v["params"]["update"]["content"]["text"]), Some("tool_call") => Got::Break, _ => Got::Nothing },
            None if v["id"] == 9 => Got::End(if v["error"].is_object() { Err(fault(&v["error"])) } else if v["result"]["stopReason"] == "end_turn" { Ok(()) } else { Err(format!("응답이 중단됨: {}", v["result"]["stopReason"].as_str().unwrap_or(""))) }),
            _ => Got::Nothing,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn r(a: Ai, s: &str) -> Got { read(a, &serde_json::from_str(s).unwrap()) }
    #[test] fn answers_of_every_cli_become_the_same() {
        assert_eq!(r(Ai::Claude, r#"{"event":{"delta":{"text":"R 1"}}}"#), Got::Text("R 1".into())); assert_eq!(r(Ai::Claude, r#"{"type":"result","is_error":true,"result":"limit"}"#), Got::End(Err("limit".into())));
        assert_eq!(r(Ai::Gpt, r#"{"method":"item/agentMessage/delta","params":{"delta":"R 1"}}"#), Got::Text("R 1".into())); assert_eq!(r(Ai::Gpt, r#"{"method":"turn/completed","params":{"turn":{"status":"completed"}}}"#), Got::End(Ok(())));
        assert_eq!(r(Ai::Gpt, r#"{"method":"turn/completed","params":{"turn":{"status":"failed","error":{"message":"usage limit"}}}}"#), Got::End(Err("usage limit".into())));
        assert_eq!(r(Ai::Gpt, r#"{"method":"error","params":{"willRetry":true,"error":{"message":"x"}}}"#), Got::Nothing);
        assert_eq!(r(Ai::Gemini, r#"{"method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"text":"R 1"}}}}"#), Got::Text("R 1".into())); assert_eq!(r(Ai::Gemini, r#"{"method":"session/update","params":{"update":{"sessionUpdate":"agent_thought_chunk","content":{"text":"R 1"}}}}"#), Got::Nothing);
        assert_eq!(r(Ai::Gemini, r#"{"id":9,"result":{"stopReason":"end_turn"}}"#), Got::End(Ok(()))); assert!(matches!(r(Ai::Gemini, r#"{"id":9,"result":{"stopReason":"max_tokens"}}"#), Got::End(Err(_))));
    }
    #[test] fn gemini_gets_thousandths() {
        let p = gemini_prompt(); assert!(PROMPT.contains(PIXELS)); assert!(!p.contains("픽셀")); assert_eq!(p.lines().count(), PROMPT.lines().count());
        assert!(p.contains("C up 11,119 939,690 \"")); assert!(p.contains("U 255 45,170 907,283 921,244 936,140 \"저항 돌파")); assert!(p.contains("H 223 45,690 44,950 \"")); assert!(p.contains("좌표는 이미지의 가로와"));
        assert_eq!(pixels(Ai::Gemini, "E 500 45,010 \"a".into(), 1200, 700), "E 350.0 45,010 \"a"); assert_eq!(pixels(Ai::Gpt, "E 500 45,010 \"a".into(), 1200, 700), "E 500 45,010 \"a");
    }
    #[test] fn tools_are_always_refused() {
        let Got::Reply(v) = r(Ai::Gemini, r#"{"id":3,"method":"session/request_permission","params":{}}"#) else { panic!() }; assert_eq!(v["result"]["outcome"]["outcome"], "cancelled"); assert_eq!(v["id"], 3);
        let Got::Reply(v) = r(Ai::Gpt, r#"{"id":4,"method":"item/commandExecution/requestApproval","params":{}}"#) else { panic!() }; assert!(v["error"].is_object());
        assert!(wants(&json!({"method": "session/request_permission"})) && wants(&json!({"method": "item/commandExecution/requestApproval"})) && !wants(&json!({"method": "fs/read_text_file"})));
        assert_eq!(ending(Got::End(Err("응답이 중단됨: cancelled".into())), true, true), Got::End(Err(REFUSED.into()))); assert_eq!(ending(Got::End(Ok(())), true, true), Got::End(Ok(()))); assert_eq!(ending(Got::End(Ok(())), false, false), Got::End(Ok(())));
    }
}
