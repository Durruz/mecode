//! Язык окна меняет инструкции агентам. Отдельный файл: язык общий на весь процесс.
use mecode_core::{
    AgentId, Config, Hub,
    pair::{Next, PairRun, PairStart},
    persistent::{PersistentRun, PersistentStart},
    research,
};
use serde_json::json;

fn russian(text: &str) -> bool {
    text.chars().any(|c| ('а'..='я').contains(&c.to_ascii_lowercase()) || ('А'..='Я').contains(&c))
}

fn prompts(hub: &Hub) -> Vec<String> {
    let preview = |plan: bool| {
        let op = json!({"action": "preview", "text": "Fix the test", "target": "codex", "plan": plan, "files": [{"name": "log.txt"}]});
        hub.codex_request(op).unwrap()["text"].as_str().unwrap().to_owned()
    };
    let start: PairStart = serde_json::from_value(json!({"task": "Fix it", "doer": "claude", "reviewer": "codex", "max_rounds": 2})).unwrap();
    let mut pair = PairRun::new(&start, 1);
    let ask = |next| match next {
        Next::Ask { prompt, .. } => prompt,
        Next::Finish => panic!("пара остановилась раньше времени"),
    };
    let review = ask(pair.advance("Done", &["src/app.js".into()], "Claude", "Codex"));
    let fix = ask(pair.advance("Bug\n```mecode-review\n{\"opened\":true,\"findings\":[{\"file\":\"src/app.js:1\",\"text\":\"bug\"}]}\n```", &[], "Claude", "Codex"));
    let again = ask(pair.advance("No\n```mecode-fixes\n{\"items\":[{\"n\":1,\"status\":\"disputed\"}]}\n```", &[], "Claude", "Codex"));
    let goal: PersistentStart = serde_json::from_value(json!({"objective": "Tests are green", "agent": AgentId::Codex})).unwrap();
    vec![preview(false), preview(true), review, fix, again, PersistentRun::new(goal).prompt(), research::compose_message("Why?", &[])]
}

#[test]
fn agents_get_instructions_in_the_window_language() {
    let dir = std::env::temp_dir().join(format!("mecode-english-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    {
        let hub = Hub::new(Config::load_or_create(&dir).unwrap(), &dir).unwrap();
        for text in prompts(&hub) {
            assert!(russian(&text), "у тех, кто не выбирал язык, инструкции остаются русскими: {text}");
        }
        hub.patch_preferences(json!({"language": "en"})).unwrap();
        for text in prompts(&hub) {
            assert!(!russian(&text), "в английском окне остался русский текст: {text}");
        }
        assert!(hub.patch_preferences(json!({"language": "../en"})).is_err());
    }
    // После перезапуска язык остаётся.
    mecode_core::words::set_language("");
    let hub = Hub::new(Config::load_or_create(&dir).unwrap(), &dir).unwrap();
    assert!(mecode_core::words::english());
    hub.patch_preferences(json!({"language": "ru"})).unwrap();
    assert!(!mecode_core::words::english());
    drop(hub);
    let _ = std::fs::remove_dir_all(dir);
}
