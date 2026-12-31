use super::uinput::NativeInput;
use crate::{
    agent::{Input, Key},
    config::Backend,
    platform::execute,
};
use anyhow::{Result, bail};
use evdev::KeyCode;
use tokio::process::Command;

pub enum InputDevice {
    Native(NativeInput),
    Xdotool,
    Ydotool,
}

impl InputDevice {
    pub fn problem(&self) -> Option<&'static str> {
        match self {
            Self::Xdotool if !std::path::Path::new("/usr/bin/xdotool").is_file() => {
                Some("Install xdotool.")
            }
            Self::Xdotool if std::env::var_os("DISPLAY").is_none() => {
                Some("X11 display unavailable.")
            }
            Self::Ydotool if !std::path::Path::new("/usr/bin/ydotool").is_file() => {
                Some("Install ydotool.")
            }
            _ => None,
        }
    }

    pub fn open(backend: Backend) -> Result<Self> {
        Ok(match backend {
            Backend::Uinput => Self::Native(NativeInput::open()?),
            Backend::Xdotool => Self::Xdotool,
            Backend::Ydotool => Self::Ydotool,
            Backend::SendInput => bail!("sendinput is Windows-only"),
        })
    }

    pub async fn send(&self, event: Input) -> Result<String> {
        let program = match self {
            Self::Native(device) => return device.send(event).await,
            Self::Xdotool => "/usr/bin/xdotool",
            Self::Ydotool => "/usr/bin/ydotool",
        };
        let mut cmd = Command::new(program);
        cmd.args(input_args(matches!(self, Self::Xdotool), &event));
        let stdin = match event {
            Input::Text { text } => Some(text),
            _ => None,
        };
        execute(cmd, stdin).await
    }
}

pub(super) fn linux_key(key: Key) -> (&'static str, KeyCode) {
    match key {
        Key::Enter => ("Return", KeyCode::KEY_ENTER),
        Key::Backspace => ("BackSpace", KeyCode::KEY_BACKSPACE),
        Key::Tab => ("Tab", KeyCode::KEY_TAB),
        Key::Escape => ("Escape", KeyCode::KEY_ESC),
        Key::Left => ("Left", KeyCode::KEY_LEFT),
        Key::Right => ("Right", KeyCode::KEY_RIGHT),
        Key::Up => ("Up", KeyCode::KEY_UP),
        Key::Down => ("Down", KeyCode::KEY_DOWN),
        Key::Space => ("space", KeyCode::KEY_SPACE),
        Key::Play => ("XF86AudioPlay", KeyCode::KEY_PLAYPAUSE),
        Key::Mute => ("XF86AudioMute", KeyCode::KEY_MUTE),
        Key::VolumeUp => ("XF86AudioRaiseVolume", KeyCode::KEY_VOLUMEUP),
        Key::VolumeDown => ("XF86AudioLowerVolume", KeyCode::KEY_VOLUMEDOWN),
    }
}

fn input_args(x11: bool, event: &Input) -> Vec<String> {
    let args = match *event {
        Input::Move { x, y } => {
            return vec![
                if x11 {
                    "mousemove_relative"
                } else {
                    "mousemove"
                }
                .into(),
                "--".into(),
                x.to_string(),
                y.to_string(),
            ];
        }
        Input::Click { right } => vec![
            "click",
            match (x11, right) {
                (true, false) => "1",
                (true, true) => "3",
                (false, false) => "0xC0",
                (false, true) => "0xC1",
            },
        ],
        Input::Scroll { up } if x11 => vec!["click", if up { "4" } else { "5" }],
        Input::Scroll { up } => vec!["mousemove", "-w", "--", "0", if up { "1" } else { "-1" }],
        // Keep typed text out of process listings and disable escape expansion.
        Input::Text { .. } => vec!["type", "--file", "-"],
        Input::Key { key } => {
            let (symbol, code) = linux_key(key);
            if !x11 {
                let code = code.code();
                return vec!["key".into(), format!("{code}:1"), format!("{code}:0")];
            }
            vec!["key", symbol]
        }
    };
    args.into_iter().map(String::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_type_via_stdin() {
        for x11 in [true, false] {
            let args = input_args(
                x11,
                &Input::Text {
                    text: "--help".into(),
                },
            );
            assert_eq!(args, ["type", "--file", "-"]);
        }
    }
}
