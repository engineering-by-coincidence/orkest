//! What the user allows to be used where. They write that into a file, and nothing here changes it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

use ork_harness::Worker;
use ork_home::at;
use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, Visitor};
use serde_json::Value;

use crate::{Order, real_directory};

/// The file, in the home of the user.
const FILE: &str = ".config/ork/policy.json";

/// What may be used in a directory and below it, and which hosts may be reached.
pub struct Policy {
    file: PathBuf,
    exists: bool,
    directories: BTreeMap<PathBuf, Vec<Permit>>,
    hosts: BTreeMap<String, Folders>,
}

/// Where folders of this machine are on another one. A path from the home there has no `/` in front.
type Folders = BTreeMap<PathBuf, PathBuf>;

/// Something that may be used. What it leaves out does not matter.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Permit {
    harness: String,
    /// In this, `*` stands for any text.
    model: Option<String>,
    /// As an order names it.
    account: Option<PathBuf>,
    /// Whether this order may spend bought credits.
    #[serde(default)]
    credits: bool,
    /// Whether its agent may work in a pane without asking anyone first.
    #[serde(default)]
    yolo: bool,
}

/// What an order may do that nobody but the user can allow.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Extras {
    pub credits: bool,
    pub yolo: bool,
}

/// An order or a host that the user does not allow.
#[derive(Debug)]
pub struct Refusal {
    what: String,
    label: &'static str,
    allowed: String,
    file: PathBuf,
}

type Loaded = (BTreeMap<PathBuf, Vec<Permit>>, BTreeMap<String, Folders>);

/// Takes what the file lists as it comes. A map would drop one of two entries with the same name.
struct Entries;

/// True when `name` is a host name as `ssh` knows it.
pub fn is_host(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && chars.all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '.' | '_' | '-'))
}

impl Policy {
    /// Reads the file, if there is one. A mistake in it is an error, because it could allow too much.
    pub fn read(user_home: &Path) -> io::Result<Self> {
        let file = user_home.join(FILE);
        let loaded = list(&file, user_home).map_err(|error| at(&file, &error))?;
        let exists = loaded.is_some();
        let (directories, hosts) = loaded.unwrap_or_default();
        Ok(Self {
            file,
            exists,
            directories,
            hosts,
        })
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    pub fn exists(&self) -> bool {
        self.exists
    }

    /// Refuses a host that is not listed under `"hosts"`.
    pub fn check_host(&self, host: &str) -> Result<(), Refusal> {
        if self.hosts.contains_key(host) {
            return Ok(());
        }
        let hosts: Vec<_> = self.hosts.keys().map(String::as_str).collect();
        Err(Refusal {
            what: format!("the host {host}"),
            label: "allowed",
            allowed: hosts.join(", "),
            file: self.file.clone(),
        })
    }

    /// Where a directory of this machine is on a host, if the user says that of a folder around it.
    pub fn place(&self, host: &str, directory: &Path) -> Option<PathBuf> {
        let folders = self.hosts.get(host)?;
        // The closest folder counts.
        let mut around = directory.ancestors();
        let (here, there) = around.find_map(|it| folders.get_key_value(it))?;
        let below = directory.strip_prefix(here).ok()?;
        Some(there.components().chain(below.components()).collect())
    }

    /// Refuses an order that is not allowed in each of these places. Returns what else every covering
    /// entry (at least one) allows.
    pub fn check(&self, order: &Order, places: &[&Path]) -> Result<Extras, Refusal> {
        let mut extras: Option<Extras> = None;
        for place in places {
            // The closest directory counts.
            let mut around = place.ancestors();
            let listed = around.find_map(|it| self.directories.get_key_value(it));
            let Some((directory, permits)) = listed else {
                continue;
            };
            if !permits.iter().any(|permit| permit.covers(order)) {
                let permits: Vec<_> = permits.iter().map(ToString::to_string).collect();
                let order = describe(&order.harness, Some(&order.model), Some(&order.account));
                return Err(Refusal {
                    what: format!("{order} in {}", directory.display()),
                    label: "allowed there",
                    allowed: permits.join(", "),
                    file: self.file.clone(),
                });
            }
            let covering = || permits.iter().filter(|permit| permit.covers(order));
            let before = extras.unwrap_or(Extras {
                credits: true,
                yolo: true,
            });
            extras = Some(Extras {
                credits: before.credits && covering().any(|permit| permit.credits),
                yolo: before.yolo && covering().any(|permit| permit.yolo),
            });
        }
        Ok(extras.unwrap_or_default())
    }
}

impl<'de> Visitor<'de> for Entries {
    type Value = Vec<(String, Value)>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("directories and what may be used there")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        std::iter::from_fn(|| map.next_entry().transpose()).collect()
    }
}

impl Permit {
    fn covers(&self, order: &Order) -> bool {
        let model = self.model.as_ref();
        let account = self.account.as_ref();
        self.harness == order.harness
            && model.is_none_or(|it| fits(&order.model, it))
            && account.is_none_or(|it| it == Path::new(&order.account))
    }
}

impl fmt::Display for Permit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let account = self.account.as_ref().map(|it| it.display().to_string());
        let text = describe(&self.harness, self.model.as_deref(), account.as_deref());
        formatter.write_str(&text)
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let allowed = if self.allowed.is_empty() {
            "nothing"
        } else {
            &self.allowed
        };
        write!(
            formatter,
            "the user does not allow {}\n{}: {allowed}\nonly the user changes that, in {}",
            self.what,
            self.label,
            self.file.display()
        )
    }
}

/// What a file allows, by the directories that its paths lead to and the hosts that it names.
fn list(file: &Path, user_home: &Path) -> io::Result<Option<Loaded>> {
    let text = match fs::read(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // No file means no limits. A link that leads nowhere means that somebody wanted some.
            let mut links = file.ancestors().filter(|it| it.is_symlink());
            return match links.find(|it| !it.exists()) {
                Some(link) => Err(mistake(&link.display(), "this link leads nowhere")),
                None => Ok(None),
            };
        }
        text => text?,
    };
    let mut reader = serde_json::Deserializer::from_slice(&text);
    let entries = reader.deserialize_map(Entries)?;
    reader.end()?;
    let mut directories = BTreeMap::new();
    let mut hosts = None;
    for (key, value) in entries {
        if key == "hosts" {
            if hosts.is_some() {
                return Err(mistake(&"hosts", "another entry is about hosts"));
            }
            hosts = Some(list_hosts(value, user_home)?);
            continue;
        }
        let mut permits: Vec<Permit> = serde_json::from_value(value)?;
        for permit in &mut permits {
            if Worker::from_name(&permit.harness).is_none() {
                let names = Worker::ALL.map(Worker::name).join(", ");
                return Err(mistake(
                    &permit.harness,
                    &format!("the harnesses are {names}"),
                ));
            }
            permit.account = permit.account.take().map(|it| expand(&it, user_home));
        }
        // An entry without a directory would allow everything.
        let directory = rooted(Path::new(&key), user_home)?;
        let directory = real_directory(&directory).map_err(|error| at(&directory, &error))?;
        if directories.insert(directory, permits).is_some() {
            return Err(mistake(&key, "another entry is about the same directory"));
        }
    }
    Ok(Some((directories, hosts.unwrap_or_default())))
}

/// The hosts that may be reached, and where the user says that folders are there.
fn list_hosts(value: Value, user_home: &Path) -> io::Result<BTreeMap<String, Folders>> {
    let hosts: BTreeMap<String, Folders> = serde_json::from_value(value)?;
    let read = |(host, folders): (String, Folders)| {
        if is_host(&host) {
            Ok((host, list_folders(&folders, user_home)?))
        } else {
            Err(mistake(&host, "not a host name"))
        }
    };
    hosts.into_iter().map(read).collect()
}

fn list_folders(written: &Folders, user_home: &Path) -> io::Result<Folders> {
    let mut folders = Folders::new();
    for (here, there) in written {
        // A command begins in the home there.
        folders.insert(rooted(here, user_home)?, rooted(there, Path::new(""))?);
    }
    // A session names the directory that a link leads to.
    for (here, there) in folders.clone() {
        if let Ok(real) = fs::canonicalize(here) {
            folders.entry(real).or_insert(there);
        }
    }
    Ok(folders)
}

/// What is wrong with something in the file.
fn mistake(subject: &dyn fmt::Display, reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{subject}: {reason}"))
}

fn describe(harness: &str, model: Option<&str>, account: Option<&str>) -> String {
    let model = model.map_or_else(String::new, |it| format!(" {it}"));
    let account = account.map_or_else(String::new, |it| format!(" on the account of {it}"));
    format!("{harness}{model}{account}")
}

/// A path as the user writes it, in which `~` stands for the home.
fn expand(path: &Path, home: &Path) -> PathBuf {
    let below = path.strip_prefix("~").map(|rest| home.join(rest));
    below.unwrap_or_else(|_| path.to_path_buf())
}

/// The same for a path that must not depend on where somebody is.
fn rooted(path: &Path, home: &Path) -> io::Result<PathBuf> {
    if path.is_absolute() || path.starts_with("~") {
        Ok(expand(path, home))
    } else {
        Err(mistake(&path.display(), "neither from / nor from ~"))
    }
}

fn fits(name: &str, pattern: &str) -> bool {
    match pattern.split_once('*') {
        None => name == pattern,
        Some((start, end)) => name.strip_prefix(start).is_some_and(|rest| {
            let mut ends = (0..=rest.len()).filter_map(|it| rest.get(it..));
            ends.any(|rest| fits(rest, end))
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::{fits, is_host};

    #[test]
    fn host_names_follow_ssh_rules() {
        assert!(
            ["builder", "gpu-01", "a.b_c-2", "9box", "Builder"]
                .into_iter()
                .all(is_host)
        );
        assert!(
            !["", "-bad", ".dot", "_srv", "u@h", "a/b", "a b"]
                .into_iter()
                .any(is_host)
        );
    }

    #[test]
    fn a_star_stands_for_any_text() {
        for (pattern, name, expected) in [
            ("opus", "opus", true),
            ("opus", "opus-5", false),
            ("opus*", "opus", true),
            ("*/deepseek-*", "openrouter/deepseek/deepseek-v4", true),
            ("*/deepseek-*", "deepseek-v4", false),
            ("gpt-*-luna", "gpt-6-luna", true),
            ("gpt-*-luna", "gpt-6-luna-2", false),
            ("*", "", true),
            ("", "opus", false),
        ] {
            assert_eq!(fits(name, pattern), expected, "{pattern} {name}");
        }
    }
}
