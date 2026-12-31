//! Persistent Linux virtual devices. Only created when the agent opts in.
use crate::agent::{Input, KEYS, lookup_key, validate_text};
use anyhow::{Context, Result};
use evdev::{
    AttributeSet, InputEvent, KeyCode, KeyEvent, RelativeAxisCode as Axis, RelativeAxisEvent,
    uinput::VirtualDevice,
};
use std::{
    io,
    sync::{Arc, Mutex},
    time::Duration,
};

struct Devices {
    mouse: VirtualDevice,
    keyboard: VirtualDevice,
}

pub struct NativeInput(Arc<Mutex<Devices>>);

impl NativeInput {
    pub fn open() -> Result<Self> {
        let mouse = VirtualDevice::builder()
            .context("input = 'uinput' requires read/write access to /dev/uinput")?
            .name("Arelius Mouse")
            .with_keys(&AttributeSet::from_iter([
                KeyCode::BTN_LEFT,
                KeyCode::BTN_RIGHT,
            ]))?
            .with_relative_axes(&AttributeSet::from_iter([
                Axis::REL_X,
                Axis::REL_Y,
                Axis::REL_WHEEL,
            ]))?
            .build()?;
        let mut keys = AttributeSet::from_iter(KEYS.iter().map(|&(_, _, key)| key));
        keys.insert(KeyCode::KEY_LEFTSHIFT);
        for &(first, plain, _) in ROWS {
            for offset in 0..plain.len() {
                keys.insert(KeyCode(first.0 + offset as u16));
            }
        }
        let keyboard = VirtualDevice::builder()?
            .name("Arelius Keyboard")
            .with_keys(&keys)?
            .build()?;
        Ok(Self(Arc::new(Mutex::new(Devices { mouse, keyboard }))))
    }

    pub async fn send(&self, event: Input) -> Result<String> {
        let devices = self.0.clone();
        tokio::task::spawn_blocking(move || {
            // Keep each request together, including Shift presses and releases.
            let mut devices = devices
                .lock()
                .map_err(|_| anyhow::anyhow!("input unavailable"))?;
            dispatch(event, |target, events| match target {
                Target::Mouse => devices.mouse.emit(events),
                Target::Keyboard => devices.keyboard.emit(events),
            })?;
            Ok(String::new())
        })
        .await?
    }
}

// Contiguous Linux key codes for the US layout, with and without Shift.
const ROWS: &[(KeyCode, &str, &str)] = &[
    (KeyCode::KEY_1, "1234567890-=", "!@#$%^&*()_+"),
    (KeyCode::KEY_Q, "qwertyuiop[]", "QWERTYUIOP{}"),
    (KeyCode::KEY_A, "asdfghjkl;'`", "ASDFGHJKL:\"~"),
    (KeyCode::KEY_BACKSLASH, "\\zxcvbnm,./", "|ZXCVBNM<>?"),
    (KeyCode::KEY_SPACE, " ", " "),
];

fn stroke(byte: u8) -> Result<(KeyCode, bool)> {
    for &(first, plain, shifted) in ROWS {
        for (row, shift) in [(plain, false), (shifted, true)] {
            if let Some(i) = row.bytes().position(|b| b == byte) {
                return Ok((KeyCode(first.0 + i as u16), shift));
            }
        }
    }
    anyhow::bail!("uinput supports printable US ASCII text only")
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Mouse,
    Keyboard,
}

fn dispatch(
    event: Input,
    mut emit: impl FnMut(Target, &[InputEvent]) -> io::Result<()>,
) -> Result<()> {
    let mut tap = |target, code, shift| -> io::Result<()> {
        let down = *KeyEvent::new(code, 1);
        let up = *KeyEvent::new(code, 0);
        if shift {
            emit(target, &[*KeyEvent::new(KeyCode::KEY_LEFTSHIFT, 1), down])?;
            emit(target, &[up, *KeyEvent::new(KeyCode::KEY_LEFTSHIFT, 0)])
        } else {
            emit(target, &[down])?;
            emit(target, &[up])
        }
    };
    match event {
        Input::Move { x, y } => emit(
            Target::Mouse,
            &[
                *RelativeAxisEvent::new(Axis::REL_X, x.into()),
                *RelativeAxisEvent::new(Axis::REL_Y, y.into()),
            ],
        )?,
        Input::Scroll { up } => emit(
            Target::Mouse,
            &[*RelativeAxisEvent::new(
                Axis::REL_WHEEL,
                if up { 1 } else { -1 },
            )],
        )?,
        Input::Click { right } => tap(
            Target::Mouse,
            if right {
                KeyCode::BTN_RIGHT
            } else {
                KeyCode::BTN_LEFT
            },
            false,
        )?,
        Input::Key { key } => tap(Target::Keyboard, lookup_key(&key)?.1, false)?,
        Input::Text { text } => {
            validate_text(&text)?;
            // Reject the entire string before typing anything into the focused app.
            let strokes = text.bytes().map(stroke).collect::<Result<Vec<_>>>()?;
            for (code, shift) in strokes {
                tap(Target::Keyboard, code, shift)?;
                // Avoid overrunning the compositor's event buffer on long strings.
                std::thread::sleep(Duration::from_millis(4));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reports(event: Input) -> Vec<(Target, Vec<InputEvent>)> {
        let mut frames = Vec::new();
        dispatch(event, |device, events| {
            frames.push((device, events.to_vec()));
            Ok(())
        })
        .unwrap();
        frames
    }

    #[test]
    fn mouse_reports_preserve_direction_and_release_buttons() {
        assert_eq!(
            reports(Input::Move { x: -20, y: 8 }),
            [(
                Target::Mouse,
                vec![
                    *RelativeAxisEvent::new(Axis::REL_X, -20),
                    *RelativeAxisEvent::new(Axis::REL_Y, 8),
                ]
            )]
        );
        for (up, value) in [(true, 1), (false, -1)] {
            assert_eq!(
                reports(Input::Scroll { up }),
                [(
                    Target::Mouse,
                    vec![*RelativeAxisEvent::new(Axis::REL_WHEEL, value)]
                )]
            );
        }
        for (right, code) in [(true, KeyCode::BTN_RIGHT), (false, KeyCode::BTN_LEFT)] {
            assert_eq!(
                reports(Input::Click { right }),
                [
                    (Target::Mouse, vec![*KeyEvent::new(code, 1)]),
                    (Target::Mouse, vec![*KeyEvent::new(code, 0)]),
                ]
            );
        }
    }

    #[test]
    fn keyboard_and_media_taps_are_balanced() {
        for &(key, _, code) in KEYS {
            assert_eq!(
                reports(Input::Key { key: key.into() }),
                [
                    (Target::Keyboard, vec![*KeyEvent::new(code, 1)]),
                    (Target::Keyboard, vec![*KeyEvent::new(code, 0)]),
                ]
            );
        }
        assert_eq!(
            reports(Input::Text { text: "A!".into() }),
            [
                (
                    Target::Keyboard,
                    vec![
                        *KeyEvent::new(KeyCode::KEY_LEFTSHIFT, 1),
                        *KeyEvent::new(KeyCode::KEY_A, 1)
                    ]
                ),
                (
                    Target::Keyboard,
                    vec![
                        *KeyEvent::new(KeyCode::KEY_A, 0),
                        *KeyEvent::new(KeyCode::KEY_LEFTSHIFT, 0)
                    ]
                ),
                (
                    Target::Keyboard,
                    vec![
                        *KeyEvent::new(KeyCode::KEY_LEFTSHIFT, 1),
                        *KeyEvent::new(KeyCode::KEY_1, 1)
                    ]
                ),
                (
                    Target::Keyboard,
                    vec![
                        *KeyEvent::new(KeyCode::KEY_1, 0),
                        *KeyEvent::new(KeyCode::KEY_LEFTSHIFT, 0)
                    ]
                ),
            ]
        );
        for byte in b' '..=b'~' {
            assert!(stroke(byte).is_ok());
        }
    }

    #[test]
    fn invalid_input_emits_nothing() {
        for event in [
            Input::Text {
                text: String::new(),
            },
            Input::Text {
                text: "abc\n".into(),
            },
            Input::Text {
                text: "hello 🐈".into(),
            },
            Input::Text {
                text: "a".repeat(257),
            },
            Input::Key {
                key: "unknown".into(),
            },
        ] {
            assert!(dispatch(event, |_, _| panic!("unexpected input")).is_err());
        }
    }
}
