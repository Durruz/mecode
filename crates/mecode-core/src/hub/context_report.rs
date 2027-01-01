//! Раздел «Оптимизация контекста»: сэкономленные токены, замер размера запроса и длина инструкций проекта.
use super::commands::NATIVE;
use super::*;
use crate::auto_model::{self, Load};
use crate::model::ProviderOptions;
use crate::tokens::{TurnUsage, tokens_of};
use serde_json::{Value, json};

/// Прогонов у каждого набора настроек: один случайный ответ не должен решать.
const RUNS: usize = 3;
const PROBE_LIMIT: Duration = Duration::from_secs(90);
/// С этого размера инструкции заметны в каждом запросе, в токенах.
const LONG_RULES: u64 = 5000;
/// Codex читает из файлов проекта не больше 32 КиБ (`project_doc_max_bytes`).
const CODEX_RULES: usize = 32 * 1024;

/// От этих настроек зависит размер запроса агента. Остальные меняют скорость, доступ или сам разговор.
fn shape(agent: AgentId, o: &ProviderOptions) -> Vec<bool> {
    match agent {
        AgentId::Claude => vec![o.claude_disable_memory, o.claude_disable_subagents, o.claude_disable_workflow, o.claude_disable_1m,
            o.claude_short_skills, o.claude_chrome, o.claude_mecode_servers_only],
        _ => vec![o.codex_memories, o.codex_disable_subagents],
    }
}

/// Файлы инструкций, которые CLI сам добавляет к каждому запросу. `home` — папка настроек этого CLI.
fn rule_files(agent: AgentId, workspace: &Path, home: Option<&Path>) -> Vec<(PathBuf, String)> {
    let read = |path: PathBuf| Some((path.clone(), std::fs::read_to_string(path).ok().filter(|text| !text.trim().is_empty())?));
    // Корень диска оба CLI пропускают.
    let above: Vec<&Path> = workspace.ancestors().filter(|dir| dir.parent().is_some()).collect();
    let mut found: Vec<_> = if agent == AgentId::Claude {
        let own = ["CLAUDE.md", ".claude/CLAUDE.md", "CLAUDE.local.md"];
        let mine: Vec<_> = above.iter().flat_map(|dir| own.map(|name| dir.join(name))).filter_map(read).collect();
        // Без своих файлов Claude Code читает общий AGENTS.md.
        if mine.is_empty() { above.iter().map(|dir| dir.join("AGENTS.md")).filter_map(read).collect() } else { mine }
    } else {
        // Codex идёт от корня репозитория; без Git читает только саму папку.
        let depth = above.iter().position(|dir| dir.join(".git").exists()).unwrap_or(0);
        above.iter().take(depth + 1).filter_map(|dir| ["AGENTS.override.md", "AGENTS.md"].into_iter().find_map(|name| read(dir.join(name)))).collect()
    };
    let global = home.map(|home| home.join(if agent == AgentId::Claude { "CLAUDE.md" } else { "AGENTS.md" }));
    if let Some(file) = global.filter(|path| !found.iter().any(|(known, _)| known == path)).and_then(read) { found.push(file); }
    found
}

impl Hub {
    /// Экономия Mecode за сегодня, 7 и 30 дней: `[ответов, сэкономлено токенов, отправлено токенов]` для каждого агента.
    pub fn context_savings(&self) -> Value {
        let today = chrono::Local::now().date_naive();
        let mut sums = [[[0u64; 3]; 3]; 2];
        for entry in crate::tokens::entries(&self.data_dir.join("tokens.jsonl")) {
            let (Some(place), Some([standard, actual])) = (NATIVE.iter().position(|agent| *agent == entry.agent), entry.prompt_chars) else { continue };
            let age = (today - entry.ts.with_timezone(&chrono::Local).date_naive()).num_days();
            for (sum, days) in sums[place].iter_mut().zip([1, 7, 30]) {
                if (0..days).contains(&age) {
                    sum[0] += 1;
                    sum[1] += tokens_of(entry.agent, standard.saturating_sub(actual));
                    sum[2] += tokens_of(entry.agent, actual);
                }
            }
        }
        json!({ "claude": sums[0], "codex": sums[1] })
    }

    /// Сколько места в каждом запросе занимают CLAUDE.md и AGENTS.md папки этого чата.
    pub fn context_files(&self, room_id: &str) -> anyhow::Result<Value> {
        let workspace = self.rooms.lock().unwrap().get(room_id).context("Чат не найден")?.room.workspace.clone();
        let workspace = std::path::absolute(&workspace).unwrap_or(workspace);
        let preferences = self.preferences();
        let mut report = json!({});
        for agent in NATIVE {
            let config = self.room_config(room_id, &preferences, agent);
            let (account, variable, folder) = if agent == AgentId::Claude { (config.claude.account_home, "CLAUDE_CONFIG_DIR", ".claude") }
                else { (config.codex.account_home, "CODEX_HOME", ".codex") };
            let home = account.or_else(|| std::env::var_os(variable).map(PathBuf::from))
                .or_else(|| std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(|home| PathBuf::from(home).join(folder)));
            let files: Vec<_> = rule_files(agent, &workspace, home.as_deref()).into_iter().map(|(path, text)| {
                let chars = if agent == AgentId::Codex && text.len() > CODEX_RULES { text.chars().count() * CODEX_RULES / text.len() } else { text.chars().count() };
                (path, tokens_of(agent, chars as u64))
            }).collect();
            let total: u64 = files.iter().map(|(_, tokens)| tokens).sum();
            report[agent.name()] = json!({
                "files": files.iter().map(|(path, tokens)| json!({ "path": path, "tokens": tokens })).collect::<Vec<_>>(),
                "tokens": total, "long": total > LONG_RULES,
            });
        }
        Ok(report)
    }

    /// Размер одного запроса с заводскими настройками и с выбранными: одна и та же просьба, три прогона, числа от провайдера.
    pub async fn context_measure(self: &Arc<Self>, agent: AgentId) -> anyhow::Result<Value> {
        let preferences = self.preferences();
        anyhow::ensure!(NATIVE.contains(&agent), "Замер есть только у Claude Code и Codex");
        anyhow::ensure!(self.agent_enabled(&preferences, agent), "{} отключён в настройках", agent.display());
        if let Some(reason) = self.cli_block_reason(agent, "") { anyhow::bail!("{} · {reason}", agent.display()); }
        let cfg = self.room_config("", &preferences, agent);
        let catalog = self.cli_catalog(agent).await;
        let light = auto_model::choose(agent, Load::Simple, preferences.auto_models.get(agent), &catalog);
        let workspace = self.data_dir.join("measure");
        std::fs::create_dir_all(&workspace)?;
        let spec = |options: ProviderOptions| TurnSpec {
            agent, options, task: Task::Probe, session: None, inline_rules: false, pair_review: false,
            prompt: say("Ответь одним словом: готово", "Answer with one word: done").into(), system: String::new(),
            settings: AgentSettings { model: light.model.clone(), effort: light.effort.clone(), permission: Permission::Edits, ..Default::default() },
            images: Vec::new(), extra_dirs: Vec::new(), launch_retries: 0, env: preferences.environment.for_workspace(&workspace),
            mcp_servers: preferences.mcp_servers.enabled_servers().into_iter().map(|s| s.into()).collect(), workspace: workspace.clone(),
        };
        let chosen = preferences.provider_options.clone();
        let same = shape(agent, &chosen) == shape(agent, &ProviderOptions::default());
        let (mut before, mut after) = (0, 0);
        for _ in 0..RUNS {
            // Пара запросов идёт вместе: больше процессов разом компьютеру ни к чему.
            let plain = async { if same { Ok(0) } else { self.probe(spec(ProviderOptions::default()), &cfg).await } };
            let (plain, tuned) = tokio::join!(plain, self.probe(spec(chosen.clone()), &cfg));
            before += plain?;
            after += tuned?;
        }
        let runs = RUNS as u64;
        let name = catalog.iter().find(|m| m.id == light.model).map_or(light.model.clone(), |m| m.name.clone());
        Ok(json!({ "before": if same { after } else { before } / runs, "after": after / runs, "same": same, "runs": runs, "model": name }))
    }

    async fn probe(self: &Arc<Self>, spec: TurnSpec, cfg: &Config) -> anyhow::Result<u64> {
        let (agent, prompt_tokens) = (spec.agent, tokens_of(spec.agent, spec.prompt.chars().count() as u64));
        let token = CancellationToken::new();
        let _stop = token.clone().drop_guard();
        let (tx, mut rx) = mpsc::channel(64);
        let work = self.launch_aside(spec, cfg.clone(), tx, token);
        let (mut usage, mut failure) = (None::<TurnUsage>, None);
        tokio::time::timeout(PROBE_LIMIT, async {
            while let Some(event) = rx.recv().await {
                match event {
                    AgentEvent::Usage(value) => usage = Some(value),
                    AgentEvent::Error(text) => failure = Some(text),
                    _ => {}
                }
            }
        }).await.with_context(|| format!("{} не ответил вовремя", agent.display()))?;
        let Some(usage) = usage.filter(|usage| usage.total_input() > 0) else {
            work.await??;
            anyhow::bail!("{}", failure.unwrap_or_else(|| format!("{} не назвал расход токенов", agent.display())));
        };
        // Замер тоже тратит лимит, поэтому попадает в журнал расхода.
        crate::tokens::append_usage(&self.data_dir.join("tokens.jsonl"), &crate::tokens::TokenUsage {
            prompt_tokens, provider: Some(agent.display().into()), ..crate::tokens::TokenUsage::measured(agent, &usage)
        });
        Ok(usage.total_input())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_files_are_the_ones_the_cli_reads() -> anyhow::Result<()> {
        // Относительный путь оставляет предков за пределами стенда вне обхода.
        // В TEMP внутри проекта у Claude иначе появляются настоящие AGENTS.md.
        let root = PathBuf::from(format!("mecode-rules-{}", uuid::Uuid::new_v4()));
        let (home, inner) = (root.join("home"), root.join("repo/app"));
        for dir in [&home, &inner, &root.join("repo/.git")] { std::fs::create_dir_all(dir)?; }
        let names = |agent, workspace: &Path| -> Vec<String> {
            rule_files(agent, workspace, Some(&home)).into_iter()
                .map(|(path, _)| path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/")).collect()
        };
        std::fs::write(root.join("AGENTS.md"), "вне репозитория")?;
        std::fs::write(root.join("repo/AGENTS.md"), "правила")?;
        std::fs::write(inner.join("AGENTS.md"), " \n")?;
        assert_eq!(names(AgentId::Codex, &inner), ["repo/AGENTS.md"], "пустой файл и папка выше репозитория не считаются");
        assert_eq!(names(AgentId::Codex, &root), ["AGENTS.md"], "без Git читается только сама папка");
        assert_eq!(names(AgentId::Claude, &inner), ["repo/AGENTS.md", "AGENTS.md"], "без CLAUDE.md Claude Code читает AGENTS.md");
        std::fs::write(root.join("repo/CLAUDE.md"), "правила")?;
        std::fs::write(home.join("CLAUDE.md"), "общие")?;
        assert_eq!(names(AgentId::Claude, &inner), ["repo/CLAUDE.md", "home/CLAUDE.md"]);
        std::fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn savings_are_counted_in_tokens_for_both_agents() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-savings-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let log = dir.join("tokens.jsonl");
        let add = |agent, days: i64, chars| crate::tokens::append_usage(&log, &crate::tokens::TokenUsage {
            ts: Utc::now() - chrono::Duration::days(days), prompt_chars: chars, ..crate::tokens::TokenUsage::measured(agent, &TurnUsage::default())
        });
        add(AgentId::Claude, 0, Some([5000, 2500]));
        add(AgentId::Claude, 3, Some([2500, 2500]));
        add(AgentId::Codex, 20, Some([7800, 3900]));
        add(AgentId::Codex, 40, Some([7800, 3900]));
        add(AgentId::Codex, 0, None);
        let sums = hub.context_savings();
        assert_eq!(sums["claude"], json!([[1, 1000, 1000], [2, 1000, 2000], [2, 1000, 2000]]));
        assert_eq!(sums["codex"], json!([[0, 0, 0], [0, 0, 0], [1, 1000, 1000]]));
        // Записи прежних версий с полем Codex остаются в счёте.
        std::fs::write(&log, std::fs::read_to_string(&log)?.replace("\"prompt_chars\"", "\"codex_prompt_chars\""))?;
        assert_eq!(hub.context_savings(), sums);
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
