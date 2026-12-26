//! 고를 수 있는 AI. 모두 각 회사의 공식 CLI 를 이 컴퓨터에 로그인된 본인 계정으로 부른다.
use crate::platform::process;
use std::process::{Command, Stdio};

#[derive(Clone, Copy, PartialEq, Eq, Debug)] pub enum Ai { Claude, Gpt, Gemini }
pub const ALL: [Ai; 3] = [Ai::Claude, Ai::Gpt, Ai::Gemini];

impl Ai {
    /// 설정 파일에 적는 이름
    pub fn key(self) -> &'static str { match self { Ai::Claude => "claude", Ai::Gpt => "gpt", Ai::Gemini => "gemini" } }
    pub fn from(k: &str) -> Option<Ai> { ALL.into_iter().find(|a| a.key() == k) }
    pub fn name(self) -> &'static str { match self { Ai::Claude => "Claude", Ai::Gpt => "GPT", Ai::Gemini => "제미나이" } }
    /// 설치하는 프로그램 이름
    pub fn tool(self) -> &'static str { match self { Ai::Claude => "Claude Code", Ai::Gpt => "Codex", Ai::Gemini => "Antigravity" } }
    pub fn program(self) -> &'static str { match self { Ai::Claude => "claude", Ai::Gpt => "codex", Ai::Gemini => "agy" } }
    /// 로그인하는 계정
    pub fn account(self) -> &'static str { match self { Ai::Claude => "Claude", Ai::Gpt => "ChatGPT", Ai::Gemini => "Google" } }
    /// 내려받는 크기(MB)
    pub fn size(self) -> u32 { match self { Ai::Claude => 350, Ai::Gpt => 200, Ai::Gemini => 340 } }
    pub fn guide(self) -> &'static str { match self { Ai::Claude => "https://code.claude.com/docs/ko/terminal-guide", Ai::Gpt => "https://github.com/openai/codex#readme", Ai::Gemini => "https://antigravity.google/docs/install/?tab=cli" } }
    /// 화면을 보내기 전에 알릴 내용
    pub fn notice(self) -> &'static str { match self {
        Ai::Claude => "Anthropic(Claude)으로 전송됩니다.",
        Ai::Gpt => "OpenAI(ChatGPT)로 전송됩니다. 보낸 내용이 모델 개선에 쓰이는지는 ChatGPT 계정의 데이터 설정에 따릅니다.",
        Ai::Gemini => "Google(제미나이)로 전송됩니다. Google은 개인 계정으로 주고받은 내용을 서비스 개선에 쓰고 직원이 볼 수 있다고 안내합니다. Antigravity 설정에서 끌 수 있습니다.",
    } }
    /// (보이는 이름, 모델). 첫 번째가 기본이다.
    pub fn models(self) -> &'static [(&'static str, &'static str)] { match self {
        Ai::Claude => &[("Opus 5.6 (권장)", "claude-opus-5-6"), ("Sonnet 5.6", "claude-sonnet-5-6"), ("Haiku 5.5", "claude-haiku-5-5")],
        Ai::Gpt => &[("GPT-6.3 Astra (권장)", "gpt-6.3-astra"), ("GPT-6.2 Sol", "gpt-6.2-sol"), ("GPT-6.1 Terra", "gpt-6.1-terra")],
        Ai::Gemini => &[("Gemini Carbon (권장)", "gemini-4-carbon-low"), ("Gemini Hydrogen", "gemini-4-hydrogen-low"), ("Gemini Neon (느림)", "gemini-4-neon-low")],
    } }

    /// 공식 로그인 명령. 브라우저 열기와 로그인은 모두 그 프로그램이 한다.
    pub fn login(self) -> &'static [&'static str] { match self { Ai::Claude => &["auth", "login", "--claudeai"], Ai::Gpt => &["login"], Ai::Gemini => &["login"] } }

    /// 로그인되어 있는지와 요금제 이름. 확인하지 못하면 되어 있다고 보고, 분석할 때 나오는 오류로 알린다.
    pub fn logged_in(self) -> (bool, Option<&'static str>) {
        let Some(cli) = process::find_cli(self) else { return (false, None) }; let mut c = Command::new(cli);
        c.args(match self { Ai::Claude => &["auth", "status"][..], Ai::Gpt => &["login", "status"], Ai::Gemini => &["login", "--status"] }).stdin(Stdio::null()); clean(&mut c); process::quiet(&mut c);
        let Ok(o) = c.output() else { return (true, None) };
        match self { Ai::Claude => claude(&o.stdout), _ => status(o.status.code(), &format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))) }
    }
}

fn claude(out: &[u8]) -> (bool, Option<&'static str>) {
    let v: serde_json::Value = serde_json::from_slice(out).unwrap_or_default();
    (v["loggedIn"].as_bool().unwrap_or(true), match v["subscriptionType"].as_str() { Some("pro") => Some("Pro"), Some("max") => Some("Max"), Some("ultra") => Some("Ultra"), Some("team") => Some("Team"), Some("enterprise") => Some("Enterprise"), _ => None })
}
/// 두 CLI 모두 로그인되어 있지 않으면 1 로 끝난다. API 키로 로그인되어 있으면 요금이 따로 나가므로 알린다.
fn status(code: Option<i32>, text: &str) -> (bool, Option<&'static str>) { (code != Some(1), (code == Some(0) && text.to_lowercase().contains("api key")).then_some("API 키")) }

/// 로그인된 구독 계정을 쓰도록 API 키와 상위 Claude 세션 변수를 뺀다
pub fn clean(c: &mut Command) {
    const KEYS: [&str; 7] = ["OPENAI_API_KEY", "OPENAI_BASE_URL", "CODEX_API_KEY", "CODEX_ACCESS_TOKEN", "GEMINI_API_KEY", "GOOGLE_API_KEY", "GOOGLE_APPLICATION_CREDENTIALS"];
    for (k, _) in std::env::vars_os() { let s = k.to_string_lossy(); if (s.starts_with("CLAUDE") && !process::KEEP_ENV.contains(&&*s)) || s.starts_with("ANTHROPIC_") || s.starts_with("AGY_") || KEYS.contains(&&*s) { c.env_remove(&k); } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn login_state_is_read() {
        assert_eq!(claude(br#"{"loggedIn":true,"subscriptionType":"max"}"#), (true, Some("Max"))); assert!(!claude(br#"{"loggedIn":false}"#).0);
        assert_eq!(status(Some(0), "Logged in using ChatGPT"), (true, None)); assert_eq!(status(Some(0), "Logged in using an API key - sk-***"), (true, Some("API 키")));
        assert!(!status(Some(1), "Not logged in").0); assert!(status(Some(2), "unknown flag").0); assert!(status(None, "").0);
    }
    #[test] fn names_round_trip() { for a in ALL { assert_eq!(Ai::from(a.key()), Some(a)); assert!(!a.models().is_empty()) } assert_eq!(Ai::from("x"), None) }
}
