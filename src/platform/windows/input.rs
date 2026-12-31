//! Send a complete gesture in one call so other input cannot interleave its events.
use crate::{
    agent::{Input, Key},
    config::Backend,
};
use anyhow::{Result, ensure};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

pub struct InputDevice;

impl InputDevice {
    pub fn problem(&self) -> Option<&'static str> {
        super::desktop::problem()
    }

    pub fn open(backend: Backend) -> Result<Self> {
        ensure!(matches!(backend, Backend::SendInput), "expected sendinput");
        Ok(Self)
    }

    pub async fn send(&self, event: Input) -> Result<String> {
        tokio::task::spawn_blocking(move || {
            let events = encode(event);
            if let Some(reason) = super::desktop::problem() {
                anyhow::bail!(reason);
            }
            // SAFETY: the slice holds initialized Win32 INPUT records for the entire call.
            let sent = unsafe {
                SendInput(events.len() as u32, events.as_ptr(), size_of::<INPUT>() as i32)
            };
            ensure!(
                sent as usize == events.len(),
                "Windows accepted {sent}/{} input events. Check that the agent runs in the unlocked desktop session and the target is not elevated.",
                events.len()
            );
            Ok(String::new())
        }).await?
    }
}

fn mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data as u32,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn tap(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> [INPUT; 2] {
    [flags, flags | KEYEVENTF_KEYUP].map(|flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    })
}

fn virtual_key(key: Key) -> (VIRTUAL_KEY, KEYBD_EVENT_FLAGS) {
    match key {
        Key::Enter => (VK_RETURN, 0),
        Key::Backspace => (VK_BACK, 0),
        Key::Tab => (VK_TAB, 0),
        Key::Escape => (VK_ESCAPE, 0),
        Key::Space => (VK_SPACE, 0),
        Key::Left => (VK_LEFT, KEYEVENTF_EXTENDEDKEY),
        Key::Right => (VK_RIGHT, KEYEVENTF_EXTENDEDKEY),
        Key::Up => (VK_UP, KEYEVENTF_EXTENDEDKEY),
        Key::Down => (VK_DOWN, KEYEVENTF_EXTENDEDKEY),
        Key::Play => (VK_MEDIA_PLAY_PAUSE, KEYEVENTF_EXTENDEDKEY),
        Key::Mute => (VK_VOLUME_MUTE, KEYEVENTF_EXTENDEDKEY),
        Key::VolumeUp => (VK_VOLUME_UP, KEYEVENTF_EXTENDEDKEY),
        Key::VolumeDown => (VK_VOLUME_DOWN, KEYEVENTF_EXTENDEDKEY),
    }
}

fn encode(event: Input) -> Vec<INPUT> {
    match event {
        Input::Move { x, y } => vec![mouse(MOUSEEVENTF_MOVE, x.into(), y.into(), 0)],
        Input::Click { right } => {
            let (down, up) = if right {
                (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
            } else {
                (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
            };
            vec![mouse(down, 0, 0, 0), mouse(up, 0, 0, 0)]
        }
        Input::Scroll { up } => vec![mouse(MOUSEEVENTF_WHEEL, 0, 0, if up { 120 } else { -120 })],
        Input::Key { key } => {
            let (vk, flags) = virtual_key(key);
            tap(vk, 0, flags).into()
        }
        Input::Text { text } => text
            .encode_utf16()
            .flat_map(|unit| tap(0, unit, KEYEVENTF_UNICODE))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mouse_record(event: &INPUT) -> MOUSEINPUT {
        assert_eq!(event.r#type, INPUT_MOUSE);
        // SAFETY: encode sets the union member corresponding to the checked type.
        unsafe { event.Anonymous.mi }
    }

    #[test]
    fn relative_mouse_buttons_and_wheel() {
        let movement = mouse_record(&encode(Input::Move { x: -12, y: 4 })[0]);
        assert_eq!(
            (movement.dwFlags, movement.dx, movement.dy),
            (MOUSEEVENTF_MOVE, -12, 4)
        );
        for (up, delta) in [(true, 120), (false, -120)] {
            let wheel = mouse_record(&encode(Input::Scroll { up })[0]);
            assert_eq!(
                (wheel.dwFlags, wheel.mouseData as i32),
                (MOUSEEVENTF_WHEEL, delta)
            );
        }
        for (right, down, up) in [
            (true, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            (false, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        ] {
            let events = encode(Input::Click { right });
            assert_eq!(
                events
                    .iter()
                    .map(|e| mouse_record(e).dwFlags)
                    .collect::<Vec<_>>(),
                [down, up]
            );
        }
    }

    fn keys(event: Input) -> Vec<(u16, u16, u32)> {
        encode(event)
            .iter()
            .map(|e| {
                assert_eq!(e.r#type, INPUT_KEYBOARD);
                // SAFETY: encode sets the union member corresponding to the checked type.
                let key = unsafe { e.Anonymous.ki };
                (key.wVk, key.wScan, key.dwFlags)
            })
            .collect()
    }

    #[test]
    fn named_keys_are_balanced() {
        for (key, vk, flags) in [
            (Key::Enter, VK_RETURN, 0),
            (Key::Left, VK_LEFT, KEYEVENTF_EXTENDEDKEY),
            (Key::Play, VK_MEDIA_PLAY_PAUSE, KEYEVENTF_EXTENDEDKEY),
            (Key::Mute, VK_VOLUME_MUTE, KEYEVENTF_EXTENDEDKEY),
            (Key::VolumeUp, VK_VOLUME_UP, KEYEVENTF_EXTENDEDKEY),
            (Key::VolumeDown, VK_VOLUME_DOWN, KEYEVENTF_EXTENDEDKEY),
        ] {
            assert_eq!(
                keys(Input::Key { key }),
                [(vk, 0, flags), (vk, 0, flags | KEYEVENTF_KEYUP)]
            );
        }
    }

    #[test]
    fn unicode_includes_surrogate_pairs() {
        let records = keys(Input::Text {
            text: "é🐈".into()
        });
        let expected: Vec<_> = [0xe9, 0xd83d, 0xdc08]
            .into_iter()
            .flat_map(|unit| {
                [
                    (0, unit, KEYEVENTF_UNICODE),
                    (0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
                ]
            })
            .collect();
        assert_eq!(records, expected);
    }
}
