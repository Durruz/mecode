//! Режим чата: кто что делает и сколько можно потратить. Выбирает человек, хранит сам чат.
//! Запускают режимы `hub/pair.rs`, `hub/persistent.rs` и `desktop/src/workflows/team.rs`.

use serde::{Deserialize, Serialize};

use crate::model::AgentId;

/// Поля совпадают с выбором в окне (`modes.js`): сюда он приходит как есть.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatMode {
    /// «С проверкой».
    Pair { doer: AgentId, reviewer: AgentId, max_rounds: u8 },
    /// «Команда».
    Team {
        lead: AgentId,
        workers: Vec<AgentId>,
        reviewer: AgentId,
        turns: usize,
        #[serde(default)]
        tokens: u64,
    },
    /// «Автопилот».
    Autopilot {
        agent: AgentId,
        minutes: u32,
        steps: u32,
        #[serde(default)]
        tokens: u64,
        /// Следующие цели.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        queue: Vec<String>,
    },
}

/// Команда, которую человек запустил из чата. Пока она не отдала итог, чат занят и для соседей на доске.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamHold {
    pub run: String,
    /// Работа сделана, человек ещё не перенёс правки в проект.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ready: bool,
}

/// Итог команды. Она работала в своих чатах, поэтому ответа агента в этом чате нет.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    /// Последнее сообщение чата к этому времени: более поздний ответ агента важнее.
    pub seq: u64,
    pub text: String,
}
