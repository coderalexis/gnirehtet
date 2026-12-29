/*
 * Copyright (C) 2017 Genymobile
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

//! The content of the window, from top to bottom. The user interface only has to lay it out.

use crate::icon::Icon;
use crate::machine::{Link, View};
use crate::texts;
use crate::traffic::Traffic;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Connect,
    Disconnect,
    Switch { serial: String, on: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// On the left of the next item.
    Icon(Icon),
    Title,
    Button(Command),
    /// Title of a section.
    Heading,
    Text,
    /// A less important text.
    Note,
    /// On the right of the next item. The command is the one executed when it is activated.
    Switch {
        on: bool,
        command: Command,
    },
    /// The items of the two columns are on the same row.
    Column {
        right: bool,
        style: ColumnStyle,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnStyle {
    Label,
    Value,
    Note,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Identify the item when the content changes, so that it is updated instead of being replaced.
    pub key: String,
    pub kind: Kind,
    /// Also read by the screen readers.
    pub text: String,
}

/// Return the content of the window.
pub fn items(view: &View, traffic: &Traffic) -> Vec<Item> {
    let mut items = Vec::new();
    let mut add = |key: String, kind: Kind, text: String| items.push(Item { key, kind, text });

    add("icon".into(), Kind::Icon(view.icon()), String::new());
    add("title".into(), Kind::Title, view.text());
    let (command, text) = if view.connect {
        (Command::Disconnect, texts::DISCONNECT)
    } else {
        (Command::Connect, texts::CONNECT)
    };
    add("connect".into(), Kind::Button(command), text.into());

    let columns = [
        (
            texts::DOWNLOAD,
            traffic.speeds.map(|(down, _)| down),
            traffic.down_total,
        ),
        (
            texts::UPLOAD,
            traffic.speeds.map(|(_, up)| up),
            traffic.up_total,
        ),
    ];
    for style in [ColumnStyle::Label, ColumnStyle::Value, ColumnStyle::Note] {
        for (i, (label, speed, total)) in columns.iter().enumerate() {
            let text = match style {
                ColumnStyle::Label => label.to_string(),
                ColumnStyle::Value => speed.map_or(texts::NO_SPEED.into(), texts::speed),
                ColumnStyle::Note => texts::session_total(*total),
            };
            let right = i == 1;
            let key = format!("{:?}-{}", style, i);
            add(key, Kind::Column { right, style }, text);
        }
    }

    add("devices".into(), Kind::Heading, texts::DEVICES.into());
    match &view.devices {
        None => add(
            "no-device".into(),
            Kind::Note,
            texts::CHECKING_DEVICES.into(),
        ),
        Some(devices) if devices.is_empty() => add(
            "no-device".into(),
            Kind::Note,
            texts::NO_DEVICE_CONNECTED.into(),
        ),
        Some(devices) => {
            for device in devices {
                let serial = &device.serial;
                let kind = Kind::Switch {
                    on: device.on,
                    command: Command::Switch {
                        serial: serial.clone(),
                        on: !device.on,
                    },
                };
                let text = texts::switch(&device.label, device.on);
                add(format!("switch-{}", serial), kind, text);
                add(format!("name-{}", serial), Kind::Text, device.label.clone());
                let link = link_text(device.link).to_string();
                add(format!("link-{}", serial), Kind::Note, link);
            }
        }
    }

    if !view.problems.is_empty() {
        add("problems".into(), Kind::Heading, texts::PROBLEMS.into());
        for (i, problem) in view.problems.iter().enumerate() {
            let text = match &problem.device {
                Some(device) => texts::about_device(device, &problem.message),
                None => problem.message.clone(),
            };
            add(format!("problem-{}", i), Kind::Text, text);
            if let Some(hint) = &problem.hint {
                add(format!("hint-{}", i), Kind::Note, format!("→ {}", hint));
            }
        }
    }
    items
}

fn link_text(link: Link) -> &'static str {
    match link {
        Link::Connected => texts::DEVICE_CONNECTED,
        Link::Connecting => texts::DEVICE_CONNECTING,
        Link::NotConnected => texts::DEVICE_NOT_CONNECTED,
        Link::Off => texts::DEVICE_OFF,
        Link::OffButActive => texts::DEVICE_OFF_ACTIVE,
        Link::Ready => texts::DEVICE_READY,
        Link::NotReady => texts::DEVICE_NOT_READY,
        Link::AlreadyActive => texts::DEVICE_ACTIVE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::{DeviceView, ProblemView, State};
    use std::collections::HashSet;

    fn view() -> View {
        let device = |serial: &str, on, link| DeviceView {
            serial: serial.to_string(),
            label: format!("Phone {}", serial),
            on,
            link,
        };
        View {
            state: State::Connected {
                count: 1,
                issue: None,
            },
            connect: true,
            devices: Some(vec![
                device("A", true, Link::Connected),
                device("B", false, Link::Off),
            ]),
            problems: vec![
                ProblemView {
                    device: Some("Phone A".to_string()),
                    message: "Message".to_string(),
                    hint: Some("solution".to_string()),
                },
                ProblemView {
                    device: None,
                    message: "Other".to_string(),
                    hint: None,
                },
            ],
        }
    }

    fn texts_of(items: &[Item]) -> Vec<&str> {
        items.iter().map(|item| item.text.as_str()).collect()
    }

    #[test]
    fn whole_window() {
        let traffic = Traffic {
            speeds: Some((21_500_000, 120_000)),
            down_total: 1_200_000_000,
            up_total: 5_000_000,
        };
        let items = items(&view(), &traffic);
        assert_eq!(
            [
                "",
                "Connected (1 device)",
                "Disconnect",
                "Download",
                "Upload",
                "21.5 MB/s",
                "120 KB/s",
                "1.2 GB in this session",
                "5.0 MB in this session",
                "Devices",
                "Phone A: on",
                "Phone A",
                "Connected",
                "Phone B: off",
                "Phone B",
                "Switched off",
                "Problems",
                "Phone A: Message",
                "→ solution",
                "Other",
            ],
            texts_of(&items)[..]
        );
        let keys: HashSet<_> = items.iter().map(|item| &item.key).collect();
        assert_eq!(items.len(), keys.len());
        // a switch does the opposite of its state
        for (key, expected) in [("switch-A", false), ("switch-B", true)] {
            let item = items.iter().find(|item| item.key == key).unwrap();
            assert!(
                matches!(&item.kind, Kind::Switch { on, command: Command::Switch { on: target, .. } }
                if *target == expected && *on != expected)
            );
        }
    }

    #[test]
    fn without_device_nor_problem() {
        let mut view = View {
            state: State::Stopped,
            connect: false,
            devices: None,
            problems: Vec::new(),
        };
        let traffic = Traffic::default();
        let result = items(&view, &traffic);
        let texts = texts_of(&result);
        assert_eq!(["", "Disconnected", "Connect"], texts[..3]);
        assert_eq!(["–", "–"], texts[5..7]);
        assert_eq!(["Devices", texts::CHECKING_DEVICES], texts[9..]);
        view.devices = Some(Vec::new());
        let result = items(&view, &traffic);
        assert_eq!(Some(&texts::NO_DEVICE_CONNECTED), texts_of(&result).last());
    }
}
