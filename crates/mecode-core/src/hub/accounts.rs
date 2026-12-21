//! Desktop subscription profiles. Credentials stay in the CLI's own home.
//! Lock order: rooms, turns, accounts, limits. Never hold a lock across CLI I/O.
use super::*;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{fs, process::Stdio};
use uuid::Uuid;

const MAIN: &str = "main";

#[derive(Clone, Serialize, Deserialize)]
struct Profile {
    id: String,
    name: String,
    ready: bool,
    include: bool,
    hours: u8,
    week: u8,
    cached: Option<Limits>,
}

impl Profile {
    fn new(id: String, name: String) -> Self {
        Self {
            ready: id == MAIN,
            id,
            name,
            include: true,
            hours: 0,
            week: 0,
            cached: None,
        }
    }

    fn margin(&self, data: Option<&Limits>) -> Option<f64> {
        let limits = data?;
        let now = Utc::now();
        let age = (now - limits.updated_at).num_seconds();
        if limits.error.is_some() || !(-60..=900).contains(&age) || limits.windows.is_empty() {
            return None;
        }
        // A confirmed low window is enough to stop. A positive result must
        // account for every configured reserve, even on a partial CLI reply.
        let mut margin = None::<f64>;
        let mut hours_known = self.hours == 0;
        let mut week_known = self.week == 0;
        for w in &limits.windows {
            if !w.used_percent.is_finite()
                || w.used_percent < 0.0
                || w.resets_at.is_some_and(|t| t <= now.timestamp())
            {
                continue;
            }
            let reserve = match w.id.as_str() {
                "5h" => {
                    hours_known = true;
                    self.hours
                }
                "7d" => {
                    week_known = true;
                    self.week
                }
                _ => continue,
            };
            let left = 100.0 - w.used_percent - f64::from(reserve);
            margin = Some(margin.unwrap_or(left).min(left));
        }
        margin.filter(|v| *v <= 0.0 || (hours_known && week_known))
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Book {
    active: String,
    auto: bool,
    profiles: Vec<Profile>,
    #[serde(skip)]
    revision: u64,
    #[serde(skip)]
    login: Option<String>,
}

impl Default for Book {
    fn default() -> Self {
        Self {
            active: MAIN.into(),
            auto: false,
            profiles: vec![Profile::new(MAIN.into(), "Основной".into())],
            revision: 0,
            login: None,
        }
    }
}

impl Book {
    fn get(&self, id: &str) -> Result<&Profile> {
        self.profiles
            .iter()
            .find(|p| p.id == id)
            .context("Аккаунт не найден")
    }
    fn get_mut(&mut self, id: &str) -> Result<&mut Profile> {
        self.profiles
            .iter_mut()
            .find(|p| p.id == id)
            .context("Аккаунт не найден")
    }
    fn reached(&self, limits: Option<&Limits>) -> bool {
        self.auto
            && self
                .get(&self.active)
                .is_ok_and(|p| p.include && p.margin(limits).is_some_and(|v| v <= 0.0))
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            self.get(&self.active)?.ready && self.get(MAIN)?.ready,
            "Неверный активный аккаунт"
        );
        let mut ids = std::collections::HashSet::new();
        for p in &self.profiles {
            ensure!(
                (p.id == MAIN
                    || Uuid::try_parse(&p.id).is_ok_and(|v| v.simple().to_string() == p.id))
                    && ids.insert(&p.id)
                    && p.hours <= 100
                    && p.week <= 100,
                "Неверные настройки аккаунта"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Accounts {
    codex: Book,
    claude: Book,
}

impl Accounts {
    pub(super) fn load(dir: &Path, limits: &mut AllLimits) -> Result<Self> {
        let path = dir.join("cli-accounts.json");
        let data: Self = if path.exists() {
            serde_json::from_slice(&fs::read(path)?)?
        } else {
            Self::default()
        };
        for agent in [AgentId::Codex, AgentId::Claude] {
            let book = data.book(agent);
            book.validate()?;
            if limits
                .owners
                .get(&agent)
                .map(String::as_str)
                .unwrap_or(MAIN)
                != book.active
            {
                *slot(limits, agent) = None;
            }
            limits.owners.insert(agent, book.active.clone());
        }
        Ok(data)
    }
    fn book(&self, agent: AgentId) -> &Book {
        match agent {
            AgentId::Codex => &self.codex,
            AgentId::Claude => &self.claude,
            _ => unreachable!(),
        }
    }
    fn book_mut(&mut self, agent: AgentId) -> &mut Book {
        match agent {
            AgentId::Codex => &mut self.codex,
            AgentId::Claude => &mut self.claude,
            _ => unreachable!(),
        }
    }
    fn save(&self, dir: &Path) -> Result<()> {
        let tmp = dir.join("cli-accounts.json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(tmp, dir.join("cli-accounts.json"))?;
        Ok(())
    }
    pub(super) fn revision(&self, agent: AgentId) -> u64 {
        self.book(agent).revision
    }
}

fn slot(limits: &mut AllLimits, agent: AgentId) -> &mut Option<Limits> {
    match agent {
        AgentId::Codex => &mut limits.codex,
        AgentId::Claude => &mut limits.claude,
        _ => unreachable!(),
    }
}

impl Hub {
    fn cli_config(&self, agent: AgentId, id: &str) -> Config {
        let mut cfg = self.cfg.clone();
        if id != MAIN {
            let path = self
                .data_dir
                .join("cli-accounts")
                .join(agent.name())
                .join(id);
            match agent {
                AgentId::Codex => cfg.codex.account_home = Some(path),
                AgentId::Claude => cfg.claude.account_home = Some(path),
                _ => unreachable!(),
            }
        }
        cfg
    }
    pub(super) fn cli_snapshot(&self, agent: AgentId) -> (Config, u64) {
        let data = self.accounts.lock().unwrap();
        let book = data.book(agent);
        (self.cli_config(agent, &book.active), book.revision)
    }
    pub(super) fn cli_blocked(&self, agent: AgentId) -> bool {
        if !matches!(agent, AgentId::Claude | AgentId::Codex) {
            return false;
        }
        let data = self.accounts.lock().unwrap();
        let book = data.book(agent);
        book.auto && book.reached(slot(&mut self.limits.lock().unwrap(), agent).as_ref())
    }
    pub(super) fn prepare_cli_session(&self, room: &mut Room, agent: AgentId) {
        if !matches!(agent, AgentId::Claude | AgentId::Codex) {
            return;
        }
        let data = self.accounts.lock().unwrap();
        let id = &data.book(agent).active;
        if room
            .session_accounts
            .get(&agent)
            .map(String::as_str)
            .unwrap_or(MAIN)
            != id
        {
            room.sessions.remove(&agent);
            if agent == AgentId::Codex {
                room.codex_prompt = None;
            }
            room.context.remove(&agent);
            room.session_accounts.insert(agent, id.clone());
        }
    }
    fn account_view(&self, agent: AgentId) -> Value {
        let data = self.accounts.lock().unwrap();
        let book = data.book(agent);
        let active = slot(&mut self.limits.lock().unwrap(), agent).clone();
        let profiles: Vec<_> = book
            .profiles
            .iter()
            .map(|p| {
                let quota = if p.id == book.active {
                    active.as_ref()
                } else {
                    p.cached.as_ref()
                };
                json!({"id": p.id, "name":p.name, "ready":p.ready, "include":p.include,
                "hours":p.hours, "week":p.week, "margin":p.margin(quota),
                "windows":quota.map(|q|&q.windows), "plan":quota.and_then(|q|q.plan.as_deref())})
            })
            .collect();
        json!({"active":book.active, "auto":book.auto, "profiles":profiles,
            "reached":book.reached(active.as_ref()), "limits":active, "revision":book.revision})
    }
    fn change_book<T>(
        &self,
        agent: AgentId,
        edit: impl FnOnce(&mut Book) -> Result<T>,
    ) -> Result<T> {
        let mut data = self.accounts.lock().unwrap();
        let mut next = data.clone();
        let book = next.book_mut(agent);
        let result = edit(book)?;
        book.validate()?;
        book.revision += 1;
        next.save(&self.data_dir)?;
        *data = next;
        Ok(result)
    }
    fn choose_account(
        &self,
        agent: AgentId,
        id: &str,
        checked: Option<(u64, Limits)>,
    ) -> Result<()> {
        let rooms = self.rooms.lock().unwrap();
        let turns = self.turns.lock().unwrap();
        ensure!(
            !rooms.values().any(|st| st.running.contains_key(&agent)
                || st
                    .room
                    .persistent
                    .as_ref()
                    .is_some_and(|run| run.agent == agent && run.active()))
                && !turns.waiting.iter().any(|(_, a)| *a == agent),
            "Дождитесь завершения задач этого провайдера."
        );
        let mut data = self.accounts.lock().unwrap();
        let mut next = data.clone();
        let book = next.book_mut(agent);
        let mut all = self.limits.lock().unwrap();
        let current = slot(&mut all, agent);
        let target = book.get(id)?;
        ensure!(
            target.ready && book.login.as_deref() != Some(id),
            "Сначала завершите вход."
        );
        let new_limits = if let Some((revision, measured)) = checked {
            ensure!(
                revision == book.revision
                    && book.reached(current.as_ref())
                    && target.include
                    && target.margin(Some(&measured)).is_some_and(|m| m > 0.0),
                "Настройки или лимит изменились."
            );
            Some(measured)
        } else {
            target.cached.clone()
        };
        if id == book.active {
            return Ok(());
        }
        let old = std::mem::replace(&mut book.active, id.to_owned());
        book.get_mut(&old)?.cached = current.clone();
        book.get_mut(id)?.cached = None;
        book.revision += 1;
        next.save(&self.data_dir)?;
        *data = next;
        *current = new_limits;
        all.owners.insert(agent, id.to_owned());
        self.save_limits(&all);
        Ok(())
    }

    async fn login_account(&self, agent: AgentId, id: &str) -> Result<()> {
        {
            let mut data = self.accounts.lock().unwrap();
            let book = data.book_mut(agent);
            ensure!(
                book.login.is_none() && id != MAIN && !book.get(id)?.ready,
                "Создайте отдельный профиль для нового входа."
            );
            book.login = Some(id.to_owned());
        }
        let result = async {
            let cfg = self.cli_config(agent, id);
            let home = cfg
                .agent(agent)
                .account_home
                .as_deref()
                .context("Нет папки профиля")?;
            fs::create_dir_all(home)?;
            let mut cmd = tokio::process::Command::new(&cfg.agent(agent).bin);
            agents::apply_account(&mut cmd, agent, Some(home));
            if agent == AgentId::Claude {
                cmd.arg("auth");
            }
            cmd.arg("login")
                .current_dir(home)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true);
            #[cfg(windows)]
            cmd.creation_flags(0x0800_0000);
            let status = tokio::time::timeout(Duration::from_secs(300), cmd.status())
                .await
                .context("Время входа истекло.")?
                .context("Не удалось запустить CLI.")?;
            ensure!(
                status.success(),
                "CLI не подтвердил вход. Повторите попытку."
            );
            self.change_book(agent, |book| {
                book.get_mut(id)?.ready = true;
                Ok(())
            })
        }
        .await;
        self.accounts.lock().unwrap().book_mut(agent).login = None;
        result
    }

    async fn probe_account(&self, agent: AgentId, id: &str) -> Result<Limits> {
        let cfg = self.cli_config(agent, id);
        let dir = self.data_dir.join("probe");
        if agent == AgentId::Claude {
            fs::create_dir_all(&dir)?;
        }
        Adapter::from(agent).limits(&cfg, &dir).await
    }

    async fn refresh_account(&self, agent: AgentId, id: &str) -> Result<()> {
        let (revision, current) = {
            let data = self.accounts.lock().unwrap();
            let book = data.book(agent);
            ensure!(book.get(id)?.ready, "Сначала войдите в аккаунт.");
            (book.revision, book.active == id)
        };
        if current {
            ensure!(
                self.refresh_provider(agent, Instant::now()).await.is_none(),
                "Не удалось обновить лимиты. Проверьте вход в CLI."
            );
        } else {
            let latest = self.probe_account(agent, id).await.map_err(|_| {
                anyhow::anyhow!("Не удалось проверить лимиты. Проверьте вход в CLI.")
            })?;
            self.change_book(agent, |book| {
                ensure!(
                    revision == book.revision,
                    "Аккаунт изменился. Обновите лимиты ещё раз."
                );
                book.get_mut(id)?.cached = Some(latest);
                Ok(())
            })?;
        }
        Ok(())
    }
    async fn auto_account(&self, agent: AgentId) -> Result<bool> {
        let (revision, mut candidates) = {
            let data = self.accounts.lock().unwrap();
            let book = data.book(agent);
            if !book.reached(slot(&mut self.limits.lock().unwrap(), agent).as_ref()) {
                return Ok(false);
            }
            let candidates: Vec<_> = book
                .profiles
                .iter()
                .filter(|p| {
                    p.ready
                        && p.include
                        && p.id != book.active
                        && p.margin(p.cached.as_ref()).is_none_or(|m| m > 0.0)
                })
                .cloned()
                .collect();
            (book.revision, candidates)
        };
        candidates.sort_by(|a, b| {
            b.margin(b.cached.as_ref())
                .partial_cmp(&a.margin(a.cached.as_ref()))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for p in candidates {
            if self.accounts.lock().unwrap().revision(agent) != revision {
                return Ok(false);
            }
            let Ok(fresh) = self.probe_account(agent, &p.id).await else {
                continue;
            };
            if p.margin(Some(&fresh)).is_some_and(|v| v > 0.0) {
                self.choose_account(agent, &p.id, Some((revision, fresh)))?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Only exposed as a native desktop command. Never mounted on local or LAN HTTP.
    pub async fn cli_accounts(&self, agent: AgentId, op: Value) -> Result<Value> {
        ensure!(
            matches!(agent, AgentId::Codex | AgentId::Claude),
            "Неверный провайдер"
        );
        let id = op["id"].as_str().unwrap_or_default();
        let mut created = None;
        let mut changed = false;
        match op["action"].as_str().unwrap_or_default() {
            "list" => {}
            "auto" => self.change_book(agent, |book| {
                book.auto = op["enabled"].as_bool().context("Укажите режим")?;
                Ok(())
            })?,
            "add" | "edit" => {
                let name = op["name"].as_str().unwrap_or_default().trim();
                ensure!(
                    !name.is_empty()
                        && name.chars().count() <= 40
                        && !name.chars().any(char::is_control),
                    "Введите название до 40 символов."
                );
                self.change_book(agent, |book| {
                    let add = op["action"] == "add";
                    ensure!(
                        !book
                            .profiles
                            .iter()
                            .any(|p| (add || p.id != id)
                                && p.name.to_lowercase() == name.to_lowercase()),
                        "Такое имя уже есть."
                    );
                    if add {
                        let new_id = Uuid::new_v4().simple().to_string();
                        book.profiles
                            .push(Profile::new(new_id.clone(), name.into()));
                        created = Some(new_id);
                    } else {
                        let p = book.get_mut(id)?;
                        p.name = name.into();
                        let pct = |k: &str| {
                            op[k]
                                .as_u64()
                                .filter(|n| *n <= 100)
                                .map(|n| n as u8)
                                .context("Укажите целое число от 0 до 100.")
                        };
                        p.hours = pct("hours")?;
                        p.week = pct("week")?;
                        p.include = op["include"].as_bool().context("Выберите участие")?;
                    }
                    Ok(())
                })?;
            }
            "login" => self.login_account(agent, id).await?,
            "refresh" => self.refresh_account(agent, id).await?,
            "select" => {
                self.choose_account(agent, id, None)?;
                changed = true;
            }
            "check" => {
                changed = self.auto_account(agent).await?;
            }
            _ => bail!("Неизвестная операция"),
        }
        let mut view = self.account_view(agent);
        view["created"] = json!(created);
        view["changed"] = json!(changed);
        Ok(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const CODEX: AgentId = AgentId::Codex;

    fn limits(hours: f64, week: f64) -> Limits {
        agents::codex::parse_rate_limits(
            &json!({
                "primary":{"usedPercent":100.0 - hours},
                "secondary":{"usedPercent":100.0 - week}
            }),
            "usedPercent",
            "resetsAt",
            "planType",
        )
        .unwrap()
    }

    #[test]
    fn codex_either_window_and_expired_data() {
        let mut p = Profile::new(MAIN.into(), "Test".into());
        assert!(p.margin(Some(&limits(0.4, 1.0))).unwrap() > 0.0);
        assert_eq!(p.margin(Some(&limits(0.0, 12.0))), Some(0.0));
        p.hours = 20;
        p.week = 10;
        assert_eq!(p.margin(Some(&limits(21.0, 11.0))), Some(1.0));
        assert_eq!(p.margin(Some(&limits(20.0, 91.0))), Some(0.0));
        assert_eq!(p.margin(Some(&limits(92.0, 10.0))), Some(0.0));
        let mut q = limits(18.0, 22.0);
        q.windows[0].resets_at = Some(Utc::now().timestamp() - 1);
        assert_eq!(p.margin(Some(&q)), None);
        q.windows[1].used_percent = 90.0;
        assert_eq!(p.margin(Some(&q)), Some(0.0));
        let mut partial = limits(55.0, 40.0);
        partial.windows.pop();
        assert_eq!(p.margin(Some(&partial)), None);
        partial.windows[0].used_percent = 81.0;
        assert_eq!(p.margin(Some(&partial)), Some(-1.0));
        assert_eq!(p.margin(None), None);
        assert_eq!(
            p.margin(Some(&Limits {
                error: Some("offline".into()),
                ..limits(0.0, 0.0)
            })),
            None
        );
    }

    #[tokio::test]
    async fn codex_profiles_survive_restart_and_isolate_cli_sessions() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-codex-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir)?;
        let hub = Hub::new(Config::default(), &dir)?;
        let mut room = hub.create_room("Test", &dir.to_string_lossy())?;
        room.sessions.insert(CODEX, "old".into());
        let mut id = String::new();
        for i in 1..=32 {
            id = hub
                .cli_accounts(CODEX, json!({"action":"add","name":format!("Test {i}")}))
                .await?["created"]
                .as_str()
                .unwrap()
                .into();
        }
        assert!(hub.choose_account(CODEX, "../outside", None).is_err());
        assert!(hub.choose_account(CODEX, &id, None).is_err());
        hub.change_book(CODEX, |b| {
            b.get_mut(&id)?.ready = true;
            Ok(())
        })?;
        hub.cli_accounts(CODEX,json!({"action":"edit","id":"main","hours":20,"week":10,"name":"Reserve","include":true})).await?;
        hub.cli_accounts(CODEX, json!({"action":"auto","enabled":true}))
            .await?;
        hub.set_limits(CODEX, limits(22.0, 10.0));
        assert!(hub.cli_blocked(CODEX));
        let revision = hub.cli_snapshot(CODEX).1;
        assert!(
            hub.choose_account(CODEX, &id, Some((revision - 1, limits(50.0, 50.0))))
                .is_err()
        );
        assert!(
            hub.choose_account(CODEX, &id, Some((revision, limits(0.0, 80.0))))
                .is_err()
        );
        hub.turns
            .lock()
            .unwrap()
            .waiting
            .push_back((room.id.clone(), CODEX));
        assert!(hub.choose_account(CODEX, &id, None).is_err());
        hub.turns.lock().unwrap().waiting.clear();
        hub.choose_account(CODEX, &id, Some((revision, limits(86.0, 32.0))))?;
        assert!(!hub.cli_blocked(CODEX));
        hub.prepare_cli_session(&mut room, CODEX);
        assert!(!room.sessions.contains_key(&CODEX));
        assert_eq!(room.session_accounts[&CODEX], id);
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        let view = hub.account_view(CODEX);
        assert_eq!(view["profiles"].as_array().unwrap().len(), 33);
        assert_eq!(view["active"], id);
        assert_eq!(view["profiles"][0]["hours"], 20);
        assert_eq!(view["profiles"][0]["week"], 10);
        assert_eq!(
            hub.cli_snapshot(CODEX).0.codex.account_home.unwrap(),
            dir.join("cli-accounts").join("codex").join(&id)
        );
        assert_eq!(view["limits"]["windows"][0]["used_percent"], 14.0);
        hub.choose_account(CODEX, MAIN, None)?;
        assert!(hub.cli_blocked(CODEX));
        assert!(hub.cli_snapshot(CODEX).0.codex.account_home.is_none());
        drop(hub);
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
