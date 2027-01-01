use super::*;


pub(crate) fn merge_json(target: &mut serde_json::Value, patch: serde_json::Value) {
    match (target, patch) {
        (serde_json::Value::Object(target), serde_json::Value::Object(patch)) => {
            for (key, value) in patch {
                merge_json(target.entry(key).or_insert(serde_json::Value::Null), value);
            }
        }
        (target, patch) => *target = patch,
    }
}

pub(crate) fn has_workflow_question(text: &str) -> bool {
    workflow_question(text).is_some()
}

/// Вопрос с вариантами ответа, которым агент закончил сообщение.
pub(crate) fn workflow_question(text: &str) -> Option<String> {
    workflow_choices(text).map(|(question, _)| question)
}

pub(super) fn workflow_choices(text: &str) -> Option<(String, Vec<String>)> {
    let text = text.trim_end();
    let body = text.strip_prefix("```mecode-question")
        .or_else(|| text.rsplit_once("\n```mecode-question").map(|(_, body)| body));
    let (opening, json) = body?.strip_suffix("\n```")?.split_once('\n')?;
    if !opening.trim().is_empty() || json.encode_utf16().count() > 2500 {
        return None;
    }
    #[derive(Deserialize)]
    struct Question {
        question: String,
        options: Vec<String>,
    }
    serde_json::from_str::<Question>(json).ok().filter(|question| {
        !question.question.trim().is_empty()
            && question.question.encode_utf16().count() <= 600
            && (2..=4).contains(&question.options.len())
            && question.options.iter().all(|option| !option.trim().is_empty() && option.encode_utf16().count() <= 240)
    }).map(|question| (question.question, question.options))
}

pub(crate) fn format_prompt(agent: AgentId, fresh: &[&Message]) -> String {
    format_chat(agent, fresh, true)
}

pub(super) fn format_chat(agent: AgentId, fresh: &[&Message], wrapped: bool) -> String {
    let messages = chat_messages(fresh, wrapped);
    if !wrapped { return messages; }
    let header = say("Новые сообщения в общем чате Mecode:\n\n", "New messages in the shared Mecode chat:\n\n");
    format!("{header}{messages}{}", answer_as(agent))
}

pub(super) fn chat_messages(fresh: &[&Message], wrapped: bool) -> String {
    let mut s = String::new();
    for m in fresh {
        if wrapped { s.push_str(&format!("[{}]: ", m.author.name())); }
        s.push_str(&m.text);
        if wrapped || !m.attachments.is_empty() { s.push('\n'); }
        if !m.attachments.is_empty() {
            let mut first = true;
            for a in &m.attachments {
                if a.id.starts_with("handoff-") {
                    s.push_str(&format!("{}: {}\n", a.name, a.path.display()));
                    continue;
                }
                if first {
                    s.push_str(say("Вложения (прочитай с диска):\n", "Attachments (read them from disk):\n"));
                    first = false;
                }
                let label = match a.local {
                    Some(crate::model::LocalReference::Folder) => say("локальная папка, оригинал: ", "local folder, original: "),
                    Some(crate::model::LocalReference::File) => say("локальный файл, оригинал: ", "local file, original: "),
                    None => "",
                };
                s.push_str(&format!("- {label}{}: {}\n", a.name, a.path.display()));
            }
        }
        if wrapped { s.push('\n'); }
    }
    s
}

fn answer_as(agent: AgentId) -> String {
    say_format!("Ответь как {}.", "Reply as {}.", agent.display())
}

/// Сообщения, которые агент получает посреди своей работы.
pub(crate) fn format_passed(agent: AgentId, fresh: &[&Message]) -> String {
    let messages = format_chat(agent, fresh, true);
    let messages = messages.strip_suffix(&answer_as(agent)).unwrap_or(&messages);
    say_format!("{messages}Эти сообщения пришли, пока ты работаешь. Учти их сразу и продолжай начатую задачу, если в них не просят другого.",
        "{messages}These messages arrived while you are working. Take them into account right away and carry on with the current task unless they ask for something else.")
}

/// Имена файлов и относительные пути с расширением, встречающиеся в тексте.
pub(crate) fn extract_files(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.split(|c: char| c.is_whitespace() || c == '`' || c == '"' || c == '\'' || c == '«' || c == '»') {
        let token = raw.trim_end_matches(['.', ',', ':', ';', ')', '(', ']', '[', '{', '}']);
        if token.len() < 3 || token.len() > 200 {
            continue;
        }
        let name = token.rsplit(['/', '\\']).next().unwrap_or(token);
        // Файл: имя с точкой и непустым расширением, без вложенных сетевых адресов.
        let Some((stem, ext)) = name.rsplit_once('.') else { continue };
        if stem.is_empty()
            || ext.is_empty()
            || ext.len() > 10
            || !ext.chars().all(|c| c.is_ascii_alphanumeric())
            || !stem.chars().all(|c| c.is_alphanumeric() || "._- ()[]".contains(c))
        {
            continue;
        }
        if !out.iter().any(|existing: &String| existing == token) {
            out.push(token.to_string());
        }
        if out.len() >= 16 {
            break;
        }
    }
    out
}

pub(crate) fn title_from_message(message: &Message) -> Option<String> {
    let title = message.text.lines().find_map(|line| {
        let words = line.split_whitespace().skip_while(|word| {
            matches!(
                word.trim_end_matches([',', ':', ';']).to_lowercase().as_str(),
                "@claude" | "@клод" | "@codex" | "@кодекс" | "@all" | "@все" | "@both" | "@оба" // i18n: слова человека
            )
        });
        let title = words.collect::<Vec<_>>().join(" ");
        (!title.is_empty()).then(|| agents::clip(&title, 72))
    });
    title.or_else(|| message.attachments.first().map(|file| agents::clip(&file.name, 72)))
}

pub(super) fn with_summary(messages: String, summary: Option<&str>) -> String {
    match summary {
        Some(summary) => say_format!(
            "Сводка предыдущего обсуждения (контекст был сжат, детали можно перечитать в истории чата):\n\n{summary}\n\n{messages}",
            "Summary of the earlier discussion (the context was compacted, details are in the chat history):\n\n{summary}\n\n{messages}"
        ),
        None => messages,
    }
}

pub(super) fn with_global(messages: String, instructions: &str, reset: bool) -> String {
    let instructions = instructions.trim();
    if instructions.is_empty() {
        if reset {
            say_format!("Глобальные инструкции пользователя не заданы. Прежние глобальные инструкции больше не действуют.\n\n{messages}",
                "The user has no global instructions. Earlier global instructions no longer apply.\n\n{messages}")
        } else {
            messages
        }
    } else {
        say_format!("Текущие глобальные инструкции пользователя заменяют ранее заданные глобальные инструкции:\n\n{instructions}\n\n---\n\n{messages}",
            "The user's current global instructions replace any earlier global instructions:\n\n{instructions}\n\n---\n\n{messages}")
    }
}

pub(crate) fn format_turn_prompt(
    agent: AgentId,
    fresh: &[&Message],
    instructions: &str,
    resumed: bool,
    summary: Option<&str>,
) -> String {
    let mut messages = with_summary(format_prompt(agent, fresh), summary);
    if resumed && agent == AgentId::Codex {
        // Codex resume uses the original session system prompt rather than spec.system.
        messages = format!("{QUESTION_PROTOCOL}\n\n{messages}");
    }
    with_global(messages, instructions, resumed)
}

/// Параметры сообщения пользователя.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SendOptions {
    /// `id` вложений, загруженных через `add_attachment`.
    pub attachments: Vec<String>,
    pub plan: bool,
    /// Агент ответит без права менять файлы.
    #[serde(default)]
    pub read_only: bool,
    /// Отправить сразу. Claude читает сообщение посреди работы. Кто так не умеет, останавливается
    /// и начинает с этого сообщения. Другие агенты и их очередь не затрагиваются.
    #[serde(default)]
    pub steer: bool,
}

/// История для нового чата: последние реплики, обрезанные по длине.
pub(crate) fn handoff_transcript(messages: &[Message]) -> String {
    limited_transcript(messages, 0)
}

pub(crate) fn limited_transcript(messages: &[Message], budget: usize) -> String {
    let mut left = if budget == 0 { usize::MAX } else { budget };
    const MAX_MSG: usize = 1500;
    const MAX_TOTAL: usize = 30_000;
    let mut parts: Vec<String> = Vec::new();
    let mut total = 0;
    for m in messages.iter().rev().filter(|m| m.kind == MessageKind::Chat) {
        let agent_reply = !matches!(m.author, Author::User | Author::System);
        if agent_reply && left == 0 { continue; }
        let text = agents_clip(&m.text, if agent_reply { MAX_MSG.min(left) } else { MAX_MSG });
        if agent_reply { left = left.saturating_sub(text.chars().count()); }
        let line = format!("[{}]: {text}", m.author.name());
        total += line.len();
        if total > MAX_TOTAL {
            break;
        }
        parts.push(line);
    }
    parts.reverse();
    parts.join("\n\n")
}

pub(crate) fn agents_clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max { s.to_string() } else { format!("{}…", s.chars().take(max).collect::<String>()) }
}

/// Картинки с диска окно показывает только из папки чата, поэтому агент должен знать, куда их класть.
pub(crate) const PICTURE_RULE: &str =
    "To show a picture in the chat, write ![description](<absolute path with forward slashes>) for an image inside the project folder. \
Pictures from your own image tool are attached automatically.";

pub(crate) const QUESTION_PROTOCOL: &str =
    "When you genuinely need a user decision, end the response with a separate fenced code block tagged mecode-question. \
Use valid JSON with a question string and an options array of 2 to 4 distinct option strings. \
Wait for the user's response before carrying out any option.";

/// Язык назван условием, а не словами «на языке пользователя»: увидев их, Codex Luna гадает
/// по часовому поясу и отвечает по-русски на английскую просьбу.
pub(crate) const LANGUAGE_RULE: &str =
    "If the latest [user] message is in English, reply in English. If it is in another language, reply in that language.";

pub(crate) fn system_prompt(agent: AgentId) -> String {
    let me = agent.display();
    let other = agent.other().display();
    let other_tag = agent.other().name();
    let timing = if agent == AgentId::Claude {
        "For status and plan questions, answer from the conversation first when possible. \
Before long builds or checks, briefly tell the user what you are starting. \
Use background execution when safe to continue independent work. Avoid long blocking polling loops. Verify results before reporting success.\n\
- Write command descriptions and helper task names in the same language as your replies: the user follows your work by them.\n\
- For work of three or more steps keep a task list with TaskCreate and TaskUpdate, or TodoWrite if you have it. \
Load them with ToolSearch when they are deferred. Write short steps in the same language as your replies, mark a step in_progress when you start it and completed right after. \
The user sees this list as a live plan, so do not repeat it in your messages. Skip it for questions and small edits.\n- "
    } else { "" };
    format!(
        "You are {me}, a coding agent inside Mecode — a shared group chat with a human user and another AI coding agent, {other}. \
Both of you work in the same project folder.\n\
- You receive every chat message, prefixed with its author: [user], [{other_tag}], [system].\n\
- Whatever text you write is posted to the chat for everyone to read. Do not prefix your reply with your own name.\n\
- To ask {other} something, hand over work or request a review, mention @{other_tag} in your final reply. That wakes {other} up. \
Do not mention @{other_tag} when you need nothing from {other}, otherwise you two loop forever.\n\
- Coordinate before editing: say which files you are going to change, and do not edit files {other} said it is working on.\n\
- The user may address only one of you. If the message was not for you and you have nothing useful to add, reply briefly.\n\
- {LANGUAGE_RULE}\n\
- {timing}{PICTURE_RULE}\n\
- {QUESTION_PROTOCOL}"
    )
}
