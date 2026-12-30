//! «Подобрать самому»: оценка задачи перед первым ответом, запись о выборе в чат и ступень выше, если модель не справилась.
//! Выбранная модель остаётся за чатом. Посреди разговора её меняет только человек.
use super::turns::PromptMetrics;
use super::*;
use crate::auto_model::{self, AUTO, Choice, Load, Pick, Rows};

/// Дольше ждать оценку незачем: человек ждёт ответа.
const RATE_LIMIT: Duration = Duration::from_secs(12);
/// Когда лимита осталось меньше, берём модель экономнее. Проценты.
const LOW: f64 = 8.0;

/// Что оценивать.
pub(super) struct Wish {
    text: String,
    files: usize,
    plan: bool,
    goal: bool,
    /// Уровень уже назвал руководитель команды.
    known: Option<Load>,
}

fn effort_name(effort: &str) -> &str {
    match effort {
        "" => "рассуждение по умолчанию",
        "low" => "низкое рассуждение",
        "medium" => "среднее рассуждение",
        "high" => "высокое рассуждение",
        "xhigh" => "очень высокое рассуждение",
        "max" => "максимальное рассуждение",
        other => other,
    }
}

/// Запись в чате. Первая строка для человека, последняя для окна: по ней оно рисует строку с кнопкой «Сменить».
fn record(name: &str, load: Load, why: &str, choice: &Choice) -> String {
    let or_dash = |text: &str| if text.is_empty() { "-".to_owned() } else { text.to_owned() };
    format!("Подобрано: {name}, {}\n{}\n{why}\n= {} {} {}", effort_name(&choice.effort), load.title(), or_dash(&choice.model), or_dash(&choice.effort), load.name())
}

fn name_of(catalog: &[ModelInfo], id: &str) -> String {
    match catalog.iter().find(|m| m.id == id) {
        Some(model) if !id.is_empty() => model.name.clone(),
        _ if id.is_empty() => "модель по умолчанию".into(),
        _ => id.into(),
    }
}

impl Hub {
    /// Что оценивать в этом ходе. `None`: модель уже выбрана.
    pub(super) fn wish(st: &RoomState, agent: AgentId, settings: &AgentSettings, fresh: &[&Message], plan: bool) -> Option<Wish> {
        if settings.model != AUTO || !matches!(agent, AgentId::Claude | AgentId::Codex) { return None; }
        let own: Vec<&&Message> = fresh.iter().filter(|m| m.author == Author::User).collect();
        // Задание могло прийти не от человека: по проводу доски, от другого агента или от режима.
        let source: Vec<&Message> = if own.is_empty() { fresh.to_vec() } else { own.into_iter().copied().collect() };
        Some(Wish {
            text: source.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n\n"),
            files: source.iter().map(|m| m.attachments.len()).sum(),
            plan,
            goal: st.room.persistent.as_ref().is_some_and(|run| run.active() && run.agent == agent),
            known: Load::named(&settings.effort),
        })
    }

    /// Остаток самого заполненного окна лимита за вычетом запаса, в процентах.
    fn limit_left(&self, agent: AgentId, room: &str) -> Option<f64> {
        self.limit_margin(agent, room).map(|left| left.max(0.0))
    }

    /// Новый чат с «Подобрать самому» начинает тот агент, у которого есть лимит. Чат с разговором остаётся со своим.
    pub(super) fn detour_auto(&self, st: &mut RoomState, preferences: &Preferences, targets: &mut Vec<AgentId>, text: &str) {
        let [agent] = targets[..] else { return };
        let other = match agent {
            AgentId::Claude => AgentId::Codex,
            AgentId::Codex => AgentId::Claude,
            _ => return,
        };
        let settings = Self::turn_settings(st, agent, preferences);
        let spent = |agent| self.cli_block_reason(agent, &st.room.id).is_some() || self.limit_left(agent, &st.room.id).is_some_and(|left| left < 1.0);
        if settings.model != AUTO || !router::mentions(text, &preferences.acp_profiles).is_empty()
            || st.room.sessions.contains_key(&agent) || st.messages.iter().any(|m| m.author == Author::from(agent) && m.kind == MessageKind::Chat)
            || !self.agent_enabled(preferences, other) || !spent(agent) || spent(other)
            // Про лимит второго агента ничего не известно: значит, им ещё не пользовались и входа может не быть.
            || self.limit_left(other, &st.room.id).is_none()
        {
            return;
        }
        let known = Self::turn_settings(st, other, preferences);
        st.room.agents.insert(other, AgentSettings { model: AUTO.into(), effort: String::new(), permission: settings.permission, ..known });
        if st.room.default_target.agent() == Some(agent) { st.room.default_target = Target::from(other); }
        st.detour = Some(agent);
        targets[0] = other;
    }

    /// Выбирает модель до запуска CLI. Ошибка оценки не мешает работе: тогда берётся средняя ступень.
    pub(super) async fn pick_model(self: &Arc<Self>, room_id: &str, spec: &mut TurnSpec, cfg: &Config, wish: Wish, token: &CancellationToken) {
        let agent = spec.agent;
        self.emit(Event::AgentProgress { room_id: room_id.into(), agent, text: "Подбираю модель…".into() });
        let catalog = tokio::select! {
            _ = token.cancelled() => return,
            list = self.cli_catalog(agent) => list,
        };
        let rows = self.preferences.lock().unwrap().auto_models.get(agent).clone();
        let task = auto_model::Task { text: &wish.text, files: wish.files, plan: wish.plan, goal: wish.goal };
        let known = wish.known.map(|load| (load, "уровень назвал руководитель команды"));
        let (mut load, mut why) = match known.or_else(|| task.obvious()) {
            Some((load, why)) => (load, why.to_owned()),
            None => match self.rate(room_id, spec, cfg, &rows, &catalog, &wish.text, token).await {
                Ok((load, judge)) => (load, format!("задачу оценила {judge}")),
                Err(error) => {
                    if token.is_cancelled() { return; }
                    tracing::warn!("оценка задачи для подбора модели: {error:#}");
                    (Load::Usual, "оценить задачу не вышло, взята средняя ступень".to_owned())
                }
            },
        };
        if let Some(left) = self.limit_left(agent, room_id) && left < LOW && load > Load::Simple {
            load = load.lower();
            why = format!("лимита осталось {left:.0}%, поэтому взята модель экономнее");
        }
        let choice = auto_model::choose(agent, load, &rows, &catalog);
        let next = auto_model::stronger(agent, load, &choice, &rows, &catalog);
        let mut rooms = self.rooms.lock().unwrap();
        let Some(st) = rooms.get_mut(room_id) else { return };
        let settings = Self::turn_settings(st, agent, &self.preferences());
        if settings.model != AUTO {
            // Пока задача оценивалась, человек выбрал модель сам.
            (spec.settings.model, spec.settings.effort) = (settings.model, settings.effort);
            return;
        }
        (spec.settings.model, spec.settings.effort) = (choice.model.clone(), choice.effort.clone());
        if let Some(from) = st.detour.take() { why = format!("у {} кончился лимит, {why}", from.display()); }
        self.settle(st, agent, load, &why, choice, next, &catalog);
    }

    /// Модель закрепляется за чатом, в ленте появляется запись о выборе.
    #[allow(clippy::too_many_arguments)]
    fn settle(&self, st: &mut RoomState, agent: AgentId, load: Load, why: &str, choice: Choice, next: Option<Choice>, catalog: &[ModelInfo]) {
        let text = record(&name_of(catalog, &choice.model), load, why, &choice);
        let known = st.room.agents.get(&agent).cloned().unwrap_or_else(|| self.preferences().room_agent_defaults(agent));
        st.room.agents.insert(agent, AgentSettings { model: choice.model.clone(), effort: choice.effort.clone(), ..known });
        if let Some(open) = st.open.get_mut(&agent) {
            // Сообщение посреди этого хода сравнит модель с выбранной: перезапускать ход из-за подбора нельзя.
            (open.settings.model, open.settings.effort) = (choice.model.clone(), choice.effort.clone());
        }
        st.room.auto.insert(agent, Pick { load, choice, next, offer: false });
        self.push(st, agent.into(), MessageKind::Activity, text);
        let _ = self.store.save_room(&st.room);
        self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) });
    }

    /// Быстрая модель того же агента отвечает одним словом. Инструментов, файлов и истории чата у неё нет.
    #[allow(clippy::too_many_arguments)]
    async fn rate(self: &Arc<Self>, room_id: &str, spec: &TurnSpec, cfg: &Config, rows: &Rows, catalog: &[ModelInfo], text: &str, token: &CancellationToken) -> anyhow::Result<(Load, String)> {
        let agent = spec.agent;
        let judge = auto_model::choose(agent, Load::Simple, rows, catalog);
        let name = name_of(catalog, &judge.model);
        let ask = TurnSpec {
            task: Task::Aside,
            session: None,
            prompt: auto_model::question(text),
            system: String::new(),
            inline_rules: false,
            pair_review: false,
            settings: AgentSettings { model: judge.model, effort: judge.effort, permission: Permission::Read, fast: false },
            images: Vec::new(),
            extra_dirs: Vec::new(),
            mcp_servers: Vec::new(),
            ..spec.clone()
        };
        let metrics = PromptMetrics { prompt_tokens: crate::tokens::estimate_tokens(&ask.prompt), codex_prompt_chars: None };
        let token = token.child_token();
        // Опоздавшая оценка не должна работать дальше за счёт лимита.
        let _stop = token.clone().drop_guard();
        let (tx, mut rx) = mpsc::channel(64);
        let work = self.launch_aside(ask, cfg.clone(), tx, token);
        let (mut said, mut failure, mut usage) = (String::new(), None, None);
        tokio::time::timeout(RATE_LIMIT, async {
            while let Some(event) = rx.recv().await {
                match event {
                    AgentEvent::Text(text) => said.push_str(&text),
                    AgentEvent::Error(text) => failure = Some(text),
                    AgentEvent::Usage(value) => usage = Some(value),
                    _ => {}
                }
            }
        }).await.context("быстрая модель не ответила вовремя")?;
        self.record_tokens(room_id, agent, metrics, &said, usage.as_ref(), agent.display().to_string());
        if said.trim().is_empty() {
            work.await??;
            bail!("{}", failure.unwrap_or_else(|| "пустой ответ".into()));
        }
        Ok((auto_model::verdict(&said).with_context(|| format!("непонятная оценка: {}", said.chars().take(80).collect::<String>()))?, name))
    }

    /// Ответ на предложение взять модель сильнее. Согласие меняет модель и просит решить задачу заново.
    pub async fn raise_model(self: &Arc<Self>, room_id: &str, agent: AgentId, accept: bool) -> anyhow::Result<Room> {
        let catalog = if accept { self.cli_catalog(agent).await } else { Vec::new() };
        let room = {
            let mut rooms = self.rooms.lock().unwrap();
            let st = rooms.get_mut(room_id).context("комната не найдена")?;
            let pick = st.room.auto.get_mut(&agent).context("В этом чате модель выбирали вы. Сменить её можно у поля ввода.")?;
            pick.offer = false;
            if accept {
                let next = pick.next.clone().context("Сильнее этой модели у агента нет")?;
                let rows = self.preferences.lock().unwrap().auto_models.get(agent).clone();
                let load = [Load::Usual, Load::Hard].into_iter().filter(|load| *load > pick.load)
                    .find(|load| auto_model::choose(agent, *load, &rows, &catalog) == next).unwrap_or(pick.load.max(Load::Usual));
                let after = auto_model::stronger(agent, load, &next, &rows, &catalog);
                // Идущий ход начнётся заново уже с новой моделью и должен снова увидеть своё сообщение.
                if let Some(id) = st.run_ids.get(&agent)
                    && let Some(seq) = self.runs.lock().unwrap().iter().find(|run| run.id == *id).map(|run| run.prompt_seq)
                {
                    st.room.cursors.insert(agent, seq);
                }
                self.settle(st, agent, load, "прошлая модель не справилась", next, after, &catalog);
            } else {
                self.store.save_room(&st.room)?;
                self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) });
            }
            st.room.clone()
        };
        if accept {
            let text = say("Прошлое решение не подошло. Найди причину и реши задачу заново.", "The previous solution did not work. Find the cause and solve the task again.");
            self.deliver(room_id, text, SendOptions { steer: true, ..Default::default() }, Some(agent))?;
        }
        Ok(room)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::canvas::tests::Desk;
    use crate::model::Limits;
    use serde_json::json;

    fn desk() -> Desk {
        let desk = Desk::new();
        desk.hub.patch_preferences(json!({"default_target": "claude", "agent_defaults": {"claude": {"model": AUTO}, "codex": {"model": AUTO}}})).unwrap();
        desk
    }

    fn room(desk: &Desk) -> String {
        desk.hub.create_room("Подбор", &desk.dir.to_string_lossy()).unwrap().id
    }

    /// Агента в проверке нет: ход быстро срывается, но модель к этому времени уже выбрана.
    async fn settled(desk: &Desk, id: &str) -> Room {
        for _ in 0..400 {
            let room = desk.hub.room(id).unwrap();
            if room.busy.is_empty() && room.queued.is_empty() { return room.room; }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("ход не закончился");
    }

    fn records(desk: &Desk, id: &str) -> Vec<String> {
        desk.hub.messages(id).unwrap().iter().filter(|m| m.kind == MessageKind::Activity && m.text.starts_with("Подобрано: ")).map(|m| m.text.clone()).collect()
    }

    fn limit(desk: &Desk, agent: AgentId, used: f64) {
        let resets = (Utc::now() + chrono::Duration::hours(2)).timestamp();
        let limits: Limits = serde_json::from_value(json!({"windows": [{"id": "5h", "used_percent": used, "resets_at": resets}], "updated_at": Utc::now()})).unwrap();
        desk.hub.set_limits(agent, limits);
    }

    #[tokio::test]
    async fn the_model_is_chosen_once_and_stays_with_the_chat() -> anyhow::Result<()> {
        let desk = desk();
        let id = room(&desk);
        desk.hub.send(&id, "Сделай рефакторинг хранилища", SendOptions::default())?;
        let first = settled(&desk, &id).await;
        let chosen = &first.agents[&AgentId::Claude];
        assert_eq!((chosen.model.as_str(), chosen.effort.as_str()), ("claude-opus-5-6", "high"));
        assert_eq!(records(&desk, &id), ["Подобрано: Opus 5.6, высокое рассуждение\nСложная задача\nбольшая или тонкая работа\n= claude-opus-5-6 high hard"]);
        desk.hub.send(&id, "Спасибо", SendOptions::default())?;
        let second = settled(&desk, &id).await;
        assert_eq!(second.agents[&AgentId::Claude], first.agents[&AgentId::Claude], "посреди чата модель сама не меняется");
        assert_eq!(records(&desk, &id).len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn an_unrated_task_gets_the_middle_step_and_a_low_limit_the_cheaper_one() -> anyhow::Result<()> {
        let desk = desk();
        let id = room(&desk);
        // Быстрой модели в проверке нет, правила этот случай не знают.
        desk.hub.send(&id, "Добавь фильтр по дате в список заказов", SendOptions::default())?;
        assert_eq!(settled(&desk, &id).await.agents[&AgentId::Claude].model, "claude-sonnet-5-6");
        assert!(records(&desk, &id)[0].contains("оценить задачу не вышло"));
        limit(&desk, AgentId::Claude, 95.0);
        let low = room(&desk);
        desk.hub.send(&low, "Сделай рефакторинг хранилища", SendOptions::default())?;
        assert_eq!(settled(&desk, &low).await.agents[&AgentId::Claude].model, "claude-sonnet-5-6");
        assert!(records(&desk, &low)[0].contains("лимита осталось 5%"));
        Ok(())
    }

    #[tokio::test]
    async fn a_new_chat_goes_to_the_agent_that_still_has_a_limit() -> anyhow::Result<()> {
        let desk = desk();
        limit(&desk, AgentId::Claude, 100.0);
        let blind = room(&desk);
        desk.hub.send(&blind, "Привет", SendOptions::default())?;
        assert!(!settled(&desk, &blind).await.auto.contains_key(&AgentId::Codex), "про второго агента ничего не известно");
        limit(&desk, AgentId::Codex, 10.0);
        let fresh = room(&desk);
        desk.hub.send(&fresh, "Привет", SendOptions::default())?;
        let moved = settled(&desk, &fresh).await;
        assert_eq!(moved.default_target.agent(), Some(AgentId::Codex));
        assert!(records(&desk, &fresh)[0].contains("у Claude кончился лимит, короткий вопрос"), "{:?}", records(&desk, &fresh));
        let named = room(&desk);
        desk.hub.send(&named, "@claude Привет", SendOptions::default())?;
        assert_eq!(settled(&desk, &named).await.default_target.agent(), Some(AgentId::Claude), "названного агента не меняем");
        Ok(())
    }

    #[tokio::test]
    async fn a_complaint_offers_the_next_step_and_only_the_person_takes_it() -> anyhow::Result<()> {
        let desk = desk();
        let id = room(&desk);
        desk.hub.send(&id, "Исправь опечатку в шапке", SendOptions::default())?;
        assert!(!settled(&desk, &id).await.auto[&AgentId::Claude].offer);
        desk.hub.send(&id, "Не работает, та же ошибка", SendOptions::default())?;
        let asked = settled(&desk, &id).await;
        assert!(asked.auto[&AgentId::Claude].offer);
        assert_eq!(asked.agents[&AgentId::Claude].model, "claude-sonnet-5-6", "без согласия модель прежняя");
        desk.hub.raise_model(&id, AgentId::Claude, false).await?;
        assert!(!desk.hub.room(&id)?.room.auto[&AgentId::Claude].offer);
        desk.hub.raise_model(&id, AgentId::Claude, true).await?;
        let raised = settled(&desk, &id).await;
        assert_eq!((raised.agents[&AgentId::Claude].model.as_str(), raised.auto[&AgentId::Claude].load), ("claude-opus-5-6", Load::Hard));
        assert!(desk.hub.messages(&id)?.iter().any(|m| m.author == Author::User && m.text.starts_with("Прошлое решение не подошло")));
        desk.hub.set_agent(&id, AgentId::Claude, AgentSettings { model: "claude-haiku-5-5".into(), ..Default::default() })?;
        assert!(desk.hub.room(&id)?.room.auto.is_empty(), "человек выбрал сам");
        assert!(desk.hub.raise_model(&id, AgentId::Claude, true).await.is_err());
        Ok(())
    }
}
