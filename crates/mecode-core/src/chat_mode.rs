//! Режим чата: кто что делает и сколько можно потратить. Выбирает человек, хранит сам чат.
//! Запускают режимы `hub/pair.rs`, `hub/persistent.rs` и `desktop/src/workflows/team.rs`.

use serde::{Deserialize, Serialize};

use crate::model::{AgentId, Permission};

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
        /// Состав подбирает руководитель, работа идёт кругами до цели. Тогда `workers` — кого он может позвать.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        crew: Option<CrewChoice>,
        /// Что можно руководителю и проверяющему. Пусто — только читать.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        access: Option<TeamAccess>,
        /// Кто берёт часть исполнителя после двух сбоев подряд.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spare: Option<AgentId>,
        /// Исполнители работают по одному: у них общий предел запросов в минуту.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        in_turn: bool,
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

/// Доступ тех, кто смотрит чужую работу. Их правки в проект не попадают при любом выборе: он про команды и тесты.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamAccess {
    #[serde(default = "read_only")]
    pub lead: Permission,
    #[serde(default = "read_only")]
    pub reviewer: Permission,
}

fn read_only() -> Permission { Permission::Read }

/// Команда до цели: сколько кругов и чем проверяется цель.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CrewChoice {
    pub rounds: u8,
    /// Команда, которую Mecode запускает сам после каждого круга.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub check: String,
    /// Условие словами: по нему судит проверяющий.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub done_when: String,
}

/// Команда, которую человек запустил из чата. Пока она не отдала итог, чат занят и для соседей на доске.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamHold {
    pub run: String,
    /// Работа сделана, человек ещё не перенёс правки в проект.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ready: bool,
    /// Команда стоит: нужно согласие с планом, ответ на вопрос или новый предел.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asks: bool,
}

/// Итог команды. Она работала в своих чатах, поэтому ответа агента в этом чате нет.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    /// Последнее сообщение чата к этому времени: более поздний ответ агента важнее.
    pub seq: u64,
    pub text: String,
}
