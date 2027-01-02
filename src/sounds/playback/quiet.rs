//! Only query notification preferences, never change system settings.
//! Unavailable integrations leave the user's Mandoor sound choice in effect.

#[cfg(windows)]
pub(super) fn active() -> bool {
    use windows::{
        UI::Notifications::{ToastNotificationManager, ToastNotificationMode},
        Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    };
    use windows_sys::Win32::UI::Shell::{QUNS_ACCEPTS_NOTIFICATIONS, SHQueryUserNotificationState};

    // SAFETY: This is a fresh playback thread. Balance each successful
    // initialization here after all the temporary WinRT objects have dropped.
    let mode = if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
        let result = ToastNotificationManager::GetDefault()
            .and_then(|manager| manager.NotificationMode())
            .map(|mode| mode == ToastNotificationMode::Unrestricted)
            .ok();
        unsafe { RoUninitialize() };
        result
    } else {
        None
    };
    let mut state = 0;
    // SAFETY: A writable QUERY_USER_NOTIFICATION_STATE for this synchronous call.
    let shell = (unsafe { SHQueryUserNotificationState(&mut state) } == 0)
        .then_some(state == QUNS_ACCEPTS_NOTIFICATIONS);
    suppressed(mode, shell)
}

#[cfg(any(windows, test))]
fn suppressed(mode_allows: Option<bool>, shell_allows: Option<bool>) -> bool {
    mode_allows == Some(false) || shell_allows == Some(false)
}

#[cfg(any(target_os = "linux", all(test, unix)))]
mod linux {
    use std::{
        io::{Read, Seek},
        process::{Command, Stdio},
        time::Duration,
    };

    #[derive(Debug, PartialEq)]
    enum Desktop {
        Gnome,
        Plasma,
    }

    fn desktop(names: &str) -> Option<Desktop> {
        names.split(':').find_map(|name| {
            if name.eq_ignore_ascii_case("GNOME") {
                Some(Desktop::Gnome)
            } else if name.eq_ignore_ascii_case("KDE") {
                Some(Desktop::Plasma)
            } else {
                None
            }
        })
    }

    fn query(cmd: &mut Command, quiet_value: &str, limit: Duration) -> std::io::Result<bool> {
        // Anonymous output avoids a blocked pipe if a helper inherits stdout.
        let mut output = tempfile::tempfile()?;
        let child = cmd
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(Stdio::null())
            .spawn()?;
        let Some(status) = super::super::wait_bounded(child, limit)? else {
            return Ok(true); // Skip a stale alert after a hung desktop service.
        };
        if !status.success() || output.metadata()?.len() > 32 {
            return Ok(false);
        }
        output.rewind()?;
        let mut text = String::new();
        output.take(33).read_to_string(&mut text)?;
        Ok(text.trim() == quiet_value)
    }

    #[cfg(target_os = "linux")]
    pub(in super::super) fn active() -> bool {
        let names = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let limit = Duration::from_millis(300);
        match desktop(&names) {
            Some(Desktop::Gnome) => query(
                Command::new("/usr/bin/gsettings").args([
                    "get",
                    "org.gnome.desktop.notifications",
                    "show-banners",
                ]),
                "false",
                limit,
            ),
            Some(Desktop::Plasma) => query(
                Command::new("/usr/bin/busctl").args([
                    "--user",
                    "--auto-start=no",
                    "get-property",
                    "org.freedesktop.Notifications",
                    "/org/freedesktop/Notifications",
                    "org.freedesktop.Notifications",
                    "Inhibited",
                ]),
                "b true",
                limit,
            ),
            None => return false,
        }
        .unwrap_or(false)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn notification_queries_are_desktop_specific_and_bounded() {
            assert_eq!(desktop("ubuntu:GNOME"), Some(Desktop::Gnome));
            assert_eq!(desktop("kde"), Some(Desktop::Plasma));
            assert_eq!(desktop("OTHER"), None);
            let check = |s: &str, expected: &str| {
                query(
                    Command::new("/bin/echo").arg(s),
                    expected,
                    Duration::from_secs(2),
                )
                .unwrap()
            };
            assert!(check("false", "false"));
            assert!(!check("true", "false"));
            assert!(check("b true", "b true"));
            assert!(!check("b false", "b true"));
            assert!(!check("error: b true", "b true"));
            assert!(!check(&format!("false{}", " ".repeat(50)), "false"));
            assert!(
                query(
                    &mut Command::new("/missing/mandoor-setting"),
                    "false",
                    Duration::from_secs(1)
                )
                .is_err()
            );
            assert!(
                query(
                    Command::new("/bin/sleep").arg("10"),
                    "false",
                    Duration::from_millis(60)
                )
                .unwrap()
            );
        }
    }
}

#[cfg(target_os = "linux")]
pub(super) use linux::active;

#[cfg(test)]
#[test]
fn either_windows_restriction_suppresses_the_cue() {
    for other in [None, Some(true), Some(false)] {
        assert!(suppressed(other, Some(false)));
        assert!(suppressed(Some(false), other));
    }
    assert!(!suppressed(None, None));
    assert!(!suppressed(Some(true), None));
    assert!(!suppressed(Some(true), Some(true)));
}
