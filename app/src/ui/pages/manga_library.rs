//! Manga Library: manga sources (local, Suwayomi, OPDS, Komga, MangaDex), series and chapters.
//!
//! STUB: owned by the `manga-library` swarm agent.

use iced::widget::{container, text};
use iced::{Element, Length, Task};

use super::Changed;
use crate::host::AppHandle;
use crate::ui::{Data, Message};

#[derive(Debug, Clone)]
pub enum Msg {}

#[allow(dead_code)]
fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::MangaLibrary(msg))
}

#[derive(Default)]
pub struct State {}

impl State {
    pub fn open(&mut self, _app: &AppHandle, _data: &Data) -> Task<Message> {
        Task::none()
    }

    pub fn changed(&mut self, _what: Changed, _app: &AppHandle, _data: &Data) -> Task<Message> {
        Task::none()
    }

    pub fn posters(&self, _data: &Data, _out: &mut Vec<String>) {}

    pub fn update(&mut self, msg: Msg, _app: &AppHandle, _data: &Data) -> Task<Message> {
        match msg {}
    }

    pub fn view<'a>(&'a self, _data: &'a Data) -> Element<'a, Message> {
        container(text("Manga Library")).width(Length::Fill).into()
    }
}
