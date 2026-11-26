// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use std::{env, fs, path::PathBuf};

fn main() {
    let package = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("Cargo package root"));
    let source = fs::canonicalize(package.join("src")).expect("physical xtask source directory");
    let owner = source.parent().expect("xtask source owner");
    assert_eq!(source, owner.join("src"), "unexpected xtask source layout");
    println!("cargo::rerun-if-changed=src");
    println!(
        "cargo::rustc-env=SIM_XTASK_SOURCE_OWNER={}",
        owner.display()
    );
}
