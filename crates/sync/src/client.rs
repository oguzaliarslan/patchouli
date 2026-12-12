use patchouli_core::{
    Anime, Fields, ListEntry, Manga, MangaFields, MangaListEntry, SeasonName, ServiceId,
};

use crate::accounts::Account;
use crate::anilist::{self, AniList};
use crate::myanimelist::{self, MyAnimeList};
use crate::search::SearchParams;
use crate::{Error, Result};

/// A user's list as fetched from a service.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RemoteList {
    pub anime: Vec<Anime>,
    pub entries: Vec<ListEntry>,
}

/// What a service returned after saving an entry.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedEntry {
    pub entry: Option<ListEntry>,
    /// AniList also returns the anime.
    pub anime: Option<Anime>,
}

/// A user's manga list as fetched from a service.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RemoteMangaList {
    pub manga: Vec<Manga>,
    pub entries: Vec<MangaListEntry>,
}

/// What a service returned after saving a manga list entry.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedMangaEntry {
    pub entry: Option<MangaListEntry>,
    /// AniList also returns the manga.
    pub manga: Option<Manga>,
}

/// Sequels and recommendations of one anime.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Related {
    pub anime_id: i32,
    pub sequels: Vec<Anime>,
    /// Most recommended first. From MyAnimeList these have only an ID, title
    /// and picture.
    pub recommendations: Vec<Anime>,
}

/// A logged-in client for one service.
pub enum Client {
    AniList(AniList),
    MyAnimeList(MyAnimeList),
}

impl Client {
    pub fn service(&self) -> ServiceId {
        match self {
            Self::AniList(_) => ServiceId::AniList,
            Self::MyAnimeList(_) => ServiceId::MyAnimeList,
        }
    }

    /// The logged-in user.
    pub async fn user(&self) -> Result<Account> {
        match self {
            Self::AniList(c) => c.user().await,
            Self::MyAnimeList(c) => c.user().await,
        }
    }

    pub async fn fetch_list(&self, username: &str) -> Result<RemoteList> {
        match self {
            Self::AniList(c) => c.fetch_list(username).await,
            Self::MyAnimeList(c) => c.fetch_list(username).await,
        }
    }

    pub async fn save_entry(&self, entry: &ListEntry, dirty: Fields) -> Result<SavedEntry> {
        match self {
            Self::AniList(c) => c.save_entry(entry, dirty).await,
            Self::MyAnimeList(c) => c.save_entry(entry, dirty).await,
        }
    }

    pub async fn delete_entry(&self, entry: &ListEntry) -> Result<()> {
        match self {
            Self::AniList(c) => c.delete_entry(entry).await,
            Self::MyAnimeList(c) => c.delete_entry(entry).await,
        }
    }

    pub async fn fetch_anime(&self, id: i32) -> Result<Option<Anime>> {
        match self {
            Self::AniList(c) => c.fetch_anime(id).await,
            Self::MyAnimeList(c) => c.fetch_anime(id).await,
        }
    }

    pub async fn season(&self, season: SeasonName, year: i32) -> Result<Vec<Anime>> {
        match self {
            Self::AniList(c) => c.season(season, year).await,
            Self::MyAnimeList(c) => c.season(season, year).await,
        }
    }

    /// Removes `anime_id` from the user's list. Unlike [`Self::delete_entry`],
    /// this works without the service's entry ID.
    pub async fn delete_anime(&self, username: &str, anime_id: i32) -> Result<()> {
        let id = match self {
            Self::AniList(c) => match c.entry_id(username, anime_id).await? {
                Some(id) => id,
                None => return Ok(()), // not in the list
            },
            Self::MyAnimeList(_) => 0,
        };
        self.delete_entry(&ListEntry {
            id,
            anime_id,
            ..ListEntry::default()
        })
        .await
    }

    /// Sequels and recommendations of `ids`. AniList answers 50 anime per
    /// request; MyAnimeList needs one request per anime, plus one per sequel.
    pub async fn related(&self, ids: &[i32]) -> Result<Vec<Related>> {
        match self {
            Self::AniList(c) => c.related(ids).await,
            Self::MyAnimeList(c) => c.related(ids).await,
        }
    }

    pub async fn search(&self, params: &SearchParams) -> Result<Vec<Anime>> {
        match self {
            Self::AniList(c) => c.search(params).await,
            Self::MyAnimeList(c) => c.search(params).await,
        }
    }

    // ---------------------------------------------------------------------
    // Manga

    pub async fn fetch_manga_list(&self, username: &str) -> Result<RemoteMangaList> {
        match self {
            Self::AniList(c) => c.fetch_manga_list(username).await,
            Self::MyAnimeList(c) => c.fetch_manga_list(username).await,
        }
    }

    pub async fn save_manga_entry(
        &self,
        entry: &MangaListEntry,
        dirty: MangaFields,
    ) -> Result<SavedMangaEntry> {
        match self {
            Self::AniList(c) => c.save_manga_entry(entry, dirty).await,
            Self::MyAnimeList(c) => c.save_manga_entry(entry, dirty).await,
        }
    }

    pub async fn delete_manga_entry(&self, entry: &MangaListEntry) -> Result<()> {
        match self {
            Self::AniList(c) => c.delete_manga_entry(entry).await,
            Self::MyAnimeList(c) => c.delete_manga_entry(entry).await,
        }
    }

    /// Removes `manga_id` from the user's manga list without requiring the
    /// service's entry ID up front.
    pub async fn delete_manga(&self, username: &str, manga_id: i32) -> Result<()> {
        let id = match self {
            Self::AniList(c) => match c.manga_entry_id(username, manga_id).await? {
                Some(id) => id,
                None => return Ok(()),
            },
            Self::MyAnimeList(_) => 0,
        };
        self.delete_manga_entry(&MangaListEntry {
            id,
            manga_id,
            ..MangaListEntry::default()
        })
        .await
    }

    pub async fn fetch_manga(&self, id: i32) -> Result<Option<Manga>> {
        match self {
            Self::AniList(c) => c.fetch_manga(id).await,
            Self::MyAnimeList(c) => c.fetch_manga(id).await,
        }
    }

    pub async fn search_manga(&self, query: &str) -> Result<Vec<Manga>> {
        match self {
            Self::AniList(c) => c.search_manga(query).await,
            Self::MyAnimeList(c) => c.search_manga(query).await,
        }
    }

    pub fn manga_page_url(&self, id: i32) -> String {
        match self {
            Self::AniList(_) => anilist::manga_page_url(id),
            Self::MyAnimeList(_) => myanimelist::manga_page_url(id),
        }
    }
}

pub fn anime_page_url(service: ServiceId, id: i32) -> Result<String> {
    match service {
        ServiceId::AniList => Ok(anilist::anime_page_url(id)),
        ServiceId::MyAnimeList => Ok(myanimelist::anime_page_url(id)),
        ServiceId::Kitsu => Err(Error::NotConfigured("Kitsu is not supported yet.".into())),
    }
}

pub fn manga_page_url(service: ServiceId, id: i32) -> Result<String> {
    match service {
        ServiceId::AniList => Ok(anilist::manga_page_url(id)),
        ServiceId::MyAnimeList => Ok(myanimelist::manga_page_url(id)),
        ServiceId::Kitsu => Err(Error::NotConfigured("Kitsu is not supported yet.".into())),
    }
}
