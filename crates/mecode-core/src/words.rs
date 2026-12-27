//! Язык текстов, которые Mecode пишет агентам и в окна Windows.
//!
//! Ошибки и служебные сообщения ядро отдаёт по-русски, их переводит окно (`desktop/ui/i18n.js`).
//! Инструкции агентам окно не видит, поэтому их язык выбирается здесь. Для любого языка, кроме
//! русского, агент получает английские: ответ он пишет на языке человека.
use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

/// `code` — язык окна из настроек. Пустой означает русский: так записано у всех, кто был до выбора языка.
pub fn set_language(code: &str) {
    ENGLISH.store(!matches!(code, "" | "ru"), Ordering::Relaxed);
}

pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

pub fn say(russian: &'static str, english_text: &'static str) -> &'static str {
    if english() { english_text } else { russian }
}

/// То же для текста с подстановками: `say_format!("Ответь как {name}.", "Reply as {name}.")`.
#[macro_export]
macro_rules! say_format {
    ($russian:literal, $english:literal $(, $($value:tt)*)?) => {
        if $crate::words::english() { format!($english $(, $($value)*)?) } else { format!($russian $(, $($value)*)?) }
    };
}
