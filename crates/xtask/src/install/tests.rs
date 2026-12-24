//! The installer against a made-up home and a host that only records what it is asked to run.

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::PathBuf;
use std::{env, fs, process};

use super::{Machine, Options, RunMode, parse_options, run};
use crate::install_report::Report;

struct Home {
    root: PathBuf,
    /// Commands that fail, by a part of their line.
    failing: Vec<&'static str>,
    version: &'static str,
    calls: RefCell<Vec<String>>,
}

impl Home {
    fn new(name: &str) -> Self {
        let root = env::temp_dir().join(format!("ork-install-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let home = Self {
            root,
            failing: Vec::new(),
            version: "ork 0.1.0\n",
            calls: RefCell::new(Vec::new()),
        };
        home.write("built/ork", "new");
        home
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.root.join(path)).ok()
    }

    fn names(&self, path: &str) -> Vec<String> {
        fs::read_dir(self.root.join(path))
            .into_iter()
            .flatten()
            .map(|it| it.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    fn install(&self, options: &[&str], is_mac: bool) -> Report {
        self.install_with_path(options, is_mac, self.root.join(".local/bin").into())
    }

    fn install_with_path(&self, options: &[&str], is_mac: bool, path: OsString) -> Report {
        let Options { is_check, desktop } = parse_options(options).unwrap();
        self.calls.borrow_mut().clear();
        let exec = |mode: RunMode, program: &str, arguments: &[&str]| {
            self.answer(mode, program, arguments)
        };
        run(&Machine {
            home: self.root.clone(),
            path,
            cargo: "cargo".to_owned(),
            target_dir: self.root.join("target"),
            built_ork: self.root.join("built/ork"),
            is_mac,
            is_check,
            desktop,
            exec: &exec,
        })
    }

    fn answer(&self, mode: RunMode, program: &str, arguments: &[&str]) -> Result<String, String> {
        let line = format!("{program} {}", arguments.join(" "))
            .replace(&self.root.display().to_string(), "~");
        if mode == RunMode::Capture {
            return Ok(self.version.to_owned());
        }
        self.calls.borrow_mut().push(line.clone());
        if self.failing.iter().any(|part| line.contains(part)) {
            return Err("it broke".to_owned());
        }
        Ok(String::new())
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

const BUILD: &str = "cargo build --release --locked --package ork --target-dir ~/target";
const SETUP: &str = "~/.local/bin/ork setup";
const HERDR: &str = "sh adapters/herdr/install.sh --ork ~/.local/bin/ork";
const MACOS: &str = "sh adapters/macos/install.sh --ork ~/.local/bin/ork";
const PLASMA: &str = "sh adapters/plasma/install.sh --ork ~/.local/bin/ork";

#[test]
fn only_known_options_are_taken() {
    let both = Options {
        is_check: true,
        desktop: true,
    };
    assert_eq!(parse_options(&["--desktop", "--check"]), Some(both));
    assert_eq!(parse_options(&[]), Some(Options::default()));
    assert_eq!(parse_options(&["--bogus"]), None);
}

#[test]
fn a_first_install_builds_places_and_sets_up_and_the_next_one_replaces() {
    let home = Home::new("first");
    let report = home.install(&[], true);
    assert!(report.ok, "{:?}", report.problems);
    assert_eq!(*home.calls.borrow(), [BUILD, SETUP]);
    assert_eq!(home.read(".local/bin/ork").as_deref(), Some("new"));

    home.write("built/ork", "newer");
    assert!(home.install(&[], true).ok);
    assert_eq!(home.read(".local/bin/ork").as_deref(), Some("newer"));
    assert_eq!(home.names(".local/bin"), ["ork"]);
}

#[test]
fn adapters_are_installed_where_they_are_used_or_asked_for() {
    let home = Home::new("adapters");
    home.write(".config/herdr-app/layout.json", "{}");
    home.install(&[], true);
    assert_eq!(*home.calls.borrow(), [BUILD, SETUP, HERDR]);
    home.install(&["--desktop"], true);
    assert_eq!(*home.calls.borrow(), [BUILD, SETUP, HERDR, MACOS]);
    home.install(&["--desktop"], false);
    assert_eq!(*home.calls.borrow(), [BUILD, SETUP, HERDR, PLASMA]);

    home.write("Applications/Ork Quota.app/Contents/Info.plist", "");
    home.install(&[], true);
    assert_eq!(*home.calls.borrow(), [BUILD, SETUP, HERDR, MACOS]);
}

#[test]
fn a_check_names_the_steps_and_changes_nothing() {
    let home = Home::new("check");
    home.write(".config/herdr-app/layout.json", "{}");
    let report = home.install(&["--check", "--desktop"], true);
    assert!(home.calls.borrow().is_empty());
    assert_eq!(home.read(".local/bin/ork"), None);
    assert_eq!(
        report.render(),
        [
            "Nothing was changed (--check).",
            "install  ~/.local/bin/ork",
            "setup    ~/.local/bin/ork",
            "install  ~/.config/herdr-app",
            "install  ~/Applications/Ork Quota.app",
        ]
    );
}

#[test]
fn nothing_is_changed_when_the_start_is_wrong() {
    let mut home = Home::new("wrong");
    let report = home.install_with_path(&[], true, "/usr/bin".into());
    assert!(report.problems.concat().contains("not on PATH"));
    assert!(home.calls.borrow().is_empty());

    home.write(".local/bin/ork", "old");
    home.failing = vec!["cargo build"];
    assert!(!home.install(&[], true).ok);
    assert_eq!(*home.calls.borrow(), [BUILD]);

    home.version = "something else 2.0\n";
    let report = home.install(&[], true);
    assert!(
        report
            .problems
            .concat()
            .contains("belongs to another program")
    );
    assert!(home.calls.borrow().is_empty());
    assert_eq!(home.read(".local/bin/ork").as_deref(), Some("old"));
}

#[test]
fn a_binary_that_cannot_be_placed_leaves_no_trace_and_stops_the_install() {
    let home = Home::new("place");
    home.write(".local/bin/ork/in-the-way", "");
    let report = home.install(&[], true);
    assert!(report.problems.concat().starts_with("~/.local/bin/ork: "));
    assert_eq!(*home.calls.borrow(), [BUILD]);
    assert_eq!(home.names(".local/bin"), ["ork"]);
}

#[test]
fn what_failed_is_said_with_the_command_that_tries_again() {
    let mut home = Home::new("failed");
    home.write(".config/herdr-app/layout.json", "{}");
    home.failing = vec!["ork setup", "herdr", "macos"];
    let report = home.install(&["--desktop"], true);
    assert!(!report.ok);
    let text = report.render().join("\n");
    assert!(
        text.contains("error: ~/.local/bin/ork setup failed"),
        "{text}"
    );
    assert!(
        text.contains("error: adapters/herdr/install.sh: it broke"),
        "{text}"
    );
    assert!(
        text.ends_with(
            "Not done yet: setting up the harnesses (ork setup), installing the Herdr integration \
             and installing the quota display. Fix what failed above and run cargo xtask install \
             --desktop again."
        ),
        "{text}"
    );

    home.failing = vec!["macos"];
    let text = home.install(&["--desktop"], true).render().join("\n");
    assert!(
        text.ends_with("try again with: cargo xtask install --desktop"),
        "{text}"
    );
}
