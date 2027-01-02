//! The desktop owns the status icon. The independent runtime owns all work.
use async_channel::Sender;
use mandoor::paths::{APP_ID, NAME, PRODUCTION};

#[derive(Clone, Copy)]
pub(super) enum Action {
    Mute,
    #[cfg(target_os = "linux")]
    RefreshMute(bool),
    Open,
    Quit,
}

/// The menu bar shows icons 18 points high, so this covers Retina displays.
#[cfg(target_os = "macos")]
const SIZE: u32 = 36;
#[cfg(not(target_os = "macos"))]
const SIZE: u32 = 32;

/// macOS colors this shape to match the menu bar. Only its alpha matters.
#[cfg(target_os = "macos")]
fn artwork() -> &'static [u8] {
    if PRODUCTION {
        include_bytes!("../../assets/status.png")
    } else {
        include_bytes!("../../assets/status-dev.png")
    }
}
#[cfg(not(target_os = "macos"))]
fn artwork() -> &'static [u8] {
    if PRODUCTION {
        include_bytes!("../../assets/icon.png")
    } else {
        include_bytes!("../../assets/icon-dev.png")
    }
}

fn pixels() -> anyhow::Result<Vec<u8>> {
    Ok(
        image::load_from_memory_with_format(artwork(), image::ImageFormat::Png)?
            .thumbnail_exact(SIZE, SIZE)
            .into_rgba8()
            .into_raw(),
    )
}

#[cfg(any(target_os = "macos", windows))]
thread_local! {
    /// Menus belong to the main thread, where the whole UI runs.
    static MUTE: std::cell::RefCell<Option<tray_icon::menu::CheckMenuItem>> =
        const { std::cell::RefCell::new(None) };
}
/// The saved choice decides, not the click.
pub(super) fn show_muted(muted: bool) {
    #[cfg(any(target_os = "macos", windows))]
    MUTE.with_borrow(|item| {
        if let Some(item) = item {
            item.set_checked(muted);
        }
    });
    #[cfg(target_os = "linux")]
    let _ = muted;
}
pub(super) fn shows_muted() -> bool {
    #[cfg(any(target_os = "macos", windows))]
    return MUTE.with_borrow(|item| item.as_ref().is_some_and(|item| item.is_checked()));
    #[cfg(target_os = "linux")]
    false
}

#[cfg(any(target_os = "macos", windows))]
pub(super) async fn install(tx: Sender<Action>) -> anyhow::Result<tray_icon::TrayIcon> {
    use tray_icon::{
        Icon, TrayIconBuilder,
        menu::{Menu, MenuEvent, MenuItem},
    };
    let open = MenuItem::new(format!("Open {NAME}"), true, None);
    let quit = MenuItem::new(format!("Quit {NAME} UI"), true, None);
    let mute = tray_icon::menu::CheckMenuItem::new("Mute sounds", true, false, None);
    let menu = Menu::with_items(&[&open, &mute, &quit])?;
    let mute_id = mute.id().clone();
    MUTE.set(Some(mute));
    let open_id = open.id().clone();
    let quit_id = quit.id().clone();
    let icon = TrayIconBuilder::new()
        .with_id(APP_ID)
        .with_icon(Icon::from_rgba(pixels()?, SIZE, SIZE)?)
        .with_icon_as_template(cfg!(target_os = "macos"))
        .with_tooltip(NAME)
        .with_menu(Box::new(menu))
        .build()?;
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if event.id == open_id {
            let _ = tx.try_send(Action::Open);
        } else if event.id == quit_id {
            let _ = tx.try_send(Action::Quit);
        }
        if event.id == mute_id {
            let _ = tx.try_send(Action::Mute);
        }
    }));
    Ok(icon)
}

#[cfg(target_os = "linux")]
pub(super) struct Indicator {
    tx: Sender<Action>,
    icon: ksni::Icon,
    pub(super) muted: bool,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for Indicator {
    fn id(&self) -> String {
        APP_ID.into()
    }
    fn title(&self) -> String {
        NAME.into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![self.icon.clone()]
    }
    fn activate(&mut self, _: i32, _: i32) {
        let _ = self.tx.try_send(Action::Open);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        let mut items: Vec<_> = [
            (format!("Open {NAME}"), Action::Open),
            (format!("Quit {NAME} UI"), Action::Quit),
        ]
        .into_iter()
        .map(|(label, action)| {
            ksni::menu::StandardItem {
                label,
                activate: Box::new(move |item: &mut Self| {
                    let _ = item.tx.try_send(action);
                }),
                ..Default::default()
            }
            .into()
        })
        .collect();
        items.insert(
            1,
            ksni::menu::CheckmarkItem {
                label: "Mute sounds".into(),
                checked: self.muted,
                activate: Box::new(|item: &mut Self| {
                    let _ = item.tx.try_send(Action::Mute);
                }),
                ..Default::default()
            }
            .into(),
        );
        items
    }
}

#[cfg(target_os = "linux")]
pub(super) async fn install(tx: Sender<Action>) -> anyhow::Result<ksni::Handle<Indicator>> {
    use ksni::TrayMethods;
    let mut data = pixels()?;
    for rgba in data.as_chunks_mut::<4>().0 {
        rgba.rotate_right(1); // StatusNotifierItem requires ARGB in network order.
    }
    let icon = ksni::Icon {
        width: SIZE as i32,
        height: SIZE as i32,
        data,
    };
    Ok(Indicator {
        tx,
        icon,
        muted: false,
    }
    .spawn()
    .await?)
}
