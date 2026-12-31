//! Сообщения чата, которые агент получает посреди работы, не останавливаясь.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::mpsc;

pub(super) struct Note {
    pub(super) seq: u64,
    pub(super) text: String,
    /// Codex получает картинки отдельно, Claude открывает их по пути из текста.
    pub(super) images: Vec<PathBuf>,
}

/// Вход в идущий ход: остаётся у чата, пока агент занят.
pub(crate) struct Door {
    notes: mpsc::UnboundedSender<Note>,
    answered: Arc<AtomicBool>,
}

/// Другая сторона `Door`, живёт вместе с ходом.
pub(crate) struct Inbox {
    pub(super) notes: mpsc::UnboundedReceiver<Note>,
    answered: Arc<AtomicBool>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Passed {
    /// Агент прочитает сообщение в этом же ходе.
    Taken,
    /// Ход уже закончен: сообщению нужен следующий.
    Answered,
    /// Этот ход сообщений не принимает.
    Closed,
}

pub(crate) fn door() -> (Door, Inbox) {
    let (tx, rx) = mpsc::unbounded_channel();
    let answered = Arc::new(AtomicBool::new(false));
    (Door { notes: tx, answered: answered.clone() }, Inbox { notes: rx, answered })
}

impl Door {
    pub(crate) fn pass(&self, seq: u64, text: String, images: Vec<PathBuf>) -> Passed {
        match self.notes.send(Note { seq, text, images }) {
            Ok(()) => Passed::Taken,
            Err(_) if self.answered.load(Ordering::SeqCst) => Passed::Answered,
            Err(_) => Passed::Closed,
        }
    }
}

impl Inbox {
    /// Последнее сообщение перед концом хода. После `None` вход закрыт.
    pub(super) fn last_call(&mut self, answered: bool) -> Option<Note> {
        if let Ok(note) = self.notes.try_recv() { return Some(note); }
        self.answered.store(answered, Ordering::SeqCst);
        self.notes.close();
        // Сообщение могло прийти между проверкой и закрытием.
        self.notes.try_recv().ok()
    }

    /// Следующее сообщение, а без входа — вечное ожидание.
    pub(super) async fn next(inbox: &mut Option<Self>) -> Option<Note> {
        match inbox {
            Some(inbox) => inbox.notes.recv().await,
            None => std::future::pending().await,
        }
    }
}
