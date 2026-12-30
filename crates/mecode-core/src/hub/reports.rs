use super::*;

impl Hub {
    /// Отмена запущенного Code Mode комнаты: дерево процессов вызова завершается.
    pub fn cancel_code_run(&self, room_id: &str) -> bool {
        let Some(cancel) = self.code_runs.lock().unwrap().get(room_id).cloned() else { return false };
        cancel.cancel();
        true
    }

    /// Журнал вызовов Code Mode комнаты (или всех комнат), новые первыми.
    pub fn code_runs(&self, room_id: Option<&str>, limit: usize) -> Vec<crate::code_mode::CodeRunRecord> {
        let records = self.code_records.lock().unwrap();
        records
            .iter()
            .rev()
            .filter(|record| room_id.is_none_or(|id| record.room_id == id))
            .take(limit.max(1))
            .cloned()
            .collect()
    }

    /// Журнал расхода токенов: записи ходов, новые первыми. По нему сравнивают
    /// одинаковые задачи до и после сжатия контекста.
    pub fn token_usage(&self, room_id: Option<&str>, limit: usize) -> Vec<crate::tokens::TokenUsage> {
        crate::tokens::read_usage(&self.data_dir.join("tokens.jsonl"), room_id, limit)
    }

    /// Сравнение одинаковых задач до и после сжатия по журналу комнаты.
    /// Считается по всему журналу комнаты, а не по последним `limit` записям.
    pub fn token_comparison(&self, room_id: Option<&str>) -> crate::tokens::TokenComparison {
        self.token_report(room_id, 0).1
    }

    pub fn token_report(&self, room_id: Option<&str>, limit: usize) -> (Vec<crate::tokens::TokenUsage>, crate::tokens::TokenComparison) {
        crate::tokens::report(&self.data_dir.join("tokens.jsonl"), room_id, limit)
    }

    /// Поиск в интернете для чата: до `limit` источников с заголовком и выдержкой.
    pub async fn web_search(&self, query: &str, limit: usize) -> anyhow::Result<Vec<crate::research::Source>> {
        let sources = crate::research::search(query, limit).await?;
        let path = self.data_dir.join("research.jsonl");
        for source in &sources {
            crate::research::append_source(&path, source);
        }
        Ok(sources)
    }

    /// Страница источника с текстом. Ошибки одного адреса не отменяют остальные.
    pub async fn web_fetch(&self, url: &str) -> anyhow::Result<crate::research::SourcePage> {
        let page = crate::research::fetch(url).await?;
        crate::research::append_source(&self.data_dir.join("research.jsonl"), &page.source);
        Ok(page)
    }

    /// Готовое сообщение с источниками: вопрос, выдержки и правила ссылок.
    pub async fn research_message(&self, question: &str, urls: &[String]) -> anyhow::Result<String> {
        anyhow::ensure!(!question.trim().is_empty(), "сформулируйте вопрос");
        anyhow::ensure!(!urls.is_empty(), "выберите хотя бы один источник");
        anyhow::ensure!(urls.len() <= 5, "для одного сообщения — не больше пяти источников");
        let mut pages = Vec::new();
        let mut failed = Vec::new();
        for url in urls {
            match self.web_fetch(url).await {
                Ok(page) => pages.push(page),
                Err(error) => failed.push(format!("{url}: {error:#}")),
            }
        }
        anyhow::ensure!(!pages.is_empty(), "не удалось открыть ни один источник: {}", failed.join("; "));
        let mut text = crate::research::compose_message(question, &pages);
        if !failed.is_empty() {
            text.push_str(&format!("
Не удалось открыть: {}.
", failed.join("; ")));
        }
        Ok(text)
    }

    /// Расписания из общего хранилища ядра.
    pub fn automations(&self) -> anyhow::Result<Vec<crate::automations::Automation>> {
        self.automations.list()
    }

    /// Создаёт или обновляет расписание.
    pub fn save_automation(&self, draft: crate::automations::AutomationDraft) -> anyhow::Result<crate::automations::Automation> {
        self.automations.save(draft)
    }

    pub fn delete_automation(&self, id: &str) -> anyhow::Result<()> {
        self.automations.delete(id)
    }

    /// Запускает расписание немедленно, не дожидаясь срока.
    pub fn run_automation_now(self: &Arc<Self>, id: &str) -> anyhow::Result<crate::automations::Automation> {
        let entry = self.automations.get(id)?.ok_or_else(|| anyhow::anyhow!("автоматизация не найдена"))?;
        self.execute_automation(&entry);
        self.automations.get(id)?.ok_or_else(|| anyhow::anyhow!("автоматизация не найдена"))
    }

    /// Отправляет промпт автоматизации в её чат и возвращает итог для журнала расписаний.
    pub(crate) fn execute_automation(self: &Arc<Self>, entry: &crate::automations::Automation) -> String {
        // Отметка до отправки: перезапуск приложения не повторит тот же ход.
        let _ = self.automations.mark(&entry.id, "Запуск");
        let status = match self.room(&entry.room_id) {
            Err(_) => "Пропущено: чат не найден".to_string(),
            Ok(view) if view.room.archived => "Пропущено: чат в архиве".to_string(),
            Ok(view) if !view.busy.is_empty() => "Пропущено: агент занят".to_string(),
            Ok(_) => match self.send(&entry.room_id, &entry.prompt, SendOptions::default()) {
                Ok(_) => "Промпт отправлен".to_string(),
                Err(error) => format!("Ошибка отправки: {error:#}"),
            },
        };
        let _ = self.automations.mark(&entry.id, &status);
        status
    }

    /// Проверяет расписания и запускает те, чей срок наступил.
    pub fn run_due_automations(self: &Arc<Self>, started: chrono::DateTime<Utc>) -> anyhow::Result<()> {
        let now = Utc::now();
        for entry in self.automations.list()? {
            if !entry.enabled {
                continue;
            }
            match crate::automations::due_state(&entry, started, now) {
                None => {}
                Some(regular) => {
                    // Пропуск из-за простоя: догоняем только при явном согласии пользователя.
                    if !regular && !entry.catch_up {
                        let _ = self.automations.mark(&entry.id, "Пропущено: время прошло, догон выключен");
                        continue;
                    }
                    self.execute_automation(&entry);
                }
            }
        }
        Ok(())
    }

    /// Планировщик: раз в 20 секунд проверяет сроки. Живёт в ядре, поэтому расписания
    /// работают и без открытого окна, пока запущен процесс Mecode.
    pub async fn automation_loop(self: Arc<Self>) {
        let started = Utc::now();
        let period = std::time::Duration::from_secs(20);
        let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticks.tick().await;
            if let Err(error) = self.run_due_automations(started) {
                tracing::warn!("планировщик расписаний: {error:#}");
            }
            self.resume_after_limits().await;
        }
    }
}
