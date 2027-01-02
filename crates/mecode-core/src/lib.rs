//! Ядро Mecode: общий чат, в котором пользователь, Claude и Codex видят сообщения друг друга.

pub mod agents;
pub mod artifacts;
pub mod auto_model;
pub mod automations;
pub mod canvas;
pub mod canvas_layout;
pub mod chat_mode;
pub mod checkpoints;
pub mod code_mode;
pub mod computer;
pub mod config;
pub mod cycle;
pub mod github;
pub mod hub;
pub mod issue;
pub mod mcp;
pub mod model;
pub mod portable;
pub mod portable_scan;
pub mod preferences;
pub mod pace;
pub mod pair;
pub mod persistent;
pub mod plan;
pub mod process;
pub mod research;
pub mod router;
pub mod runs;
pub mod sandbox;
pub mod secrets;
pub mod shtab;
pub mod shtab_drive;
pub mod store;
pub mod tokens;
pub mod usage_chart;
pub mod ui_config;
pub mod words;

pub use config::Config;
pub use hub::Hub;
pub use model::{
    AgentId, AgentSettings, Attachment, Author, ContextUsage, Event, LimitWindow, Limits, Message,
    MessageKind, Permission, Room, SavedPrompt, Target,
};
