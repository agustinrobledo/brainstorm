//! The app's side of updating: one `Update` state for the whole app, checked
//! at launch and once a day, installed and restarted from Settings. The work
//! itself is `brain_core::update`.

use brain_core::update::{self, Release};
use gpui::{App, AppContext as _, BorrowAppContext as _, Global};
use std::path::PathBuf;
use std::time::Duration;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Installing(Release),
    /// Installed over the bundle; it runs after a restart.
    Ready(Release),
    Failed(String),
}

pub struct Updater {
    pub state: Update,
    /// The `.app` this process runs from, or on Windows the folder it was
    /// installed into. A bare `cargo run` binary has none, and so nothing to replace.
    pub bundle: Option<PathBuf>,
}
impl Global for Updater {}

pub fn state(cx: &App) -> (&Update, bool) {
    match cx.try_global::<Updater>() {
        Some(u) => (&u.state, u.bundle.is_some()),
        None => (&Update::Idle, false),
    }
}

/// Sets the state and checks now and every day after, in an installed app.
pub fn start(cx: &mut App) {
    let bundle = std::env::current_exe().ok().and_then(|exe| update::bundle_of(&exe));
    let installed = bundle.is_some();
    if cfg!(windows)
        && let Some(dir) = &bundle
    {
        update::remove_old(dir);
    }
    cx.set_global(Updater { state: Update::Idle, bundle });
    if !installed {
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            cx.update(check);
            cx.background_executor().timer(CHECK_EVERY).await;
        }
    })
    .detach();
}

fn set(state: Update, cx: &mut App) {
    if let Some(updater) = cx.try_global::<Updater>()
        && updater.state == state
    {
        return;
    }
    cx.update_global::<Updater, _>(|u, _| u.state = state);
}

pub fn check(cx: &mut App) {
    if matches!(state(cx).0, Update::Checking | Update::Installing(_) | Update::Ready(_)) {
        return;
    }
    set(Update::Checking, cx);
    let found = cx.background_spawn(async { update::latest() });
    cx.spawn(async move |cx| {
        let next = match found.await {
            Ok(Some(release)) if update::is_newer(VERSION, &release.version) => Update::Available(release),
            Ok(_) => Update::UpToDate,
            Err(e) => Update::Failed(format!("{e:#}")),
        };
        cx.update(|cx| set(next, cx));
    })
    .detach();
}

pub fn install(cx: &mut App) {
    let Some(updater) = cx.try_global::<Updater>() else { return };
    let (Update::Available(release), Some(bundle)) = (&updater.state, updater.bundle.clone()) else { return };
    let release = release.clone();
    set(Update::Installing(release.clone()), cx);
    let done = cx.background_spawn({
        let release = release.clone();
        async move { update::install(&release, &bundle) }
    });
    cx.spawn(async move |cx| {
        let next = match done.await {
            Ok(()) => Update::Ready(release),
            Err(e) => Update::Failed(format!("{e:#}")),
        };
        cx.update(|cx| set(next, cx));
    })
    .detach();
}

/// Quits and opens the bundle again, which now holds the new version.
pub fn restart(cx: &mut App) {
    let Some(bundle) = cx.try_global::<Updater>().and_then(|u| u.bundle.clone()) else { return };
    match update::relaunch(&bundle) {
        Ok(()) => cx.quit(),
        Err(e) => set(Update::Failed(format!("{e:#}")), cx),
    }
}
