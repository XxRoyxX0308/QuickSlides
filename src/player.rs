//! Plays videos and sounds right on the slide, with the browser that is a part of Windows.

use crate::media::Media;
use crate::package::Package;
use crate::scene::Scene;
use eframe::egui::{self, Color32, Key, OpenUrl, Rect, Spinner, Vec2, vec2};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// The buttons for a sound, in pixels.
const SOUND: Vec2 = vec2(320.0, 54.0);
/// The smallest video that can still be used.
const VIDEO: Vec2 = vec2(200.0, 120.0);

/// The numbers by which the file knows a slide and a shape on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub slide: u32,
    pub shape: u32,
}

#[derive(Default)]
pub struct Player {
    /// The window of the program. In tests, there is none.
    window: Option<isize>,
    playing: Option<Playing>,
}

struct Playing {
    place: Place,
    media: Media,
    browser: browser::Browser,
    /// Set in every frame in which it is on screen.
    is_seen: bool,
}

impl Player {
    pub fn set_window(&mut self, frame: &eframe::Frame) {
        use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
        if let Ok(RawWindowHandle::Win32(window)) = frame.window_handle().map(|w| w.as_raw()) {
            self.window = Some(window.hwnd.get());
        }
    }

    pub fn start(&mut self, ctx: &egui::Context, package: &Package, place: Place, media: &Media) {
        self.stop();
        let page = page(package, media).zip(self.window);
        match page.and_then(|(page, window)| browser::Browser::open(ctx, window, page)) {
            Some(browser) => {
                self.playing = Some(Playing { place, media: media.clone(), browser, is_seen: true });
            }
            None => play_elsewhere(ctx, package, media),
        }
        ctx.request_repaint();
    }

    pub fn stop(&mut self) {
        self.playing = None;
    }

    pub fn is_playing(&self) -> bool {
        self.playing.is_some()
    }

    /// Keeps it on its place while that is on screen. `slide` is where the slide is, and `room`
    /// what can be seen of it.
    pub fn show(&mut self, ui: &mut egui::Ui, id: u32, scene: &Scene, slide: Rect, room: Rect) {
        let Some(playing) = self.playing.as_mut().filter(|playing| playing.place.slide == id) else { return };
        let Some(place) = scene.place(playing.place.shape) else { return };
        let scale = slide.width() / scene.width.max(1.0) as f32;
        let size = match playing.media.is_sound() {
            true => SOUND,
            false => (vec2(place.w as f32, place.h as f32) * scale).max(VIDEO),
        };
        let size = size.min(slide.size());
        let (x, y) = place.center();
        let center = slide.min + vec2(x as f32, y as f32) * scale;
        let center = center.max(slide.min + size / 2.0).min(slide.max - size / 2.0);
        let area = Rect::from_center_size(center, size).intersect(room);
        if !area.is_positive() {
            return;
        }
        playing.is_seen = true;
        playing.browser.put(area * ui.pixels_per_point());
        ui.painter().rect_filled(area, 0, Color32::BLACK);
        if !playing.browser.is_ready() {
            let middle = Rect::from_center_size(area.center(), Vec2::splat(28.0));
            ui.put(middle, Spinner::new().color(Color32::GRAY));
        }
    }

    /// Ends what is not on screen any more. Returns the keys that the browser has no use for.
    pub fn finish_frame(&mut self, ctx: &egui::Context, package: Option<&Package>) -> Vec<Key> {
        let Some(playing) = &mut self.playing else { return Vec::new() };
        let mut keys = playing.browser.take_keys();
        let has_failed = playing.browser.has_failed();
        if has_failed && let Some(package) = package {
            play_elsewhere(ctx, package, &playing.media);
        }
        let is_over = !std::mem::take(&mut playing.is_seen) || keys.contains(&Key::Escape);
        if is_over || has_failed {
            self.stop();
            ctx.request_repaint();
        }
        keys.retain(|key| *key != Key::Escape);
        keys
    }
}

/// A page with nothing but the video, and the file that goes with it.
struct Page {
    html: String,
    file: Option<(String, Arc<[u8]>)>,
}

fn page(package: &Package, media: &Media) -> Option<Page> {
    const START: &str = "<!doctype html><meta charset=utf-8><style>html,body,iframe,video,audio{\
        margin:0;width:100%;height:100%;border:0;background:#000;overflow:hidden;display:block}\
        audio{background:#f1f3f4}</style>";
    if !media.plays_here() {
        return None;
    }
    if let Some(name) = media.youtube() {
        let html = format!(
            "{START}<iframe src=\"https://www.youtube-nocookie.com/embed/{name}?autoplay=1&rel=0\" \
            allow=\"autoplay; encrypted-media; fullscreen; picture-in-picture\" allowfullscreen \
            referrerpolicy=\"strict-origin-when-cross-origin\"></iframe>"
        );
        return Some(Page { html, file: None });
    }
    let Media::Part(part) = media else { return None };
    let name = format!("media.{}", media.ending()?);
    let kind = if media.is_sound() { "audio" } else { "video" };
    let html = format!("{START}<{kind} src=\"{name}\" controls autoplay></{kind}>");
    Some(Page { html, file: Some((name, package.bytes(part)?)) })
}

/// A new folder for files that are only needed for a while.
fn folder(name: &str) -> std::io::Result<PathBuf> {
    let all = std::env::temp_dir().join("QuickSlides");
    let path = all.join(name);
    std::fs::create_dir_all(&path)?;
    // Whatever was still open when it should have been removed.
    let is_old = |entry: &std::fs::DirEntry| {
        let age = entry.metadata().and_then(|about| about.modified()).map(|time| time.elapsed());
        matches!(age, Ok(Ok(age)) if age > Duration::from_secs(24 * 60 * 60))
    };
    let is_play = |entry: &std::fs::DirEntry| entry.file_name().to_string_lossy().starts_with("play-");
    for entry in std::fs::read_dir(&all)?.flatten().filter(|entry| is_play(entry) && is_old(entry)) {
        let _ = std::fs::remove_dir_all(entry.path());
    }
    Ok(path)
}

/// Opens it with the program that Windows has for it.
fn play_elsewhere(ctx: &egui::Context, package: &Package, media: &Media) {
    match (media, media.ending()) {
        (Media::Web(address), _) if media.plays() => ctx.open_url(OpenUrl::new_tab(address)),
        (Media::Part(part), Some(ending)) => {
            let Some(file) = package.bytes(part) else { return };
            let Ok(folder) = folder(&format!("play-{}", std::process::id())) else { return };
            let path = folder.join(format!("media.{ending}"));
            if std::fs::write(&path, file).is_ok() {
                let _ = opener::open(&path);
            }
        }
        _ => {}
    }
}

#[cfg(windows)]
mod browser {
    use super::Page;
    use eframe::egui::{self, Key, Rect};
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use webview2_com::{
        AcceleratorKeyPressedEventHandler, CoreWebView2EnvironmentOptions,
        CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
        NavigationStartingEventHandler, NewWindowRequestedEventHandler, take_pwstr,
    };
    use windows::Win32::Foundation::{E_POINTER, HWND, RECT};
    use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE, VK_NEXT, VK_PRIOR};
    use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, Result};

    /// The page has an address of its own, as YouTube asks who shows its videos. Names like this one
    /// never lead anywhere.
    const HOST: &str = "quickslides.example";

    #[derive(Default)]
    struct State {
        controller: Option<ICoreWebView2Controller>,
        place: RECT,
        keys: Vec<Key>,
        is_closed: bool,
        has_failed: bool,
    }

    type Shared = Rc<RefCell<State>>;

    /// All of this happens in the thread of the window, also what comes back later.
    pub struct Browser {
        state: Shared,
        window: HWND,
        folder: PathBuf,
    }

    impl Browser {
        pub fn open(ctx: &egui::Context, window: isize, page: Page) -> Option<Browser> {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let number = COUNT.fetch_add(1, Relaxed);
            let folder = super::folder(&format!("play-{}-{number}", std::process::id())).ok()?;
            std::fs::write(folder.join("index.html"), page.html).ok()?;
            if let Some((name, file)) = page.file {
                std::fs::write(folder.join(name), file).ok()?;
            }
            let browser = Browser { state: Shared::default(), window: HWND(window as _), folder };
            browser.start(ctx).ok()?;
            Some(browser)
        }

        fn start(&self, ctx: &egui::Context) -> Result<()> {
            let (state, window, folder) = (self.state.clone(), self.window, self.folder.clone());
            let ctx = ctx.clone();
            let fail = {
                let (state, ctx) = (state.clone(), ctx.clone());
                move |error: windows::core::Error| {
                    state.borrow_mut().has_failed = true;
                    ctx.request_repaint();
                    error
                }
            };
            let created = Box::new(move |result: Result<()>, environment: Option<ICoreWebView2Environment>| {
                let fail_later = fail.clone();
                let ready = Box::new(move |result: Result<()>, controller: Option<ICoreWebView2Controller>| {
                    let controller = result.and(controller.ok_or(E_POINTER.into()));
                    let shown = controller.and_then(|controller| show(controller, &state, &folder, &ctx));
                    shown.map_err(&fail_later)
                });
                let ready = CreateCoreWebView2ControllerCompletedHandler::create(ready);
                let environment = result.and(environment.ok_or(E_POINTER.into()));
                // SAFETY: the window belongs to this thread.
                let started = environment.and_then(|e| unsafe { e.CreateCoreWebView2Controller(window, &ready) });
                started.map_err(&fail)
            });
            let options = CoreWebView2EnvironmentOptions::default();
            // SAFETY: nobody else knows the options yet, and all texts live until the call is over.
            unsafe {
                // The click that starts a video is not made in the browser.
                options.set_additional_browser_arguments("--autoplay-policy=no-user-gesture-required".into());
                let options: ICoreWebView2EnvironmentOptions = options.into();
                CreateCoreWebView2EnvironmentWithOptions(
                    PCWSTR::null(),
                    &HSTRING::from(super::folder("browser")?.as_path()),
                    &options,
                    &CreateCoreWebView2EnvironmentCompletedHandler::create(created),
                )
            }
        }

        pub fn put(&mut self, area: Rect) {
            let mut state = self.state.borrow_mut();
            let place = RECT {
                left: area.left().round() as i32,
                top: area.top().round() as i32,
                right: area.right().round() as i32,
                bottom: area.bottom().round() as i32,
            };
            if state.place != place {
                state.place = place;
                if let Some(controller) = &state.controller {
                    // SAFETY: this is the thread that the controller belongs to.
                    let _ = unsafe { controller.SetBounds(place) };
                }
            }
        }

        pub fn take_keys(&mut self) -> Vec<Key> {
            std::mem::take(&mut self.state.borrow_mut().keys)
        }

        pub fn has_failed(&self) -> bool {
            self.state.borrow().has_failed
        }

        /// Whether there is a page, or soon will be.
        pub fn is_ready(&self) -> bool {
            self.state.borrow().controller.is_some()
        }
    }

    impl Drop for Browser {
        fn drop(&mut self) {
            let controller = {
                let mut state = self.state.borrow_mut();
                state.is_closed = true;
                state.controller.take()
            };
            // SAFETY: as above. The window gets the keys again.
            unsafe {
                if let Some(controller) = controller {
                    let _ = controller.Close();
                }
                let _ = SetFocus(Some(self.window));
            }
            // The browser can hold on to its files for a moment.
            let folder = std::mem::take(&mut self.folder);
            std::thread::spawn(move || {
                for _ in 0..20 {
                    if std::fs::remove_dir_all(&folder).is_ok() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
            });
        }
    }

    /// Sets up the browser as soon as it is there.
    fn show(
        controller: ICoreWebView2Controller,
        state: &Shared,
        folder: &std::path::Path,
        ctx: &egui::Context,
    ) -> Result<()> {
        // SAFETY: this runs in the thread of the window, and all texts live until the calls are over.
        unsafe {
            if state.borrow().is_closed {
                return controller.Close();
            }
            let view = controller.CoreWebView2()?;
            let settings = view.Settings()?;
            settings.SetAreDevToolsEnabled(false)?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            settings.SetIsStatusBarEnabled(false)?;
            settings.SetIsZoomControlEnabled(false)?;
            settings.cast::<ICoreWebView2Settings3>()?.SetAreBrowserAcceleratorKeysEnabled(false)?;
            let black = COREWEBVIEW2_COLOR { A: 255, R: 0, G: 0, B: 0 };
            controller.cast::<ICoreWebView2Controller2>()?.SetDefaultBackgroundColor(black)?;
            view.cast::<ICoreWebView2_3>()?.SetVirtualHostNameToFolderMapping(
                &HSTRING::from(HOST),
                &HSTRING::from(folder),
                COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS,
            )?;

            let mut token = 0;
            let (keys, wake) = (state.clone(), ctx.clone());
            let pressed = move |_, event: Option<ICoreWebView2AcceleratorKeyPressedEventArgs>| {
                let Some(event) = event else { return Ok(()) };
                let (mut kind, mut code) = (COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP, 0);
                event.KeyEventKind(&mut kind)?;
                event.VirtualKey(&mut code)?;
                let key = match code as u16 {
                    code if code == VK_ESCAPE.0 => Key::Escape,
                    code if code == VK_NEXT.0 => Key::PageDown,
                    code if code == VK_PRIOR.0 => Key::PageUp,
                    _ => return Ok(()),
                };
                event.SetHandled(true)?;
                if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN {
                    keys.borrow_mut().keys.push(key);
                    wake.request_repaint();
                }
                Ok(())
            };
            let pressed = AcceleratorKeyPressedEventHandler::create(Box::new(pressed));
            controller.add_AcceleratorKeyPressed(&pressed, &mut token)?;

            // Links on the page open in the usual browser.
            let clicked = |_, event: Option<ICoreWebView2NewWindowRequestedEventArgs>| {
                let Some(event) = event else { return Ok(()) };
                event.SetHandled(true)?;
                open_outside(|address| event.Uri(address))
            };
            let clicked = NewWindowRequestedEventHandler::create(Box::new(clicked));
            view.add_NewWindowRequested(&clicked, &mut token)?;
            let left = |_, event: Option<ICoreWebView2NavigationStartingEventArgs>| {
                let Some(event) = event else { return Ok(()) };
                let mut address = PWSTR::null();
                event.Uri(&mut address)?;
                if !take_pwstr(address).starts_with(&format!("https://{HOST}/")) {
                    event.SetCancel(true)?;
                }
                Ok(())
            };
            let left = NavigationStartingEventHandler::create(Box::new(left));
            view.add_NavigationStarting(&left, &mut token)?;

            controller.SetBounds(state.borrow().place)?;
            view.Navigate(&HSTRING::from(format!("https://{HOST}/index.html")))?;
            state.borrow_mut().controller = Some(controller.clone());
            let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            Ok(())
        }
    }

    fn open_outside(read: impl FnOnce(*mut PWSTR) -> Result<()>) -> Result<()> {
        let mut address = PWSTR::null();
        read(&mut address)?;
        let address = take_pwstr(address);
        if address.starts_with("https://") {
            let _ = opener::open(address);
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod browser {
    use super::Page;
    use eframe::egui::{self, Key, Rect};

    pub struct Browser;

    impl Browser {
        pub fn open(_: &egui::Context, _: isize, _: Page) -> Option<Browser> {
            None
        }

        pub fn put(&mut self, _: Rect) {}

        pub fn take_keys(&mut self) -> Vec<Key> {
            Vec::new()
        }

        pub fn has_failed(&self) -> bool {
            false
        }

        pub fn is_ready(&self) -> bool {
            false
        }
    }
}
