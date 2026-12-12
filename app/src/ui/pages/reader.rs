//! Reader: the native manga chapter reader.
//!
//! STUB: owned by the `manga-reader` swarm agent.

use iced::widget::{container, text};
use iced::{Element, Length, Task, keyboard};

use super::Changed;
use crate::host::AppHandle;
use crate::manga::{LibraryChapter, LibrarySeries};
use crate::ui::{Data, Message};

/// What to read: sent by the library with
/// `Message::Page(pages::Msg::OpenReader(Open { .. }))`.
#[allow(dead_code)] // STUB: read once the reader is built
#[derive(Debug, Clone)]
pub struct Open {
    pub series: LibrarySeries,
    /// All chapters of the series, in reading order.
    pub chapters: Vec<LibraryChapter>,
    /// Index into `chapters` of the chapter to open.
    pub chapter: usize,
}

#[derive(Debug, Clone)]
pub enum Msg {}

#[allow(dead_code)]
fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Reader(msg))
}

#[derive(Default)]
pub struct State {}

impl State {
    /// Starts reading `open`; called right before navigating to `Page::Reader`.
    pub fn load(&mut self, _open: Open, _app: &AppHandle, _data: &Data) -> Task<Message> {
        Task::none()
    }

    pub fn open(&mut self, _app: &AppHandle, _data: &Data) -> Task<Message> {
        Task::none()
    }

    pub fn changed(&mut self, _what: Changed, _app: &AppHandle, _data: &Data) -> Task<Message> {
        Task::none()
    }

    pub fn posters(&self, _data: &Data, _out: &mut Vec<String>) {}

    /// Keys while the reader is shown and no overlay is open (Escape included).
    pub fn key(&mut self, _key: keyboard::Key, _modifiers: keyboard::Modifiers) -> Task<Message> {
        Task::none()
    }

    /// Hide the app sidebar and status bar (immersive reading).
    pub fn immersive(&self) -> bool {
        false
    }

    pub fn update(&mut self, msg: Msg, _app: &AppHandle, _data: &Data) -> Task<Message> {
        match msg {}
    }

    pub fn view<'a>(&'a self, _data: &'a Data) -> Element<'a, Message> {
        container(text("Reader")).width(Length::Fill).into()
    }
}
