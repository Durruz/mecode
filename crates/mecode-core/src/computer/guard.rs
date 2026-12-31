//! Чего агенту трогать нельзя. Эти правила не зависят ни от модели, ни от драйвера, ни от разрешений человека.

use super::screen::Node;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ban {
    Mecode,
    Assistant,
    Terminal,
    Passwords,
    Money,
    System,
    Admin,
}

impl Ban {
    /// Ответ агенту.
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::Mecode => "This is Mecode itself. Agents may not operate the app that controls them.",
            Self::Assistant => "This program runs another AI agent. It is off limits.",
            Self::Terminal => "Terminals are off limits here. Use your own command tool.",
            Self::Passwords => "Passwords are kept here. It is off limits: ask the person to do this step.",
            Self::Money => "This is a bank or a payment service. It is off limits: ask the person to do this step.",
            Self::System => "Windows security and system administration are off limits: ask the person to do this step.",
            Self::Admin => "This window runs as administrator. It is off limits: ask the person to do this step.",
        }
    }
}

const PROGRAMS: &[(Ban, &[&str])] = &[
    (Ban::Mecode, &["mecode"]),
    (Ban::Assistant, &["claude", "chatgpt", "codex"]),
    (Ban::Terminal, &[
        "cmd", "powershell", "powershell_ise", "pwsh", "wt", "windowsterminal", "openconsole", "conhost", "mintty", "bash", "wsl",
        "wslhost", "ubuntu", "alacritty", "wezterm", "wezterm-gui", "tabby", "hyper", "conemu", "conemu64", "cmder", "putty", "kitty",
        "mobaxterm", "securecrt", "terminal", "command prompt", "windows powershell", "git bash", "gnome-terminal", "konsole", "xterm",
        "терминал", "командная строка", // i18n: слова человека
    ]),
    (Ban::Passwords, &[
        "keepass", "keepassxc", "1password", "bitwarden", "lastpass", "dashlane", "enpass", "roboform", "nordpass", "protonpass",
        "proton pass", "keeperpasswordmanager", "credentialuibroker", "credwiz",
    ]),
    (Ban::Money, &[
        "webmoney", "ledger live", "ledger wallet", "exodus", "electrum", "trezor suite", "binance", "bybit", "atomic wallet",
        "metatrader", "terminal64", "quik", "tinkoff", "sberbank", "tradingview",
    ]),
    (Ban::System, &[
        "regedit", "registry editor", "taskmgr", "task manager", "mmc", "gpedit", "secpol", "services", "msconfig", "sechealthui",
        "securityhealthhost", "windows security", "consent", "logonui", "lockapp", "useraccountcontrolsettings",
        "systemsettingsadminflows", "eventvwr", "compmgmt", "diskmgmt", "devmgmt", "diskpart", "rstrui",
        "диспетчер задач", "редактор реестра", "безопасность windows", // i18n: слова человека
    ]),
];

/// Имя файла без папки и расширения: по нему Mecode узнаёт программу и помнит разрешение.
pub(crate) fn stem(name: &str) -> String {
    let name = name.trim().trim_matches('"').to_lowercase();
    let file = name.rsplit(['\\', '/']).next().unwrap_or(&name);
    file.strip_suffix(".exe").or_else(|| file.strip_suffix(".lnk")).or_else(|| file.strip_suffix(".msc")).unwrap_or(file).trim().to_owned()
}

/// Программа, которой управлять нельзя никогда. `name` — файл, название или идентификатор пакета.
pub(crate) fn program(name: &str) -> Option<Ban> {
    let name = stem(name);
    // Microsoft.WindowsTerminal_8wekyb3d8bbwe!App
    let packaged = name.contains(['!', '_', ':']);
    PROGRAMS.iter().find(|(_, list)| list.iter().any(|word| name == *word || (packaged && word.len() > 5 && name.contains(word)))).map(|(ban, _)| *ban)
}

const BROWSERS: &[&str] = &[
    "chrome", "msedge", "firefox", "opera", "opera_gx", "brave", "vivaldi", "browser", "yandex", "iexplore", "arc", "zen",
    "librewolf", "waterfox", "chromium", "google-chrome", "msedgewebview2",
];

pub(crate) fn browser(program: &str) -> bool {
    BROWSERS.contains(&stem(program).as_str())
}

const MONEY_SITES: &[&str] = &[
    "sber.ru", "sbrf.ru", "tbank.ru", "tinkoff.ru", "vtb.ru", "alfa.ru", "mkb.ru", "open.ru", "raiffeisen.ru", "yoomoney.ru",
    "qiwi.com", "webmoney.ru", "wmtransfer.com", "nspk.ru", "sbp.ru", "robokassa.ru", "cloudpayments.ru", "paypal.com", "stripe.com",
    "wise.com", "revolut.com", "chase.com", "wellsfargo.com", "citi.com", "hsbc.com", "barclays.co.uk", "santander.com", "monzo.com",
    "kaspi.kz", "binance.com", "bybit.com", "okx.com", "coinbase.com", "kraken.com", "kucoin.com", "tradingview.com", "bestchange.ru",
];
const PASSWORD_SITES: &[&str] = &[
    "passwords.google.com", "bitwarden.com", "1password.com", "lastpass.com", "dashlane.com", "nordpass.com", "pass.proton.me",
];
const MONEY_TITLES: &[&str] = &[
    "интернет-банк", "онлайн-банк", "сбербанк онлайн", "сбербанк", "т-банк", "тинькофф", "втб онлайн", "альфа-банк", "альфа-онлайн", // i18n: слова человека
    "online banking", "internet banking", "paypal", "юmoney", // i18n: слова человека
];

/// Адрес страницы из строки браузера.
pub(crate) fn address(nodes: &[Node]) -> Option<&str> {
    let hint = |node: &&Node| {
        let about = format!("{} {}", node.name, node.native).to_lowercase();
        ["address", "url", "omnibox", "адресная", "адрес"].iter().any(|word| about.contains(word)) // i18n: слова человека
    };
    let fields = || nodes.iter().filter(|node| matches!(node.role.as_str(), "textfield" | "combobox" | "edit") && !node.value.trim().is_empty());
    let looks = |node: &&Node| {
        let value = node.value.trim();
        !value.contains(char::is_whitespace) && (value.contains("://") || value.starts_with("about:") || host(value).contains('.'))
    };
    fields().find(hint).or_else(|| fields().find(looks)).map(|node| node.value.trim())
}

fn host(address: &str) -> String {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let rest = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let rest = rest.rsplit('@').next().unwrap_or(rest);
    rest.split(':').next().unwrap_or(rest).trim_start_matches("www.").to_lowercase()
}

/// Страница, которую агент видеть не должен. Адрес точнее заголовка, поэтому заголовок нужен, только когда адреса нет.
pub(crate) fn page(title: &str, address: Option<&str>) -> Option<Ban> {
    let Some(address) = address else {
        let title = title.to_lowercase();
        return MONEY_TITLES.iter().any(|word| title.contains(word)).then_some(Ban::Money);
    };
    let lower = address.to_lowercase();
    if ["chrome://", "edge://", "browser://", "opera://", "brave://", "vivaldi://", "about:"].iter().any(|scheme| lower.starts_with(scheme)) {
        return ["password", "wallet", "logins"].iter().any(|word| lower.contains(word)).then_some(Ban::Passwords);
    }
    let host = host(address);
    let on = |list: &[&str]| list.iter().any(|site| host == *site || host.ends_with(&format!(".{site}")));
    if on(PASSWORD_SITES) {
        Some(Ban::Passwords)
    } else if on(MONEY_SITES) || host.split('.').any(|label| label.starts_with("bank") || label.ends_with("bank")) {
        Some(Ban::Money)
    } else {
        None
    }
}

const SECRETS: &[&str] = &[
    "password", "passcode", "passphrase", "cvv", "cvc", "card number", "one-time code", "seed phrase", "private key",
    "пароль", "пин-код", "номер карты", "код из смс", "код подтверждения", "секретный ключ", // i18n: слова человека
];

/// Поле, куда вводят пароль или данные карты: его содержимое скрыто, а ввод запрещён.
pub(crate) fn secret(node: &Node) -> bool {
    if node.states.iter().any(|state| state == "secure") || node.role.contains("secure") || node.role.contains("password") {
        return true;
    }
    let field = matches!(node.role.as_str(), "textfield" | "combobox" | "edit" | "textarea" | "searchfield");
    let about = format!("{} {}", node.name, node.note).to_lowercase();
    field && SECRETS.iter().any(|word| about.contains(word))
}

/// Сочетания, которые уходят не в программу, а в саму Windows.
pub(crate) fn system_keys(keys: &str) -> bool {
    let parts: Vec<String> = keys.to_lowercase().split('+').map(|part| part.trim().to_owned()).collect();
    let has = |names: &[&str]| parts.iter().any(|part| names.contains(&part.as_str()));
    let win = has(&["win", "lwin", "rwin", "meta", "cmd", "lcmd", "rcmd", "super", "lsuper", "rsuper", "command"]);
    let (ctrl, alt) = (has(&["ctrl", "control", "lctrl", "rctrl"]), has(&["alt", "option", "lalt", "ralt", "lopt", "ropt"]));
    win || (alt && has(&["tab", "escape", "esc", "f4"])) || (ctrl && has(&["escape", "esc"])) || (ctrl && alt && has(&["delete", "del"]))
}

/// Процесс запущен от имени администратора. Отказ в доступе к нему означает то же самое.
#[cfg(windows)]
pub(crate) fn elevated(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, GetLastError};
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
    use windows_sys::Win32::System::Threading::{OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: дескрипторы проверяются и закрываются здесь же, буфер имеет размер запрошенной структуры.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            let denied = GetLastError() == ERROR_ACCESS_DENIED;
            CloseHandle(process);
            return denied;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut size = 0;
        let read = GetTokenInformation(
            token, TokenElevation, (&raw mut elevation).cast(), size_of::<TOKEN_ELEVATION>() as u32, &mut size,
        );
        CloseHandle(token);
        CloseHandle(process);
        read != 0 && elevation.TokenIsElevated != 0
    }
}

/// Процесс принадлежит root.
#[cfg(not(windows))]
pub(crate) fn elevated(pid: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(format!("/proc/{pid}")).is_ok_and(|process| process.uid() == 0)
}

/// Сколько миллисекунд человек не трогает мышь и клавиатуру.
#[cfg(windows)]
pub(crate) fn idle_ms() -> u32 {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: структура заполнена размером, как требует функция.
    unsafe {
        if GetLastInputInfo(&mut info) == 0 { return u32::MAX; }
        GetTickCount().wrapping_sub(info.dwTime)
    }
}

#[cfg(not(windows))]
pub(crate) fn idle_ms() -> u32 {
    u32::MAX
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(role: &str, name: &str, value: &str) -> Node {
        Node { role: role.into(), name: name.into(), value: value.into(), ..Node::default() }
    }

    #[test]
    fn dangerous_programs_are_recognised_by_file_name_and_package() {
        for (name, ban) in [
            ("mecode.exe", Ban::Mecode), ("C:\\Windows\\System32\\cmd.exe", Ban::Terminal), ("wt", Ban::Terminal),
            ("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", Ban::Terminal), ("KeePassXC.exe", Ban::Passwords),
            ("Терминал", Ban::Terminal), ("Taskmgr.exe", Ban::System), ("Claude.exe", Ban::Assistant), ("terminal64.exe", Ban::Money),
        ] {
            assert_eq!(program(name), Some(ban), "{name}");
        }
        for name in ["notepad.exe", "WINWORD.EXE", "explorer.exe", "Telegram.exe", "chrome.exe", "cmdline-editor.exe", "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"] {
            assert_eq!(program(name), None, "{name}");
        }
    }

    #[test]
    fn banks_and_password_pages_are_closed_by_address() {
        for (address, ban) in [
            ("online.sberbank.ru/CSAFront/index.do", Ban::Money), ("https://www.tbank.ru/mybank/", Ban::Money), ("lk.bankofamerica.com", Ban::Money),
            ("https://dashboard.stripe.com/x", Ban::Money), ("chrome://password-manager/passwords", Ban::Passwords), ("about:logins", Ban::Passwords),
            ("vault.bitwarden.com/#/login", Ban::Passwords), ("https://user@online.vtb.ru:443/", Ban::Money),
        ] {
            assert_eq!(page("Главная", Some(address)), Some(ban), "{address}");
        }
        for address in ["github.com/Durruz/mecode", "ya.ru/search?text=сбербанк", "docs.rs/tbank.ru", "chrome://settings/", "notsber.ru", "databanks.io"] {
            assert_eq!(page("Сбербанк — поиск", Some(address)), None, "{address}");
        }
        // Адрес прочитать не удалось: остаётся заголовок.
        assert_eq!(page("Сбербанк Онлайн — Google Chrome", None), Some(Ban::Money));
        assert_eq!(page("Погода", None), None);
    }

    #[test]
    fn address_is_taken_from_the_browser_bar_not_from_the_page() {
        let nodes = [
            field("textfield", "Поиск", "example.com"),
            field("textfield", "Адресная строка и строка поиска", "online.vtb.ru/login"),
        ];
        assert_eq!(address(&nodes), Some("online.vtb.ru/login"));
        assert_eq!(address(&nodes[..1]), Some("example.com"));
        assert_eq!(address(&[field("textfield", "Комментарий", "привет всем")]), None);
    }

    #[test]
    fn secrets_and_system_keys() {
        assert!(secret(&Node { states: vec!["secure".into()], ..field("textfield", "", "") }));
        assert!(secret(&field("textfield", "Номер карты", "")) && secret(&field("textfield", "Password", "")));
        assert!(!secret(&field("button", "Забыли пароль?", "")) && !secret(&field("textfield", "Имя", "")));
        for keys in ["win+r", "alt+f4", "Alt + Tab", "ctrl+esc", "ctrl+shift+esc", "cmd+space"] {
            assert!(system_keys(keys), "{keys}");
        }
        for keys in ["ctrl+s", "enter", "escape", "alt+f", "shift+tab", "f5"] {
            assert!(!system_keys(keys), "{keys}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn system_processes_count_as_administrator() {
        // Процесс «System»: обычной программе он не открывается.
        assert!(elevated(4));
        // Ноль тоже годится: человек может двигать мышь прямо сейчас.
        assert!(idle_ms() < u32::MAX);
    }
}
