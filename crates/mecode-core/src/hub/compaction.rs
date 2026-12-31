use super::*;

/// Include selected chat text only on a fresh session after compaction.
/// Do not accumulate copies in the persisted summary, or replay tool events.
pub(super) fn pinned_summary(st: &RoomState, summary: &str, through: u64) -> String {
    let mut result = summary.to_owned();
    if st.room.context_pins.is_empty() { return result; }
    for msg in st.messages.iter().filter(|m| m.seq <= through && m.kind == MessageKind::Chat
        && m.author != Author::System && st.room.context_pins.contains(&m.seq)) {
        let text = msg.text.trim();
        if !text.is_empty() && !result.contains(text) {
            result.push_str(&say_format!("\n\nЗакреплённая цитата из истории №{} ({:?})\n{}","\n\nPinned quote from the history #{} ({:?})\n{}",msg.seq,msg.author,text));
        }
    }
    result
}

impl Hub {
    pub(super) fn pin_context(&self, id: &str, seq:u64, enabled:bool) -> anyhow::Result<Vec<u64>> {
        let mut rooms=self.rooms.lock().unwrap();
        let st=rooms.get_mut(id).context("Чат не найден")?;
        anyhow::ensure!(!st.room.workflow,"Чат сценария");
        let mut next=st.room.clone();
        next.context_pins.retain(|n|*n!=seq);
        if enabled {
            let history=st.messages.read();
            let clear=history.iter().filter(|m|m.kind==MessageKind::Clear).map(|m|m.seq).max().unwrap_or_default();
            anyhow::ensure!(history.iter().any(|m|m.seq==seq && m.seq>clear && m.kind==MessageKind::Chat && m.author!=Author::System && !m.text.trim().is_empty()), "Нужно сообщение из текущего контекста");
            next.context_pins.push(seq);
            let chars:usize=history.iter().filter(|m| next.context_pins.contains(&m.seq)).map(|m|m.text.chars().count()).sum();
            anyhow::ensure!(chars<=12000 && next.context_pins.len()<=30,"Можно закрепить до 30 сообщений общим объёмом до 12 000 символов.");
        }
        self.store.save_room(&next)?;
        st.room=next.clone();
        self.emit(Event::RoomUpdated{room:Box::new(next)});
        Ok(st.room.context_pins.clone())
    }
    /// Очищает контекст агентов: новые сессии CLI, прежняя история остаётся только для чтения.
    pub fn clear_context(self: &Arc<Self>, room_id: &str) -> anyhow::Result<Room> {
        let mut rooms = self.rooms.lock().unwrap();
        let waiting = self.turns.lock().unwrap().waiting.iter().any(|(id, _)| id == room_id);
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(!st.room.workflow, "в чате сценария контекст очищать нельзя");
        anyhow::ensure!(st.running.is_empty() && !waiting, "остановите агентов перед очисткой контекста");
        let marker = self.push(st, Author::System, MessageKind::Clear, "Контекст очищен".into());
        self.console.lock().unwrap().forget(room_id);
        self.claude_live.forget_room(room_id);
        st.room.sessions.clear();
        st.room.codex_prompt = None;
        st.room.context.clear();
        // Действующая сводка тоже отменяется: иначе ход после очистки продолжался бы
        // со сводки сжатия прежнего разговора.
        st.room.compact = None;
        st.room.context_pins.clear();
        st.room.forgot.clear();
        st.room.resume = None;
        st.room.cursors.values_mut().for_each(|cursor| *cursor = marker.seq);
        st.room.cursors.extend(AgentId::ALL.map(|agent| (agent, marker.seq)));
        self.store.save_room(&st.room)?;
        self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) });
        Ok(st.room.clone())
    }

    /// Черновик сводки для сжатия: разбор пройденной части разговора без изменения сессии.
    /// Возвращает и границу сообщений: её нужно передать при подтверждении.
    pub fn preview_summary(&self, room_id: &str) -> anyhow::Result<String> {
        Ok(self.preview_summary_at(room_id)?.0)
    }

    /// Сводка и граница сообщений, по которым она построена.
    pub fn preview_summary_at(&self, room_id: &str) -> anyhow::Result<(String, u64)> {
        let rooms = self.rooms.lock().unwrap();
        let st = rooms.get(room_id).context("комната не найдена")?;
        let covered = covered_end(st);
        let messages: Vec<&Message> = st
            .messages
            .iter()
            .filter(|m| m.seq > covered && m.kind == MessageKind::Chat)
            .collect();
        anyhow::ensure!(!messages.is_empty(), "в чате ещё нет сообщений для сводки");
        let up_to = messages.iter().map(|message| message.seq).max().unwrap_or(covered);
        Ok((build_summary(&messages), up_to))
    }

    /// Сжимает контекст: сохраняет сводку до границы, пересоздаёт сессии CLI,
    /// следующие ходы агенты начинают со сводки и сообщений после границы.
    /// Отменённый вызов (занятые агенты, пустая сводка) сессию не меняет.
    pub fn compact(&self, room_id: &str, summary: &str) -> anyhow::Result<Room> {
        let up_to = {
            let rooms = self.rooms.lock().unwrap();
            let st = rooms.get(room_id).context("комната не найдена")?;
            st.messages.last().map_or(0, |message| message.seq)
        };
        self.compact_at(room_id, summary, up_to)
    }

    /// Сжатие до границы из предпросмотра: сообщения, пришедшие после неё,
    /// остаются в чате непрочитанными и попадут в следующий ход.
    pub fn compact_at(&self, room_id: &str, summary: &str, up_to: u64) -> anyhow::Result<Room> {
        let summary = summary.trim();
        anyhow::ensure!(!summary.is_empty(), "пустая сводка");
        anyhow::ensure!(summary.len() <= 20_000, "сводка больше 20 000 символов");
        let mut rooms = self.rooms.lock().unwrap();
        let waiting = self.turns.lock().unwrap().waiting.iter().any(|(id, _)| id == room_id);
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(!st.room.workflow, "в чате сценария контекст сжимать нельзя");
        anyhow::ensure!(st.running.is_empty() && !waiting, "остановите агентов перед сжатием контекста");
        let last = st.messages.last().map_or(0, |message| message.seq);
        anyhow::ensure!(up_to > 0 && up_to <= last, "граница сжатия устарела — обновите предпросмотр");
        anyhow::ensure!(up_to > covered_end(st), "граница сжатия уже покрыта прошлой сводкой");
        self.apply_compaction(st, summary, false, &[], up_to);
        self.store.save_room(&st.room)?;
        self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) });
        Ok(st.room.clone())
    }

    /// Записывает границу сжатия и пересоздаёт сессии агентов.
    /// Замеры токенов до и после остаются в сводке: ими сравнивают одинаковые задачи до и после сжатия.
    /// Повторное сжатие не теряет прежнюю сводку: она остаётся в новой как более ранний контекст.
    pub(crate) fn apply_compaction(&self, st: &mut RoomState, summary: &str, auto: bool, preserve: &[AgentId], up_to: u64) {
        let covered = covered_end(st);
        let end = up_to.clamp(covered, st.messages.last().map_or(covered, |message| message.seq));
        // Ожидающие агенты должны получить полные непрочитанные сообщения даже
        // после перезапуска, в том числе когда курсор ещё не был создан.
        let preserved: Vec<_> = preserve.iter().map(|agent| {
            (*agent, st.room.cursors.get(agent).copied().unwrap_or(covered))
        }).collect();
        let before: String = st
            .messages
            .iter()
            .filter(|m| m.seq > covered && m.kind == MessageKind::Chat)
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let tokens_before = crate::tokens::estimate_tokens(&before);
        let summary = merge_summaries(st.room.compact.as_ref().map_or("", |c| c.summary.as_str()), summary);
        let tokens_after = crate::tokens::estimate_tokens(&summary);
        // Консервативная оценка помечается явно, пока провайдер не сообщил окно контекста.
        let conservative = st.room.context.values().all(|usage| usage.window.is_none());
        let _marker = self.push(
            st,
            Author::System,
            MessageKind::Compact,
            format!(
                "Контекст сжат{}: сводка до сообщения {}. Замер токенов {} → {}{}",
                if auto { " автоматически по бюджету" } else { "" },
                end,
                tokens_before,
                tokens_after,
                if conservative { ", окно не измерено — оценка консервативная" } else { "" },
            ),
        );
        st.room.compact = Some(crate::model::Compaction {
            seq_end: end,
            summary: summary.to_string(),
            ts: Utc::now(),
            auto,
            tokens_before: Some(tokens_before),
            tokens_after: Some(tokens_after),
            conservative,
        });
        // Пересоздание сессий: следующий ход получит сводку вместо полной истории CLI.
        self.claude_live.forget_room(&st.room.id);
        st.room.sessions.clear();
        st.room.codex_prompt = None;
        st.room.context.clear();
        st.room.cursors.values_mut().for_each(|cursor| *cursor = end);
        st.room.cursors.extend(AgentId::ALL.map(|agent| (agent, end)));
        st.room.cursors.extend(preserved);
    }

    /// Автоматическое сжатие по бюджету: измерение провайдера или консервативная оценка окна.
    /// Отключается настройкой `context_compaction.auto_percent`; в чатах сценариев не работает.
    /// Для включения пользователь должен установить `context_compaction.safety_gate = true`.
    pub(crate) fn maybe_auto_compact(&self, st: &mut RoomState, agent: AgentId, preferences: &Preferences, pending: &[AgentId]) {
        if let Some((summary, preserve)) = Self::auto_summary(st, &st.room, agent, preferences, pending, None) {
            self.apply_compaction(st, &summary, true, &preserve, st.messages.last().map_or(0, |message| message.seq));
        }
    }

    /// Simulate the same decision for a draft without persisting any changes.
    pub(super) fn auto_summary(st: &RoomState, room: &Room, agent: AgentId, preferences: &Preferences,
        pending: &[AgentId], draft: Option<&Message>) -> Option<(String, Vec<AgentId>)> {
        let policy = &preferences.context_compaction;
        if !policy.safety_gate { return None; }
        let percent = policy.auto_percent?;
        if room.workflow || !st.running.is_empty() {
            return None;
        }
        let covered = covered_end(st);
        let visible: Vec<&Message> = st
            .messages
            .iter()
            .chain(draft)
            .filter(|m| m.seq > covered && m.kind == MessageKind::Chat)
            .collect();
        if visible.is_empty() {
            return None;
        }
        let usage = room.context.get(&agent).copied().unwrap_or_default();
        let window = usage.window.or(policy.assume_window)?;
        // Заполненность контекста: точное измерение провайдера или оценка по тексту разговора.
        let used = if usage.used > 0 {
            usage.used
        } else {
            let text = visible.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n");
            crate::tokens::estimate_tokens(&text)
        };
        if used < window.saturating_mul(percent as u64) / 100 {
            return None;
        }
        let mut preserve = pending.to_vec();
        if !preserve.contains(&agent) { preserve.push(agent); }
        let boundary = preserve.iter().map(|id| st.room.cursors.get(id).copied().unwrap_or(covered)).min().unwrap_or(covered);
        let processed: Vec<_> = visible.into_iter().filter(|message| message.seq <= boundary).collect();
        if processed.is_empty() { return None; }
        let summary = build_summary(&processed);
        (!summary.trim().is_empty()).then_some((summary, preserve))
    }
}

/// Граница «пройденного» контекста: сводка сжатия, если она действует, иначе последняя
/// очистка. Старая история после `clear_context` не должна возвращаться в сводку и ходы.
pub(crate) fn covered_end(st: &RoomState) -> u64 {
    let compacted = st.room.compact.as_ref().map_or(0, |c| c.seq_end);
    let cleared = st.messages.iter().rev().find(|m| m.kind == MessageKind::Clear).map_or(0, |m| m.seq);
    compacted.max(cleared)
}

/// Новая сводка сжатия поверх прежней: повторное сжатие не должно терять решения и файлы
/// из более ранней сводки. При переполнении обрезается начало прежней (самое давнее),
/// новая часть сохраняется целиком: её правил пользователь.
pub(crate) fn merge_summaries(previous: &str, new_part: &str) -> String {
    const MAX_CHARS: usize = 20_000;
    let previous = previous.trim();
    let new_part = new_part.trim();
    if previous.is_empty() {
        return new_part.to_string();
    }
    let header = say("Сводка предыдущего сжатия (более ранний контекст):\n", "Summary from the previous compaction (earlier context):\n");
    let merged = format!("{header}{previous}\n\n{new_part}");
    if merged.chars().count() <= MAX_CHARS {
        return merged;
    }
    let new_chars = new_part.chars().count();
    let header_chars = header.chars().count() + 2 + 1; // заголовок + "\n\n" + многоточие
    let keep = MAX_CHARS.saturating_sub(header_chars + new_chars);
    let old: Vec<char> = previous.chars().collect();
    let cut = old.len().saturating_sub(keep);
    format!("{header}\u{2026}{}\n\n{new_part}", old[cut..].iter().collect::<String>())
}

/// Сводка сжатия: детерминированная выжимка пройденной части разговора.
/// Блоки: задачи пользователя, ход работы (ответы агентов), важные файлы, незавершённое.
pub(crate) fn build_summary(messages: &[&Message]) -> String {
    let clip = |text: &str, limit: usize| {
        let flat: String = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let mut out: String = flat.chars().take(limit).collect();
        if flat.chars().count() > limit {
            out.push('…');
        }
        out.trim().to_string()
    };

    let mut tasks: Vec<String> = Vec::new();
    let mut work: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    for m in messages {
        let line = clip(&m.text, 240);
        if line.is_empty() {
            continue;
        }
        match m.author {
            Author::User => tasks.push(line),
            Author::System => {}
            _ => work.push(format!("[{}]: {}", m.author.name(), line)),
        }
        for file in extract_files(&m.text) {
            if !files.contains(&file) {
                files.push(file);
            }
        }
    }

    let mut out = String::new();
    let push_block = |out: &mut String, title: &str, items: &[String], max: usize| {
        if items.is_empty() {
            return;
        }
        out.push_str(title);
        out.push_str(":\n");
        for item in items.iter().rev().take(max).collect::<Vec<_>>().into_iter().rev() {
            out.push_str(&format!("- {item}\n"));
        }
        out.push('\n');
    };
    push_block(&mut out, say("Задачи пользователя", "User's tasks"), &tasks, 3);
    push_block(&mut out, say("Ход работы: ответы агентов", "Progress: agents' answers"), &work, 3);
    push_block(&mut out, say("Важные файлы", "Important files"), &files, 8);
    if let Some(last) = messages.iter().rev().find(|m| m.author == Author::User) {
        out.push_str(say("Незавершённое:\n", "Unfinished:\n"));
        out.push_str(&say_format!(
            "- Последний запрос пользователя ещё не закрыт: {}\n",
            "- The user's last request is not closed yet: {}\n",
            clip(&last.text, 240)
        ));
    }
    out.trim().to_string()
}
