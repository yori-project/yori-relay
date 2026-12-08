//! `yori-relay --version`: the workspace's
//! version and the commit it was built from, saying a build that isn't the
//! release pipeline's is a local one, by the same rule as `yori --version`.

use crate::support::{exited, relay};

#[test]
fn its_version_is_the_workspace_s_with_its_commit_and_says_a_local_build() {
    let output = exited(relay(&[]).arg("--version"));
    assert!(output.status.success());
    let said = String::from_utf8(output.stdout).unwrap();
    let starts = format!("yori-relay {} (", env!("CARGO_PKG_VERSION"));
    assert!(said.starts_with(&starts) && said.trim_end().ends_with(", local build)"), "{said}");
}
