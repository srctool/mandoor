//! Best-effort notifications. Device latency and missing players never
//! block the UI, and a busy device cannot build a queue of stale alerts.
use super::Event;
mod quiet;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub struct Player {
    busy: Arc<AtomicBool>,
}

struct Playing(Arc<AtomicBool>);

impl Drop for Playing {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Player {
    #[cfg(any(windows, target_os = "linux"))]
    pub fn play(&self, event: Event, volume: u8) {
        self.try_start(event, volume, |wav| {
            // Query only on this sound's background thread. A suppressed
            // event is consumed, so leaving quiet mode never replays it.
            if !quiet::active() {
                play(wav);
            }
        });
    }

    fn try_start(
        &self,
        event: Event,
        volume: u8,
        output: impl FnOnce(Vec<u8>) + Send + 'static,
    ) -> bool {
        if volume == 0 || self.busy.swap(true, Ordering::AcqRel) {
            return false;
        }
        let playing = Playing(self.busy.clone());
        std::thread::Builder::new()
            .name("mandoor-sound".into())
            .spawn(move || {
                let _guard = playing;
                output(event.wav_at_volume(volume));
            })
            .is_ok()
    }
}

#[cfg(windows)]
fn play(wav: Vec<u8>) {
    use windows_sys::Win32::Media::Audio::{
        PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC, SND_SYSTEM,
    };
    // SAFETY: SND_MEMORY takes a complete RIFF buffer. Synchronous playback
    // on this worker keeps it alive until the API has finished reading it.
    unsafe {
        PlaySoundW(
            wav.as_ptr().cast(),
            std::ptr::null_mut(),
            SND_MEMORY | SND_NODEFAULT | SND_SYNC | SND_SYSTEM,
        );
    }
}

#[cfg(target_os = "linux")]
fn play(wav: Vec<u8>) {
    use std::{path::Path, process::Command, time::Duration};

    // Only system utilities, with fixed arguments. No shell, no PATH search,
    // and no second attempt that could repeat a partially played sound.
    let mut player = if Path::new("/usr/bin/paplay").is_file() {
        let mut player = Command::new("/usr/bin/paplay");
        player.args(["--property=media.role=event", "--stream-name=Mandoor"]);
        player
    } else {
        let mut player = Command::new("/usr/bin/aplay");
        player.args(["-q", "-t", "wav"]);
        player
    };
    let _ = play_with(&mut player, &wav, Duration::from_millis(super::GAP));
}

#[cfg(any(target_os = "linux", all(test, unix)))]
fn play_with(
    player: &mut std::process::Command,
    wav: &[u8],
    limit: std::time::Duration,
) -> std::io::Result<bool> {
    use std::{
        io::{Seek, Write},
        process::Stdio,
    };
    // An anonymous, seekable input also works with players that require
    // the RIFF length up front. No writer is left waiting on a full pipe.
    let mut input = tempfile::tempfile()?;
    input.write_all(wav)?;
    input.rewind()?;
    let child = player
        .stdin(input)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(wait_bounded(child, limit)?.is_some_and(|status| status.success()))
}

#[cfg(any(target_os = "linux", all(test, unix)))]
fn wait_bounded(
    mut child: std::process::Child,
    limit: std::time::Duration,
) -> std::io::Result<Option<std::process::ExitStatus>> {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(Some(status)),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(15)),
            _ => {
                let _ = child.kill();
                child.wait()?;
                return Ok(None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    #[test]
    fn scales_only_the_audio_samples_and_never_clips() {
        for event in Event::ALL {
            let full = event.wav();
            assert_eq!(full, event.wav_at_volume(255));
            let samples = |file: &[u8]| {
                file[44..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| i32::from(i16::from_le_bytes(*b)))
                    .collect::<Vec<_>>()
            };
            let reference = samples(&full);
            assert!(reference.iter().any(|s| s.abs() > 1000));
            for volume in [0, 20, 60, 80] {
                let rendered = event.wav_at_volume(volume);
                assert_eq!(&rendered[..44], &full[..44]);
                for (&base, sample) in reference.iter().zip(samples(&rendered)) {
                    assert!(base.abs() < i32::from(i16::MAX));
                    assert!((sample - base * i32::from(volume) / 100).abs() <= 1);
                }
            }
        }
        assert_eq!(Event::Quota.wav(), Event::Input.wav());
    }

    #[test]
    fn muted_and_busy_notifications_are_dropped_instead_of_queued() {
        let player = Player::default();
        let (send, receive) = mpsc::channel();
        let (played, output) = mpsc::channel();
        assert!(!player.try_start(Event::Input, 0, |_| unreachable!()));
        assert!(player.try_start(Event::Approval, 60, move |wav| {
            played.send(wav).unwrap();
            receive.recv_timeout(Duration::from_secs(3)).unwrap();
        }));
        assert!(!player.try_start(Event::Finished, 60, |_| unreachable!()));
        assert_eq!(
            output.recv_timeout(Duration::from_secs(3)).unwrap(),
            Event::Approval.wav_at_volume(60)
        );
        send.send(()).unwrap();
        for _ in 0..200 {
            if !player.busy.load(Ordering::Acquire) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Audio worker did not release its slot");
    }

    #[cfg(unix)]
    #[test]
    fn missing_failed_and_stalled_players_are_reaped_without_an_audio_device() {
        use std::process::Command;
        let wav = Event::Finished.wav();
        let limit = Duration::from_secs(2);
        assert!(play_with(&mut Command::new("/missing/mandoor-audio"), &wav, limit).is_err());
        assert!(!play_with(&mut Command::new("/usr/bin/false"), &wav, limit).unwrap());
        assert!(play_with(&mut Command::new("/bin/cat"), &wav, limit).unwrap());
        assert!(
            !play_with(
                Command::new("/bin/sleep").arg("15"),
                &wav,
                Duration::from_millis(60)
            )
            .unwrap()
        );
    }
}
