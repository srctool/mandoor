//! Decides which sound a change in the work deserves. It plays nothing itself,
//! so the rules can be tested without an audio device.
use crate::engine::{Id, State, Status, Task};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(any(windows, target_os = "linux", test))]
mod playback;
#[cfg(any(windows, target_os = "linux"))]
pub use playback::Player;

/// At least this much time passes between two sounds.
pub const GAP: u64 = 2_000;
/// How long a request stays unanswered before each reminder.
pub const REMIND: u64 = 5 * 60_000;
/// Samples per second of the sounds made here.
const RATE: u32 = 22_050;

/// The most urgent comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Approval,
    Input,
    Quota,
    Failed,
    Interrupted,
    Finished,
    Changed,
}
impl Event {
    pub const ALL: [Self; 7] = [
        Self::Approval,
        Self::Input,
        Self::Quota,
        Self::Failed,
        Self::Interrupted,
        Self::Finished,
        Self::Changed,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Approval => "Need Approval",
            Self::Input => "Need Input",
            Self::Quota => "Account out of credit",
            Self::Failed => "Task failed",
            Self::Interrupted => "Work interrupted",
            Self::Finished => "Task finished",
            Self::Changed => "Task started or cancelled",
        }
    }
    /// Waits for the user, also when the app opens later.
    fn waits(self) -> bool {
        matches!(self, Self::Approval | Self::Input | Self::Quota)
    }
    /// Frequency, start and length of each note in milliseconds.
    fn notes(self) -> &'static [(f32, u32, u32)] {
        match self {
            Self::Approval => &[(587.3, 0, 160), (880.0, 170, 260)],
            Self::Input | Self::Quota => &[(659.3, 0, 380)],
            Self::Failed => &[(293.7, 0, 220), (196.0, 230, 360)],
            Self::Interrupted => &[(146.8, 0, 420)],
            Self::Finished => &[(1046.5, 0, 120), (1318.5, 90, 120), (1568.0, 180, 320)],
            Self::Changed => &[(1200.0, 0, 35)],
        }
    }
    /// A short mono WAV file. Made here, so no recording needs a license.
    pub fn wav(self) -> Vec<u8> {
        self.wav_at_volume(100)
    }
    /// Adjust the samples only. Never change the user's output device volume.
    fn wav_at_volume(self, volume: u8) -> Vec<u8> {
        let gain = f32::from(volume.min(100)) / 100.;
        let at = |ms: u32| (RATE * ms / 1000) as usize;
        let notes = self.notes();
        let length = notes.iter().map(|(_, from, ms)| at(from + ms)).max();
        let mut wave = vec![0f32; length.unwrap_or_default()];
        for (pitch, from, ms) in notes {
            let count = at(*ms);
            for n in 0..count {
                let time = n as f32 / RATE as f32;
                // A quick rise and a slow fall leave no click at either end.
                let rise = (time / 0.008).min(1.);
                let fall = (1. - n as f32 / count as f32).powi(2);
                let turn = std::f32::consts::TAU * pitch * time;
                let tone = turn.sin() + 0.25 * (2. * turn).sin();
                wave[at(*from) + n] += 0.35 * tone * rise * fall;
            }
        }
        let size = wave.len() as u32 * 2;
        let mut file = Vec::with_capacity(size as usize + 44);
        file.extend(b"RIFF");
        file.extend((size + 36).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16u32.to_le_bytes());
        for value in [1u16, 1] {
            file.extend(value.to_le_bytes());
        }
        file.extend(RATE.to_le_bytes());
        file.extend((RATE * 2).to_le_bytes());
        for value in [2u16, 16] {
            file.extend(value.to_le_bytes());
        }
        file.extend(b"data");
        file.extend(size.to_le_bytes());
        for sample in wave {
            let value = (gain * sample.clamp(-1., 1.) * f32::from(i16::MAX)) as i16;
            file.extend(value.to_le_bytes());
        }
        file
    }
}

/// The user's choices for this flavor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sounds {
    pub muted: bool,
    /// From 0 to 100.
    pub volume: u8,
    /// Only the events that differ from their default.
    pub events: BTreeMap<Event, bool>,
    /// Plays again while something waits for the user.
    pub remind: bool,
}
impl Default for Sounds {
    fn default() -> Self {
        Self {
            muted: false,
            volume: 60,
            events: BTreeMap::new(),
            remind: false,
        }
    }
}
impl Sounds {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn plays(&self, event: Event) -> bool {
        let usual = event != Event::Changed;
        !self.muted && self.volume > 0 && self.events.get(&event).copied().unwrap_or(usual)
    }
    pub fn toggle(&mut self, event: Event) {
        let usual = event != Event::Changed;
        let on = self.events.get(&event).copied().unwrap_or(usual);
        self.events.remove(&event);
        if on == usual {
            self.events.insert(event, !on);
        }
    }
}

/// What may deserve a sound, with something that tells two of them apart.
type Seen = BTreeSet<(Event, Id, Id)>;

fn look(state: &State) -> Seen {
    let mut seen = Seen::new();
    for task in state.tasks.values() {
        for w in task.workers.iter().filter_map(|id| state.workers.get(id)) {
            if w.replaced_by.is_some() || w.dropped {
                continue;
            }
            let request = w.progress.request.as_ref().map_or(0, |r| r.id);
            let event = match w.status() {
                _ if w.quota_blocked() => Event::Quota,
                _ if state.repeated_failure(w).is_some() => Event::Input,
                Status::WaitingApproval => Event::Approval,
                Status::WaitingInput => Event::Input,
                Status::Interrupted => Event::Interrupted,
                _ if w.needs_consent() => Event::Approval,
                _ => continue,
            };
            seen.insert((event, w.id, request));
        }
        for w in state.waiting_starts(task) {
            seen.insert((Event::Approval, w.id, 0));
        }
        if state.awaiting_attempt(task) {
            seen.insert((Event::Approval, task.id, Id::from(task.attempts)));
        }
        if let Some(to) = state.awaiting_tokens(task) {
            // A raise is a new question when more work waits.
            seen.insert((Event::Approval, task.id, Id::from(u16::MAX) + to));
        }
        if state.awaiting_release(task) {
            seen.insert((Event::Approval, task.id, 0));
        }
        seen.insert((Event::Changed, task.id, 0));
        if let Some(event) = ended(state, task) {
            // A later attempt can end the same task again.
            seen.insert((event, task.id, task.workers.len() as Id));
        }
    }
    seen
}
fn ended(state: &State, task: &Task) -> Option<Event> {
    if state.matches(task, Status::Failed) {
        Some(Event::Failed)
    } else if state.matches(task, Status::Completed) {
        Some(Event::Finished)
    } else if state.matches(task, Status::Cancelled) {
        Some(Event::Changed)
    } else {
        None
    }
}

/// Remembers what was already seen and when the last sound played.
#[derive(Default)]
pub struct Chooser {
    seen: Option<Seen>,
    last: Option<u64>,
    /// Came too soon after another sound.
    waiting: Option<(Event, Id, Id)>,
    /// When something began to wait for the user, or the last reminder.
    asked: Option<u64>,
}
impl Chooser {
    /// A sound may be due although nothing changed.
    pub fn is_waiting(&self) -> bool {
        self.waiting.is_some() || self.asked.is_some()
    }
    /// The one sound to play now. `now` is in milliseconds.
    pub fn next(&mut self, state: &State, sounds: &Sounds, now: u64) -> Option<Event> {
        let seen = look(state);
        let fresh: Vec<_> = match &self.seen {
            Some(before) => seen.difference(before).copied().collect(),
            // The app just opened. Only what still waits matters now.
            None => seen
                .iter()
                .filter(|(event, ..)| event.waits())
                .copied()
                .collect(),
        };
        let open = seen
            .iter()
            .find(|(event, ..)| event.waits() && sounds.plays(*event))
            .copied();
        let remind = match (open, self.asked) {
            (Some(_), Some(asked)) if sounds.remind && now.saturating_sub(asked) >= REMIND => open,
            _ => None,
        };
        self.asked = match open {
            Some(_) if remind.is_some() || fresh.iter().any(|(event, ..)| event.waits()) => {
                Some(now)
            }
            Some(_) => self.asked.or(Some(now)),
            None => None,
        };
        // A closed request needs no late sound.
        let found = self
            .waiting
            .take()
            .filter(|old| seen.contains(old))
            .into_iter()
            .chain(fresh)
            .chain(remind)
            .filter(|(event, ..)| sounds.plays(*event))
            .min();
        self.seen = Some(seen);
        let found = found?;
        if self.last.is_some_and(|last| now.saturating_sub(last) < GAP) {
            self.waiting = Some(found);
            return None;
        }
        self.last = Some(now);
        Some(found.0)
    }
}
