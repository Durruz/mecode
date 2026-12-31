//! Суть команды оболочки. Перед ней агенты пишут переход в папку, настройку PowerShell и кодировку:
//! в ленте чата из-за них не видно, что агент делает на самом деле. Полный скрипт остаётся в терминале агента.

/// Команда без подготовки перед ней. Если вся команда и есть подготовка, остаётся её последняя часть.
pub fn essence(command: &str) -> &str {
    let mut rest = command.trim();
    while let Some(next) = skip_setup(rest).map(str::trim_start).filter(|next| !next.is_empty()) {
        rest = next;
    }
    rest
}

/// Текст после первой части команды, если эта часть только готовит место для остальных.
fn skip_setup(text: &str) -> Option<&str> {
    if text.starts_with('#') {
        return text.split_once('\n').map(|(_, rest)| rest);
    }
    // Оператор вызова PowerShell: & "C:\…\node.exe" script.js
    if let Some(rest) = text.strip_prefix("& ") {
        return Some(rest);
    }
    let (head, rest) = word(text);
    let name = head.to_ascii_lowercase();
    match name.as_str() {
        "cd" | "chdir" | "pushd" | "sl" | "set-location" | "push-location" => {
            let (mut folder, mut rest) = word(rest);
            while folder.eq_ignore_ascii_case("/d") || folder.eq_ignore_ascii_case("-path") || folder.eq_ignore_ascii_case("-literalpath") {
                (folder, rest) = word(rest);
            }
            return separator(rest);
        }
        "chcp" | "set" | "set-strictmode" | "export" => return separator(value(rest)),
        _ => {}
    }
    let variable = name.strip_prefix('$').is_some_and(|name| {
        name.starts_with("env:") || name.starts_with("psdefaultparametervalues") || matches!(name.split('=').next().unwrap_or_default(),
            "erroractionpreference" | "progresspreference" | "warningpreference" | "informationpreference" | "verbosepreference" | "outputencoding"
            | "psnativecommanduseerroractionpreference" | "psstyle.outputrendering")
    });
    if variable || name.starts_with("[console]::") || name.starts_with("[system.console]::") {
        return separator(value(text));
    }
    // Переменные перед командой: RUST_LOG=debug cargo test
    let assigned = head.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    });
    assigned.then(|| separator(rest).unwrap_or(rest))
}

/// Первое слово и остаток. Пробел в кавычках и после обратной черты слово не рвёт: "C:\Мои документы", my\ app.
fn word(text: &str) -> (&str, &str) {
    let text = text.trim_start_matches([' ', '\t']);
    let (mut quote, mut last) = (None, ' ');
    for (at, ch) in text.char_indices() {
        let escaped = std::mem::replace(&mut last, ch) == '\\' && ch == ' ';
        match quote {
            Some(open) if ch == open => quote = None,
            Some(_) => {}
            None if escaped => {}
            None if ch == '\'' || ch == '"' => quote = Some(ch),
            None if ch.is_whitespace() || matches!(ch, ';' | '&' | '|') => return text.split_at(at),
            None => {}
        }
    }
    (text, "")
}

/// Остаток после всех слов этой части команды.
fn value(mut text: &str) -> &str {
    loop {
        text = text.trim_start_matches([' ', '\t']);
        if text.is_empty() || text.starts_with([';', '&', '|', '\r', '\n']) {
            return text;
        }
        text = word(text).1;
    }
}

/// Часть команды закончилась разделителем. Труба означает, что она ещё не закончена.
fn separator(text: &str) -> Option<&str> {
    let text = text.trim_start_matches([' ', '\t']);
    ["&&", ";", "&", "\r\n", "\n"].iter().find_map(|mark| text.strip_prefix(mark))
}

#[cfg(test)]
mod tests {
    use super::essence;

    #[test]
    fn the_command_is_seen_without_what_prepares_it() {
        for (full, bare) in [
            ("Set-Location -LiteralPath 'C:\\Base Me\\Mecode'; Get-Content src\\main.rs", "Get-Content src\\main.rs"),
            ("$ErrorActionPreference='Stop'; Set-Location \"C:\\Мои проекты\"\nrg -n 'fn main' src", "rg -n 'fn main' src"),
            ("$ErrorActionPreference = 'Stop'\r\n$ProgressPreference = \"SilentlyContinue\"\r\n[Console]::OutputEncoding = [Text.Encoding]::UTF8\r\ncargo test", "cargo test"),
            ("cd /home/me/my\\ app && RUST_LOG=debug CI=1 npm test", "npm test"),
            ("cd /d D:\\work & chcp 65001 >nul & dir", "dir"),
            ("set -euo pipefail\n# собрать всё\nmake build", "make build"),
            ("export PATH=\"$HOME/bin:$PATH\"; python run.py", "python run.py"),
            ("$env:RUST_BACKTRACE = '1'; & 'C:\\Program Files\\nodejs\\node.exe' app.js", "'C:\\Program Files\\nodejs\\node.exe' app.js"),
        ] {
            assert_eq!(essence(full), bare, "{full}");
        }
        // Здесь убирать нечего: иначе от команды осталось бы не то или ничего.
        for same in ["cd ..", "Set-Location 'C:\\a b'", "$files = Get-ChildItem", "echo 'a; b'", "set | findstr PATH", "git commit -m 'cd x; y'", "\"C:\\a b\\tool.exe\" --help", ""] {
            assert_eq!(essence(same), same);
        }
        assert_eq!(essence("cd a; cd b"), "cd b");
    }
}
