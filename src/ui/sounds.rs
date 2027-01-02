//! Plays the chosen sound while the app is open, with or without a window.
use super::*;
use mandoor::sounds::{Chooser, Event, Sounds};
use std::time::Instant;

/// One for the whole app, so a second window never repeats a sound.
#[derive(Default)]
pub(super) struct Ears {
    chooser: Chooser,
    /// The newest choices, from a window or from the status icon.
    sounds: Sounds,
    /// Tests choose sounds but play none.
    silent: bool,
    /// The last choice, for tests.
    pub(super) heard: Option<Event>,
    #[cfg(any(windows, target_os = "linux"))]
    player: mandoor::sounds::Player,
    #[cfg(target_os = "linux")]
    pub(super) menu: Option<async_channel::Sender<status_icon::Action>>,
    #[cfg(target_os = "macos")]
    playing: Option<objc2::rc::Retained<objc2_app_kit::NSSound>>,
}
impl gpui::Global for Ears {}

/// Asks the runtime about once a second. It never starts a stopped runtime.
pub(super) fn watch(paths: Paths, silent: bool, cx: &mut App) {
    cx.set_global(Ears {
        silent,
        ..Default::default()
    });
    let begin = Instant::now();
    cx.spawn(async move |cx| {
        let mut state = mandoor::engine::State::default();
        let mut known = (0, 0);
        loop {
            let path = paths.clone();
            let reply = cx
                .background_spawn(async move { runtime::send(&path, &Cmd::Poll(known.0, known.1)) })
                .await;
            let view = reply.ok().and_then(|reply| reply.view);
            cx.update(|cx| {
                let ears = cx.global_mut::<Ears>();
                let new = view.is_some();
                if let Some(view) = view {
                    known = (view.generation, view.state.revision);
                    ears.choose(view.sounds);
                    state = view.state;
                }
                if new || ears.chooser.is_waiting() {
                    let now = begin.elapsed().as_millis() as u64;
                    if let Some(event) = ears.chooser.next(&state, &ears.sounds, now) {
                        ears.play(event);
                    }
                }
            });
            cx.background_executor().timer(Duration::from_secs(1)).await;
        }
    })
    .detach();
}
/// From the status icon, also without a window.
pub(super) async fn toggle_mute(paths: Paths, cx: &mut AsyncApp) -> Result<()> {
    let mut next = cx.update(|cx| cx.global::<Ears>().sounds.clone());
    next.muted = !next.muted;
    let wanted = next.clone();
    let reply = cx
        .background_spawn(async move { runtime::send(&paths, &Cmd::SetSounds(wanted)) })
        .await?;
    if let Some(error) = reply.error {
        anyhow::bail!(error);
    }
    cx.update(|cx| {
        cx.global_mut::<Ears>().choose(next);
        cx.refresh_windows();
    });
    Ok(())
}

impl Ears {
    pub(super) fn choose(&mut self, sounds: Sounds) {
        status_icon::show_muted(sounds.muted);
        #[cfg(target_os = "linux")]
        if self.sounds.muted != sounds.muted
            && let Some(menu) = &self.menu
        {
            let _ = menu.try_send(status_icon::Action::RefreshMute(sounds.muted));
        }
        self.sounds = sounds;
    }
    pub(super) fn muted(&self) -> bool {
        self.sounds.muted
    }
    /// A missing device only means silence. Work never waits for a sound.
    fn play(&mut self, event: Event) {
        self.heard = Some(event);
        if !self.silent {
            self.start(event);
        }
    }
    #[cfg(target_os = "macos")]
    fn start(&mut self, event: Event) {
        self.playing = start(event, self.sounds.volume);
    }
    #[cfg(any(windows, target_os = "linux"))]
    fn start(&mut self, event: Event) {
        self.player.play(event, self.sounds.volume);
    }
}
#[cfg(target_os = "macos")]
fn start(event: Event, volume: u8) -> Option<objc2::rc::Retained<objc2_app_kit::NSSound>> {
    use objc2::AllocAnyThread;
    let data = objc2_foundation::NSData::with_bytes(&event.wav());
    let sound = objc2_app_kit::NSSound::initWithData(objc2_app_kit::NSSound::alloc(), &data)?;
    sound.setVolume(f32::from(volume.min(100)) / 100.);
    sound.play().then_some(sound)
}

impl Ui {
    pub(super) fn sound_settings(&self, cx: &Ctx) -> Div {
        let sounds = &cx.global::<Ears>().sounds;
        let mut body = panel(cx).mt_3().child(heading("Sounds"));
        #[cfg(target_os = "linux")]
        {
            body = body.child(hint("Linux playback uses paplay or aplay from /usr/bin. Without either player, alerts stay visual.", cx));
        }
        let save = |change: fn(&mut Sounds)| {
            move |ui: &mut Ui, cx: &mut Ctx| {
                let mut next = cx.global::<Ears>().sounds.clone();
                change(&mut next);
                ui.send(Cmd::SetSounds(next));
            }
        };
        let on = !sounds.muted;
        body = body
            .child(hint(
                "A short sound when a task needs you or ends. It also plays while this window is closed, until you quit.",
                cx,
            ))
            .child(
                row()
                    .child(
                        button(
                            "sounds-on",
                            if on { "Sounds on" } else { "Sounds off" },
                            on,
                            cx,
                            save(|s| s.muted = !s.muted),
                        )
                        .aria_toggled(choice(on)),
                    )
                    .child(pad())
                    .child(hint(format!("Volume {}%", sounds.volume), cx))
                    .child(button(
                        "sounds-quieter",
                        "Quieter",
                        false,
                        cx,
                        save(|s| s.volume = s.volume.saturating_sub(20).max(20)),
                    ))
                    .child(button(
                        "sounds-louder",
                        "Louder",
                        false,
                        cx,
                        save(|s| s.volume = (s.volume + 20).min(100)),
                    )),
            );
        if !on {
            return body;
        }
        for event in Event::ALL {
            let on = sounds.plays(event);
            body = body.child(
                row()
                    .child(event.label())
                    .child(pad())
                    .child(
                        button(
                            format!("sound-preview-{event:?}"),
                            "Preview",
                            false,
                            cx,
                            move |_, cx| cx.global_mut::<Ears>().play(event),
                        )
                        .accessibility_label(format!("Preview sound for {}", event.label())),
                    )
                    .child(
                        button(
                            format!("sound-{event:?}"),
                            if on { "On" } else { "Off" },
                            on,
                            cx,
                            move |ui, cx| {
                                let mut next = cx.global::<Ears>().sounds.clone();
                                next.toggle(event);
                                ui.send(Cmd::SetSounds(next));
                            },
                        )
                        .aria_label(format!("Sound for {}", event.label()))
                        .aria_toggled(choice(on)),
                    ),
            );
        }
        let remind = sounds.remind;
        body.child(
            row()
                .child("Remind me every 5 minutes while something waits")
                .child(pad())
                .child(
                    button(
                        "sounds-remind",
                        if remind { "On" } else { "Off" },
                        remind,
                        cx,
                        save(|s| s.remind = !s.remind),
                    )
                    .aria_label("Reminder sound")
                    .aria_toggled(choice(remind)),
                ),
        )
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::{Event, start};

    /// macOS accepts every file. At volume zero nobody hears this.
    #[std::prelude::v1::test]
    fn the_system_reads_every_sound() {
        use objc2::AllocAnyThread;
        for event in Event::ALL {
            let data = objc2_foundation::NSData::with_bytes(&event.wav());
            let sound =
                objc2_app_kit::NSSound::initWithData(objc2_app_kit::NSSound::alloc(), &data);
            let length = sound.expect("Unreadable sound").duration();
            assert!(length > 0.02 && length < 1., "{event:?}: {length}");
        }
        drop(start(Event::Finished, 0));
    }
}
