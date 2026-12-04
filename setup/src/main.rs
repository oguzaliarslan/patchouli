//! Patchouli's setup window.
//!
//! The window is ours (iced); the actual install is done by the NSIS
//! installer embedded in this exe, run silently. That keeps the uninstall
//! entry, shortcuts and the auto-updater (which downloads the NSIS installer)
//! working the same way.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    fs,
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

use iced::futures::{SinkExt, Stream};
use iced::widget::{
    Space, button, center, checkbox, column, container, image, mouse_area, pin, progress_bar, row,
    stack, svg, text, text_input,
};
use iced::{
    Alignment, Background, Border, Color, Element, Font, Length, Point, Size, Subscription, Task,
    Theme, keyboard, window,
};
use windows::Win32::{
    Foundation::HANDLE,
    System::Threading::{GetProcessIoCounters, IO_COUNTERS},
};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

const PAYLOAD: &[u8] = include_bytes!(env!("PATCHOULI_PAYLOAD"));
const PAYLOAD_BYTES: &str = env!("PATCHOULI_PAYLOAD_BYTES");
const VERSION: &str = env!("CARGO_PKG_VERSION");
const PRODUCT: &str = "Patchouli";
const MAIN_BINARY: &str = "patchouli.exe";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Patchouli";
const LEAF: &[u8] = include_bytes!("../leaf.png");
const WIDTH: f32 = 560.0;
const HEIGHT: f32 = 400.0;

const FONT: Font = Font::with_name("Segoe UI");
const BOLD: Font = Font {
    weight: iced::font::Weight::Semibold,
    ..FONT
};

// --- Install -------------------------------------------------------------------

struct Existing {
    dir: String,
    version: String,
}

fn existing_install() -> Option<Existing> {
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(UNINSTALL_KEY)
        .ok()?;
    let dir: String = key.get_value("InstallLocation").ok()?;
    let version: String = key.get_value("DisplayVersion").unwrap_or_default();
    Some(Existing {
        dir: dir.trim_matches('"').to_string(),
        version,
    })
}

fn desktop_shortcut() -> Option<PathBuf> {
    let profile = std::env::var_os("USERPROFILE")?;
    Some(
        Path::new(&profile)
            .join("Desktop")
            .join(format!("{PRODUCT}.lnk")),
    )
}

/// True when the installed app is running: Windows won't let us open a
/// running exe for writing.
fn is_running(dir: &str) -> bool {
    let exe = Path::new(dir).join(MAIN_BINARY);
    exe.exists() && fs::OpenOptions::new().write(true).open(&exe).is_err()
}

#[derive(Debug, Clone)]
enum Install {
    Progress(f32, String),
    Finished(Result<(), String>),
}

/// Runs the install on a thread, reporting progress.
fn install(dir: PathBuf, desktop: bool) -> impl Stream<Item = Install> {
    iced::stream::channel(64, async move |mut output| {
        let (sender, mut receiver) = iced::futures::channel::mpsc::unbounded();
        thread::spawn(move || {
            let report = |percent: f32, file: String| {
                let _ = sender.unbounded_send(Install::Progress(percent, file));
            };
            let result = run_install(&dir, desktop, &report);
            let _ = sender.unbounded_send(Install::Finished(result));
        });
        while let Some(event) = iced::futures::StreamExt::next(&mut receiver).await {
            let _ = output.send(event).await;
        }
    })
}

fn run_install(dir: &Path, desktop: bool, report: &dyn Fn(f32, String)) -> Result<(), String> {
    let temp =
        tempfile::tempdir().map_err(|e| format!("Couldn't create a temporary folder: {e}"))?;
    let setup = temp.path().join(format!("{PRODUCT}-setup.exe"));
    fs::write(&setup, PAYLOAD).map_err(|e| format!("Couldn't unpack the installer: {e}"))?;

    let clock = Instant::now();
    let expected = PAYLOAD_BYTES.parse::<u64>().unwrap_or(0);

    // NSIS wants /D last and unquoted, even with spaces, so pass it raw.
    let mut child = Command::new(&setup)
        .arg("/S")
        .raw_arg(format!("/D={}", dir.display()))
        .spawn()
        .map_err(|e| format!("Couldn't start the installer: {e}"))?;

    // Progress = bytes the NSIS process has written so far. (File times are
    // no use: NSIS gives installed files the timestamps they were built with.)
    let mut shown = 0.0_f64;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        let written = bytes_written(&child);
        let percent = if expected > 0 {
            written as f64 / expected as f64 * 100.0
        } else {
            // No size to go on: ease towards the end over ~20 s.
            100.0 * (1.0 - (-clock.elapsed().as_secs_f64() / 8.0).exp())
        };
        shown = shown.max(percent.min(97.0));
        let file = if expected > 0 && written > 0 {
            format!(
                "Copying files · {} of {}",
                megabytes(written.min(expected)),
                megabytes(expected)
            )
        } else {
            "Copying files".to_string()
        };
        report(shown as f32, file);
        thread::sleep(Duration::from_millis(120));
    };

    if !status.success() {
        let code = status.code().unwrap_or(-1);
        return Err(match code {
            1 => "The installer was cancelled.".into(),
            2 => format!(
                "The installer stopped. A newer {PRODUCT} may already be installed, \
                 or the folder isn't writable."
            ),
            _ => format!("The installer stopped with code {code}."),
        });
    }

    // Silent NSIS always makes a desktop shortcut; drop it if unticked.
    if !desktop && let Some(link) = desktop_shortcut() {
        let _ = fs::remove_file(link);
    }
    report(100.0, String::new());
    Ok(())
}

/// Bytes the process has written to disk (and anything else) since it started.
fn bytes_written(child: &Child) -> u64 {
    let mut counters = IO_COUNTERS::default();
    let handle = HANDLE(child.as_raw_handle());
    // SAFETY: `handle` belongs to `child`, which is alive for this call.
    match unsafe { GetProcessIoCounters(handle, &mut counters) } {
        Ok(()) => counters.WriteTransferCount,
        Err(_) => 0,
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_048_576.0)
}

fn launch(dir: &str) -> Result<(), String> {
    Command::new(Path::new(dir).join(MAIN_BINARY))
        .current_dir(dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Couldn't open {PRODUCT}: {e}"))
}

/// "0.2.0" vs "0.1.0".
fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parts = |s: &str| -> Vec<u64> {
        s.split(['.', '-'])
            .map(|n| n.parse().unwrap_or(0))
            .collect()
    };
    let (pa, pb) = (parts(a), parts(b));
    for i in 0..pa.len().max(pb.len()) {
        let ord = pa.get(i).unwrap_or(&0).cmp(pb.get(i).unwrap_or(&0));
        if ord.is_ne() {
            return ord;
        }
    }
    std::cmp::Ordering::Equal
}

// --- Window --------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Welcome,
    Running,
    Progress,
    Done,
    Error,
}

#[derive(Debug, Clone)]
enum Message {
    Window(Option<window::Id>),
    Mode(iced::theme::Mode),
    Frame(Instant),
    Drag,
    Minimize,
    Close,
    Install,
    Back,
    ToggleOptions,
    Dir(String),
    Desktop(bool),
    Browse,
    Browsed(Option<String>),
    Event(Install),
    Open,
    Escape,
}

struct Setup {
    window: Option<window::Id>,
    dark: bool,
    screen: Screen,
    dir: String,
    desktop: bool,
    options: bool,
    installing: bool,
    percent: f32,
    file: String,
    error: String,
    /// The welcome screen's button and note, from what's installed.
    action: &'static str,
    note: Option<(String, bool)>,
    updating: bool,
    downgrade: bool,
    started: Instant,
    now: Instant,
    leaf: image::Handle,
}

impl Setup {
    fn new() -> (Self, Task<Message>) {
        let existing = existing_install();
        let default_dir = std::env::var("LOCALAPPDATA")
            .map(|d| Path::new(&d).join(PRODUCT).display().to_string())
            .unwrap_or_default();
        let mut setup = Self {
            window: None,
            dark: false,
            screen: Screen::Welcome,
            dir: existing
                .as_ref()
                .map(|e| e.dir.clone())
                .filter(|d| !d.is_empty())
                .unwrap_or(default_dir),
            desktop: true,
            options: false,
            installing: false,
            percent: 0.0,
            file: String::new(),
            error: String::new(),
            action: "Install",
            note: None,
            updating: false,
            downgrade: false,
            started: Instant::now(),
            now: Instant::now(),
            leaf: image::Handle::from_bytes(LEAF),
        };
        if PAYLOAD.is_empty() {
            setup.note = Some((
                "Development build: there's no installer inside, so Install won't do anything."
                    .into(),
                true,
            ));
        } else if let Some(existing) = existing {
            // Keep a missing desktop shortcut missing on updates.
            setup.desktop = desktop_shortcut().is_some_and(|p| p.exists());
            let installed = if existing.version.is_empty() {
                "0"
            } else {
                &existing.version
            };
            match compare_versions(VERSION, installed) {
                std::cmp::Ordering::Greater => {
                    setup.action = "Update";
                    setup.updating = true;
                    setup.note = Some((
                        format!(
                            "Updates {} to {VERSION}. Your library and settings stay as they are.",
                            existing.version
                        ),
                        false,
                    ));
                }
                std::cmp::Ordering::Equal => {
                    setup.action = "Reinstall";
                    setup.note = Some((
                        format!("Version {} is already installed.", existing.version),
                        false,
                    ));
                }
                std::cmp::Ordering::Less => {
                    setup.downgrade = true;
                    setup.note = Some((
                        format!(
                            "A newer version ({}) is already installed. Setup won't replace it with an older one.",
                            existing.version
                        ),
                        true,
                    ));
                }
            }
        }
        (
            setup,
            Task::batch([
                window::latest().map(Message::Window),
                iced::system::theme().map(Message::Mode),
            ]),
        )
    }

    fn close(&self) -> Task<Message> {
        iced::exit()
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Window(id) => self.window = id,
            Message::Mode(mode) => self.dark = mode == iced::theme::Mode::Dark,
            Message::Frame(now) => self.now = now,
            Message::Drag => return self.window.map_or_else(Task::none, window::drag),
            Message::Minimize => {
                return self
                    .window
                    .map_or_else(Task::none, |id| window::minimize(id, true));
            }
            Message::Close if !self.installing => return self.close(),
            Message::Close => {}
            Message::Escape if !self.installing => return self.close(),
            Message::Escape => {}
            Message::Back => self.screen = Screen::Welcome,
            Message::ToggleOptions => self.options = !self.options,
            Message::Dir(dir) => self.dir = dir,
            Message::Desktop(on) => self.desktop = on,
            Message::Browse => {
                let mut dialog = rfd::AsyncFileDialog::new();
                if let Some(parent) = Path::new(&self.dir).parent().filter(|p| p.is_dir()) {
                    dialog = dialog.set_directory(parent);
                }
                return Task::perform(dialog.pick_folder(), |folder| {
                    // A chosen parent like `D:\Apps` becomes `D:\Apps\Patchouli`.
                    Message::Browsed(folder.map(|f| {
                        let mut dir = f.path().to_path_buf();
                        if dir
                            .file_name()
                            .is_none_or(|n| !n.eq_ignore_ascii_case(PRODUCT))
                        {
                            dir.push(PRODUCT);
                        }
                        dir.display().to_string()
                    }))
                });
            }
            Message::Browsed(dir) => {
                if let Some(dir) = dir {
                    self.dir = dir;
                }
            }
            Message::Install => {
                if self.installing {
                    return Task::none();
                }
                if self.downgrade {
                    self.fail(
                        "A newer version is already installed. Uninstall it first if you want an older version."
                            .into(),
                    );
                    return Task::none();
                }
                let dir = self.dir.trim().to_owned();
                if dir.is_empty() {
                    self.options = true;
                    return Task::none();
                }
                if is_running(&dir) {
                    self.screen = Screen::Running;
                    return Task::none();
                }
                if PAYLOAD.is_empty() {
                    self.fail("This is a development build with no installer inside.".into());
                    return Task::none();
                }
                let path = PathBuf::from(&dir);
                if !path.is_absolute() {
                    self.fail("Choose a full folder path, like C:\\Apps\\Patchouli.".into());
                    return Task::none();
                }
                self.installing = true;
                self.percent = 0.0;
                self.file = "Getting ready…".into();
                self.screen = Screen::Progress;
                return Task::run(install(path, self.desktop), Message::Event);
            }
            Message::Event(Install::Progress(percent, file)) => {
                self.percent = percent.clamp(0.0, 100.0);
                self.file = if file.is_empty() {
                    "Finishing up…".into()
                } else {
                    file
                };
            }
            Message::Event(Install::Finished(result)) => {
                self.installing = false;
                match result {
                    Ok(()) => {
                        self.percent = 100.0;
                        self.screen = Screen::Done;
                    }
                    Err(e) => self.fail(e),
                }
            }
            Message::Open => match launch(self.dir.trim()) {
                Ok(()) => return self.close(),
                Err(e) => self.fail(e),
            },
        }
        Task::none()
    }

    fn fail(&mut self, message: String) {
        self.error = message;
        self.screen = Screen::Error;
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            window::frames().map(Message::Frame),
            window::close_requests().map(|_| Message::Close),
            iced::system::theme_changes().map(Message::Mode),
            keyboard::listen().filter_map(|event| match event {
                keyboard::Event::KeyPressed {
                    key: keyboard::Key::Named(keyboard::key::Named::Escape),
                    ..
                } => Some(Message::Escape),
                _ => None,
            }),
        ])
    }

    fn colors(&self) -> &'static Colors {
        if self.dark { &DARK } else { &LIGHT }
    }

    fn view(&self) -> Element<'_, Message> {
        let c = self.colors();
        let card = container(self.card())
            .padding([22, 22])
            .width(340)
            .style(move |_| container::Style {
                background: Some(c.card.into()),
                text_color: Some(c.text),
                border: Border {
                    color: c.card_border,
                    width: 1.0,
                    radius: 14.0.into(),
                },
                shadow: iced::Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.18),
                    offset: iced::Vector::new(0.0, 10.0),
                    blur_radius: 30.0,
                },
                snap: true,
            });
        let chrome = |icon: &'static str, message: Message| {
            let svg = svg(svg::Handle::from_memory(icon.as_bytes()))
                .width(12)
                .height(12)
                .style(move |_, _| svg::Style {
                    color: Some(c.chrome),
                });
            button(center(svg))
                .width(32)
                .height(28)
                .padding(0)
                .style(move |_, status| button::Style {
                    background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                        .then(|| c.chrome_hover.into()),
                    border: iced::border::rounded(6),
                    ..button::Style::default()
                })
                .on_press(message)
        };
        let mut controls = row![chrome(MINIMIZE, Message::Minimize)].spacing(2);
        if self.screen != Screen::Progress {
            controls = controls.push(chrome(CLOSE, Message::Close));
        }
        let titlebar = mouse_area(
            container(row![Space::new().width(Length::Fill), controls])
                .padding([6, 6])
                .height(40)
                .width(Length::Fill),
        )
        .on_press(Message::Drag);
        let page = column![
            titlebar,
            center(card).height(Length::Fill),
            container(
                text(format!("Version {VERSION}"))
                    .size(11)
                    .color(c.text_soft)
            )
            .center_x(Length::Fill)
            .padding([8, 0]),
        ];
        let scene = container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Gradient(
                    iced::gradient::Linear::new(std::f32::consts::PI)
                        .add_stop(0.0, c.scene_top)
                        .add_stop(0.55, c.scene_mid)
                        .add_stop(1.0, c.scene_low)
                        .into(),
                )),
                ..Default::default()
            });
        stack![scene, self.leaves(), page].into()
    }

    /// Falling pixel leaves. Sizes are whole multiples of the 32 px sprite.
    fn leaves(&self) -> Element<'_, Message> {
        const COUNT: usize = 11;
        let elapsed = self.now.duration_since(self.started).as_secs_f32();
        let mut layer = stack![Space::new().width(Length::Fill).height(Length::Fill)];
        for i in 0..COUNT {
            let size = if i % 4 == 0 { 32.0 } else { 16.0 };
            let duration = 11.0 + ((i * 7) % 9) as f32;
            let t = ((elapsed + i as f32 * 1.9) % duration) / duration;
            let sway = if i % 2 == 1 { 24.0 } else { -24.0 };
            let base_x = (i as f32 / COUNT as f32) * WIDTH + if i % 2 == 1 { 17.0 } else { -11.0 };
            let x = base_x + sway * (t * std::f32::consts::TAU).sin();
            let y = -40.0 + t * (HEIGHT + 80.0);
            layer = layer.push(
                pin(image(self.leaf.clone())
                    .width(size)
                    .height(size)
                    .filter_method(image::FilterMethod::Nearest)
                    .opacity(if size == 32.0 { 0.55_f32 } else { 0.35 }))
                .position(Point::new(x, y)),
            );
        }
        layer.into()
    }

    fn card(&self) -> Element<'_, Message> {
        let c = self.colors();
        let compact = self.options && !self.downgrade && self.screen == Screen::Welcome;
        let logo_size = if compact { 32.0 } else { 64.0 };
        let logo = image(self.leaf.clone())
            .width(logo_size)
            .height(logo_size)
            .filter_method(image::FilterMethod::Nearest);
        let sub = |s: String| text(s).color(c.text_soft).align_x(Alignment::Center);
        let content: Element<'_, Message> = match self.screen {
            Screen::Welcome => {
                let mut col = column![text(PRODUCT).size(22).font(BOLD)]
                    .spacing(8)
                    .align_x(Alignment::Center);
                if !compact {
                    col = col.push(sub("A quiet tracker for the anime you watch".into()));
                }
                if let Some((note, warn)) = &self.note {
                    col = col.push(
                        text(note.clone())
                            .size(12)
                            .color(if *warn { c.danger } else { c.text_soft })
                            .align_x(Alignment::Center),
                    );
                }
                if self.downgrade {
                    col = col.push(secondary(c, "Close", Message::Close));
                } else {
                    col = col.push(primary(c, self.action, Message::Install)).push(
                        button(text(if self.options { "Hide options" } else { "Options" }).size(12))
                            .style(move |_, _| button::Style {
                                text_color: c.text_soft,
                                ..button::Style::default()
                            })
                            .on_press(Message::ToggleOptions),
                    );
                    if self.options {
                        col = col.push(
                            column![
                                text("Install folder").size(12).color(c.text_soft),
                                row![
                                    text_input("", &self.dir)
                                        .size(12)
                                        .padding([6, 8])
                                        .on_input(Message::Dir)
                                        .style(move |_, status| field(c, status)),
                                    secondary(c, "Browse", Message::Browse).padding([4, 10]),
                                ]
                                .spacing(6)
                                .align_y(Alignment::Center),
                                checkbox(self.desktop)
                                    .label("Desktop shortcut")
                                    .on_toggle(Message::Desktop)
                                    .size(15)
                                    .style(move |_, status| check(c, status)),
                            ]
                            .spacing(6)
                            .width(Length::Fill),
                        );
                    }
                }
                col.into()
            }
            Screen::Running => column![
                text(format!("Close {PRODUCT} first")).size(16).font(BOLD),
                sub("It's open right now, so its files can't be replaced. Quit it from the tray icon, then try again.".into()),
                row![
                    primary(c, "Try again", Message::Install),
                    secondary(c, "Back", Message::Back)
                ]
                .spacing(8),
            ]
            .spacing(10)
            .align_x(Alignment::Center)
            .into(),
            Screen::Progress => column![
                text(if self.updating { "Updating" } else { "Installing" })
                    .size(16)
                    .font(BOLD),
                progress_bar(0.0..=100.0, self.percent)
                    .length(Length::Fill)
                    .girth(8)
                    .style(move |_| progress_bar::Style {
                        background: c.track.into(),
                        bar: c.leaf.into(),
                        border: iced::border::rounded(4),
                    }),
                row![
                    text(self.file.clone()).size(12).color(c.text_soft).width(Length::Fill),
                    text(format!("{}%", self.percent.round() as u32)).size(12).color(c.text_soft),
                ],
            ]
            .spacing(10)
            .align_x(Alignment::Center)
            .into(),
            Screen::Done => column![
                text(format!("{PRODUCT} is ready")).size(16).font(BOLD),
                sub("Find it in your Start menu any time.".into()),
                row![
                    primary(c, &format!("Open {PRODUCT}"), Message::Open),
                    secondary(c, "Close", Message::Close)
                ]
                .spacing(8),
            ]
            .spacing(10)
            .align_x(Alignment::Center)
            .into(),
            Screen::Error => column![
                text("Setup couldn't finish").size(16).font(BOLD),
                sub(self.error.clone()),
                row![
                    primary(c, "Try again", Message::Back),
                    secondary(c, "Close", Message::Close)
                ]
                .spacing(8),
            ]
            .spacing(10)
            .align_x(Alignment::Center)
            .into(),
        };
        column![logo, content]
            .spacing(12)
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .into()
    }
}

const MINIMIZE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="M2 6h8" stroke="currentColor" stroke-width="1.2" fill="none"/></svg>"#;
const CLOSE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" stroke-width="1.2" fill="none"/></svg>"#;

struct Colors {
    scene_top: Color,
    scene_mid: Color,
    scene_low: Color,
    card: Color,
    card_border: Color,
    text: Color,
    text_soft: Color,
    field: Color,
    field_border: Color,
    track: Color,
    leaf: Color,
    leaf_strong: Color,
    on_leaf: Color,
    chrome: Color,
    chrome_hover: Color,
    danger: Color,
}

const fn rgb(hex: u32) -> Color {
    Color::from_rgb8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const LIGHT: Colors = Colors {
    scene_top: rgb(0xe9efe0),
    scene_mid: rgb(0xd5e6c8),
    scene_low: rgb(0xb4d39f),
    card: rgb(0xfbf8f0),
    card_border: rgb(0xddd6c4),
    text: rgb(0x22301f),
    text_soft: rgb(0x5f6b55),
    field: rgb(0xffffff),
    field_border: rgb(0xcfc7b2),
    track: rgb(0xe2dccb),
    leaf: rgb(0x3f9a48),
    leaf_strong: rgb(0x2c6e3a),
    on_leaf: rgb(0xffffff),
    chrome: rgb(0x3b5f34),
    chrome_hover: Color::from_rgba(22.0 / 255.0, 50.0 / 255.0, 31.0 / 255.0, 0.08),
    danger: rgb(0xb42318),
};

const DARK: Colors = Colors {
    scene_top: rgb(0x0c1e14),
    scene_mid: rgb(0x16341f),
    scene_low: rgb(0x26583a),
    card: rgb(0x121713),
    card_border: rgb(0x26302a),
    text: rgb(0xeef4ee),
    text_soft: rgb(0x9fb0a2),
    field: rgb(0x0c100d),
    field_border: rgb(0x34433a),
    track: rgb(0x25302a),
    leaf: rgb(0x4caf55),
    leaf_strong: rgb(0x3f9a48),
    on_leaf: rgb(0x07140b),
    chrome: rgb(0xa9c0aa),
    chrome_hover: Color::from_rgba(1.0, 1.0, 1.0, 0.08),
    danger: rgb(0xf97066),
};

fn primary<'a>(c: &'static Colors, label: &str, message: Message) -> button::Button<'a, Message> {
    button(text(label.to_owned()).font(BOLD))
        .padding([7, 22])
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(if hovered { c.leaf_strong } else { c.leaf }.into()),
                text_color: if hovered { Color::WHITE } else { c.on_leaf },
                border: Border {
                    color: c.leaf_strong,
                    width: 1.0,
                    radius: 7.0.into(),
                },
                ..button::Style::default()
            }
        })
        .on_press(message)
}

fn secondary<'a>(c: &'static Colors, label: &str, message: Message) -> button::Button<'a, Message> {
    button(text(label.to_owned()).font(BOLD))
        .padding([7, 22])
        .style(move |_, status| button::Style {
            background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                .then(|| c.chrome_hover.into()),
            text_color: c.text,
            border: Border {
                color: c.field_border,
                width: 1.0,
                radius: 7.0.into(),
            },
            ..button::Style::default()
        })
        .on_press(message)
}

fn field(c: &Colors, status: text_input::Status) -> text_input::Style {
    text_input::Style {
        background: c.field.into(),
        border: Border {
            color: if matches!(status, text_input::Status::Focused { .. }) {
                c.leaf
            } else {
                c.field_border
            },
            width: 1.0,
            radius: 6.0.into(),
        },
        icon: c.text_soft,
        placeholder: c.text_soft,
        value: c.text,
        selection: Color { a: 0.3, ..c.leaf },
    }
}

fn check(c: &Colors, status: checkbox::Status) -> checkbox::Style {
    let checked = match status {
        checkbox::Status::Active { is_checked }
        | checkbox::Status::Hovered { is_checked }
        | checkbox::Status::Disabled { is_checked } => is_checked,
    };
    checkbox::Style {
        background: if checked { c.leaf } else { c.field }.into(),
        icon_color: c.on_leaf,
        border: Border {
            color: if checked {
                c.leaf_strong
            } else {
                c.field_border
            },
            width: 1.0,
            radius: 4.0.into(),
        },
        text_color: Some(c.text),
    }
}

fn main() -> iced::Result {
    let icon = image_rgba().and_then(|(rgba, w, h)| window::icon::from_rgba(rgba, w, h).ok());
    iced::application(Setup::new, Setup::update, Setup::view)
        .title(|_: &Setup| format!("{PRODUCT} Setup"))
        .theme(|s: &Setup| if s.dark { Theme::Dark } else { Theme::Light })
        .subscription(Setup::subscription)
        .window(window::Settings {
            size: Size::new(WIDTH, HEIGHT),
            resizable: false,
            decorations: false,
            position: window::Position::Centered,
            icon,
            exit_on_close_request: false,
            ..window::Settings::default()
        })
        .default_font(FONT)
        .settings(iced::Settings {
            default_text_size: iced::Pixels(13.0),
            ..iced::Settings::default()
        })
        .run()
}

/// The leaf as the window icon.
fn image_rgba() -> Option<(Vec<u8>, u32, u32)> {
    let handle = ::image::load_from_memory(LEAF).ok()?.to_rgba8();
    let (w, h) = handle.dimensions();
    Some((handle.into_raw(), w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        use std::cmp::Ordering::*;
        assert_eq!(compare_versions("0.2.0", "0.1.0"), Greater);
        assert_eq!(compare_versions("0.1.0", "0.1"), Equal);
        assert_eq!(compare_versions("0.1.0", "0.10.0"), Less);
    }
}
