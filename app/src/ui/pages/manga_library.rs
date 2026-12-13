//! Manga Library: manga sources (local, Suwayomi, OPDS, Komga, MangaDex), series and chapters.

use std::collections::HashMap;
use std::fmt;

use iced::widget::{button, column, container, image, row, stack, text};
use iced::{Alignment, Element, Length, Task};
use patchouli_core::Manga;
use patchouli_manga::model::AuthConfig;

use super::Changed;
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::manga::{
    LibraryChapter, LibrarySeries, MangaSourceRow, SeriesSummary, SourceConfig, SourceKind,
    SuwayomiExtensionSource,
};
use crate::ui::icons::{self, Icon};
use crate::ui::{Data, Message, blocking, confirm, format, future, theme, widgets};

const CARD_WIDTH: f32 = 140.0;

/// The configured sources and every persisted series.
type Loaded = (Vec<MangaSourceRow>, Vec<LibrarySeries>);

// --- Messages ----------------------------------------------------------------------

#[derive(Debug, Clone)]
pub enum Msg {
    Loaded(Result<Loaded, CommandError>),
    Filter(SourceFilter),
    Home,
    BrowseBack,

    // Adding a source.
    ShowAdd,
    CancelAdd,
    AddKind(Kind),
    AddAuth(AuthMode),
    AddField(Field, String),
    AddDataSaver(bool),
    PickFolder,
    PickedFolder(Option<String>),
    SubmitAdd,
    Added(Result<MangaSourceRow, CommandError>),

    // Removing a source.
    RemoveSource(String, String),
    RemoveSourceConfirmed(String),

    // Browsing a source.
    Browse(String),
    BrowseQuery(String),
    BrowseSubmit,
    Browsed(u64, Result<Vec<SeriesSummary>, CommandError>),
    ExtSources(String, Result<Vec<SuwayomiExtensionSource>, CommandError>),
    ExtSelect(ExtChoice),

    // A series.
    OpenSeries {
        source_id: String,
        external_id: String,
        title: String,
        cover: String,
    },
    SeriesOpened(
        u64,
        Result<(LibrarySeries, Vec<LibraryChapter>), CommandError>,
    ),
    SeriesRefreshed(
        i64,
        Result<(LibrarySeries, Vec<LibraryChapter>), CommandError>,
    ),
    Read(usize),
    RemoveSeries(i64, String),
    RemoveSeriesConfirmed(i64),
    SeriesRemoved(Result<(), CommandError>),
    LinkQuery(String),
    LinkSearch,
    LinkResults(u64, Result<Vec<Manga>, CommandError>),
    Link(Option<i32>),
    Linked(Option<i32>, Result<(), CommandError>),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::MangaLibrary(msg))
}

// --- Choices -----------------------------------------------------------------------

/// A source kind, shown by its display name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kind(SourceKind);

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.display_name())
    }
}

const KINDS: [Kind; 8] = [
    Kind(SourceKind::Local),
    Kind(SourceKind::Suwayomi),
    Kind(SourceKind::Komga),
    Kind(SourceKind::Opds),
    Kind(SourceKind::MangaDex),
    Kind(SourceKind::MangaKatana),
    Kind(SourceKind::Atsumaru),
    Kind(SourceKind::MangaFire),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AuthMode {
    #[default]
    None,
    Basic,
    Bearer,
    ApiKey,
}

impl fmt::Display for AuthMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AuthMode::None => "No sign-in",
            AuthMode::Basic => "Username and password",
            AuthMode::Bearer => "Bearer token",
            AuthMode::ApiKey => "API key",
        })
    }
}

const AUTH_MODES: [AuthMode; 4] = [
    AuthMode::None,
    AuthMode::Basic,
    AuthMode::Bearer,
    AuthMode::ApiKey,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Url,
    Path,
    Username,
    Password,
    Token,
    ApiKey,
    Language,
}

/// Which source's series the library grid shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFilter {
    id: Option<String>,
    label: String,
}

impl fmt::Display for SourceFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

/// A Suwayomi extension source; an empty `id` is the server's own library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtChoice {
    id: String,
    label: String,
}

impl fmt::Display for ExtChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

// --- State -------------------------------------------------------------------------

/// The new-source form.
#[derive(Debug, Clone)]
struct AddForm {
    kind: Kind,
    name: String,
    url: String,
    path: String,
    auth: AuthMode,
    username: String,
    password: String,
    token: String,
    api_key: String,
    language: String,
    data_saver: bool,
    saving: bool,
    error: Option<String>,
}

impl Default for AddForm {
    fn default() -> Self {
        Self {
            kind: Kind(SourceKind::Local),
            name: String::new(),
            url: String::new(),
            path: String::new(),
            auth: AuthMode::None,
            username: String::new(),
            password: String::new(),
            token: String::new(),
            api_key: String::new(),
            language: "en".into(),
            data_saver: false,
            saving: false,
            error: None,
        }
    }
}

impl AddForm {
    fn auth_config(&self) -> AuthConfig {
        match self.auth {
            AuthMode::None => AuthConfig::None,
            AuthMode::Basic => AuthConfig::Basic {
                username: self.username.trim().to_owned(),
                password: self.password.clone(),
            },
            AuthMode::Bearer => AuthConfig::Bearer {
                token: self.token.trim().to_owned(),
            },
            AuthMode::ApiKey => AuthConfig::ApiKey {
                header: "X-API-Key".into(),
                key: self.api_key.trim().to_owned(),
            },
        }
    }

    /// The source to save, or what is missing.
    fn config(&self) -> Result<SourceConfig, String> {
        let name = self.name.trim();
        let url = self.url.trim();
        let needs_url = || {
            if url.is_empty() {
                Err("Enter the server's address.".to_owned())
            } else {
                Ok(url.to_owned())
            }
        };
        Ok(match self.kind.0 {
            SourceKind::Local => {
                let path = self.path.trim();
                if path.is_empty() {
                    return Err("Choose a folder.".into());
                }
                SourceConfig::local("", name, path)
            }
            SourceKind::Suwayomi => {
                SourceConfig::suwayomi("", name, needs_url()?, self.auth_config())
            }
            SourceKind::Opds => SourceConfig::opds("", name, needs_url()?, self.auth_config()),
            SourceKind::Komga => SourceConfig::komga("", name, needs_url()?, self.auth_config()),
            SourceKind::MangaDex => {
                let language = self.language.trim();
                SourceConfig::mangadex(
                    "",
                    name,
                    if language.is_empty() { "en" } else { language },
                    self.data_saver,
                )
            }
            kind @ (SourceKind::MangaKatana | SourceKind::Atsumaru) => {
                SourceConfig::web("", name, kind)
            }
            SourceKind::MangaFire => {
                let language = self.language.trim();
                let mut config = SourceConfig::web("", name, SourceKind::MangaFire);
                config.language =
                    Some(if language.is_empty() { "en" } else { language }.to_owned());
                config
            }
        })
    }
}

/// Browsing or searching one source.
struct Browse {
    source: MangaSourceRow,
    kind: Option<SourceKind>,
    config: Option<SourceConfig>,
    query: String,
    results: Option<Result<Vec<SeriesSummary>, CommandError>>,
    loading: bool,
    /// Suwayomi extension sources, with the server library first.
    ext: Option<Result<Vec<ExtChoice>, CommandError>>,
    ext_selected: Option<ExtChoice>,
}

/// One series and its chapters.
struct SeriesView {
    series: LibrarySeries,
    chapters: Vec<LibraryChapter>,
    link_query: String,
    link_results: Option<Result<Vec<Manga>, CommandError>>,
    link_searching: bool,
    linking: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Screen {
    #[default]
    Library,
    Browse,
    Series,
}

#[derive(Default)]
pub struct State {
    loaded: Option<Result<Loaded, CommandError>>,
    loading: bool,
    filter: Option<String>,
    add: Option<AddForm>,
    screen: Screen,
    browse: Option<Browse>,
    /// The series being opened, while it loads, or the error opening it.
    opening: Option<(String, Option<CommandError>)>,
    series: Option<SeriesView>,
    /// Where the series view's back button goes.
    series_from_browse: bool,
    /// Bumped by every request whose answer may arrive out of order.
    seq: u64,
}

impl State {
    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    fn sources(&self) -> &[MangaSourceRow] {
        match &self.loaded {
            Some(Ok((sources, _))) => sources,
            _ => &[],
        }
    }

    fn source_name(&self, id: &str) -> String {
        self.sources()
            .iter()
            .find(|s| s.id == id)
            .map_or_else(|| id.to_owned(), |s| s.name.clone())
    }

    fn visible_series(&self) -> Vec<&LibrarySeries> {
        match &self.loaded {
            Some(Ok((_, series))) => series
                .iter()
                .filter(|s| self.filter.as_ref().is_none_or(|f| &s.source_id == f))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn reload(&mut self, app: &AppHandle) -> Task<Message> {
        self.loading = true;
        blocking(
            app,
            |s| {
                Ok((
                    crate::manga::sources_list(s)?,
                    crate::manga::library_series_list(s)?,
                ))
            },
            |r| wrap(Msg::Loaded(r)),
        )
    }

    /// Re-reads the open series' progress from the database, without asking its source.
    fn refresh_series(&self, app: &AppHandle) -> Task<Message> {
        let Some(view) = &self.series else {
            return Task::none();
        };
        let id = view.series.id;
        blocking(
            app,
            move |s| {
                let db = s.db.lock()?;
                let series = patchouli_db::manga_reader::get_series(&db, id)?
                    .ok_or_else(|| CommandError::new("This series is no longer in the library."))?;
                let chapters = patchouli_db::manga_reader::list_chapters(&db, id)?;
                Ok((series, chapters))
            },
            move |r| wrap(Msg::SeriesRefreshed(id, r)),
        )
    }

    pub fn open(&mut self, app: &AppHandle, _data: &Data) -> Task<Message> {
        Task::batch([self.reload(app), self.refresh_series(app)])
    }

    pub fn changed(&mut self, what: Changed, app: &AppHandle, _data: &Data) -> Task<Message> {
        if !matches!(what, Changed::MangaLibrary) {
            return Task::none();
        }
        Task::batch([self.reload(app), self.refresh_series(app)])
    }

    pub fn posters(&self, _data: &Data, out: &mut Vec<String>) {
        let mut push = |url: &str| {
            if is_http(url) {
                out.push(url.to_owned());
            }
        };
        match self.screen {
            Screen::Library => {
                for s in self.visible_series() {
                    push(&s.cover_url);
                }
            }
            Screen::Browse => {
                if let Some(Browse {
                    results: Some(Ok(results)),
                    ..
                }) = &self.browse
                {
                    for r in results {
                        if let Some(url) = &r.cover_url {
                            push(url);
                        }
                    }
                }
            }
            Screen::Series => {
                if let Some(view) = &self.series {
                    push(&view.series.cover_url);
                    if let Some(Ok(results)) = &view.link_results {
                        for m in results {
                            push(&m.image_url);
                        }
                    }
                }
            }
        }
    }

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
            Msg::Loaded(result) => {
                self.loading = false;
                if let Ok((sources, _)) = &result
                    && let Some(id) = &self.filter
                    && !sources.iter().any(|s| &s.id == id)
                {
                    self.filter = None;
                }
                self.loaded = Some(result);
                Task::none()
            }
            Msg::Filter(filter) => {
                self.filter = filter.id;
                Task::none()
            }
            Msg::Home => {
                self.screen = Screen::Library;
                Task::none()
            }
            Msg::BrowseBack => {
                self.screen = if self.browse.is_some() {
                    Screen::Browse
                } else {
                    Screen::Library
                };
                Task::none()
            }

            Msg::ShowAdd => {
                self.add = Some(AddForm::default());
                self.screen = Screen::Library;
                Task::none()
            }
            Msg::CancelAdd => {
                self.add = None;
                Task::none()
            }
            Msg::AddKind(kind) => {
                if let Some(form) = &mut self.add {
                    form.kind = kind;
                    form.error = None;
                }
                Task::none()
            }
            Msg::AddAuth(mode) => {
                if let Some(form) = &mut self.add {
                    form.auth = mode;
                }
                Task::none()
            }
            Msg::AddField(field, value) => {
                if let Some(form) = &mut self.add {
                    let slot = match field {
                        Field::Name => &mut form.name,
                        Field::Url => &mut form.url,
                        Field::Path => &mut form.path,
                        Field::Username => &mut form.username,
                        Field::Password => &mut form.password,
                        Field::Token => &mut form.token,
                        Field::ApiKey => &mut form.api_key,
                        Field::Language => &mut form.language,
                    };
                    *slot = value;
                    form.error = None;
                }
                Task::none()
            }
            Msg::AddDataSaver(on) => {
                if let Some(form) = &mut self.add {
                    form.data_saver = on;
                }
                Task::none()
            }
            Msg::PickFolder => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .set_title("Select manga folder")
                        .pick_folder()
                        .await
                        .map(|f| f.path().display().to_string())
                },
                |path| wrap(Msg::PickedFolder(path)),
            ),
            Msg::PickedFolder(path) => {
                if let (Some(form), Some(path)) = (&mut self.add, path) {
                    form.path = path;
                    form.error = None;
                }
                Task::none()
            }
            Msg::SubmitAdd => {
                let Some(form) = &mut self.add else {
                    return Task::none();
                };
                if form.saving {
                    return Task::none();
                }
                let config = match form.config() {
                    Ok(config) => config,
                    Err(e) => {
                        form.error = Some(e);
                        return Task::none();
                    }
                };
                form.saving = true;
                form.error = None;
                let name = form.name.trim().to_owned();
                let handle = app.clone();
                blocking(
                    app,
                    move |s| crate::manga::source_add(&handle, s, name, config),
                    |r| wrap(Msg::Added(r)),
                )
            }
            Msg::Added(Ok(row)) => {
                self.add = None;
                // Known right away, so browsing it needn't wait for the reload.
                if let Some(Ok((sources, _))) = &mut self.loaded
                    && !sources.iter().any(|s| s.id == row.id)
                {
                    sources.push(row.clone());
                }
                let name = row.name.clone();
                Task::batch([
                    self.reload(app),
                    crate::ui::notify(format!("Added {name}")),
                    Task::done(wrap(Msg::Browse(row.id))),
                ])
            }
            Msg::Added(Err(e)) => {
                if let Some(form) = &mut self.add {
                    form.saving = false;
                    form.error = Some(e.message);
                }
                Task::none()
            }

            Msg::RemoveSource(id, name) => confirm(
                "Remove source",
                &format!(
                    "Remove {name}? Its series and reading progress are removed from the library. \
                     Files and servers are not touched."
                ),
                "Remove",
                move || wrap(Msg::RemoveSourceConfirmed(id)),
            ),
            Msg::RemoveSourceConfirmed(id) => {
                if self.browse.as_ref().is_some_and(|b| b.source.id == id) {
                    self.browse = None;
                    if self.screen == Screen::Browse {
                        self.screen = Screen::Library;
                    }
                }
                if self
                    .series
                    .as_ref()
                    .is_some_and(|v| v.series.source_id == id)
                {
                    self.series = None;
                    if self.screen == Screen::Series {
                        self.screen = Screen::Library;
                    }
                }
                let handle = app.clone();
                blocking(
                    app,
                    move |s| crate::manga::source_remove(&handle, s, id),
                    Message::Done,
                )
            }

            Msg::Browse(source_id) => {
                let Some(source) = self.sources().iter().find(|s| s.id == source_id).cloned()
                else {
                    return Task::none();
                };
                let kind = source.kind.parse::<SourceKind>().ok();
                let config = serde_json::from_str::<SourceConfig>(&source.config_json).ok();
                self.browse = Some(Browse {
                    source,
                    kind,
                    config: config.clone(),
                    query: String::new(),
                    results: None,
                    loading: false,
                    ext: None,
                    ext_selected: None,
                });
                self.screen = Screen::Browse;
                let mut tasks = vec![self.run_browse(app)];
                if kind == Some(SourceKind::Suwayomi)
                    && let Some(config) = config
                {
                    let id = source_id.clone();
                    tasks.push(future(
                        app,
                        move |_| crate::manga::suwayomi_list_sources(config),
                        move |r| wrap(Msg::ExtSources(id.clone(), r)),
                    ));
                }
                Task::batch(tasks)
            }
            Msg::BrowseQuery(query) => {
                if let Some(b) = &mut self.browse {
                    b.query = query;
                }
                Task::none()
            }
            Msg::BrowseSubmit => self.run_browse(app),
            Msg::Browsed(seq, result) => {
                if seq == self.seq
                    && let Some(b) = &mut self.browse
                {
                    b.loading = false;
                    b.results = Some(result);
                }
                Task::none()
            }
            Msg::ExtSources(source_id, result) => {
                if let Some(b) = &mut self.browse
                    && b.source.id == source_id
                    && b.ext.is_none()
                {
                    b.ext = Some(result.map(|list| {
                        let mut choices = vec![ExtChoice {
                            id: String::new(),
                            label: "Server library".into(),
                        }];
                        choices.extend(list.into_iter().map(|e| ExtChoice {
                            label: if e.lang.is_empty() {
                                e.display_name
                            } else {
                                format!("{} ({})", e.display_name, e.lang)
                            },
                            id: e.id,
                        }));
                        choices
                    }));
                }
                Task::none()
            }
            Msg::ExtSelect(choice) => {
                if let Some(b) = &mut self.browse {
                    b.ext_selected = (!choice.id.is_empty()).then_some(choice);
                }
                // A server library listing doesn't need a query; an extension does.
                let has_query = self
                    .browse
                    .as_ref()
                    .is_some_and(|b| !b.query.trim().is_empty() || b.ext_selected.is_none());
                if has_query {
                    self.run_browse(app)
                } else {
                    Task::none()
                }
            }

            Msg::OpenSeries {
                source_id,
                external_id,
                title,
                cover,
            } => {
                self.series_from_browse = self.screen == Screen::Browse;
                self.screen = Screen::Series;
                self.series = None;
                self.opening = Some((title.clone(), None));
                let seq = self.next_seq();
                future(
                    app,
                    move |app| async move {
                        crate::manga::series_open(
                            &app,
                            app.state(),
                            source_id,
                            external_id,
                            title,
                            cover,
                        )
                        .await
                    },
                    move |r| wrap(Msg::SeriesOpened(seq, r)),
                )
            }
            Msg::SeriesOpened(seq, result) => {
                if seq != self.seq {
                    return Task::none();
                }
                match result {
                    Ok((series, chapters)) => {
                        self.opening = None;
                        self.series = Some(SeriesView {
                            series,
                            chapters,
                            link_query: String::new(),
                            link_results: None,
                            link_searching: false,
                            linking: false,
                        });
                    }
                    Err(e) => {
                        if let Some((_, error)) = &mut self.opening {
                            *error = Some(e);
                        }
                    }
                }
                Task::none()
            }
            Msg::SeriesRefreshed(id, result) => {
                let Some(view) = self.series.as_mut().filter(|v| v.series.id == id) else {
                    return Task::none();
                };
                match result {
                    Ok((series, fresh)) => {
                        view.series = series;
                        let fresh: HashMap<i64, LibraryChapter> =
                            fresh.into_iter().map(|c| (c.id, c)).collect();
                        // Keep the reading order; only progress changes.
                        for chapter in &mut view.chapters {
                            if let Some(f) = fresh.get(&chapter.id) {
                                *chapter = f.clone();
                            }
                        }
                    }
                    Err(_) => {
                        // Removed elsewhere.
                        self.series = None;
                        if self.screen == Screen::Series {
                            self.screen = Screen::Library;
                        }
                    }
                }
                Task::none()
            }
            Msg::Read(index) => {
                let Some(view) = &self.series else {
                    return Task::none();
                };
                if index >= view.chapters.len() {
                    return Task::none();
                }
                Task::done(Message::Page(super::Msg::OpenReader(Box::new(
                    super::reader::Open {
                        series: view.series.clone(),
                        chapters: view.chapters.clone(),
                        chapter: index,
                    },
                ))))
            }
            Msg::RemoveSeries(id, title) => confirm(
                "Remove series",
                &format!(
                    "Remove {title} from the library? Its reading progress here is forgotten."
                ),
                "Remove",
                move || wrap(Msg::RemoveSeriesConfirmed(id)),
            ),
            Msg::RemoveSeriesConfirmed(id) => {
                let handle = app.clone();
                blocking(
                    app,
                    move |s| crate::manga::series_remove(&handle, s, id),
                    |r| wrap(Msg::SeriesRemoved(r)),
                )
            }
            Msg::SeriesRemoved(result) => match result {
                Ok(()) => {
                    self.series = None;
                    self.screen = if self.series_from_browse && self.browse.is_some() {
                        Screen::Browse
                    } else {
                        Screen::Library
                    };
                    Task::none()
                }
                Err(e) => Task::done(Message::Done(Err(e))),
            },
            Msg::LinkQuery(query) => {
                if let Some(view) = &mut self.series {
                    view.link_query = query;
                }
                Task::none()
            }
            Msg::LinkSearch => {
                let seq = self.next_seq();
                let Some(view) = &mut self.series else {
                    return Task::none();
                };
                let query = view.link_query.trim().to_owned();
                let query = if query.is_empty() {
                    view.series.title.clone()
                } else {
                    query
                };
                view.link_searching = true;
                future(
                    app,
                    move |app| async move { crate::manga::manga_search(app.state(), query).await },
                    move |r| wrap(Msg::LinkResults(seq, r)),
                )
            }
            Msg::LinkResults(seq, result) => {
                if seq == self.seq
                    && let Some(view) = &mut self.series
                {
                    view.link_searching = false;
                    view.link_results = Some(result);
                }
                Task::none()
            }
            Msg::Link(manga_id) => {
                let Some(view) = &mut self.series else {
                    return Task::none();
                };
                view.linking = true;
                let series_id = view.series.id;
                let handle = app.clone();
                blocking(
                    app,
                    move |s| crate::manga::series_link_tracker(&handle, s, series_id, manga_id),
                    move |r| wrap(Msg::Linked(manga_id, r)),
                )
            }
            Msg::Linked(manga_id, result) => {
                if let Some(view) = &mut self.series {
                    view.linking = false;
                    if result.is_ok() {
                        view.series.tracker_manga_id = manga_id;
                        view.series.tracker_service = manga_id.map(|_| data.settings.sync_service);
                        view.link_results = None;
                    }
                }
                Task::done(Message::Done(result))
            }
        }
    }

    /// Lists or searches the browsed source.
    fn run_browse(&mut self, app: &AppHandle) -> Task<Message> {
        let seq = self.next_seq();
        let Some(b) = &mut self.browse else {
            return Task::none();
        };
        b.loading = true;
        let query = b.query.trim().to_owned();
        if let (Some(ext), Some(config)) = (&b.ext_selected, &b.config) {
            let config = config.clone();
            let ext_id = ext.id.clone();
            return future(
                app,
                move |_| crate::manga::suwayomi_search_source(config, ext_id, query),
                move |r| wrap(Msg::Browsed(seq, r)),
            );
        }
        let source_id = b.source.id.clone();
        let query = (!query.is_empty()).then_some(query);
        future(
            app,
            move |app| async move { crate::manga::source_browse(app.state(), source_id, query).await },
            move |r| wrap(Msg::Browsed(seq, r)),
        )
    }

    // --- Views -------------------------------------------------------------------------

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        match self.screen {
            Screen::Library => self.view_library(data),
            Screen::Browse => match &self.browse {
                Some(b) => self.view_browse(b, data),
                None => self.view_library(data),
            },
            Screen::Series => self.view_series(data),
        }
    }

    fn view_library<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let add = widgets::btn_icon(
            Icon::Plus,
            "Add source",
            (self.add.is_none()).then(|| wrap(Msg::ShowAdd)),
        );
        let mut page = column![widgets::header("Manga Library", vec![add.into()])].spacing(16);

        if let Some(form) = &self.add {
            page = page.push(add_form(form));
        }

        let (sources, series) = match &self.loaded {
            None => return widgets::page(page.push(widgets::empty("Loading…"))),
            Some(Err(e)) => return widgets::page(page.push(widgets::error_notice(&e.message))),
            Some(Ok(loaded)) => loaded,
        };

        if sources.is_empty() {
            if self.add.is_none() {
                page = page.push(
                    column![
                        widgets::empty("Add a source to get started."),
                        widgets::muted(
                            "A source is a folder of manga on this computer, or a Suwayomi, \
                             Komga, OPDS or MangaDex server."
                        )
                        .size(13),
                        widgets::primary("Add source", Some(wrap(Msg::ShowAdd))),
                    ]
                    .spacing(10),
                );
            }
            return widgets::page(page);
        }

        // Sources.
        let mut list = column![].spacing(0);
        for source in sources {
            let count = series.iter().filter(|s| s.source_id == source.id).count();
            let kind = source
                .kind
                .parse::<SourceKind>()
                .map_or_else(|_| source.kind.clone(), |k| k.display_name().to_owned());
            let line = row![
                icons::icon(source_icon(&source.kind), 16.0),
                text(source.name.clone()).font(widgets::BOLD),
                widgets::badge(kind),
                widgets::small(format::plural(count, "series", "series")),
                widgets::spacer(),
                widgets::btn_icon(
                    Icon::Search,
                    "Browse",
                    Some(wrap(Msg::Browse(source.id.clone())))
                )
                .padding([3, 10]),
                widgets::icon_button(
                    Icon::Close,
                    "Remove source",
                    Some(wrap(Msg::RemoveSource(
                        source.id.clone(),
                        source.name.clone()
                    ))),
                ),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            list = list.push(container(line).padding([6, 4]).width(Length::Fill));
            list = list.push(widgets::divider());
        }
        page = page.push(widgets::section("Sources", list));

        // Series.
        let mut filters = vec![SourceFilter {
            id: None,
            label: "All sources".into(),
        }];
        filters.extend(sources.iter().map(|s| SourceFilter {
            id: Some(s.id.clone()),
            label: s.name.clone(),
        }));
        let selected = filters
            .iter()
            .find(|f| f.id == self.filter)
            .cloned()
            .or_else(|| filters.first().cloned());
        let visible = self.visible_series();
        let head = row![
            widgets::h2("Series"),
            widgets::small(visible.len().to_string()),
            widgets::spacer(),
            widgets::select(filters, selected, |f| wrap(Msg::Filter(f))),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        page = page.push(head);

        if visible.is_empty() {
            page = page.push(widgets::empty(if series.is_empty() {
                "No series yet. Browse a source and open a series to add it."
            } else {
                "No series from this source yet."
            }));
        } else {
            let cards = visible
                .into_iter()
                .map(|s| {
                    series_card(
                        data,
                        &s.cover_url,
                        &s.title,
                        self.source_name(&s.source_id),
                        wrap(Msg::OpenSeries {
                            source_id: s.source_id.clone(),
                            external_id: s.external_id.clone(),
                            title: s.title.clone(),
                            cover: s.cover_url.clone(),
                        }),
                    )
                })
                .collect();
            page = page.push(widgets::grid(cards, data.width - 56.0, 150.0, 14.0));
        }
        widgets::page(page)
    }

    fn view_browse<'a>(&'a self, b: &'a Browse, data: &'a Data) -> Element<'a, Message> {
        let back = widgets::btn_icon(Icon::ChevronLeft, "Library", Some(wrap(Msg::Home)));
        let mut page = column![widgets::header(&b.source.name, vec![back.into()])].spacing(14);

        let placeholder = match &b.ext_selected {
            Some(ext) => format!("Search {}", ext.label),
            None => format!("Search {}", b.source.name),
        };
        let mut bar = row![
            widgets::input(&placeholder, &b.query)
                .on_input(|q| wrap(Msg::BrowseQuery(q)))
                .on_submit(wrap(Msg::BrowseSubmit))
                .width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if b.kind == Some(SourceKind::Suwayomi) {
            match &b.ext {
                None => bar = bar.push(widgets::small("Loading extensions…")),
                Some(Ok(choices)) => {
                    let selected = b.ext_selected.clone().or_else(|| choices.first().cloned());
                    bar = bar.push(
                        widgets::select(choices.as_slice(), selected, |c| wrap(Msg::ExtSelect(c)))
                            .width(260),
                    );
                }
                Some(Err(_)) => bar = bar.push(widgets::small("Extensions unavailable")),
            }
        }
        bar = bar.push(widgets::primary(
            "Search",
            (!b.loading).then(|| wrap(Msg::BrowseSubmit)),
        ));
        page = page.push(bar);
        if let Some(Err(e)) = &b.ext {
            page = page.push(widgets::small(format!(
                "Couldn't list this server's extensions: {}",
                e.message
            )));
        }

        match &b.results {
            _ if b.loading => page = page.push(widgets::empty("Loading…")),
            None => {}
            Some(Err(e)) => {
                page = page.push(
                    row![
                        widgets::error_notice(&e.message),
                        widgets::btn("Try again", Some(wrap(Msg::BrowseSubmit))),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                );
            }
            Some(Ok(results)) if results.is_empty() => {
                page = page.push(widgets::empty(if b.query.trim().is_empty() {
                    "Nothing here yet. Try a search."
                } else {
                    "No series found."
                }));
            }
            Some(Ok(results)) => {
                let cards = results
                    .iter()
                    .map(|r| {
                        let cover = summary_cover(r);
                        let detail = match r.unread_count {
                            Some(n) if n > 0 => format!("{n} unread"),
                            _ if r.in_library => "In library".into(),
                            _ => String::new(),
                        };
                        series_card(
                            data,
                            &cover,
                            &r.title,
                            detail,
                            wrap(Msg::OpenSeries {
                                source_id: r.source_id.clone(),
                                external_id: r.id.clone(),
                                title: r.title.clone(),
                                cover: cover.clone(),
                            }),
                        )
                    })
                    .collect();
                page = page.push(widgets::grid(cards, data.width - 56.0, 150.0, 14.0));
            }
        }
        widgets::page(page)
    }

    fn view_series<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let back_label = if self.series_from_browse && self.browse.is_some() {
            "Back"
        } else {
            "Library"
        };
        let back_to = if self.series_from_browse && self.browse.is_some() {
            Screen::Browse
        } else {
            Screen::Library
        };
        let back = widgets::btn_icon(
            Icon::ChevronLeft,
            back_label,
            Some(match back_to {
                Screen::Browse => wrap(Msg::BrowseBack),
                _ => wrap(Msg::Home),
            }),
        );

        let Some(view) = &self.series else {
            let (title, error) = match &self.opening {
                Some((title, error)) => (title.as_str(), error.as_ref()),
                None => ("Series", None),
            };
            let page = column![widgets::header(title, vec![back.into()])].spacing(14);
            let page = match error {
                Some(e) => page.push(widgets::error_notice(&e.message)),
                None => page.push(widgets::empty("Loading chapters…")),
            };
            return widgets::page(page);
        };
        let series = &view.series;
        let chapters = &view.chapters;

        let read = chapters.iter().filter(|c| c.completed).count();
        let resume = resume_index(chapters);
        let started = chapters.iter().any(|c| c.completed || c.read_page > 0);

        let mut actions = row![].spacing(8).align_y(Alignment::Center);
        if let Some(index) = resume {
            let label = if started {
                format!("Continue · {}", chapter_label(&chapters[index], index))
            } else {
                "Start reading".into()
            };
            actions = actions.push(
                button(
                    row![
                        icons::colored(Icon::Play, 15.0, |t| t.accent_text),
                        text(label)
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([5, 14])
                .style(theme::primary)
                .on_press(wrap(Msg::Read(index))),
            );
            if started {
                actions = actions.push(widgets::btn("Read from start", Some(wrap(Msg::Read(0)))));
            }
        }
        actions = actions.push(widgets::danger(
            "Remove from library",
            Some(wrap(Msg::RemoveSeries(series.id, series.title.clone()))),
        ));

        let ratio = if chapters.is_empty() {
            0.0
        } else {
            read as f32 / chapters.len() as f32
        };
        let info = column![
            widgets::h1(series.title.clone()),
            widgets::muted(self.source_name(&series.source_id)),
            widgets::small(format!(
                "{} · {} read",
                format::plural(chapters.len(), "chapter", "chapters"),
                read
            )),
            container(widgets::progress(ratio, 0.0, 6.0)).width(260),
            actions,
            self.view_link(view, data),
        ]
        .spacing(10)
        .width(Length::Fill);

        let top = row![cover(data, &series.cover_url, &series.title, 180.0), info].spacing(24);
        let mut page = column![
            row![widgets::spacer(), back].align_y(Alignment::Center),
            top
        ]
        .spacing(16);

        let mut list = column![].spacing(0);
        if chapters.is_empty() {
            list = list.push(widgets::empty("This series has no chapters."));
        }
        for (index, chapter) in chapters.iter().enumerate() {
            let status: Element<'a, Message> = if chapter.completed {
                row![
                    icons::colored(Icon::Check, 14.0, |t| t.success),
                    text("Read").size(12).style(theme::success)
                ]
                .spacing(4)
                .align_y(Alignment::Center)
                .into()
            } else if chapter.read_page > 0 {
                let label = if chapter.page_count > 0 {
                    format!("Page {} of {}", chapter.read_page, chapter.page_count)
                } else {
                    format!("Page {}", chapter.read_page)
                };
                text(label).size(12).style(theme::accent).into()
            } else {
                text("Unread").size(12).style(theme::faint).into()
            };
            let mut detail = Vec::new();
            if !chapter.scanlator.is_empty() {
                detail.push(chapter.scanlator.clone());
            }
            if chapter.page_count > 0 {
                detail.push(format::plural(chapter.page_count as usize, "page", "pages"));
            }
            let title = text(chapter_label(chapter, index));
            let title = if chapter.completed {
                title.style(theme::muted)
            } else {
                title
            };
            let line = row![
                column![title, widgets::small(detail.join(" · "))]
                    .spacing(2)
                    .width(Length::Fill),
                status,
            ]
            .spacing(12)
            .align_y(Alignment::Center);
            list = list.push(
                button(container(line).padding([6, 4]).width(Length::Fill))
                    .padding(0)
                    .style(theme::plain)
                    .on_press(wrap(Msg::Read(index))),
            );
            list = list.push(widgets::divider());
        }
        page = page.push(widgets::section("Chapters", list));
        widgets::page(page)
    }

    fn view_link<'a>(&'a self, view: &'a SeriesView, data: &'a Data) -> Element<'a, Message> {
        let service = match data.settings.sync_service {
            patchouli_core::ServiceId::AniList => "AniList",
            patchouli_core::ServiceId::MyAnimeList => "MyAnimeList",
            patchouli_core::ServiceId::Kitsu => "Kitsu",
        };
        let mut col = column![widgets::label("Tracker")].spacing(8);
        if let Some(id) = view.series.tracker_manga_id {
            let linked_to = match view.series.tracker_service {
                Some(patchouli_core::ServiceId::AniList) => "AniList",
                Some(patchouli_core::ServiceId::MyAnimeList) => "MyAnimeList",
                Some(patchouli_core::ServiceId::Kitsu) => "Kitsu",
                None => service,
            };
            col = col.push(
                row![
                    text(format!("Linked to {linked_to} #{id}")),
                    widgets::link("Unlink", wrap(Msg::Link(None))),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
            col = col.push(widgets::small(
                "Finishing a chapter updates your progress there.",
            ));
            return col.into();
        }
        col = col.push(
            row![
                widgets::input(
                    &format!("Search {service} for this manga"),
                    &view.link_query
                )
                .on_input(|q| wrap(Msg::LinkQuery(q)))
                .on_submit(wrap(Msg::LinkSearch))
                .width(320),
                widgets::btn(
                    if view.link_searching {
                        "Searching…"
                    } else {
                        "Find"
                    },
                    (!view.link_searching).then(|| wrap(Msg::LinkSearch)),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        match &view.link_results {
            None => {
                col = col.push(widgets::small(format!(
                    "Link this series to {service} to update your manga list as you read."
                )));
            }
            Some(Err(e)) => col = col.push(widgets::error_notice(&e.message)),
            Some(Ok(results)) if results.is_empty() => {
                col = col.push(widgets::small("No matches."));
            }
            Some(Ok(results)) => {
                let lang = data.settings.app_title_language;
                let mut list = column![].spacing(4);
                for manga in results.iter().take(8) {
                    let title = manga.preferred_title(lang).to_owned();
                    let mut detail = Vec::new();
                    if manga.chapters > 0 {
                        detail.push(format::plural(
                            manga.chapters as usize,
                            "chapter",
                            "chapters",
                        ));
                    }
                    if manga.date_started.year > 0 {
                        detail.push(manga.date_started.year.to_string());
                    }
                    list = list.push(
                        row![
                            widgets::poster(&data.posters, &manga.image_url, &title, 36.0),
                            column![
                                text(title).font(widgets::BOLD).size(13),
                                widgets::small(detail.join(" · ")),
                            ]
                            .spacing(2)
                            .width(Length::Fill),
                            widgets::btn(
                                "Link",
                                (!view.linking).then(|| wrap(Msg::Link(Some(manga.id)))),
                            )
                            .padding([3, 10]),
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center),
                    );
                }
                col = col.push(container(list).max_width(520));
            }
        }
        col.into()
    }
}

// --- Pieces ------------------------------------------------------------------------

fn add_form<'a>(form: &'a AddForm) -> Element<'a, Message> {
    let field = |f: Field| move |v: String| wrap(Msg::AddField(f, v));
    let kind = form.kind.0;
    let mut col = column![
        row![
            widgets::h3("Add source"),
            widgets::spacer(),
            widgets::icon_button(Icon::Close, "Cancel", Some(wrap(Msg::CancelAdd))),
        ]
        .align_y(Alignment::Center),
        widgets::field(
            "Type",
            widgets::select(&KINDS[..], Some(form.kind), |k| wrap(Msg::AddKind(k))),
            None,
        ),
        widgets::field(
            "Name",
            widgets::input(kind.display_name(), &form.name).on_input(field(Field::Name)),
            Some("Optional."),
        ),
    ]
    .spacing(12);

    match kind {
        SourceKind::Local => {
            col = col.push(widgets::field(
                "Folder",
                row![
                    widgets::input("C:\\Manga", &form.path)
                        .on_input(field(Field::Path))
                        .width(Length::Fill),
                    widgets::btn_icon(Icon::Folder, "Browse…", Some(wrap(Msg::PickFolder))),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                Some("One subfolder or archive per series; CBZ, CBR, ZIP, RAR, 7z, PDF and EPUB work."),
            ));
        }
        SourceKind::MangaDex => {
            col = col.push(widgets::field(
                "Language",
                widgets::input("en", &form.language)
                    .on_input(field(Field::Language))
                    .width(120),
                Some("Chapters in this language are listed."),
            ));
            col = col.push(widgets::field(
                "",
                widgets::toggle(
                    "Data saver",
                    Some("Smaller, compressed pages."),
                    form.data_saver,
                    Some(Box::new(|on| wrap(Msg::AddDataSaver(on)))),
                ),
                None,
            ));
        }
        SourceKind::MangaFire => {
            col = col.push(widgets::field(
                "Language",
                widgets::input("en", &form.language)
                    .on_input(field(Field::Language))
                    .width(120),
                Some("One of en, es, es-419, fr, ja, pt, pt-BR."),
            ));
        }
        SourceKind::MangaKatana | SourceKind::Atsumaru => {
            col = col.push(widgets::field(
                "",
                widgets::muted("Reads the website directly. Nothing to set up."),
                None,
            ));
        }
        SourceKind::Suwayomi | SourceKind::Opds | SourceKind::Komga => {
            let example = match kind {
                SourceKind::Suwayomi => "http://localhost:4567",
                SourceKind::Komga => "http://localhost:25600",
                _ => "https://example.com/opds",
            };
            col = col.push(widgets::field(
                "Address",
                widgets::input(example, &form.url).on_input(field(Field::Url)),
                None,
            ));
            col = col.push(widgets::field(
                "Sign-in",
                widgets::select(&AUTH_MODES[..], Some(form.auth), |m| wrap(Msg::AddAuth(m))),
                None,
            ));
            match form.auth {
                AuthMode::None => {}
                AuthMode::Basic => {
                    col = col.push(widgets::field(
                        "Username",
                        widgets::input("", &form.username).on_input(field(Field::Username)),
                        None,
                    ));
                    col = col.push(widgets::field(
                        "Password",
                        widgets::input("", &form.password)
                            .secure(true)
                            .on_input(field(Field::Password)),
                        None,
                    ));
                }
                AuthMode::Bearer => {
                    col = col.push(widgets::field(
                        "Token",
                        widgets::input("", &form.token)
                            .secure(true)
                            .on_input(field(Field::Token)),
                        None,
                    ));
                }
                AuthMode::ApiKey => {
                    col = col.push(widgets::field(
                        "API key",
                        widgets::input("", &form.api_key)
                            .secure(true)
                            .on_input(field(Field::ApiKey)),
                        Some("Sent as the X-API-Key header (Komga)."),
                    ));
                }
            }
        }
    }

    if let Some(e) = &form.error {
        col = col.push(widgets::error_notice(e));
    }
    col = col.push(
        row![
            widgets::spacer(),
            widgets::ghost("Cancel", Some(wrap(Msg::CancelAdd))),
            widgets::primary(
                if form.saving {
                    "Adding…"
                } else {
                    "Add source"
                },
                (!form.saving).then(|| wrap(Msg::SubmitAdd)),
            ),
        ]
        .spacing(8),
    );
    widgets::panel(col).width(Length::Fill).into()
}

fn source_icon(kind: &str) -> Icon {
    match kind.parse::<SourceKind>() {
        Ok(SourceKind::Local) => Icon::Folder,
        _ => Icon::Shelf,
    }
}

fn is_http(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// A summary's cover: its URL, or its local file.
fn summary_cover(summary: &SeriesSummary) -> String {
    summary
        .cover_url
        .clone()
        .or_else(|| summary.cover_path.as_ref().map(|p| p.display().to_string()))
        .unwrap_or_default()
}

/// A cover from the poster cache (http), a local file, or the title's initial.
fn cover<'a>(data: &Data, src: &str, title: &str, width: f32) -> Element<'a, Message> {
    if src.is_empty() || is_http(src) {
        return widgets::poster(&data.posters, src, title, width);
    }
    let path = src.strip_prefix("file://").unwrap_or(src);
    container(stack![
        widgets::poster(&data.posters, "", title, width),
        image(image::Handle::from_path(path))
            .width(Length::Fill)
            .height(Length::Fill)
            .content_fit(iced::ContentFit::Cover)
            .border_radius(8),
    ])
    .width(Length::Fixed(width))
    .height(Length::Fixed(width * 1.5))
    .clip(true)
    .into()
}

fn series_card<'a>(
    data: &Data,
    cover_src: &str,
    title: &str,
    detail: String,
    on_press: Message,
) -> Element<'a, Message> {
    let open = button(
        container(
            column![
                cover(data, cover_src, title, CARD_WIDTH),
                text(title.to_owned()).font(widgets::BOLD).size(13),
                widgets::small(detail),
            ]
            .spacing(6),
        )
        .width(CARD_WIDTH)
        .height(CARD_WIDTH * 1.5 + 58.0)
        .clip(true),
    )
    .padding(0)
    .style(theme::bare)
    .on_press(on_press);
    open.into()
}

/// `12`, or `12.5`.
fn format_number(n: f32) -> String {
    if n.fract() == 0.0 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// `Vol. 2 Ch. 12 · Title`, or the title, or `Chapter 3`.
fn chapter_label(chapter: &LibraryChapter, index: usize) -> String {
    let mut label = String::new();
    if let Some(volume) = chapter.volume_num {
        label.push_str(&format!("Vol. {volume}"));
    }
    if let Some(number) = chapter.chapter_num {
        if !label.is_empty() {
            label.push(' ');
        }
        label.push_str(&format!("Ch. {}", format_number(number)));
    }
    let title = chapter.title.trim();
    if !title.is_empty() && title != label {
        if label.is_empty() {
            label = title.to_owned();
        } else {
            label.push_str(" · ");
            label.push_str(title);
        }
    }
    if label.is_empty() {
        label = format!("Chapter {}", index + 1);
    }
    label
}

/// The chapter to continue from: the last one read if unfinished, else the one
/// after it, else the first unread chapter.
fn resume_index(chapters: &[LibraryChapter]) -> Option<usize> {
    if chapters.is_empty() {
        return None;
    }
    let last = chapters
        .iter()
        .enumerate()
        .filter(|(_, c)| c.last_read_at > 0)
        .max_by_key(|(_, c)| c.last_read_at);
    if let Some((index, chapter)) = last {
        if !chapter.completed {
            return Some(index);
        }
        if let Some(next) = (index + 1..chapters.len()).find(|&i| !chapters[i].completed) {
            return Some(next);
        }
    }
    Some(chapters.iter().position(|c| !c.completed).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(num: f32, completed: bool, last_read_at: i64) -> LibraryChapter {
        LibraryChapter {
            chapter_num: Some(num),
            completed,
            last_read_at,
            ..LibraryChapter::default()
        }
    }

    #[test]
    fn resumes_where_reading_stopped() {
        assert_eq!(resume_index(&[]), None);
        let fresh = [chapter(1.0, false, 0), chapter(2.0, false, 0)];
        assert_eq!(resume_index(&fresh), Some(0));
        let midway = [
            chapter(1.0, true, 10),
            chapter(2.0, false, 20),
            chapter(3.0, false, 0),
        ];
        assert_eq!(resume_index(&midway), Some(1));
        let finished_one = [
            chapter(1.0, true, 10),
            chapter(2.0, true, 30),
            chapter(3.0, false, 0),
        ];
        assert_eq!(resume_index(&finished_one), Some(2));
        let all_read = [chapter(1.0, true, 10), chapter(2.0, true, 30)];
        assert_eq!(resume_index(&all_read), Some(0));
    }

    #[test]
    fn labels_chapters() {
        let mut c = chapter(12.0, false, 0);
        assert_eq!(chapter_label(&c, 0), "Ch. 12");
        c.chapter_num = Some(12.5);
        c.volume_num = Some(3);
        c.title = "The Hunt".into();
        assert_eq!(chapter_label(&c, 0), "Vol. 3 Ch. 12.5 · The Hunt");
        let bare = LibraryChapter::default();
        assert_eq!(chapter_label(&bare, 4), "Chapter 5");
    }

    #[test]
    fn local_source_needs_a_folder() {
        let form = AddForm::default();
        assert!(form.config().is_err());
        let form = AddForm {
            path: "C:\\Manga".into(),
            ..AddForm::default()
        };
        let config = form.config().unwrap();
        assert_eq!(config.kind, SourceKind::Local);
        assert!(config.id.is_empty());
    }

    #[test]
    fn remote_source_carries_auth() {
        let form = AddForm {
            kind: Kind(SourceKind::Komga),
            url: "http://localhost:25600".into(),
            auth: AuthMode::ApiKey,
            api_key: "abc".into(),
            ..AddForm::default()
        };
        let config = form.config().unwrap();
        assert_eq!(config.base_url.as_deref(), Some("http://localhost:25600"));
        assert!(matches!(config.auth, AuthConfig::ApiKey { ref key, .. } if key == "abc"));
        let missing = AddForm {
            kind: Kind(SourceKind::Suwayomi),
            ..AddForm::default()
        };
        assert!(missing.config().is_err());
    }
}
