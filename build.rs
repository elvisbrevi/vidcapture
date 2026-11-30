//! Best-effort side effect of `cargo install`: install the project's portable
//! skills for Claude Code, Codex, and OpenCode without a second manual step.
//!
//! Gated to release builds (what `cargo install` and `cargo build --release`
//! use) so the debug edit-compile-test loop stays free of filesystem side
//! effects outside the target directory. Every write is best-effort: a
//! failure here must never fail the build.

use std::env;
use std::fs;
use std::path::PathBuf;

/// Skill files, relative to `.agents/` in the repo and to `~/.agents/` and
/// `~/.claude/` once installed.
const SKILL_FILES: &[&str] = &[
    "skills/vidcapture/SKILL.md",
    "skills/vidcapture/references/trailer-render.md",
    "skills/vidcapture-trailer/SKILL.md",
];

fn main() {
    println!("cargo:rerun-if-env-changed=VIDCAPTURE_SKIP_SKILL_INSTALL");
    for file in SKILL_FILES {
        println!("cargo:rerun-if-changed=.agents/{file}");
    }

    if env::var_os("VIDCAPTURE_SKIP_SKILL_INSTALL").is_some() {
        return;
    }
    if env::var("PROFILE").as_deref() != Ok("release") {
        return;
    }
    // Windows has no HOME; its home directory is USERPROFILE.
    let Some(home) = env::var_os("HOME").or_else(|| env::var_os("USERPROFILE")) else {
        return;
    };
    let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") else {
        return;
    };
    let home = PathBuf::from(home);
    for file in SKILL_FILES {
        let Ok(contents) = fs::read(PathBuf::from(&manifest_dir).join(".agents").join(file)) else {
            continue;
        };
        for target in [home.join(".agents").join(file), home.join(".claude").join(file)] {
            if fs::read(&target).map(|existing| existing == contents).unwrap_or(false) {
                continue;
            }

            let installed = target
                .parent()
                .map(fs::create_dir_all)
                .transpose()
                .and_then(|_| fs::write(&target, &contents));

            if installed.is_ok() {
                println!("cargo:warning=Installed {} to {}", file, target.display());
            }
        }
    }
}
