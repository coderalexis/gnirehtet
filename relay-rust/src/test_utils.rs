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

//! Helpers for the tests.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

/// A temporary directory, deleted when it is dropped.
pub struct TempDir(PathBuf);

impl TempDir {
    /// `name` must be different for every test: they are executed in parallel.
    pub fn new(name: &str) -> Self {
        Self::new_in(&env::temp_dir(), name)
    }

    pub fn new_in(parent: &Path, name: &str) -> Self {
        let path = parent.join(format!("gnirehtet-test-{}-{}", process::id(), name));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
