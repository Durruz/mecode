//! Сквозная проверка переносимого конфига: экспорт из одного профиля данных,
//! импорт в чистый профиль, перезапуск и отсутствие секретов в файле.

use std::collections::BTreeMap;
use std::path::PathBuf;

use mecode_core::portable::{ApplyOptions, Bundle, PanelWidths, PortableUi, Source, UiPreferences};
use mecode_core::{Config, Hub};

fn temp_dir(label: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "mecode-portable-{label}-{}-{stamp}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cleanup(dir: &PathBuf) {
    let _ = std::fs::remove_file(dir.join("mecode.lock"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn export_to_clean_profile_import_and_restart() {
    let source_dir = temp_dir("source");
    let target_dir = temp_dir("target");

    // Исходный профиль: настройки, проект, секретная переменная среды.
    let source = {
        let config = Config::load_or_create(&source_dir).unwrap();
        let hub = Hub::new(config, &source_dir).unwrap();
        let mut prefs = hub.preferences();
        prefs.custom_instructions = "Отвечай по-русски".into();
        prefs.max_agent_hops = 5;
        prefs.project_context.insert(
            "C:\\work\\app".into(),
            mecode_core::model::ProjectContext {
                instructions: "Проект".into(),
                folders: vec!["C:\\work\\app\\src".into()],
                ..Default::default()
            },
        );
        hub.set_preferences(prefs).unwrap();
        hub.set_env_var(None, "DEPLOY_TOKEN", Some("never-export-me".into()))
            .unwrap();
        hub
    };

    let ui = PortableUi {
        preferences: UiPreferences::default(),
        panel_widths: PanelWidths {
            sidebar: Some(260),
            inspector: Some(360),
        },
    };
    let bundle = Bundle::build(
        "0.1.8-test",
        Source {
            os: "windows".into(),
            host: "test".into(),
            data_dir: source_dir.display().to_string(),
        },
        &source.preferences(),
        Some(ui),
    );
    let mut bundle = bundle;
    let mut ui_config = mecode_core::ui_config::UiConfig::default();
    ui_config.appearance.font_scale = 1.2;
    bundle.ui_config = Some(ui_config);
    let bytes = serde_json::to_vec_pretty(&bundle).unwrap();
    let file = source_dir.join("mecode-config.json");
    std::fs::write(&file, &bytes).unwrap();
    drop(source);

    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("ui_config"), "оформление включено в файл");
    assert!(
        !text.contains("never-export-me"),
        "значение переменной среды не попадает в экспорт"
    );
    assert!(!text.contains("api_key"), "в экспорте нет поля API-ключа");
    assert!(
        text.contains("DEPLOY_TOKEN"),
        "имя переменной остаётся в списке пропущенного"
    );

    // Чистый профиль: импорт с переназначением пути и команды.
    let target = {
        let config = Config::load_or_create(&target_dir).unwrap();
        let hub = Hub::new(config, &target_dir).unwrap();
        assert!(hub.preferences().custom_instructions.is_empty());
        let parsed = Bundle::parse(&bytes).unwrap();
        let imported_ui = parsed.ui_config.clone().expect("ui_config");
        assert_eq!(imported_ui.appearance.font_scale, 1.2);
        std::fs::write(
            target_dir.join("ui-config.json"),
            serde_json::to_vec_pretty(&imported_ui).unwrap(),
        )
        .unwrap();
        let options = ApplyOptions {
            path_map: BTreeMap::from([("C:\\work".into(), "D:\\projects".into())]),
            command_map: BTreeMap::new(),
            replace_profiles: false,
        };
        let next = parsed
            .settings
            .unwrap()
            .apply_to(&hub.preferences(), &options)
            .unwrap();
        hub.set_preferences(next).unwrap();
        hub
    };

    // Перезапуск: настройки должны читаться с диска и не содержать секрета.
    drop(target);
    let restarted = {
        let config = Config::load_or_create(&target_dir).unwrap();
        Hub::new(config, &target_dir).unwrap()
    };
    let prefs = restarted.preferences();
    assert_eq!(prefs.custom_instructions, "Отвечай по-русски");
    assert_eq!(prefs.max_agent_hops, 5);
    assert!(prefs.project_context.contains_key("D:/projects/app"));
    assert!(
        prefs.environment.global.is_empty(),
        "значения среды не импортируются"
    );
    let stored = std::fs::read_to_string(target_dir.join("preferences.json")).unwrap();
    assert!(!stored.contains("never-export-me"));
    let ui_text = std::fs::read_to_string(target_dir.join("ui-config.json")).unwrap();
    let ui = mecode_core::ui_config::UiConfig::parse(ui_text.as_bytes()).unwrap();
    assert_eq!(ui.appearance.font_scale, 1.2);

    drop(restarted);
    cleanup(&source_dir);
    cleanup(&target_dir);
}

#[test]
fn rollback_restores_previous_settings_after_import() {
    let dir = temp_dir("rollback");
    let hub = {
        let config = Config::load_or_create(&dir).unwrap();
        Hub::new(config, &dir).unwrap()
    };
    let mut previous = hub.preferences();
    previous.custom_instructions = "Было".into();
    hub.set_preferences(previous.clone()).unwrap();
    let backup = Bundle::build("0.1.8-test", Source::default(), &previous, None);

    let mut imported = hub.preferences();
    imported.custom_instructions = "Стало".into();
    hub.set_preferences(imported).unwrap();
    assert_eq!(hub.preferences().custom_instructions, "Стало");

    let restored = backup
        .settings
        .unwrap()
        .apply_to(&hub.preferences(), &ApplyOptions::default())
        .unwrap();
    hub.set_preferences(restored).unwrap();
    assert_eq!(hub.preferences().custom_instructions, "Было");

    drop(hub);
    cleanup(&dir);
}

#[test]
fn old_file_without_ui_config_still_parses() {
    let dir = temp_dir("compat");
    let config = Config::load_or_create(&dir).unwrap();
    let hub = Hub::new(config, &dir).unwrap();
    let bundle = Bundle::build("0.1.8-test", Source::default(), &hub.preferences(), None);
    let mut value = serde_json::to_value(bundle).unwrap();
    value.as_object_mut().unwrap().remove("ui_config");
    let parsed = Bundle::parse(serde_json::to_vec(&value).unwrap().as_slice()).unwrap();
    assert!(parsed.ui_config.is_none());
    drop(hub);
    cleanup(&dir);
}
