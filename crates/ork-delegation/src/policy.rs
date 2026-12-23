//! What the user allows to be used where. They write that into a file, and nothing here changes it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

use ork_home::at;
use serde::Deserialize;

use crate::Order;

/// The file, in the home of the user.
const FILE: &str = ".config/ork/policy.json";

/// What may be used in a directory and below it. Where nothing is listed, everything may be.
pub struct Policy {
    file: PathBuf,
    directories: BTreeMap<PathBuf, Vec<Permit>>,
}

/// Something that may be used. What it leaves out does not matter.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Permit {
    harness: String,
    /// In this, `*` stands for any text.
    model: Option<String>,
    /// As an order names it.
    account: Option<PathBuf>,
}

/// An order that the user does not allow.
#[derive(Debug)]
pub struct Refusal {
    order: String,
    directory: PathBuf,
    permits: String,
    file: PathBuf,
}

impl Policy {
    /// Reads the file, if there is one. A mistake in it is an error, because it could allow too much.
    pub fn read(user_home: &Path) -> io::Result<Self> {
        let file = user_home.join(FILE);
        let text = match fs::read(&file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => b"{}".to_vec(),
            text => text.map_err(|error| at(&file, &error))?,
        };
        let listed: BTreeMap<PathBuf, Vec<Permit>> =
            serde_json::from_slice(&text).map_err(|error| at(&file, &error.into()))?;
        let mut directories = BTreeMap::new();
        for (directory, mut permits) in listed {
            for permit in &mut permits {
                permit.account = permit.account.take().map(|it| expand(&it, user_home));
            }
            let directory = resolve(&expand(&directory, user_home));
            directories.insert(directory.map_err(|error| at(&file, &error))?, permits);
        }
        Ok(Self { file, directories })
    }

    /// Refuses an order that is not allowed in each of these places.
    pub fn check(&self, order: &Order, places: &[&Path]) -> Result<(), Refusal> {
        for place in places {
            // The closest directory counts.
            let mut around = place.ancestors();
            let listed = around.find_map(|it| self.directories.get_key_value(it));
            let Some((directory, permits)) = listed else {
                continue;
            };
            if !permits.iter().any(|permit| permit.covers(order)) {
                let permits: Vec<_> = permits.iter().map(ToString::to_string).collect();
                return Err(Refusal {
                    order: describe(&order.harness, Some(&order.model), Some(&order.account)),
                    directory: directory.clone(),
                    permits: permits.join(", "),
                    file: self.file.clone(),
                });
            }
        }
        Ok(())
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
        let permits = match self.permits.as_str() {
            "" => "nothing",
            permits => permits,
        };
        write!(
            formatter,
            "the user does not allow {} in {}\nallowed there: {permits}\nonly the user changes that, \
             in {}",
            self.order,
            self.directory.display(),
            self.file.display()
        )
    }
}

fn describe(harness: &str, model: Option<&str>, account: Option<&str>) -> String {
    let model = model.map_or_else(String::new, |it| format!(" {it}"));
    let account = account.map_or_else(String::new, |it| format!(" on the account of {it}"));
    format!("{harness}{model}{account}")
}

/// A path as the user writes it, in which `~` stands for their home.
fn expand(path: &Path, user_home: &Path) -> PathBuf {
    let below = path.strip_prefix("~").map(|rest| user_home.join(rest));
    below.unwrap_or_else(|_| path.to_path_buf())
}

/// The directory that a path leads to. One that is missing would allow everything.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    if path.is_relative() {
        let reason = format!("{}: neither from / nor from ~", path.display());
        return Err(io::Error::new(io::ErrorKind::InvalidData, reason));
    }
    fs::canonicalize(path).map_err(|error| at(path, &error))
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
    use super::fits;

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
