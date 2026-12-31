//! Отдельный графический конфиг Mecode: темы, шрифты, размеры, анимации,
//! расположение панелей и пользовательские кнопки.
//!
//! Файл `ui-config.json` лежит в папке данных, его можно править из интерфейса,
//! вручную или агентом. Схема версионирована и проверяется целиком: неизвестные
//! поля считаются ошибкой, чтобы опечатка в имени ключа не применялась молча.

use std::collections::BTreeSet;

use anyhow::{ensure, Context};
use serde::{Deserialize, Serialize};

pub const FORMAT: &str = "mecode.ui";
pub const VERSION: u32 = 1;
/// Больше 256 КиБ графический конфиг быть не должен: это настройки, а не данные.
pub const MAX_BYTES: usize = 256 * 1024;
pub const MAX_BUTTONS: usize = 24;
const MAX_PROMPT_BYTES: usize = 16 * 1024;

fn default_format() -> String {
    FORMAT.to_owned()
}

fn default_version() -> u32 {
    VERSION
}

/// Корневой документ `ui-config.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiConfig {
    #[serde(default = "default_format")]
    pub format: String,
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub appearance: Appearance,
    #[serde(default)]
    pub panels: Panels,
    #[serde(default)]
    pub buttons: Vec<CustomButton>,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            format: FORMAT.to_owned(),
            version: VERSION,
            appearance: Appearance::default(),
            panels: Panels::default(),
            buttons: Vec::new(),
        }
    }
}

impl UiConfig {
    /// Разбирает файл: BOM, размер, версия и полная валидация.
    pub fn parse(bytes: &[u8]) -> anyhow::Result<Self> {
        ensure!(bytes.len() <= MAX_BYTES, "графический конфиг больше 256 КиБ");
        let body = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
        let config: Self = serde_json::from_slice(body).context("некорректный JSON графического конфига")?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        ensure!(self.format == FORMAT, "неизвестный формат графического конфига");
        ensure!(self.version == VERSION, "неподдерживаемая версия графического конфига");
        self.appearance.validate()?;
        self.panels.validate()?;
        ensure!(self.buttons.len() <= MAX_BUTTONS, "слишком много пользовательских кнопок");
        let mut ids = BTreeSet::new();
        for button in &self.buttons {
            button.validate()?;
            ensure!(ids.insert(button.id.as_str()), "идентификаторы кнопок должны быть уникальны");
        }
        Ok(())
    }
}

/// Внешний вид интерфейса. Пустая строка у темы, палитры и режима означает
/// «не переопределять»: остаются значения из обычных настроек.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Appearance {
    pub theme: String,
    pub palette: String,
    pub color_mode: String,
    pub font_family: String,
    pub font_scale: f64,
    pub text_size: String,
    pub line_height: f64,
    pub corner_radius: u8,
    pub animations: bool,
    pub reduce_motion: bool,
    pub accent: String,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: String::new(),
            palette: String::new(),
            color_mode: String::new(),
            font_family: "system".to_owned(),
            font_scale: 1.0,
            text_size: "normal".to_owned(),
            line_height: 1.45,
            corner_radius: 8,
            animations: true,
            reduce_motion: false,
            accent: String::new(),
        }
    }
}

impl Appearance {
    fn validate(&self) -> anyhow::Result<()> {
        ensure!(
            self.theme.is_empty() || matches!(self.theme.as_str(), "graphite" | "slate" | "warm"),
            "неизвестная тема: выберите graphite, slate или warm"
        );
        ensure!(
            self.palette.is_empty() || matches!(self.palette.as_str(), "default" | "nord" | "dracula" | "solarized" | "gruvbox" | "catppuccin"),
            "неизвестная палитра"
        );
        ensure!(
            self.color_mode.is_empty() || matches!(self.color_mode.as_str(), "system" | "light" | "dark"),
            "неизвестный режим цвета"
        );
        ensure!(
            matches!(self.font_family.as_str(), "system" | "sans" | "serif" | "mono"),
            "шрифт должен быть system, sans, serif или mono"
        );
        ensure!((0.75..=1.5).contains(&self.font_scale), "масштаб шрифта должен быть от 0,75 до 1,5");
        ensure!(
            matches!(self.text_size.as_str(), "normal" | "large"),
            "размер текста должен быть normal или large"
        );
        ensure!((1.1..=2.0).contains(&self.line_height), "межстрочный интервал должен быть от 1,1 до 2,0");
        ensure!(self.corner_radius <= 24, "радиус скругления — не больше 24 px");
        ensure!(
            self.accent.is_empty() || valid_hex_color(&self.accent),
            "цвет акцента должен быть в формате #RRGGBB"
        );
        Ok(())
    }
}

fn valid_hex_color(value: &str) -> bool {
    value.len() == 7 && value.starts_with('#') && value[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Расположение и видимость панелей.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Panels {
    pub sidebar: bool,
    pub inspector: bool,
    pub sidebar_width: Option<u16>,
    pub inspector_width: Option<u16>,
    /// Панель, открытая в правом инспекторе при запуске.
    pub start_panel: String,
}

impl Default for Panels {
    fn default() -> Self {
        Self {
            sidebar: true,
            inspector: true,
            sidebar_width: None,
            inspector_width: None,
            start_panel: "events".to_owned(),
        }
    }
}

impl Panels {
    fn validate(&self) -> anyhow::Result<()> {
        if let Some(width) = self.sidebar_width {
            ensure!((180..=480).contains(&width), "ширина списка чатов — от 180 до 480 px");
        }
        if let Some(width) = self.inspector_width {
            ensure!((260..=900).contains(&width), "ширина панели контекста — от 260 до 900 px");
        }
        ensure!(
            matches!(self.start_panel.as_str(), "events" | "workspace" | "changes" | "files" | "terminal" | "plugins"),
            "неизвестная стартовая панель"
        );
        Ok(())
    }
}

/// Пользовательская кнопка. Действие либо вставляет текст в поле ввода,
/// либо запускает объявленную программу без оболочки (всегда с подтверждением).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomButton {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    pub action: Action,
    /// Подтверждение для команд включается всегда, даже если здесь `false`.
    #[serde(default)]
    pub confirm: bool,
}

impl CustomButton {
    fn validate(&self) -> anyhow::Result<()> {
        validate_id(&self.id)?;
        validate_label(&self.label, 60, true)?;
        validate_label(&self.description, 200, false)?;
        self.action.validate()
    }
}

/// Действие кнопки или команды плагина.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// Вставить текст в поле ввода текущего чата.
    Prompt { text: String },
    /// Запустить программу в папке чата. Оболочка не используется.
    Command {
        program: String,
        #[serde(default)]
        args: Vec<String>,
        /// Относительная подпапка папки чата; `..` и абсолютные пути запрещены.
        #[serde(default)]
        cwd: Option<String>,
    },
}

impl Action {
    pub fn validate(&self) -> anyhow::Result<()> {
        match self {
            Self::Prompt { text } => {
                ensure!(!text.trim().is_empty(), "текст действия кнопки пуст");
                ensure!(text.len() <= MAX_PROMPT_BYTES, "текст действия кнопки больше 16 КиБ");
                ensure!(
                    !text.chars().any(|character| character.is_control() && !matches!(character, '\n' | '\t')),
                    "текст действия кнопки содержит управляющие символы"
                );
            }
            Self::Command { program, args, cwd } => {
                ensure!(!program.trim().is_empty() && program.len() <= 500, "укажите программу действия кнопки");
                ensure!(!program.chars().any(char::is_control), "недопустимая программа действия кнопки");
                ensure!(args.len() <= 16, "слишком много аргументов действия кнопки");
                ensure!(args.iter().all(|arg| arg.len() <= 500 && !arg.chars().any(char::is_control)), "недопустимый аргумент действия кнопки");
                if let Some(cwd) = cwd {
                    ensure!(!cwd.trim().is_empty() && cwd.len() <= 500, "недопустимая рабочая папка действия кнопки");
                    ensure!(
                        !cwd.chars().any(char::is_control)
                            && !std::path::Path::new(cwd).is_absolute()
                            && !cwd.split(['/', '\\']).any(|part| part == ".."),
                        "рабочая папка действия кнопки должна быть относительной и без .."
                    );
                }
            }
        }
        Ok(())
    }
}

fn validate_id(id: &str) -> anyhow::Result<()> {
    ensure!(
        !id.is_empty()
            && id.len() <= 40
            && id.starts_with(|character: char| character.is_ascii_lowercase() || character.is_ascii_digit())
            && id.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')),
        "идентификатор кнопки: строчные латинские буквы, цифры, - и _"
    );
    Ok(())
}

fn validate_label(value: &str, limit: usize, required: bool) -> anyhow::Result<()> {
    ensure!(!required || !value.trim().is_empty(), "пустое название");
    ensure!(value.chars().count() <= limit, "название длиннее {limit} символов");
    ensure!(!value.chars().any(char::is_control), "название содержит управляющие символы");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid_and_round_trips() {
        let config = UiConfig::default();
        config.validate().unwrap();
        let json = serde_json::to_vec_pretty(&config).unwrap();
        let restored = UiConfig::parse(&json).unwrap();
        assert_eq!(restored, config);
    }

    #[test]
    fn strict_schema_rejects_typos_and_bad_values() {
        let mut value = serde_json::to_value(UiConfig::default()).unwrap();
        value["appearance"]["font_sclae"] = serde_json::json!(1.2);
        assert!(serde_json::from_value::<UiConfig>(value).is_err());

        let mut config = UiConfig::default();
        config.appearance.font_scale = 2.5;
        assert!(config.validate().unwrap_err().to_string().contains("масштаб"));

        config.appearance.font_scale = 1.1;
        config.appearance.accent = "red".into();
        assert!(config.validate().is_err());
    }

    #[test]
    fn command_buttons_are_validated_and_never_use_parent_paths() {
        let mut config = UiConfig::default();
        config.buttons.push(CustomButton {
            id: "run-tests".into(),
            label: "Тесты".into(),
            description: String::new(),
            action: Action::Command { program: "cargo".into(), args: vec!["test".into()], cwd: None },
            confirm: false,
        });
        assert!(config.validate().is_ok());

        config.buttons[0].action = Action::Command { program: "cmd".into(), args: vec![], cwd: Some("../outside".into()) };
        assert!(config.validate().is_err());

        config.buttons[0].action = Action::Command { program: "cmd".into(), args: vec![], cwd: Some(if cfg!(windows) { "C:/Windows" } else { "/etc" }.into()) };
        assert!(config.validate().is_err());
    }

    #[test]
    fn duplicate_button_ids_are_rejected() {
        let mut config = UiConfig::default();
        let button = CustomButton {
            id: "review".into(),
            label: "Ревью".into(),
            description: String::new(),
            action: Action::Prompt { text: "Проверь код".into() },
            confirm: false,
        };
        config.buttons = vec![button.clone(), button];
        assert!(config.validate().unwrap_err().to_string().contains("уникальны"));
    }

    #[test]
    fn bom_and_version_are_checked() {
        let mut bytes = vec![0xef, 0xbb, 0xbf];
        bytes.extend(serde_json::to_vec(&UiConfig::default()).unwrap());
        assert!(UiConfig::parse(&bytes).is_ok());

        let mut value = serde_json::to_value(UiConfig::default()).unwrap();
        value["version"] = serde_json::json!(2);
        let bytes = serde_json::to_vec(&value).unwrap();
        assert!(UiConfig::parse(&bytes).unwrap_err().to_string().contains("версия"));
    }
}
