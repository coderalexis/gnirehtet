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

//! Everything which does not depend on the user interface of the system.
//!
//! This program never handles the network by itself: it executes the command line `gnirehtet` and
//! displays what `gnirehtet status --json` reports.

pub mod autostart;
pub mod canvas;
pub mod cli;
pub mod controller;
pub mod guide;
pub mod icon;
pub mod ignored_devices;
pub mod journal;
pub mod json;
pub mod log_events;
pub mod machine;
pub mod notification_icon;
pub mod pages;
pub mod platform;
pub mod reason;
pub mod settings;
pub mod status;
pub mod supervisor;
pub mod texts;
pub mod traffic;
pub mod window_model;
