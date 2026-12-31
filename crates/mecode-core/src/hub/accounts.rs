//! Desktop subscription profiles. Credentials stay in the CLI's own home.
//! Lock order: rooms, turns, accounts, limits. Never hold a lock across CLI I/O.
use super::*;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::fs;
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
    #[serde(default)]
    days: std::collections::BTreeMap<String, DailyUsage>,
    // Background CLI operations hold a lease even outside a chat turn.
    #[serde(skip)]
    lease: Arc<()>,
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
            days: Default::default(),
            lease: Arc::default(),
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

#[derive(Clone, Default, Serialize, Deserialize)]
struct DailyUsage {
    turns: u64,
    tokens: u64,
    estimated: u64,
}

#[derive(Clone, Serialize, Deserialize)]
struct Book {
    active: String,
    auto: bool,
    profiles: Vec<Profile>,
    #[serde(default)]
    pins: HashMap<String, String>,
    #[serde(default)]
    ordered: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pending_removal: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    system_session: Option<String>,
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
            pins: HashMap::new(),
            ordered: false,
            pending_removal: Vec::new(),
            system_session: None,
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
    fn for_room(&self, room: &str) -> &str {
        self.pins.get(room).unwrap_or(&self.active)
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
                (p.id == MAIN || managed_id(&p.id))
                    && ids.insert(&p.id)
                    && p.hours <= 100
                    && p.week <= 100,
                "Неверные настройки аккаунта"
            );
        }
        for id in &self.pending_removal {
            ensure!(
                managed_id(id) && ids.insert(id),
                "Неверная запись об удалении аккаунта"
            );
        }
        for id in self.pins.values() {
            ensure!(self.get(id)?.ready, "Недоступный профиль чата");
        }
        Ok(())
    }
}

fn managed_id(id: &str) -> bool {
    Uuid::try_parse(id).is_ok_and(|v| v.simple().to_string() == id)
}

// Only the app-created directory for this provider and UUID is eligible.
// Reject junctions as well as symlinks, including in the parent directories.
fn managed_home(dir: &Path, agent: AgentId, id: &str) -> Result<Option<PathBuf>> {
    ensure!(
        managed_id(id),
        "Основной профиль использует системный вход CLI."
    );
    let mut path = dir.to_path_buf();
    for component in ["cli-accounts", &agent.name(), id] {
        path.push(component);
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => bail!("Не удалось проверить папку аккаунта."),
        };
        ensure!(
            meta.is_dir() && !meta.is_symlink(),
            "Небезопасный путь к папке аккаунта."
        );
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                meta.file_attributes() & 0x400 == 0,
                "Папка аккаунта перенаправлена."
            );
        }
    }
    Ok(Some(path))
}

fn purge_home(dir: &Path, agent: AgentId, id: &str) -> Result<()> {
    if let Some(home) = managed_home(dir, agent, id)? {
        fs::remove_dir_all(home)?;
    }
    Ok(())
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Accounts {
    codex: Book,
    claude: Book,
}

impl Accounts {
    pub(super) fn load(dir: &Path, limits: &mut AllLimits) -> Result<Self> {
        let path = dir.join("cli-accounts.json");
        let mut data: Self = if path.exists() {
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
        // A crash or a locked file may have interrupted cleanup after the book was saved.
        let mut cleaned = false;
        for agent in [AgentId::Codex, AgentId::Claude] {
            data.book_mut(agent).pending_removal.retain(|id| {
                let pending = purge_home(dir, agent, id).is_err();
                cleaned |= !pending;
                pending
            });
        }
        if cleaned && data.save(dir).is_err() {
            tracing::warn!("Не удалось сохранить результат очистки аккаунтов");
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
    pub(super) fn signing_in(&self, agent: AgentId) -> bool {
        let book = self.book(agent);
        book.login.as_deref() == Some(&book.active)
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
    pub(super) fn cli_snapshot(&self, agent: AgentId) -> (Config, u64, Arc<()>) {
        let data = self.accounts.lock().unwrap();
        let book = data.book(agent);
        (
            self.cli_config(agent, &book.active),
            book.revision,
            book.get(&book.active)
                .expect("validated active account")
                .lease
                .clone(),
        )
    }
    pub fn voice_codex_config(&self, room: &str) -> (String, std::path::PathBuf) {
        let cfg = self.room_config(room, &self.preferences(), AgentId::Codex).codex;
        (cfg.bin, cfg.account_home.unwrap_or_default())
    }

    pub(super) fn room_config(&self, room: &str, prefs: &Preferences, agent: AgentId) -> Config {
        if matches!(agent, AgentId::Codex | AgentId::Claude) {
            let data = self.accounts.lock().unwrap();
            self.cli_config(agent, data.book(agent).for_room(room))
        } else {
            self.effective_config_for(prefs, agent)
        }
    }

    // The rooms lock prevents profile changes until the turn finishes.
    pub(super) fn room_limits(&self, room: &str, agent: AgentId, value: Limits) {
        if matches!(agent, AgentId::Codex | AgentId::Claude) {
            let mut data = self.accounts.lock().unwrap();
            let book = data.book_mut(agent);
            let id = book.for_room(room).to_owned();
            if id != book.active {
                if let Ok(p) = book.get_mut(&id)
                    && p.cached
                        .as_ref()
                        .is_none_or(|old| old.updated_at <= value.updated_at)
                {
                    p.cached = Some(value);
                    if let Err(e) = data.save(&self.data_dir) {
                        tracing::warn!("Лимиты профиля не сохранены: {e}");
                    }
                }
                return;
            }
        }
        self.set_limits(agent, value);
    }

    pub(super) fn account_usage(&self, entry: &crate::tokens::TokenUsage) {
        if !matches!(entry.agent, AgentId::Codex | AgentId::Claude) {
            return;
        }
        let mut data = self.accounts.lock().unwrap();
        let book = data.book_mut(entry.agent);
        let id = book.for_room(&entry.room_id).to_owned();
        if let Ok(p) = book.get_mut(&id) {
            let date = entry
                .ts
                .with_timezone(&chrono::Local)
                .format("%Y-%m-%d")
                .to_string();
            let day = p.days.entry(date).or_default();
            day.turns = day.turns.saturating_add(1);
            let tokens = entry.total_input().saturating_add(entry.total_output());
            if entry.exact {
                day.tokens = day.tokens.saturating_add(tokens);
            } else {
                day.estimated = day.estimated.saturating_add(tokens);
            }
            while p.days.len() > 90 {
                p.days.pop_first();
            }
            if let Err(e) = data.save(&self.data_dir) {
                tracing::warn!("Расход профиля не сохранён: {e}");
            }
        }
    }

    pub(super) fn cli_blocked(&self, agent: AgentId, room: &str) -> bool {
        self.cli_block_reason(agent, room).is_some()
    }
    pub(super) fn cli_block_reason(&self, agent: AgentId, room: &str) -> Option<&'static str> {
        if !matches!(agent, AgentId::Claude | AgentId::Codex) {
            return None;
        }
        let data = self.accounts.lock().unwrap();
        let book = data.book(agent);
        let id = book.for_room(room);
        if book.login.as_deref() == Some(id) {
            return Some("Дождитесь завершения входа в основной аккаунт.");
        }
        let reached = if id == book.active {
            book.reached(slot(&mut self.limits.lock().unwrap(), agent).as_ref())
        } else {
            book.auto
                && book.get(id).is_ok_and(|p| {
                    p.include && p.margin(p.cached.as_ref()).is_some_and(|v| v <= 0.0)
                })
        };
        reached.then_some("Достигнут порог аккаунта. Выберите другой аккаунт в разделе «Аккаунты» или измените порог.")
    }
    /// Когда у аккаунта этого чата обновится исчерпанное окно. `None` — ждать нечего или срок неизвестен.
    pub(super) fn limit_reset(&self, agent: AgentId, room: &str) -> Option<chrono::DateTime<Utc>> {
        if !matches!(agent, AgentId::Claude | AgentId::Codex) { return None; }
        let data = self.accounts.lock().unwrap();
        let book = data.book(agent);
        let profile = book.get(book.for_room(room)).ok()?;
        let mut all = self.limits.lock().unwrap();
        let limits = if profile.id == book.active { slot(&mut all, agent).as_ref() } else { profile.cached.as_ref() }?;
        let reserve = |window: &str| if !(book.auto && profile.include) { 0 } else if window == "5h" { profile.hours } else { profile.week };
        let now = Utc::now().timestamp();
        limits.windows.iter().filter(|w| 100.0 - w.used_percent - f64::from(reserve(&w.id)) < 1.0)
            .filter_map(|w| w.resets_at).filter(|at| *at > now).max().and_then(|at| chrono::DateTime::from_timestamp(at, 0))
    }
    /// Сколько процентов осталось в самом заполненном окне аккаунта этого чата за вычетом запаса. `None` — лимиты неизвестны.
    pub(super) fn limit_margin(&self, agent: AgentId, room: &str) -> Option<f64> {
        if !matches!(agent, AgentId::Claude | AgentId::Codex) { return None; }
        let data = self.accounts.lock().unwrap();
        let book = data.book(agent);
        let profile = book.get(book.for_room(room)).ok()?;
        let mut all = self.limits.lock().unwrap();
        let limits = if profile.id == book.active { slot(&mut all, agent).as_ref() } else { profile.cached.as_ref() }?;
        let reserve = |window: &str| if !(book.auto && profile.include) { 0 } else if window == "5h" { profile.hours } else { profile.week };
        let now = Utc::now().timestamp();
        // Окно, которое уже обновилось, снова полное: старый расход в нём не считается.
        limits.windows.iter().filter(|w| w.resets_at.is_none_or(|at| at > now))
            .map(|w| 100.0 - w.used_percent - f64::from(reserve(&w.id))).min_by(f64::total_cmp)
            .or_else(|| (!limits.windows.is_empty()).then_some(100.0))
    }
    /// Чат может перейти на другой аккаунт сам.
    pub(super) fn spare_accounts(&self, agent: AgentId, room: &str) -> bool {
        if !matches!(agent, AgentId::Claude | AgentId::Codex) { return false; }
        let data = self.accounts.lock().unwrap();
        let book = data.book(agent);
        book.auto && !book.pins.contains_key(room) && book.profiles.iter().any(|p| p.ready && p.include && p.id != book.active
            && p.margin(p.cached.as_ref()).is_none_or(|left| left > 0.0))
    }
    pub(super) fn prepare_cli_session(&self, room: &mut Room, agent: AgentId) {
        if !matches!(agent, AgentId::Claude | AgentId::Codex) {
            return;
        }
        let data = self.accounts.lock().unwrap();
        let book = data.book(agent);
        let owner = book.for_room(&room.id);
        let id = if owner == MAIN {
            book.system_session.as_deref().unwrap_or(MAIN)
        } else {
            owner
        };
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
            room.session_accounts.insert(agent, id.to_owned());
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
                "days":p.days, "updated":quota.map(|q|q.updated_at), "hours":p.hours, "week":p.week, "margin":p.margin(quota),
                "windows":quota.map(|q|&q.windows), "plan":quota.and_then(|q|q.plan.as_deref())})
            })
            .collect();
        json!({"active":book.active, "login":book.login, "auto":book.auto, "profiles":profiles, "pins":book.pins, "ordered":book.ordered,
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
        ensure!(
            book.login.as_deref() != Some(MAIN),
            "Дождитесь завершения системного входа."
        );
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

    // Prevent new turns from starting between the ownership check and the update.
    fn edit_idle_profile<T>(
        &self,
        agent: AgentId,
        id: &str,
        revision: u64,
        edit: impl FnOnce(&mut Accounts) -> Result<T>,
    ) -> Result<T> {
        let rooms = self.rooms.lock().unwrap();
        let turns = self.turns.lock().unwrap();
        let mut data = self.accounts.lock().unwrap();
        let book = data.book(agent);
        let profile = book.get(id)?;
        ensure!(
            revision == book.revision,
            "Список аккаунтов изменился. Повторите действие."
        );
        ensure!(
            book.login.as_deref() != Some(id) && book.login.as_deref() != Some(MAIN),
            "Сначала завершите вход в аккаунт."
        );
        ensure!(
            Arc::strong_count(&profile.lease) == 1,
            "Идёт проверка аккаунта. Повторите через несколько секунд."
        );
        ensure!(
            !rooms.values().any(|st| book.for_room(&st.room.id) == id
                && (st.running.contains_key(&agent)
                    || st
                        .room
                        .persistent
                        .as_ref()
                        .is_some_and(|run| run.agent == agent && run.active())))
                && !turns
                    .waiting
                    .iter()
                    .any(|(room, a)| *a == agent && book.for_room(room) == id),
            "Дождитесь завершения задач этого аккаунта."
        );
        edit(&mut data)
    }

    fn detach_account(&self, agent: AgentId, id: &str, revision: u64) -> Result<bool> {
        ensure!(
            id != MAIN,
            "Основной профиль использует системный вход CLI."
        );
        self.edit_idle_profile(agent, id, revision, |data| {
            let home = managed_home(&self.data_dir, agent, id)?;
            let mut next = data.clone();
            let book = next.book_mut(agent);
            let switched = book.active == id;
            let mut all = self.limits.lock().unwrap();
            let mut restored = None;
            if switched {
                book.active = MAIN.into();
                restored = book.get_mut(MAIN)?.cached.take();
            }
            book.pins.retain(|_, owner| owner != id);
            book.profiles.retain(|p| p.id != id);
            book.pending_removal.push(id.to_owned());
            book.revision += 1;
            book.validate()?;
            // Never erase credentials if the metadata change cannot be committed.
            next.save(&self.data_dir)?;
            *data = next;
            if switched {
                *slot(&mut all, agent) = restored;
                all.owners.insert(agent, MAIN.into());
                self.save_limits(&all);
            }
            if let Some(path) = home {
                match agent {
                    AgentId::Codex => self.codex_servers.forget_home(Some(&path)),
                    _ => self.claude_live.forget_home(Some(&path)),
                }
            }
            Ok(switched)
        })
    }

    async fn remove_account(
        &self,
        agent: AgentId,
        id: &str,
        revision: u64,
    ) -> Result<(bool, bool)> {
        let switched = self.detach_account(agent, id, revision)?;
        let dir = self.data_dir.clone();
        let key = id.to_owned();
        let cleaned = matches!(
            tokio::task::spawn_blocking(move || purge_home(&dir, agent, &key)).await,
            Ok(Ok(()))
        );
        if cleaned {
            let mut data = self.accounts.lock().unwrap();
            data.book_mut(agent)
                .pending_removal
                .retain(|pending| pending != id);
            if data.save(&self.data_dir).is_err() {
                tracing::warn!("Не удалось сохранить результат очистки аккаунта");
            }
        }
        Ok((switched, !cleaned))
    }

    fn begin_system_login(&self, agent: AgentId, revision: u64) -> Result<()> {
        self.edit_idle_profile(agent, MAIN, revision, |data| {
            let mut next = data.clone();
            let book = next.book_mut(agent);
            ensure!(book.login.is_none(), "Дождитесь завершения входа.");
            book.login = Some(MAIN.to_owned());
            // A browser login can replace the credentials even if the app exits mid-flow.
            // Retire old CLI sessions before launching it. Never manipulate auth files.
            book.system_session = Some(format!("main-{}", Uuid::new_v4().simple()));
            book.get_mut(MAIN)?.cached = None;
            book.revision += 1;
            next.save(&self.data_dir)?;
            *data = next;
            if data.book(agent).active == MAIN {
                let mut all = self.limits.lock().unwrap();
                *slot(&mut all, agent) = None;
                self.save_limits(&all);
            }
            match agent {
                AgentId::Codex => self.codex_servers.forget_home(None),
                _ => self.claude_live.forget_home(None),
            }
            Ok(())
        })
    }

    async fn login_account(
        &self,
        agent: AgentId,
        id: &str,
        system: Option<u64>,
        link: Option<login_link::Receiver<'_>>,
    ) -> Result<()> {
        if let Some(revision) = system {
            ensure!(
                id == MAIN,
                "Недоступный системный профиль."
            );
            self.begin_system_login(agent, revision)?;
        } else {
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
            let workdir = if system.is_some() {
                self.data_dir.join("probe")
            } else {
                let home = cfg
                    .agent(agent)
                    .account_home
                    .as_deref()
                    .context("Нет папки профиля")?;
                home.to_owned()
            };
            fs::create_dir_all(&workdir)?;
            login_link::sign_in(
                agent,
                || {
                    let mut cmd = tokio::process::Command::new(&cfg.agent(agent).bin);
                    if system.is_none() {
                        agents::apply_account(&mut cmd, agent, Some(&workdir));
                    }
                    cmd.current_dir(&workdir);
                    cmd
                },
                link,
            )
            .await?;
            if system.is_none() {
                self.change_book(agent, |book| {
                    book.get_mut(id)?.ready = true;
                    Ok(())
                })?;
            }
            Ok(())
        }
        .await;
        let mut data = self.accounts.lock().unwrap();
        let book = data.book_mut(agent);
        book.login = None;
        if system.is_some() {
            book.revision += 1;
        }
        result
    }

    async fn probe_account(&self, agent: AgentId, id: &str) -> Result<Limits> {
        let _profile = {
            let data = self.accounts.lock().unwrap();
            let book = data.book(agent);
            ensure!(
                book.login.as_deref() != Some(id),
                "Дождитесь завершения входа."
            );
            book.get(id)?.lease.clone()
        };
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
    pub(super) async fn auto_account(&self, agent: AgentId) -> Result<bool> {
        let (revision, ordered, mut candidates) = {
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
            (book.revision, book.ordered, candidates)
        };
        if !ordered {
            candidates.sort_by(|a, b| {
                b.margin(b.cached.as_ref())
                    .partial_cmp(&a.margin(a.cached.as_ref()))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }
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
        self.cli_accounts_with_login(agent, op, None).await
    }
    pub async fn cli_accounts_with_login(
        &self,
        agent: AgentId,
        op: Value,
        link: Option<login_link::Receiver<'_>>,
    ) -> Result<Value> {
        ensure!(
            matches!(agent, AgentId::Codex | AgentId::Claude),
            "Неверный провайдер"
        );
        let id = op["id"].as_str().unwrap_or_default();
        let mut created = None;
        let mut changed = false;
        let mut cleanup_pending = false;
        match op["action"].as_str().unwrap_or_default() {
            "list" => {}
            "remove" => {
                ensure!(op["confirm"] == true, "Подтвердите удаление аккаунта.");
                let revision = op["revision"]
                    .as_u64()
                    .context("Обновите список аккаунтов.")?;
                (changed, cleanup_pending) = self.remove_account(agent, id, revision).await?;
            }
            "models" => {
                let room = op["room"].as_str().context("Выберите чат")?;
                let (cfg, revision, owner, _profile) = {
                    let data = self.accounts.lock().unwrap();
                    let book = data.book(agent);
                    let owner = book.for_room(room);
                    ensure!(
                        book.get(owner)?.ready && book.login.as_deref() != Some(owner),
                        "Сначала завершите вход."
                    );
                    (
                        self.cli_config(agent, owner),
                        book.revision,
                        owner.to_string(),
                        book.get(owner)?.lease.clone(),
                    )
                };
                let items = Adapter::from(agent)
                    .models(&cfg)
                    .await
                    .map_err(|_| anyhow::anyhow!("Не удалось получить модели профиля"))?;
                ensure!(
                    self.accounts.lock().unwrap().revision(agent) == revision,
                    "Выбор аккаунта изменился"
                );
                return Ok(json!({"owner":owner,"models":items}));
            }
            "pin" => {
                let room = op["room"].as_str().context("Выберите чат")?;
                let rooms = self.rooms.lock().unwrap();
                let st = rooms.get(room).context("Чат не найден")?;
                let turns = self.turns.lock().unwrap();
                ensure!(
                    !st.running.contains_key(&agent)
                        && !st
                            .room
                            .persistent
                            .as_ref()
                            .is_some_and(|r| r.active() && r.agent == agent)
                        && !turns.waiting.iter().any(|(r, a)| r == room && *a == agent),
                    "Дождитесь завершения задачи в чате."
                );
                self.change_book(agent, |book| {
                    if id.is_empty() {
                        book.pins.remove(room);
                    } else {
                        ensure!(
                            book.get(id)?.ready && book.login.as_deref() != Some(id),
                            "Завершите вход."
                        );
                        book.pins.insert(room.to_owned(), id.to_owned());
                    }
                    Ok(())
                })?;
            }
            "order" => self.change_book(agent, |book| {
                let dest = op["position"].as_u64().context("Укажите позицию")? as usize;
                ensure!(dest < book.profiles.len(), "Неверная позиция");
                let old = book
                    .profiles
                    .iter()
                    .position(|p| p.id == id)
                    .context("Профиль не найден")?;
                let p = book.profiles.remove(old);
                book.profiles.insert(dest, p);
                book.ordered = true;
                Ok(())
            })?,
            "sort" => self.change_book(agent, |book| {
                book.ordered = op["ordered"].as_bool().context("Укажите порядок")?;
                Ok(())
            })?,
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
            "login" => self.login_account(agent, id, None, link).await?,
            "system-login" => {
                ensure!(op["confirm"] == true, "Подтвердите смену системного входа.");
                let rev = op["revision"]
                    .as_u64()
                    .context("Обновите список аккаунтов.")?;
                self.login_account(agent, id, Some(rev), link).await?;
            }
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
        view["cleanupPending"] = json!(cleanup_pending);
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

    /// Аккаунт не дал чату ответить: дальше по проводу с ожиданием прежний ответ не уходит.
    #[tokio::test]
    async fn blocked_account_stops_the_chat_that_waits_on_a_wire() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-blocked-{}", Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let [first, second] = ["Кольца", "Камера"].map(|title| hub.create_room(title, &dir.to_string_lossy()).unwrap().id);
        hub.save_board("main", serde_json::from_value(json!({
            "revision": 0,
            "nodes": [
                {"id": "a", "kind": "chat", "x": 0, "y": 0, "w": 420, "h": 560, "room": first},
                {"id": "b", "kind": "chat", "x": 500, "y": 0, "w": 420, "h": 560, "room": second}
            ],
            "wires": [{"from": "a", "to": "b", "wait": true}]
        }))?)?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let mut turns = hub.turns.lock().unwrap();
            for (id, agent) in [(&first, CODEX), (&second, AgentId::Claude)] {
                let st = rooms.get_mut(id).unwrap();
                hub.push(st, Author::User, MessageKind::Chat, "Проверь".into());
                st.room.queued.push(agent);
                hub.queue_turn(&mut turns, id, agent);
            }
            hub.accounts.lock().unwrap().codex.login = Some(MAIN.to_owned());
            hub.dispatch_turns(&mut rooms, &mut turns);
            assert!(turns.waiting.is_empty() && rooms[&second].running.is_empty(), "второй чат не начал со старым ответом");
        }
        assert!(hub.messages(&second)?.iter().any(|m| m.text.contains("ход не начался")));
        drop(hub);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn codex_removal_guards_and_recovery() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-remove-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir)?;
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("Keep", &dir.to_string_lossy())?;
        let id = hub
            .cli_accounts(CODEX, json!({"action":"add","name":"Unused"}))
            .await?["created"]
            .as_str()
            .unwrap()
            .to_owned();
        let home = dir.join("cli-accounts").join("codex").join(&id);
        fs::create_dir_all(&home)?;
        fs::write(home.join("fixture"), "keep until confirmed")?;
        let revision = hub.account_view(CODEX)["revision"].as_u64().unwrap();
        for bad in [MAIN, "../outside", "", "missing"] {
            assert!(hub.detach_account(CODEX, bad, revision).is_err());
        }
        assert!(hub.detach_account(CODEX, &id, revision - 1).is_err());
        hub.accounts.lock().unwrap().codex.login = Some(id.clone());
        assert!(hub.detach_account(CODEX, &id, revision).is_err());
        hub.accounts.lock().unwrap().codex.login = None;
        let lease = hub.accounts.lock().unwrap().codex.get(&id)?.lease.clone();
        assert!(hub.detach_account(CODEX, &id, revision).is_err());
        drop(lease);
        fs::create_dir(dir.join("cli-accounts.json.tmp"))?;
        assert!(hub.detach_account(CODEX, &id, revision).is_err());
        fs::remove_dir(dir.join("cli-accounts.json.tmp"))?;
        assert!(home.join("fixture").exists());
        assert_eq!(
            hub.account_view(CODEX)["profiles"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        // Interrupt after persisting the deletion but before cleaning the CLI home.
        assert!(!hub.detach_account(CODEX, &id, revision)?);
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        assert!(!home.exists());
        assert!(
            hub.accounts
                .lock()
                .unwrap()
                .codex
                .pending_removal
                .is_empty()
        );
        assert!(hub.room(&room.id).is_ok());
        assert_eq!(
            hub.account_view(CODEX)["profiles"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        drop(hub);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn codex_system_login_and_profile_deletion_are_isolated() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-system-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir)?;
        let hub = Hub::new(Config::default(), &dir)?;
        let mut room = hub.create_room("Keep", &dir.to_string_lossy())?;
        let login = json!({"action":"system-login","id":MAIN,"revision":0});
        assert!(hub.cli_accounts(CODEX, login).await.is_err());
        assert!(
            hub.cli_accounts(CODEX, json!({"action":"login","id":MAIN}))
                .await
                .is_err()
        );
        room.sessions.insert(CODEX, "old".into());
        hub.set_limits(CODEX, limits(46.0, 51.0));
        hub.turns
            .lock()
            .unwrap()
            .waiting
            .push_back((room.id.clone(), CODEX));
        assert!(hub.begin_system_login(CODEX, 0).is_err());
        hub.turns.lock().unwrap().waiting.clear();
        hub.begin_system_login(CODEX, 0)?;
        assert!(hub.cli_blocked(CODEX, &room.id));
        assert!(hub.account_view(CODEX)["limits"].is_null());
        hub.accounts.lock().unwrap().codex.login = None;
        hub.prepare_cli_session(&mut room, CODEX);
        assert!(room.sessions.is_empty());
        let session = room.session_accounts[&CODEX].clone();
        assert_ne!(session, MAIN);
        let id = hub
            .cli_accounts(CODEX, json!({"action":"add","name":"Work"}))
            .await?["created"]
            .as_str()
            .unwrap()
            .to_owned();
        hub.change_book(CODEX, |book| {
            book.get_mut(&id)?.ready = true;
            book.pins.insert(room.id.clone(), id.clone());
            Ok(())
        })?;
        hub.set_limits(CODEX, limits(81.0, 93.0));
        hub.choose_account(CODEX, &id, None)?;
        hub.set_limits(CODEX, limits(1.0, 1.0));
        let rev = hub.account_view(CODEX)["revision"].as_u64().unwrap();
        hub.turns
            .lock()
            .unwrap()
            .waiting
            .push_back((room.id.clone(), CODEX));
        assert!(hub.detach_account(CODEX, &id, rev).is_err());
        hub.turns.lock().unwrap().waiting.clear();
        let other = dir.join("cli-accounts").join("claude").join(&id);
        fs::create_dir_all(&other)?;
        assert!(
            hub.cli_accounts(CODEX, json!({"action":"remove","id":id,"revision":rev}))
                .await
                .is_err()
        );
        let removed = hub
            .cli_accounts(
                CODEX,
                json!({"action":"remove","id":id,"revision":rev,"confirm":true}),
            )
            .await?;
        assert_eq!(removed["active"], MAIN);
        assert_eq!(removed["limits"]["windows"][0]["used_percent"], 19.0);
        assert!(removed["pins"].as_object().unwrap().is_empty());
        assert!(other.is_dir());
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        assert_eq!(
            hub.account_view(CODEX)["limits"]["windows"][0]["used_percent"],
            19.0
        );
        room.sessions.insert(CODEX, "new".into());
        hub.prepare_cli_session(&mut room, CODEX);
        assert_eq!(room.sessions[&CODEX], "new");
        assert_eq!(room.session_accounts[&CODEX], session);
        drop(hub);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn codex_pin_order_and_separate_limits_survive_restart() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-pin-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir)?;
        let hub = Hub::new(Config::default(), dir.as_path())?;
        let room = hub.create_room("Pinned", &dir.as_path().to_string_lossy())?;
        let second = hub
            .cli_accounts(CODEX, json!({"action":"add","name":"Beta"}))
            .await?["created"]
            .as_str()
            .unwrap()
            .to_string();
        hub.change_book(CODEX, |b| {
            b.get_mut(&second)?.ready = true;
            b.auto = true;
            Ok(())
        })?;
        hub.cli_accounts(CODEX, json!({"action":"order","id":second,"position":0}))
            .await?;
        assert!(
            hub.cli_accounts(CODEX, json!({"action":"pin","room":room.id,"id":"missing"}))
                .await
                .is_err()
        );
        hub.cli_accounts(CODEX, json!({"action":"pin","room":room.id,"id":second}))
            .await?;
        hub.set_limits(CODEX, limits(84.0, 98.0));
        hub.room_limits(&room.id, CODEX, limits(0.0, 33.0));
        assert!(hub.cli_blocked(CODEX, &room.id));
        assert!(!hub.cli_blocked(CODEX, "other"));
        drop(hub);
        let hub = Hub::new(Config::default(), dir.as_path())?;
        let view = hub.account_view(CODEX);
        assert_eq!(view["profiles"][0]["id"], second);
        assert_eq!(view["pins"][&room.id], second);
        assert_eq!(view["active"], MAIN);
        assert!(
            hub.room_config(&room.id, &hub.preferences(), CODEX)
                .codex
                .account_home
                .unwrap()
                .ends_with(&second)
        );
        hub.cli_accounts(CODEX, json!({"action":"pin","room":room.id,"id":""}))
            .await?;
        assert!(!hub.cli_blocked(CODEX, &room.id));
        drop(hub);
        fs::remove_dir_all(dir)?;
        Ok(())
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
        assert!(hub.cli_blocked(CODEX, &room.id));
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
        assert!(!hub.cli_blocked(CODEX, &room.id));
        hub.prepare_cli_session(&mut room, CODEX);
        assert!(!room.sessions.contains_key(&CODEX));
        assert_eq!(room.session_accounts[&CODEX], id);
        // Фоновая задача ядра могла как раз держать его: папка освобождается, когда она закончит.
        let closing = Arc::downgrade(&hub);
        drop(hub);
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while closing.strong_count() > 0 { tokio::time::sleep(std::time::Duration::from_millis(5)).await; }
        }).await?;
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
        assert!(hub.cli_blocked(CODEX, &room.id));
        assert!(hub.cli_snapshot(CODEX).0.codex.account_home.is_none());
        drop(hub);
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
